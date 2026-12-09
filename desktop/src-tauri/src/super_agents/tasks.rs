//! Persistent objectives for the Activities board. Execution and the user's acceptance are separate:
//! nested delegations belong to their objective, while plan/activity snapshots belong to one task.
use super::{agents::direct_id, new_id, now, Actor};
use crate::localdb::sql;
use crate::plan::{Item, Status};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use tauri::Emitter;

const COLUMNS: &str = "id,agent_id,from_agent,title,state,project_id,conversation_id,note,kind,parent_id,source_ref,review,revision,plan,activity,result,reviewed_at,created_at,updated_at,estimate_minutes,active_ms,active_since,title_state";

/// Longest title of an objective; a model or the user may shorten it, never exceed it.
pub(crate) const TITLE_MAX: usize = 60;
/// A completed objective disappears (with its delegations, history and hidden chats) after this long.
pub(crate) const KEEP_DONE_MS: i64 = 7 * 24 * 3600 * 1000;

#[derive(Clone, Serialize)]
pub(crate) struct Task {
    pub id: String, pub agent_id: String, pub from_agent: Option<String>, pub title: String,
    pub state: String, pub project_id: Option<String>, pub conversation_id: Option<String>,
    pub note: Option<String>, pub kind: String, pub parent_id: Option<String>, pub source_ref: Value,
    pub review: String, pub revision: i64, pub plan: Vec<Item>, pub activity: Value, pub result: String,
    pub reviewed_at: Option<i64>, pub created_at: i64, pub updated_at: i64,
    pub estimate_minutes: Option<i64>, pub active_ms: i64, pub active_since: Option<i64>, pub title_state: String,
}

/// First non-blank line, one space between words, at most `TITLE_MAX` characters.
pub(crate) fn clean_title(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
    line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE_MAX).collect::<String>().trim().to_string()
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
        estimate_minutes:r.get(19)?, active_ms:r.get(20)?, active_since:r.get(21)?, title_state:r.get(22)?,
    })
}

pub(crate) fn get(c: &Connection, id: &str) -> Result<Task, String> {
    sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE id=?1"), [id], row).optional())?.ok_or("task_not_found".into())
}

fn event(c: &Connection, id: &str, kind: &str, actor: &str, body: &str) -> Result<(), String> {
    if matches!(kind, "project" | "created" | "started" | "resumed" | "interrupted" | "delivered" | "failed" | "cancelled" | "changes_requested") {
        let owner: Option<String> = sql(c.query_row("SELECT coalesce(c.agent_id,t.agent_id) FROM agent_tasks t JOIN conversations c ON c.id=t.conversation_id
            WHERE t.id=?1 AND c.origin='agent'", [id], |r| r.get(0)).optional())?;
        if let Some(agent) = owner { super::enqueue_agent(c, &agent)?; }
    }
    sql(c.execute("INSERT INTO agent_task_events(task_id,kind,actor,body,created_at) VALUES(?1,?2,?3,?4,?5)",
        rusqlite::params![id, kind, actor, body, now()])).map(|_| ())
}

pub(crate) fn changed(app: &tauri::AppHandle) { let _ = app.emit("agent-tasks-changed", json!({})); }

fn active(c: &Connection, agent: &str, chat: &str) -> rusqlite::Result<Vec<Task>> {
    // An objective with no chat yet (added by hand, waiting for its agent) is not in any chat.
    c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE agent_id=?1 AND coalesce(conversation_id,?3)=?2
        AND state IN ('queued','running') AND coalesce(json_extract(activity,'$.interrupted'),0)=0
        AND NOT (kind='objective' AND conversation_id IS NULL) ORDER BY created_at,id"))?
        .query_map(rusqlite::params![agent, chat, direct_id(agent)], row)?.collect()
}

pub(crate) fn single(c: &Connection, agent: &str, chat: &str) -> rusqlite::Result<Option<Task>> {
    let mut tasks = active(c, agent, chat)?;
    Ok((tasks.len() == 1).then(|| tasks.remove(0)))
}

/// The newest delivered objective of the current session of the chat that the user has not completed yet:
/// a closed session (`sessions::close`) takes its deliveries with it.
fn in_review(c: &Connection, agent: &str, chat: &str) -> Result<Option<Task>, String> {
    sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE agent_id=?1 AND conversation_id=?2 AND kind='objective' AND parent_id IS NULL
        AND state='done' AND review='pending' AND updated_at>?3 ORDER BY updated_at DESC,rowid DESC LIMIT 1"),
        rusqlite::params![agent, chat, session_start(c, chat)?], row).optional())
}

