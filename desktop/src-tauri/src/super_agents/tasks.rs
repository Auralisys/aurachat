//! Persistent objectives for the Activities board. Execution and the user's acceptance are separate:
//! nested delegations belong to their objective, while plan/activity snapshots belong to one task.
use super::{agents::direct_id, new_id, now, Actor};
use crate::localdb::sql;
use crate::plan::{Item, Status};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use tauri::Emitter;

const COLUMNS: &str = "id,agent_id,from_agent,title,state,project_id,conversation_id,note,kind,parent_id,source_ref,review,revision,plan,activity,result,reviewed_at,created_at,updated_at";

#[derive(Clone, Serialize)]
pub(crate) struct Task {
    pub id: String, pub agent_id: String, pub from_agent: Option<String>, pub title: String,
    pub state: String, pub project_id: Option<String>, pub conversation_id: Option<String>,
    pub note: Option<String>, pub kind: String, pub parent_id: Option<String>, pub source_ref: Value,
    pub review: String, pub revision: i64, pub plan: Vec<Item>, pub activity: Value, pub result: String,
    pub reviewed_at: Option<i64>, pub created_at: i64, pub updated_at: i64,
}

fn json_column<T: serde::de::DeserializeOwned>(row: &rusqlite::Row, index: usize) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    serde_json::from_str(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(e)))
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id:r.get(0)?, agent_id:r.get(1)?, from_agent:r.get(2)?, title:r.get(3)?, state:r.get(4)?,
        project_id:r.get(5)?, conversation_id:r.get(6)?, note:r.get(7)?, kind:r.get(8)?, parent_id:r.get(9)?,
        source_ref:json_column(r, 10)?, review:r.get(11)?, revision:r.get(12)?, plan:json_column(r, 13)?,
        activity:json_column(r, 14)?, result:r.get(15)?, reviewed_at:r.get(16)?, created_at:r.get(17)?, updated_at:r.get(18)?,
    })
}

pub(crate) fn get(c: &Connection, id: &str) -> Result<Task, String> {
    sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE id=?1"), [id], row).optional())?.ok_or("task_not_found".into())
}