/// When the current session of a chat began: the first message after its last close, or now while the turn
/// that opens a new session runs (its message is saved at the end); 0 for a chat never closed.
/// Messages are ordered by `seq`, not by time: an automatic close is stamped before its turn delivers.
fn session_start(c: &Connection, chat: &str) -> Result<i64, String> {
    let closed: Option<i64> = sql(c.query_row("SELECT max(m.seq) FROM messages m,
        json_each(CASE WHEN instr(m.body,'\"session\"') AND json_valid(m.body) THEN m.body ELSE '{}' END,'$.activity') e
        WHERE m.conversation_id=?1 AND json_extract(e.value,'$.kind')='session' AND json_extract(e.value,'$.action')='close'", [chat], |r| r.get(0)))?;
    let Some(seq) = closed else { return Ok(0) };
    let first: Option<i64> = sql(c.query_row("SELECT min(json_extract(body,'$.created_at')) FROM messages WHERE conversation_id=?1 AND seq>?2",
        rusqlite::params![chat, seq], |r| r.get(0)))?;
    Ok(first.unwrap_or_else(now))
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

const DESCENDANTS: &str = "WITH RECURSIVE children(id) AS (SELECT id FROM agent_tasks WHERE parent_id=?1 UNION SELECT t.id FROM agent_tasks t JOIN children ON t.parent_id=children.id)";

fn touch(c: &Connection, id: &str) -> Result<(), String> {
    sql(c.execute("UPDATE agent_tasks SET revision=revision+1,updated_at=?2 WHERE id=?1", rusqlite::params![id, now()]))?;
    account(c, id)
}

/// The effective time runs only while someone really works on the objective: its own turn, or a
/// delegated/project chat of it. Questions, approvals, errors and unfinished plans do not count.
fn ticking(c: &Connection, task: &Task) -> Result<bool, String> {
    if task.state != "running" || task.agent_id.is_empty() { return Ok(false); }
    if task.activity["kind"] == "working" { return Ok(true); }
    sql(c.query_row(&format!("{DESCENDANTS} SELECT EXISTS(SELECT 1 FROM agent_tasks
        WHERE id IN children AND state='running' AND review!='superseded' AND json_extract(activity,'$.kind')='working')"), [&task.id], |r| r.get(0)))
}

/// Opens or closes the clock of the task and of its coordinators after any change.
fn account(c: &Connection, id: &str) -> Result<(), String> {
    let mut next = Some(id.to_string());
    for _ in 0..8 {
        let Some(id) = next.take() else { break };
        let Some(task) = sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE id=?1"), [&id], row).optional())? else { break };
        match (ticking(c, &task)?, task.active_since) {
            (true, None) => { sql(c.execute("UPDATE agent_tasks SET active_since=?2 WHERE id=?1", rusqlite::params![id, now()]))?; }
            (false, Some(since)) => { sql(c.execute("UPDATE agent_tasks SET active_ms=active_ms+?2,active_since=NULL WHERE id=?1",
                rusqlite::params![id, (now() - since).max(0)]))?; }
            _ => {}
        }
        next = task.parent_id;
    }
    Ok(())
}

/// Closes the open interval of a task at the last moment the app knew the work was alive.
fn close_clock(c: &Connection, id: &str) -> Result<(), String> {
    sql(c.execute("UPDATE agent_tasks SET active_ms=active_ms+max(0,min(?2,updated_at)-active_since),active_since=NULL WHERE id=?1 AND active_since IS NOT NULL",
        rusqlite::params![id, now()])).map(|_| ())
}

/// A plan (not a casual chat message) or opening a project task creates an objective automatically,
/// unless the same activity already has one in progress or waiting for the user's check: that one is
/// reused. Work that is different is started with the agent's `task_update` (`new_task`).
/// A shared turn with several tasks has no task-specific plan: never copy its progress to every task.
pub(crate) fn ensure(c: &Connection, agent: &str, chat: &str, source: &Value, body: &str, title: Option<&str>) -> Result<Option<String>, String> {
    let tasks = sql(active(c, agent, chat))?;
    if !tasks.is_empty() { return Ok((tasks.len() == 1).then(|| tasks[0].id.clone())); }
    if source["conversation_id"] != chat || source["message_index"].as_u64().is_none()
        || (source.get("from_agent").is_some() && title.is_none()) { return Ok(None); }
    // What a chat opened by an agent does belongs to the objective that opened it: never a card of its own.
    if child_chat(c, chat)? { return Ok(None); }
    let existing = sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE agent_id=?1 AND source_ref=?2 AND kind='objective' ORDER BY created_at DESC LIMIT 1"),
        rusqlite::params![agent, source.to_string()], row).optional())?;
    // The user opened exactly one delivered objective to correct it: that one, before any heuristic.
    if existing.is_none() {
        if let Some(task) = anchored(c, agent, chat)? {
            forget_anchor(chat);
            reopen(c, &task, agent)?;
            return Ok(Some(task.id));
        }
    }
    if let Some(task) = existing {
        // Completed by the user, or its work moved to a project chat: never reopened by a later plan of the same message.
        if task.review == "accepted" || task.activity["interrupted"] == true || task.conversation_id.as_deref() != Some(chat) { return Ok(None); }
        retire_children(c, &task.id)?;
        reopen(c, &task, agent)?;
        return Ok(Some(task.id));
    }
    if let Some(task) = in_review(c, agent, chat)? {
        reopen(c, &task, agent)?;
        return Ok(Some(task.id));
    }
    create(c, agent, chat, source, body, title).map(Some)
}

/// Back to work on the same objective: its title, estimate and the time already spent are kept.
fn reopen(c: &Connection, task: &Task, agent: &str) -> Result<(), String> {
    sql(c.execute("UPDATE agent_tasks SET state='running',review='pending',reviewed_at=NULL,plan='[]',result='',activity=?2 WHERE id=?1",
        rusqlite::params![task.id, json!({"kind":"working"}).to_string()]))?;
    touch(c, &task.id)?;
    event(c, &task.id, "started", agent, "")
}

/// A new objective in the chat. Without a given title the first line of the request is the provisional
/// one (it is shortened later by the model chosen for the agent, see `board::summarize`).
pub(crate) fn create(c: &Connection, agent: &str, chat: &str, source: &Value, body: &str, title: Option<&str>) -> Result<String, String> {
    let given = title.map(clean_title).filter(|t| !t.is_empty());
    let text = given.clone().unwrap_or_else(|| clean_title(body));
    if text.is_empty() { return Err("task_title_required".into()); }
    let project: Option<String> = sql(c.query_row("SELECT project_id FROM conversations WHERE id=?1 AND deleted_at IS NULL", [chat], |r| r.get(0)).optional())?.flatten();
    let id = new_id("t_");
    let t = now();
    sql(c.execute("INSERT INTO agent_tasks(id,agent_id,from_agent,title,note,conversation_id,project_id,kind,state,source_ref,activity,title_state,active_since,created_at,updated_at)
        VALUES(?1,?2,?3,?4,?5,?6,?7,'objective','running',?8,?9,?10,?11,?11,?11)",
        rusqlite::params![id, agent, source["from_agent"].as_str(), text, body, chat, project, source.to_string(), json!({"kind":"working"}).to_string(),
            if given.is_some() { "estimate" } else { "pending" }, t]))?;
    event(c, &id, "created", agent, "")?;
    Ok(id)
}

/// A human follow-up continues the selected delivery, or the latest unchecked one when the chat is
/// otherwise idle. Keep that delivery for this turn in case the model identifies genuinely new work.
pub(crate) fn start(c: &Connection, agent: &str, chat: &str, human: bool) -> Result<Option<Task>, String> {
    let active = sql(active(c, agent, chat))?;
    if human && active.is_empty() {
        let selected = match anchored(c, agent, chat)? {
            Some(task) => { forget_anchor(chat); Some(task) }
            None => in_review(c, agent, chat)?,
        };
        if let Some(task) = selected {
            reopen(c, &task, agent)?;
            return Ok(Some(task));
        }
    }
    for task in active {
        // An objective that waits for its delegations/chats is not working again because its chat got a message.
        if task.state == "running" && task.activity["kind"] == "waiting" && task.activity["reason"] == "delegation" && open_children(c, &task.id)? { continue; }
        if task.activity["reason"] == "error" {
            sql(c.execute(&format!("{DESCENDANTS} UPDATE agent_tasks SET review='superseded' WHERE id IN children AND state IN ('failed','cancelled')"), [&task.id]))?;
        }
        sql(c.execute("UPDATE agent_tasks SET state='running',activity=?2 WHERE id=?1", rusqlite::params![task.id, json!({"kind":"working"}).to_string()]))?;
        touch(c, &task.id)?;
        event(c, &task.id, "started", agent, "")?;
    }
    Ok(None)
}

fn open_children(c: &Connection, id: &str) -> Result<bool, String> {
    Ok(sql(c.query_row(&format!("{DESCENDANTS} SELECT count(*) FROM agent_tasks WHERE id IN children AND state IN ('queued','running') AND review!='superseded'"),
        [id], |r| r.get::<_, i64>(0)))? > 0)
}

/// Different work in the same chat (the agent said so with `task_update`): a new objective, whatever
/// is already open there. The one already delivered stays in review for the user.
pub(crate) fn fresh(c: &Connection, agent: &str, chat: &str, source: &Value, body: &str, title: Option<&str>, previous: Option<&Task>) -> Result<String, String> {
    if child_chat(c, chat)? { return Err("task_unavailable".into()); }
    if let Some(task) = previous.filter(|t| t.agent_id == agent && t.conversation_id.as_deref() == Some(chat)) {
        if sql(single(c, agent, chat))?.is_some_and(|active| active.id == task.id) {
            if open_children(c, &task.id)? { return Err("task_children_running".into()); }
            sql(c.execute("UPDATE agent_tasks SET state='done',activity=?2,result=?3,plan=?4,active_since=NULL,active_ms=?5,
                revision=revision+1,updated_at=?6 WHERE id=?1", rusqlite::params![task.id,task.activity.to_string(),task.result,
                    json!(task.plan).to_string(),task.active_ms,task.updated_at]))?;
        }
    }
    let source = if source["conversation_id"] == chat { source.clone() } else { json!({"conversation_id": chat}) };
    create(c, agent, chat, &source, body, title)
}

/// A project chat that an objective opened: a row of its own that executes in that chat, never a card.
/// The objective stays in the chat it came from and waits for the chats it opened.
pub(crate) fn open_chat(c: &Connection, root: &str, agent: &str, chat: &str, project: &str, title: &str, note: &str) -> Result<String, String> {
    let task = get(c, root)?;
    let id = new_id("t_");
    let t = now();
    sql(c.execute("INSERT INTO agent_tasks(id,agent_id,title,note,conversation_id,project_id,kind,parent_id,state,source_ref,activity,created_at,updated_at)
        VALUES(?1,?2,?3,?4,?5,?6,'chat',?7,'queued','{}',?8,?9,?9)", rusqlite::params![id, agent, clean_title(title), note, chat, project, root, json!({"kind":"queued"}).to_string(), t]))?;
    event(c, &id, "created", agent, "")?;
    if task.project_id.is_none() { sql(c.execute("UPDATE agent_tasks SET project_id=?2 WHERE id=?1", rusqlite::params![root, project]))?; }
    touch(c, root)?;
    event(c, root, "project", agent, chat)?;
    Ok(id)
}

pub(crate) fn activate(c: &Connection, id: &str) -> Result<(), String> {
    let task = get(c, id)?;
    if task.state != "queued" || task.activity["interrupted"] == true { return Ok(()); }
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
    let children: Vec<String> = sql(c.prepare(&format!("{DESCENDANTS} SELECT state FROM agent_tasks WHERE id IN children AND review!='superseded'"))
        .and_then(|mut s| s.query_map([&task.id], |r| r.get(0))?.collect()))?;
    let waiting = if outcome != "done" { None }
        else if task.activity["kind"] == "waiting" && task.activity["reason"] == "question" { Some("question") }
        else if task.activity["kind"] == "waiting" && task.activity["reason"] == "approval" { Some("approval") }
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
    if task.kind == "chat" && waiting.is_none() { settle(c, task)?; }
    Ok(waiting.is_none())
}

/// A project chat opened by an objective ended: the objective, whose own turn already ended while it
/// waited for its chats, is delivered (or reports the error) once none of them is still open.
fn settle(c: &Connection, chat: &Task) -> Result<(), String> {
    let Some(root) = chat.parent_id.as_deref() else { return Ok(()) };
    let Some(root) = sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE id=?1"), [root], row).optional())? else { return Ok(()) };
    if root.kind != "objective" || root.state != "running" || root.activity["kind"] != "waiting"
        || !matches!(root.activity["reason"].as_str(), Some("delegation" | "error")) { return Ok(()); }
    finish(c, &root, "done", &root.result).map(|_| ())
}

/// Objectives left waiting for project chats that no longer exist (a deleted chat) or whose end was missed.
pub(crate) fn settle_orphans(c: &Connection) -> Result<usize, String> {
    let lost: Vec<Task> = sql(c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks t WHERE t.kind='chat' AND t.state IN ('queued','running')
        AND t.review!='superseded' AND NOT EXISTS(SELECT 1 FROM conversations v WHERE v.id=t.conversation_id AND v.deleted_at IS NULL)"))
        .and_then(|mut s| s.query_map([], row)?.collect()))?;
    let missing = lost.len();
    for chat in lost { finish(c, &chat, "cancelled", "")?; }
    let roots: Vec<Task> = sql(c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks o WHERE kind='objective' AND parent_id IS NULL AND state='running'
        AND json_extract(activity,'$.kind')='waiting' AND json_extract(activity,'$.reason')='delegation'
        AND EXISTS(SELECT 1 FROM agent_tasks t WHERE t.parent_id=o.id AND t.kind='chat')
        AND NOT EXISTS(SELECT 1 FROM agent_tasks t WHERE t.parent_id=o.id AND t.review!='superseded' AND t.state IN ('queued','running'))"))
        .and_then(|mut s| s.query_map([], row)?.collect()))?;
    let count = roots.len();
    for root in roots { finish(c, &root, "done", &root.result)?; }
    Ok(count + missing)
}

/// Failure before a turn could start must not leave a queued task looking as if it is working.
pub(crate) fn fail_chat(c: &Connection, chat: &str, error: &str) -> Result<(), String> {
    let tasks: Vec<Task> = sql(c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE conversation_id=?1 AND state IN ('queued','running')
        AND coalesce(json_extract(activity,'$.interrupted'),0)=0"))
        .and_then(|mut s| s.query_map([chat], row)?.collect()))?;
    for task in tasks {
        finish(c, &task, "failed", error)?;
    }
    Ok(())
}

/// The board column. Anything that waits for the user (question, approval, error, interruption) is
/// in the check column too, but only a delivered objective can be completed.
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
    let unassigned = task.agent_id.is_empty();
    let chat = task.conversation_id.clone().or_else(|| (!unassigned).then(|| direct_id(&task.agent_id)));
    value["conversation_id"] = json!(chat);
    value["stage"] = json!(stage(task));
    value["unassigned"] = json!(unassigned);
    value["manual"] = json!(task.source_ref["manual"] == true);
    value["interrupted"] = json!(task.state == "queued" && task.activity["interrupted"] == true);
    value["timer_running"] = json!(task.active_since.is_some());
    value["elapsed_ms"] = json!(task.active_ms + task.active_since.map_or(0, |since| (now() - since).max(0)));
    let agent_state: Option<String> = sql(c.query_row("SELECT state FROM agents WHERE id=?1 AND deleted_at IS NULL", [&task.agent_id], |r| r.get(0)).optional())?;
    let chat_id = chat.as_deref().unwrap_or_default();
    let activity = if matches!(task.state.as_str(), "done" | "failed" | "cancelled") { json!({"kind":"idle"}) }
        else if unassigned { json!({"kind":"unassigned"}) }
        else if agent_state.as_deref() != Some("active") { json!({"kind":"paused"}) }
        else if task.state == "queued" { if value["interrupted"] == true { json!({"kind":"queued","interrupted":true}) } else { json!({"kind":"queued"}) } }
        else if !live.contains(chat_id) && (task.activity["kind"] == "working" || matches!(task.activity["reason"].as_str(), Some("question" | "approval"))) {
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

fn chat_exists(c: &Connection, id: Option<&str>) -> Result<bool, String> {
    let Some(id) = id else { return Ok(false) };
    Ok(sql(c.query_row("SELECT 1 FROM conversations WHERE id=?1 AND deleted_at IS NULL", [id], |_| Ok(())).optional())?.is_some())
}

fn child_chat(c: &Connection, id: &str) -> Result<bool, String> {
    sql(c.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND origin='agent'
        AND task_id IS NOT NULL AND deleted_at IS NULL)", [id], |r| r.get(0)))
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
    // Whatever waits for the user is in the check column; only a delivered objective can be completed.
    if out["needs_input"] == true && out["stage"] != "done" && out["interrupted"] != true { out["stage"] = json!("review"); }
    // What «Elimina» offers, from the family already in hand: no second pass over the table.
    out["deletable"] = json!(closable(root).is_ok() && !members.iter().any(|t| t.state == "running"));
    let mut links = vec![];
    for child in children.iter().rev().filter(|t| t["kind"] == "chat" && t["review"] != "superseded") {
        if !chat_exists(c, child["conversation_id"].as_str())? { continue; }
        links.push(json!({"conversation_id":child["conversation_id"], "title":child["title"], "project_id":child["project_id"],
            "project_name":child["project_name"], "state":child["state"], "activity":child["activity"]}));
    }
    if full {
        // Legacy project chats predate individual execution rows. Their migrated provenance still
        // links them to the objective; it does not imply they are currently running.
        let linked = sql(c.prepare(&format!("{DESCENDANTS} SELECT v.id,v.title,v.project_id,p.name FROM conversations v
            JOIN projects p ON p.id=v.project_id AND p.deleted_at IS NULL
            WHERE v.origin='agent' AND v.type='chat' AND v.deleted_at IS NULL AND (v.task_id=?1 OR v.task_id IN children)
            ORDER BY v.created_at,v.id")).and_then(|mut s| s.query_map([&root.id], |r| Ok(json!({
                "conversation_id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"project_id":r.get::<_,String>(2)?,
                "project_name":r.get::<_,String>(3)?,"state":null,"activity":null})))?.collect::<rusqlite::Result<Vec<_>>>()))?;
        for chat in linked {
            if let Some(existing) = links.iter_mut().find(|l| l["conversation_id"] == chat["conversation_id"]) {
                existing["title"] = chat["title"].clone();
            } else {
                links.push(chat);
            }
        }
    }
    out["chat_links"] = json!(links);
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
    c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks ORDER BY created_at DESC,rowid DESC"))?.query_map([], row)?.collect()
}

/// Delegations and the chats an objective opened are part of it, never cards of their own.
pub(crate) fn list(c: &Connection, live: &HashSet<String>) -> Result<Vec<Value>, String> {
    let all = sql(all(c))?;
    let ids: HashSet<&str> = all.iter().map(|t| t.id.as_str()).collect();
    all.iter().filter(|t| t.parent_id.as_deref().is_none_or(|id| !ids.contains(id)) && !matches!(t.kind.as_str(), "delegate" | "chat"))
        .map(|t| objective(c, t, &all, live, false)).collect()
}

pub(crate) fn detail(c: &Connection, id: &str, live: &HashSet<String>) -> Result<Value, String> {
    let all = sql(all(c))?;
    let task = all.iter().find(|t| t.id == id).ok_or("task_not_found")?;
    objective(c, task, &all, live, true)
}

fn user_only(actor: &Actor) -> Result<(), String> {
    if *actor == Actor::User { Ok(()) } else { Err("user_decision_required".into()) }
}

fn root_task(c: &Connection, id: &str) -> Result<Task, String> {
    let task = get(c, id)?;
    if task.parent_id.is_some() || matches!(task.kind.as_str(), "delegate" | "chat") { return Err("task_nested_review".into()); }
    Ok(task)
}

/// The only way to Completate: the user checked the delivered objective and clicks «Completato».
/// No model tool calls this service. A stale drawer cannot complete a newer delivery.
pub(crate) fn complete(c: &Connection, actor: &Actor, id: &str, revision: i64) -> Result<Task, String> {
    user_only(actor)?;
    let task = root_task(c, id)?;
    if task.revision != revision { return Err("task_revision_conflict".into()); }
    if task.state != "done" || task.review == "accepted" { return Err("task_not_delivered".into()); }
    let unfinished: i64 = sql(c.query_row(&format!("{DESCENDANTS} SELECT count(*) FROM agent_tasks WHERE id IN children AND review!='superseded' AND state!='done'"),
        [id], |r| r.get(0)))?;
    if unfinished != 0 { return Err("task_not_delivered".into()); }
    sql(c.execute("UPDATE agent_tasks SET review='accepted',reviewed_at=?2 WHERE id=?1", rusqlite::params![id, now()]))?;
    event(c, id, "accepted", "user", "")?;
    touch(c, id)?;
    get(c, id)
}

fn retire_children(c: &Connection, id: &str) -> Result<(), String> {
    let open: i64 = sql(c.query_row(&format!("{DESCENDANTS} SELECT count(*) FROM agent_tasks WHERE id IN children AND state IN ('queued','running')"), [id], |r| r.get(0)))?;
    if open > 0 { return Err("task_children_running".into()); }
    // Keep failed/cancelled outcomes as evidence of the earlier attempt, never turn them into success.
    sql(c.execute(&format!("{DESCENDANTS} UPDATE agent_tasks SET review='superseded' WHERE id IN children"), [id])).map(|_| ())
}

fn project_exists(c: &Connection, id: &str) -> Result<(), String> {
    sql(c.query_row("SELECT 1 FROM projects WHERE id=?1 AND deleted_at IS NULL", [id], |_| Ok(())).optional())?.map(|_| ()).ok_or_else(|| "project_not_found".into())
}

fn agent_exists(c: &Connection, id: &str) -> Result<(), String> {
    sql(c.query_row("SELECT 1 FROM agents WHERE id=?1 AND deleted_at IS NULL", [id], |_| Ok(())).optional())?.map(|_| ()).ok_or_else(|| "agent_not_found".into())
}

/// «Aggiungi attività»: the user's own task. With an agent it starts as soon as the agent is free
/// (`board::dispatch`); without one it waits for the user to assign it. No chat exists until it starts.
pub(crate) fn add(c: &Connection, actor: &Actor, title: &str, description: &str, project: Option<&str>, agent: Option<&str>) -> Result<Task, String> {
    user_only(actor)?;
    let title = clean_title(title);
    if title.is_empty() { return Err("task_title_required".into()); }
    let description = description.trim();
    if description.chars().count() > 8000 { return Err("body_too_long".into()); }
    let project = project.map(str::trim).filter(|p| !p.is_empty());
    if let Some(project) = project { project_exists(c, project)?; }
    let agent = agent.map(str::trim).filter(|a| !a.is_empty());
    if let Some(agent) = agent { agent_exists(c, agent)?; }
    let id = new_id("t_");
    let activity = if agent.is_some() { json!({"kind":"queued"}) } else { json!({"kind":"unassigned"}) };
    sql(c.execute("INSERT INTO agent_tasks(id,agent_id,title,note,project_id,kind,state,source_ref,activity,title_state,created_at,updated_at)
        VALUES(?1,?2,?3,?4,?5,'objective','queued',?6,?7,'ready',?8,?8)",
        rusqlite::params![id, agent.unwrap_or(""), title, description, project, json!({"manual":true}).to_string(), activity.to_string(), now()]))?;
    event(c, &id, "created", "user", "")?;
    get(c, &id)
}

/// A task that was added by hand and has not started (no chat yet) takes its agent from the detail.
pub(crate) fn assign(c: &Connection, actor: &Actor, id: &str, agent: &str) -> Result<Task, String> {
    user_only(actor)?;
    let task = root_task(c, id)?;
    if task.state != "queued" || task.conversation_id.is_some() || task.source_ref["manual"] != true { return Err("task_not_assignable".into()); }
    agent_exists(c, agent)?;
    sql(c.execute("UPDATE agent_tasks SET agent_id=?2,activity=?3 WHERE id=?1", rusqlite::params![id, agent, json!({"kind":"queued"}).to_string()]))?;
    touch(c, id)?;
    event(c, id, "assigned", "user", agent)?;
    get(c, id)
}

/// The agent (or the user) corrects the existing objective: a title (shortened to the limit), the
/// estimate in minutes, the project. No confirmation is asked; the title is not regenerated each turn.
pub(crate) fn describe(c: &Connection, actor: &str, id: &str, title: Option<&str>, estimate: Option<i64>, project: Option<&str>) -> Result<Task, String> {
    get(c, id)?;
    if let Some(title) = title {
        let title = clean_title(title);
        if title.is_empty() { return Err("task_title_required".into()); }
        sql(c.execute("UPDATE agent_tasks SET title=?2 WHERE id=?1", rusqlite::params![id, title]))?;
    }
    if let Some(minutes) = estimate {
        if !(1..=MAX_ESTIMATE).contains(&minutes) { return Err("estimate_invalid".into()); }
        sql(c.execute("UPDATE agent_tasks SET estimate_minutes=?2 WHERE id=?1", rusqlite::params![id, minutes]))?;
    }
    if let Some(project) = project {
        project_exists(c, project)?;
        sql(c.execute("UPDATE agent_tasks SET project_id=?2 WHERE id=?1", rusqlite::params![id, project]))?;
    }
    // What the agent states explicitly is final: the separate short model request only fills what is still missing.
    let task = get(c, id)?;
    let title_known = title.is_some() || task.title_state != "pending";
    let state = match (title_known, task.estimate_minutes.is_some() || task.title_state == "ready" && task.source_ref["manual"] == true) {
        (true, true) => "ready", (true, false) => "estimate", (false, _) => "pending",
    };
    sql(c.execute("UPDATE agent_tasks SET title_state=?2 WHERE id=?1", rusqlite::params![id, state]))?;
    touch(c, id)?;
    event(c, id, "updated", actor, "")?;
    get(c, id)
}

/// Longest estimate accepted: one week of minutes.
pub(crate) const MAX_ESTIMATE: i64 = 7 * 24 * 60;

/// A project execution corrects its parent; in the origin chat prefer the active or explicitly opened objective.
pub(crate) fn target(c: &Connection, agent: &str, chat: &str) -> Result<Option<Task>, String> {
    let mut tasks = sql(active(c, agent, chat))?;
    let found = match tasks.len() {
        0 => match anchored(c, agent, chat)? { Some(task) => Some(task), None => in_review(c, agent, chat)? },
        1 => Some(tasks.remove(0)),
        _ => return Err("task_ambiguous".into()),
    };
    match found {
        Some(task) if task.kind == "chat" => task.parent_id.as_deref().map(|parent| get(c, parent)).transpose(),
        other => Ok(other),
    }
}

static ANCHORS: Mutex<BTreeMap<String, (String, i64)>> = Mutex::new(BTreeMap::new());
const ANCHOR_MS: i64 = 30 * 60 * 1000;

/// The user opens the chat of a delivered objective from its detail to ask for a correction: the
/// next turn of that chat reopens exactly this objective, not "the newest one". Single use, 30 minutes.
pub(crate) fn anchor(c: &Connection, actor: &Actor, id: &str) -> Result<Value, String> {
    user_only(actor)?;
    let task = root_task(c, id)?;
    let chat = task.conversation_id.clone().or_else(|| (!task.agent_id.is_empty()).then(|| direct_id(&task.agent_id)));
    let ok = task.state == "done" && task.review != "accepted" && chat_exists(c, chat.as_deref())?;
    let mut anchors = ANCHORS.lock().unwrap();
    match chat {
        Some(chat) if ok => { anchors.insert(chat.clone(), (task.id, now() + ANCHOR_MS)); Ok(json!({"anchored":true,"conversation_id":chat})) }
        Some(chat) => { anchors.remove(&chat); Ok(json!({"anchored":false,"conversation_id":chat})) }
        None => Ok(json!({"anchored":false,"conversation_id":null})),
    }
}

pub(crate) fn forget_anchor(chat: &str) { ANCHORS.lock().unwrap().remove(chat); }

/// The objective the user anchored for the next turn of this chat, if it still is a delivered, unchecked one.
fn anchored(c: &Connection, agent: &str, chat: &str) -> Result<Option<Task>, String> {
    let Some((id, until)) = ANCHORS.lock().unwrap().get(chat).cloned() else { return Ok(None) };
    if until < now() { forget_anchor(chat); return Ok(None); }
    let Some(task) = sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE id=?1"), [&id], row).optional())? else { return Ok(None) };
    let own = task.conversation_id.as_deref().unwrap_or(&direct_id(agent)) == chat;
    Ok((task.agent_id == agent && own && task.parent_id.is_none() && task.state == "done" && task.review != "accepted").then_some(task))
}

/// What goes with a completed objective: its delegations, history and messages, and only the project
/// chats that its agent opened for it (never the chat it came from, never a chat of the user).
/// Returns the chats to hide; the caller refreshes the cached tree.
/// Whether an objective can be deleted. Work the agent delivered is deleted after the user's own
/// check, so that a delivery is never thrown away by mistake; one that failed, was cancelled or
/// never started is deleted as it stands — discarding an attempt is not confirming it, and it is
/// the only way those ever leave the board. Work still running stays: stopping it is another
/// action, in its chat.
fn closable(task: &Task) -> Result<(), String> {
    match task.state.as_str() {
        "running" => Err("task_running".into()),
        "done" if task.review != "accepted" => Err("task_not_completed".into()),
        _ => Ok(()),
    }
}

pub(crate) fn remove(c: &Connection, id: &str, live: &HashSet<String>) -> Result<Vec<String>, String> {
    let task = root_task(c, id)?;
    closable(&task)?;
    let running: i64 = sql(c.query_row(&format!("{DESCENDANTS} SELECT count(*) FROM agent_tasks WHERE id IN children AND state='running'"),
        [id], |r| r.get(0)))?;
    if running != 0 { return Err("task_children_running".into()); }
    let ids: Vec<String> = sql(c.prepare(&format!("{DESCENDANTS} SELECT ?1 UNION SELECT id FROM children"))
        .and_then(|mut s| s.query_map([id], |r| r.get(0))?.collect()))?;
    let members: Vec<Task> = ids.iter().map(|member| get(c, member)).collect::<Result<_, _>>()?;
    // Never the chats the work came from, nor a direct/training chat of an agent, nor one released to the user.
    let mut keep: HashSet<String> = members.iter().filter_map(|m| m.source_ref["conversation_id"].as_str().map(String::from)).collect();
    for member in &members {
        keep.insert(direct_id(&member.agent_id));
        keep.insert(super::agents::training_id(&member.agent_id));
    }
    let candidates: Vec<(String, String)> = sql(c.prepare(&format!("{DESCENDANTS} SELECT id,agent_id FROM conversations WHERE origin='agent' AND type='chat' AND deleted_at IS NULL
        AND project_id IS NOT NULL AND agent_id IS NOT NULL AND (task_id=?1 OR task_id IN (SELECT id FROM children))"))
        .and_then(|mut s| s.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()))?;
    let agents: HashSet<&str> = members.iter().map(|m| m.agent_id.as_str()).collect();
    let chats: Vec<String> = candidates.into_iter().filter(|(chat, agent)| !keep.contains(chat) && agents.contains(agent.as_str())).map(|(chat, _)| chat).collect();
    if chats.iter().any(|chat| live.contains(chat)) { return Err("chat_in_progress".into()); }
    for chat in &chats {
        forget_anchor(chat);
        crate::store::tombstone_conversation(c, chat, now())?;
        sql(c.execute("UPDATE agent_follows SET state='stopped',updated_at=?2 WHERE conversation_id=?1", rusqlite::params![chat, now()]))?;
        sql(c.execute("DELETE FROM agent_timers WHERE json_extract(payload,'$.conversation_id')=?1", [chat]))?;
    }
    for member in &ids {
        sql(c.execute("DELETE FROM agent_messages WHERE task_id=?1", [member]))?;
        sql(c.execute("DELETE FROM agent_task_events WHERE task_id=?1", [member]))?;
    }
    for member in ids.iter().rev() { sql(c.execute("DELETE FROM agent_tasks WHERE id=?1", [member]))?; }
    Ok(chats)
}

/// Agents involved in an objective, to refresh their view after it is deleted.
pub(crate) fn family_agents(c: &Connection, id: &str) -> Result<Vec<String>, String> {
    sql(c.prepare(&format!("{DESCENDANTS} SELECT DISTINCT agent_id FROM agent_tasks WHERE (id=?1 OR id IN children) AND agent_id!=''"))
        .and_then(|mut s| s.query_map([id], |r| r.get(0))?.collect()))
}

/// Completed objectives that stayed so for a week: the same effects as «Elimina».
pub(crate) fn expired(c: &Connection) -> Result<Vec<String>, String> {
    sql(c.prepare("SELECT id FROM agent_tasks WHERE parent_id IS NULL AND kind NOT IN ('delegate','chat') AND state='done' AND review='accepted'
        AND reviewed_at IS NOT NULL AND reviewed_at<?1 ORDER BY reviewed_at").and_then(|mut s| s.query_map([now() - KEEP_DONE_MS], |r| r.get(0))?.collect()))
}

/// Tasks added by hand with an agent that has not started yet, oldest first.
pub(crate) fn parked(c: &Connection) -> Result<Vec<Task>, String> {
    sql(c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks t WHERE kind='objective' AND parent_id IS NULL AND state='queued'
        AND conversation_id IS NULL AND agent_id!=''
        AND NOT EXISTS(SELECT 1 FROM agent_tasks q WHERE q.agent_id=t.agent_id AND q.kind='objective' AND q.parent_id IS NULL AND q.state='queued'
            AND q.conversation_id IS NOT NULL AND json_extract(q.activity,'$.interrupted') IS NULL)
        ORDER BY created_at,t.rowid")).and_then(|mut s| s.query_map([], row)?.collect()))
}

/// Gives a parked task its chat; false if it was meanwhile changed or taken.
pub(crate) fn claim(c: &Connection, id: &str, chat: &str) -> Result<bool, String> {
    let changed = sql(c.execute("UPDATE agent_tasks SET conversation_id=?2,
        title_state=CASE WHEN estimate_minutes IS NULL THEN 'estimate' ELSE title_state END
        WHERE id=?1 AND state='queued' AND conversation_id IS NULL AND agent_id!=''",
        rusqlite::params![id, chat]))?;
    if changed == 0 { return Ok(false); }
    touch(c, id)?;
    Ok(true)
}

/// After a restart nothing of the previous run is alive: whatever was running goes back to «Da fare»,
/// marked as interrupted, and only the user's «Riprendi» starts it again. `live` are the chats running now.
pub(crate) fn recover(c: &Connection, live: &HashSet<String>) -> Result<usize, String> {
    let running: Vec<Task> = sql(c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE agent_id!='' AND
        (state='running' OR (state='queued' AND coalesce(json_extract(activity,'$.interrupted'),0)=0
          AND (json_extract(activity,'$.resume_requested')=1 OR (kind IN ('chat','delegate') AND parent_id IS NOT NULL))))"))
        .and_then(|mut s| s.query_map([], row)?.collect()))?;
    let mut interrupted = vec![];
    for task in running {
        let chat = task.conversation_id.clone().unwrap_or_else(|| direct_id(&task.agent_id));
        let nested: Vec<String> = sql(c.prepare(&format!("{DESCENDANTS} SELECT conversation_id FROM agent_tasks WHERE id IN children AND conversation_id IS NOT NULL"))
            .and_then(|mut s| s.query_map([&task.id], |r| r.get(0))?.collect()))?;
        if live.contains(&chat) || nested.iter().any(|chat| live.contains(chat)) { continue; }
        close_clock(c, &task.id)?;
        sql(c.execute("UPDATE agent_tasks SET state='queued',activity=?2 WHERE id=?1", rusqlite::params![task.id, json!({"kind":"queued","interrupted":true}).to_string()]))?;
        interrupted.push(task);
    }
    // Close the whole family's intervals at their last known timestamps before touching an ancestor.
    for task in &interrupted {
        touch(c, &task.id)?;
        event(c, &task.id, "interrupted", &task.agent_id, "")?;
    }
    // A hand-made task that was given to its agent but whose turn never began waits for the dispatch again.
    sql(c.execute("UPDATE agent_tasks SET conversation_id=NULL WHERE kind='objective' AND parent_id IS NULL AND state='queued' AND conversation_id IS NOT NULL
        AND json_extract(source_ref,'$.manual')=1 AND json_extract(activity,'$.interrupted') IS NULL", []))?;
    Ok(interrupted.len())
}

/// Where a «Riprendi» message goes: the interrupted project chats / delegations of the objective, or its own chat.
pub(crate) struct ResumeTarget { pub id: String, pub agent: String, pub chat: String, pub title: String }
pub(crate) struct Resume { pub task: Task, pub targets: Vec<ResumeTarget>, pub nested: bool }

pub(crate) fn resumable(c: &Connection, actor: &Actor, id: &str) -> Result<Resume, String> {
    user_only(actor)?;
    let task = root_task(c, id)?;
    if task.state != "queued" || task.activity["interrupted"] != true || task.agent_id.is_empty() { return Err("task_not_interrupted".into()); }
    let children: Vec<Task> = sql(c.prepare(&format!("{DESCENDANTS} SELECT {COLUMNS} FROM agent_tasks WHERE id IN children AND state='queued'
        AND review!='superseded' AND json_extract(activity,'$.interrupted')=1 AND conversation_id IS NOT NULL AND agent_id!='' ORDER BY created_at,id"))
        .and_then(|mut s| s.query_map([id], row)?.collect()))?;
    let mut targets = vec![];
    for child in children {
        if chat_exists(c, child.conversation_id.as_deref())? {
            targets.push(ResumeTarget { id:child.id, agent:child.agent_id, chat:child.conversation_id.unwrap(), title:child.title });
        }
    }
    let nested = !targets.is_empty();
    if !nested {
        let chat = task.conversation_id.clone().unwrap_or_else(|| direct_id(&task.agent_id));
        if !chat_exists(c, Some(&chat))? { return Err("task_chat_unavailable".into()); }
        targets.push(ResumeTarget { id:task.id.clone(), agent:task.agent_id.clone(), chat, title:task.title.clone() });
    }
    Ok(Resume { task, targets, nested })
}

/// Only an explicit resume re-enables these executions for the next turn. Other interrupted work
/// in the same direct chat stays parked.
pub(crate) fn request_resume(c: &Connection, plan: &Resume) -> Result<(), String> {
    for target in &plan.targets {
        if sql(super::runtime::seat(c, &target.chat))? != Some(super::runtime::Seat::Agent(target.agent.clone())) {
            return Err("task_chat_unavailable".into());
        }
        let changed = sql(c.execute("UPDATE agent_tasks SET activity=?2 WHERE id=?1 AND state='queued' AND json_extract(activity,'$.interrupted')=1",
            rusqlite::params![target.id,json!({"kind":"queued","resume_requested":true}).to_string()]))?;
        if changed != 1 { return Err("task_not_interrupted".into()); }
        touch(c, &target.id)?;
    }
    if plan.nested { resumed(c, &plan.task.id)?; }
    Ok(())
}

/// The objective waits again for the chats that were resumed; their end delivers it.
pub(crate) fn resumed(c: &Connection, id: &str) -> Result<(), String> {
    sql(c.execute("UPDATE agent_tasks SET state='running',activity=?2 WHERE id=?1", rusqlite::params![id, json!({"kind":"waiting","reason":"delegation"}).to_string()]))?;
    touch(c, id)?;
    event(c, id, "resumed", "user", "")
}

/// Nothing could be resumed: back to interrupted.
pub(crate) fn interrupted_again(c: &Connection, id: &str) -> Result<(), String> {
    close_clock(c, id)?;
    sql(c.execute("UPDATE agent_tasks SET state='queued',activity=?2 WHERE id=?1", rusqlite::params![id, json!({"kind":"queued","interrupted":true}).to_string()]))?;
    touch(c, id)
}

/// Objectives whose title is still the provisional one or that have no estimate yet.
pub(crate) fn to_summarize(c: &Connection) -> Result<Vec<Task>, String> {
    sql(c.prepare(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE kind='objective' AND parent_id IS NULL AND agent_id!='' AND review!='superseded'
        AND title_state IN ('pending','estimate') AND (state IN ('queued','running') OR (state='done' AND review='pending')) ORDER BY created_at,id"))
        .and_then(|mut s| s.query_map([], row)?.collect()))
}

/// The answer of the short model request: a title only while the title is provisional, an estimate only
/// while there is none. What the agent already stated explicitly is never overwritten. No new revision.
pub(crate) fn apply_summary(c: &Connection, id: &str, title: Option<&str>, minutes: Option<i64>) -> Result<bool, String> {
    let Some(task) = sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_tasks WHERE id=?1 AND review NOT IN ('accepted','superseded')"),
        [id], row).optional())? else { return Ok(false) };
    if !matches!(task.title_state.as_str(), "pending" | "estimate") { return Ok(false); }
    let mut title_known = task.title_state == "estimate";
    if !title_known {
        if let Some(title) = title.map(clean_title).filter(|t| !t.is_empty()) {
            sql(c.execute("UPDATE agent_tasks SET title=?2 WHERE id=?1", rusqlite::params![id, title]))?;
            title_known = true;
        }
    }
    let mut estimate_known = task.estimate_minutes.is_some();
    if let Some(minutes) = minutes.filter(|m| !estimate_known && (1..=MAX_ESTIMATE).contains(m)) {
        sql(c.execute("UPDATE agent_tasks SET estimate_minutes=?2 WHERE id=?1", rusqlite::params![id, minutes]))?;
        estimate_known = true;
    }
    let state = match (title_known, estimate_known) { (true, true) => "ready", (true, false) => "estimate", (false, _) => "pending" };
    sql(c.execute("UPDATE agent_tasks SET title_state=?2,updated_at=?3 WHERE id=?1", rusqlite::params![id, state, now()]))?;
    event(c, id, "summarized", &task.agent_id, "")?;
    Ok(true)
}