fn event(c: &Connection, id: &str, kind: &str, actor: &str, body: &str) -> Result<(), String> {
    sql(c.execute("INSERT INTO agent_task_events(task_id,kind,actor,body,created_at) VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![id, kind, actor, body, now()])).map(|_| ())
}

pub(crate) fn changed(app: &tauri::AppHandle) { let _ = app.emit("agent-tasks-changed", json!({})); }

fn active(c: &Connection, agent: &str, chat: &str) -> rusqlite::Result<Vec<Task>> {
    c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE agent_id=?1 AND coalesce(conversation_id,?3)=?2
        AND state IN ('queued','running') ORDER BY created_at,id"))?
        .query_map(rusqlite::params![agent, chat, direct_id(agent)], row)?.collect()
}

pub(crate) fn single(c: &Connection, agent: &str, chat: &str) -> rusqlite::Result<Option<Task>> {
    let mut tasks = active(c, agent, chat)?;
    Ok((tasks.len() == 1).then(|| tasks.remove(0)))
}

/// Called in the same transaction as a delegation. Only an unambiguous current objective is its parent.
pub(crate) fn delegated(c: &Connection, id: &str, from: &str, source: Option<&Value>) -> Result<(), String> {
    let parent = match source.and_then(|s| s["conversation_id"].as_str()) {
        Some(chat) => sql(single(c, from, chat))?, None => None,
    };
    let project = match parent.as_ref().and_then(|p| p.project_id.as_deref()) {
        Some(id) => Some(id.to_string()),
        None => match source.and_then(|s| s["conversation_id"].as_str()) {
            Some(chat) => sql(c.query_row("SELECT project_id FROM conversations WHERE id=?1", [chat], |r| r.get::<_, Option<String>>(0)).optional())?.flatten(),
            None => None,
        },
    };
    sql(c.execute("UPDATE agent_tasks SET parent_id=?2,source_ref=?3,project_id=?4,activity=?5 WHERE id=?1",
        rusqlite::params![id, parent.as_ref().map(|t| &t.id), source.unwrap_or(&json!({})).to_string(), project, json!({"kind":"queued"}).to_string()]))?;
    event(c, id, "created", from, "")?;
    if let Some(parent) = parent { touch(c, &parent.id)?; }
    Ok(())
}

fn touch(c: &Connection, id: &str) -> Result<(), String> {
    sql(c.execute("UPDATE agent_tasks SET revision=revision+1,updated_at=?2 WHERE id=?1", rusqlite::params![id, now()])).map(|_| ())
}

/// A plan (not a casual chat message) or opening a project task creates an objective automatically.
/// A shared turn with several tasks has no task-specific plan: never copy its progress to every task.
pub(crate) fn ensure(c: &Connection, agent: &str, chat: &str, source: &Value, body: &str, title: Option<&str>) -> Result<Option<String>, String> {
    let tasks = sql(active(c, agent, chat))?;
    if !tasks.is_empty() { return Ok((tasks.len() == 1).then(|| tasks[0].id.clone())); }
    if source["conversation_id"] != chat || source["message_index"].as_u64().is_none()
        || (source.get("from_agent").is_some() && title.is_none()) { return Ok(None); }
    let existing = sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE agent_id=?1 AND source_ref=?2 AND kind='objective' ORDER BY created_at DESC LIMIT 1"),
        rusqlite::params![agent, source.to_string()], row).optional())?;
    if let Some(task) = existing {
        if task.conversation_id.as_deref() != Some(chat) { return Ok(None); } // the work moved to a project chat
        retire_children(c, &task.id)?;
        sql(c.execute("UPDATE agent_tasks SET state='running',review='pending',reviewed_at=NULL,plan='[]',result='',activity=?2 WHERE id=?1",
            rusqlite::params![task.id, json!({"kind":"working"}).to_string()]))?;
        touch(c, &task.id)?;
        event(c, &task.id, "started", agent, "")?;
        return Ok(Some(task.id));
    }
    let title: String = title.unwrap_or_else(|| body.lines().find(|line| !line.trim().is_empty()).unwrap_or("")).trim().chars().take(200).collect();
    if title.is_empty() { return Err("task_title_required".into()); }
    let project: Option<String> = sql(c.query_row("SELECT project_id FROM conversations WHERE id=?1 AND deleted_at IS NULL", [chat], |r| r.get(0)))?;
    let id = new_id("t_");
    sql(c.execute("INSERT INTO agent_tasks(id,agent_id,from_agent,title,note,conversation_id,project_id,kind,state,source_ref,activity,created_at,updated_at)
        VALUES(?1,?2,?3,?4,?5,?6,?7,'objective','running',?8,?9,?10,?10)",
        rusqlite::params![id, agent, source["from_agent"].as_str(), title, body, chat, project, source.to_string(), json!({"kind":"working"}).to_string(), now()]))?;
    event(c, &id, "created", agent, "")?;
    Ok(Some(id))
}

pub(crate) fn start(c: &Connection, agent: &str, chat: &str) -> Result<(), String> {
    for task in sql(active(c, agent, chat))? {
        sql(c.execute("UPDATE agent_tasks SET state='running',activity=?2 WHERE id=?1", rusqlite::params![task.id, json!({"kind":"working"}).to_string()]))?;
        touch(c, &task.id)?;
        event(c, &task.id, "started", agent, "")?;
    }
    Ok(())
}

pub(crate) fn activate(c: &Connection, id: &str) -> Result<(), String> {
    let task = get(c, id)?;
    if task.state != "queued" { return Ok(()); }
    sql(c.execute("UPDATE agent_tasks SET state='running',activity=?2 WHERE id=?1", rusqlite::params![id, json!({"kind":"working"}).to_string()]))?;
    touch(c, id)?;
    event(c, id, "started", &task.agent_id, "")
}

pub(crate) fn set_plan(c: &Connection, agent: &str, chat: &str, plan: &[Item]) -> Result<(), String> {
    let Some(task) = sql(single(c, agent, chat))? else { return Ok(()) };
    if task.state != "running" || task.plan == plan { return Ok(()); }
    sql(c.execute("UPDATE agent_tasks SET plan=?2 WHERE id=?1", rusqlite::params![task.id, json!(plan).to_string()]))?;
    touch(c, &task.id)
}

pub(crate) fn wait(c: &Connection, agent: &str, chat: &str, reason: Option<&str>) -> Result<(), String> {
    for task in sql(active(c, agent, chat))?.into_iter().filter(|task| task.state == "running") {
        let next = reason.map_or_else(|| json!({"kind":"working"}), |reason| json!({"kind":"waiting","reason":reason}));
        if task.activity == next { continue; }
        sql(c.execute("UPDATE agent_tasks SET activity=?2 WHERE id=?1", rusqlite::params![task.id, next.to_string()]))?;
        touch(c, &task.id)?;
        event(c, &task.id, if reason.is_some() { "waiting" } else { "resumed" }, agent, reason.unwrap_or(""))?;
    }
    Ok(())
}

pub(crate) fn tool(c: &Connection, agent: &str, chat: &str, action: &str, working: bool) -> Result<(), String> {
    let Some(task) = sql(single(c, agent, chat))? else { return Ok(()) };
    if task.state != "running" || task.activity["kind"] == "waiting" { return Ok(()); }
    let activity = if working { json!({"kind":"working","tool":action}) } else { json!({"kind":"working"}) };
    if activity == task.activity { return Ok(()); }
    sql(c.execute("UPDATE agent_tasks SET activity=?2 WHERE id=?1", rusqlite::params![task.id, activity.to_string()]))?;
    touch(c, &task.id)
}

pub(crate) fn move_to_project(c: &Connection, agent: &str, from: &str, to: &str, project: &str) -> Result<(), String> {
    for task in sql(active(c, agent, from))? {
        sql(c.execute("UPDATE agent_tasks SET conversation_id=?2,project_id=?3,activity=?4 WHERE id=?1",
            rusqlite::params![task.id, to, project, json!({"kind":"queued"}).to_string()]))?;
        touch(c, &task.id)?;
        event(c, &task.id, "project", agent, to)?;
    }
    Ok(())
}

/// Returns true only for a terminal execution. Open checklist items or delegated work keep the goal open.
pub(crate) fn finish(c: &Connection, task: &Task, outcome: &str, reply: &str) -> Result<bool, String> {
    let children: Vec<String> = sql(c.prepare("SELECT state FROM agent_tasks WHERE parent_id=?1 AND review!='superseded'")
        .and_then(|mut s| s.query_map([&task.id], |r| r.get(0))?.collect()))?;
    let waiting = if outcome != "done" { None }
        else if children.iter().any(|s| matches!(s.as_str(), "failed" | "cancelled")) { Some("error") }
        else if children.iter().any(|s| s != "done") { Some("delegation") }
        else if task.plan.iter().any(|item| item.status != Status::Done) { Some("unfinished") }
        else { None };
    let state = if waiting.is_some() { "running" } else { outcome };
    let activity = waiting.map_or_else(|| json!({"kind":"idle"}), |reason| json!({"kind":"waiting","reason":reason}));
    sql(c.execute("UPDATE agent_tasks SET state=?2,activity=?3,result=?4,review='pending',reviewed_at=NULL WHERE id=?1",
        rusqlite::params![task.id, state, activity.to_string(), reply]))?;
    touch(c, &task.id)?;
    event(c, &task.id, if waiting.is_some() { "waiting" } else if outcome == "done" { "delivered" } else { outcome },
        &task.agent_id, waiting.unwrap_or(""))?;
    Ok(waiting.is_none())
}

/// Failure before a turn could start must not leave a queued task looking as if it is working.
pub(crate) fn fail_chat(c: &Connection, chat: &str, error: &str) -> Result<(), String> {
    let tasks: Vec<Task> = sql(c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE conversation_id=?1 AND state IN ('queued','running')"))
        .and_then(|mut s| s.query_map([chat], row)?.collect()))?;
    for task in tasks {
        finish(c, &task, "failed", error)?;
    }
    Ok(())
}

fn stage(task: &Task) -> &'static str {
    match task.state.as_str() {
        "done" if task.review == "accepted" => "done",
        "done" => "review",
        "queued" => "todo",
        _ => "active",
    }
}

fn shown(c: &Connection, task: &Task, live: &HashSet<String>, full: bool) -> Result<Value, String> {
    let mut value = json!(task);
    if !full { value.as_object_mut().unwrap().remove("note"); value.as_object_mut().unwrap().remove("result"); }
    let chat = task.conversation_id.clone().unwrap_or_else(|| direct_id(&task.agent_id));
    value["conversation_id"] = json!(chat);
    value["stage"] = json!(stage(task));
    let agent_state: Option<String> = sql(c.query_row("SELECT state FROM agents WHERE id=?1 AND deleted_at IS NULL", [&task.agent_id], |r| r.get(0)).optional())?;
    let activity = if matches!(task.state.as_str(), "done" | "failed" | "cancelled") { json!({"kind":"idle"}) }
        else if agent_state.as_deref() != Some("active") { json!({"kind":"paused"}) }
        else if task.state == "queued" { json!({"kind":"queued"}) }
        else if !live.contains(&chat) && (task.activity["kind"] == "working" || matches!(task.activity["reason"].as_str(), Some("question" | "approval"))) {
            json!({"kind":"blocked","reason":"interrupted"})
        } else { task.activity.clone() };
    value["activity"] = activity;
    value["needs_input"] = json!(task.review != "superseded" && (matches!(value["activity"]["reason"].as_str(), Some("question" | "approval" | "error" | "interrupted" | "unfinished"))
        || matches!(task.state.as_str(), "failed" | "cancelled")));
    let project_name: Option<String> = match &task.project_id {
        Some(id) => sql(c.query_row("SELECT name FROM projects WHERE id=?1 AND deleted_at IS NULL", [id], |r| r.get(0)).optional())?,
        None => None,
    };
    value["project_name"] = json!(project_name);
    Ok(value)
}

fn family<'a>(root: &'a Task, all: &'a [Task]) -> Vec<&'a Task> {
    let mut members = vec![root];
    let mut seen: HashSet<&str> = HashSet::from([root.id.as_str()]);
    let mut pos = 0;
    while pos < members.len() {
        let parent = members[pos];
        for task in all.iter().filter(|task| task.parent_id.as_deref() == Some(parent.id.as_str())) {
            if seen.insert(&task.id) { members.push(task); }
        }
        pos += 1;
    }
    members
}

fn objective(c: &Connection, root: &Task, all: &[Task], live: &HashSet<String>, full: bool) -> Result<Value, String> {
    let members = family(root, all);
    let mut out = shown(c, root, live, full)?;
    let children: Vec<Value> = members.iter().skip(1).map(|t| shown(c, t, live, full)).collect::<Result<_, _>>()?;
    // Waiting for the user takes precedence; otherwise show who is actually executing this objective.
    let performer = children.iter().chain(std::iter::once(&out)).find(|t| t["needs_input"] == true)
        .or_else(|| children.iter().rev().chain(std::iter::once(&out)).find(|t| t["activity"]["kind"] == "working"))
        .unwrap_or(&out);
    let performer_id = performer["id"].clone();
    out["performer_id"] = performer_id;
    out["needs_input"] = json!(out["needs_input"] == true || children.iter().any(|t| t["needs_input"] == true));
    out["children"] = json!(children);
    out["updated_at"] = json!(members.iter().map(|t| t.updated_at).max().unwrap_or(root.updated_at));
    if full {
        let mut events = vec![];
        for member in members {
            let own: Vec<Value> = sql(c.prepare("SELECT id,task_id,kind,actor,body,created_at FROM agent_task_events WHERE task_id=?1 ORDER BY id")
                .and_then(|mut s| s.query_map([&member.id], |r| Ok(json!({"id":r.get::<_, i64>(0)?, "task_id":r.get::<_, String>(1)?,
                    "kind":r.get::<_, String>(2)?, "actor":r.get::<_, String>(3)?, "body":r.get::<_, String>(4)?, "created_at":r.get::<_, i64>(5)?})))?.collect()))?;
            events.extend(own);
        }
        events.sort_by_key(|e| e["id"].as_i64());
        out["events"] = json!(events);
    }
    Ok(out)
}

fn all(c: &Connection) -> rusqlite::Result<Vec<Task>> {
    c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks ORDER BY created_at DESC,id"))?.query_map([], row)?.collect()
}

pub(crate) fn list(c: &Connection, live: &HashSet<String>) -> Result<Vec<Value>, String> {
    let all = sql(all(c))?;
    let ids: HashSet<&str> = all.iter().map(|t| t.id.as_str()).collect();
    all.iter().filter(|t| t.parent_id.as_deref().is_none_or(|id| !ids.contains(id)))
        .map(|t| objective(c, t, &all, live, false)).collect()
}

pub(crate) fn detail(c: &Connection, id: &str, live: &HashSet<String>) -> Result<Value, String> {
    let all = sql(all(c))?;
    let task = all.iter().find(|t| t.id == id).ok_or("task_not_found")?;
    objective(c, task, &all, live, true)
}

/// No model tool calls this service. A stale drawer cannot accept a newer delivery.
pub(crate) fn review(c: &Connection, actor: &Actor, id: &str, revision: i64, decision: &str, feedback: &str) -> Result<Task, String> {
    if *actor != Actor::User { return Err("user_decision_required".into()); }
    let task = get(c, id)?;
    if task.parent_id.is_some() { return Err("task_nested_review".into()); }
    if task.revision != revision { return Err("task_revision_conflict".into()); }
    match decision {
        "accept" => {
            if task.state != "done" || task.review == "accepted" { return Err("task_not_delivered".into()); }
            let unfinished: i64 = sql(c.query_row("SELECT count(*) FROM agent_tasks WHERE parent_id=?1 AND review!='superseded' AND state!='done'", [id], |r| r.get(0)))?;
            if unfinished != 0 { return Err("task_not_delivered".into()); }
            sql(c.execute("UPDATE agent_tasks SET review='accepted',reviewed_at=?2 WHERE id=?1", rusqlite::params![id, now()]))?;
            event(c, id, "accepted", "user", "")?;
        }
        "changes" => {
            let feedback = feedback.trim();
            if feedback.is_empty() { return Err("task_feedback_required".into()); }
            if feedback.chars().count() > 8000 { return Err("body_too_long".into()); }
            if task.review == "accepted" || task.state == "queued" { return Err("task_not_delivered".into()); }
            let chat = task.conversation_id.clone().unwrap_or_else(|| direct_id(&task.agent_id));
            let owner: Option<String> = sql(c.query_row("SELECT agent_id FROM conversations WHERE id=?1 AND deleted_at IS NULL", [&chat], |r| r.get(0)).optional())?.flatten();
            if owner.as_deref() != Some(&task.agent_id) { return Err("task_chat_unavailable".into()); }
            retire_children(c, id)?;
            sql(c.execute("UPDATE agent_tasks SET state='queued',review='changes_requested',reviewed_at=NULL,plan='[]',result='',activity=?2 WHERE id=?1",
                rusqlite::params![id, json!({"kind":"queued"}).to_string()]))?;
            event(c, id, "changes_requested", "user", feedback)?;
        }
        _ => return Err("invalid_task_decision".into()),
    }
    touch(c, id)?;
    get(c, id)
}

fn retire_children(c: &Connection, id: &str) -> Result<(), String> {
    let descendants = "WITH RECURSIVE children(id) AS (SELECT id FROM agent_tasks WHERE parent_id=?1 UNION SELECT t.id FROM agent_tasks t JOIN children ON t.parent_id=children.id)";
    let open: i64 = sql(c.query_row(&format!("{descendants} SELECT count(*) FROM agent_tasks WHERE id IN children AND state IN ('queued','running')"), [id], |r| r.get(0)))?;
    if open > 0 { return Err("task_children_running".into()); }
    // Keep failed/cancelled outcomes as evidence of the earlier attempt, never turn them into success.
    sql(c.execute(&format!("{descendants} UPDATE agent_tasks SET review='superseded' WHERE id IN children"), [id])).map(|_| ())
}
