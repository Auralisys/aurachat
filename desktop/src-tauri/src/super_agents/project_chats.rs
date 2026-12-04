//! Project chat cleanup uses the same tombstones/outbox as the sidebar, after a human approves
//! the exact titles and revisions. Neither full access nor a team mandate substitutes that consent.
use crate::data::ChatData;
use crate::localdb::sql;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use tauri::{Emitter, Manager};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Selection {
    project_id: String,
    project_name: String,
    chats: Vec<SelectedChat>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct SelectedChat {
    id: String,
    title: String,
    revision: Option<String>,
    updated_at: u64,
    agent_id: Option<String>,
}

fn busy(c: &Connection, id: &str, live: &HashSet<String>) -> Result<bool, String> {
    Ok(live.contains(id) || sql(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM agent_tasks WHERE conversation_id=?1 AND state IN ('queued','running'))",
        [id], |r| r.get::<_, bool>(0)))?)
}

pub(super) fn list(c: &Connection, args: &Value, live: &HashSet<String>) -> Result<Value, String> {
    let tree = sql(crate::store::read_tree(c))?;
    let id = super::tools::find_project(&tree, args["project"].as_str().unwrap_or_default())?;
    let project = tree.projects.iter().find(|p| p.id == id).ok_or("project_not_found")?;
    let query = args["query"].as_str().unwrap_or_default().trim().to_lowercase();
    let offset = args.get("offset").map(|n| n.as_u64().filter(|n| *n <= 100_000).ok_or("invalid_chat_offset")).transpose()?.unwrap_or(0) as usize;
    let mut found: Vec<_> = project.conversations.iter().filter(|chat| chat.kind == "chat" && chat.title.to_lowercase().contains(&query)).collect();
    found.sort_by_key(|chat| (std::cmp::Reverse(chat.updated_at), &chat.id));
    let mut chats = vec![];
    for chat in found.iter().skip(offset).take(50) {
        let tasks: Vec<Value> = sql(c.prepare("SELECT id,title,state FROM agent_tasks WHERE conversation_id=?1 ORDER BY created_at DESC LIMIT 20")
            .and_then(|mut s| s.query_map([&chat.id], |r| Ok(json!({"id":r.get::<_, String>(0)?, "title":r.get::<_, String>(1)?, "state":r.get::<_, String>(2)?})))?.collect()))?;
        chats.push(json!({"id":chat.id,"title":chat.title,"agent_id":chat.agent_id,"linked_from":chat.linked_from,
            "updated_at":chat.updated_at,"busy":busy(c, &chat.id, live)?,"tasks":tasks}));
    }
    Ok(json!({"project_id":id,"project":project.name,"total":found.len(),"chats":chats,
        "next_offset":(offset + chats.len() < found.len()).then_some(offset + chats.len()),
        "archive_supported":false}))
}

pub(super) fn preview(c: &Connection, current: &str, args: &Value, live: &HashSet<String>) -> Result<Selection, String> {
    let tree = sql(crate::store::read_tree(c))?;
    let project_id = super::tools::find_project(&tree, args["project"].as_str().unwrap_or_default())?;
    let project = tree.projects.iter().find(|p| p.id == project_id).ok_or("project_not_found")?;
    let values = args["conversation_ids"].as_array().filter(|ids| !ids.is_empty() && ids.len() <= 20).ok_or("invalid_chat_selection")?;
    let mut ids = values.iter().map(|v| v.as_str().ok_or("invalid_chat_selection")).collect::<Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    ids.dedup();
    let mut chats = vec![];
    for id in ids {
        if id == current { return Err("cannot_delete_current_chat".into()); }
        let chat = project.conversations.iter().find(|chat| chat.id == id).ok_or("chat_not_in_project")?;
        if chat.kind != "chat" || chat.agent_id.as_ref().is_some_and(|a| id == super::agents::direct_id(a) || id == super::agents::training_id(a)) {
            return Err("protected_agent_chat".into());
        }
        if busy(c, id, live)? { return Err("chat_in_progress".into()); }
        chats.push(SelectedChat {id:chat.id.clone(),title:chat.title.clone(),revision:chat.revision.clone(),updated_at:chat.updated_at,agent_id:chat.agent_id.clone()});
    }
    Ok(Selection {project_id,project_name:project.name.clone(),chats})
}

pub(super) fn remove(c: &Connection, current: &str, selection: &Selection, live: &HashSet<String>) -> Result<(), String> {
    let args = json!({"project":selection.project_id,"conversation_ids":selection.chats.iter().map(|chat| &chat.id).collect::<Vec<_>>()});
    if preview(c, current, &args, live)? != *selection { return Err("conversation_changed".into()); }
    for chat in &selection.chats {
        crate::store::tombstone_conversation(c, &chat.id, super::now())?;
        sql(c.execute("UPDATE agent_follows SET state='stopped',updated_at=?2 WHERE conversation_id=?1", rusqlite::params![chat.id,super::now()]))?;
        sql(c.execute("DELETE FROM agent_timers WHERE json_extract(payload,'$.conversation_id')=?1", [&chat.id]))?;
    }
    Ok(())
}

pub(super) async fn dispatch(runtime: &crate::agent_runs::Runtime, name: &str, args: &Value) -> Result<Value, String> {
    runtime.execution.mode()?;
    let state = runtime.app.state::<crate::AppState>();
    let db = crate::account_db(&state, &runtime.owner)?;
    let live = state.running_chats.lock().unwrap().clone();
    if name == "list_project_chats" { return db.read(|c| Ok(list(c, args, &live)))?; }
    let selection = db.read(|c| Ok(preview(c, &runtime.conversation, args, &live)))??;
    let action = json!({"kind":"delete_project_chats","project":selection.project_name,"project_id":selection.project_id,"chats":selection.chats});
    let execution = runtime.execution.clone();
    tauri::async_runtime::spawn_blocking(move || execution.approve(action, false)).await.map_err(|e| e.to_string())??;

    let _save = state.history_save_lock.lock().await;
    runtime.execution.mode()?;
    {
        let live = state.running_chats.lock().unwrap();
        db.write(|tx| remove(tx, &runtime.conversation, &selection, &live))?;
    }
    let local: ChatData = state.data.lock().unwrap().clone();
    let tree = state.store.refreshed(&runtime.owner, &local)?;
    state.reference_access.lock().unwrap().retain_chats(&runtime.owner, &tree);
    *state.data.lock().unwrap() = tree;
    for chat in &selection.chats { super::runtime::emit_chat(&runtime.app, &runtime.owner, &chat.id); }
    let _ = runtime.app.emit("companion-updated", json!({}));
    super::tasks::changed(&runtime.app);
    super::runtime::emit_agents(&runtime.app, &selection.chats.iter().filter_map(|chat| chat.agent_id.as_deref()).collect::<Vec<_>>());
    Ok(json!({"status":"deleted","project_id":selection.project_id,"conversation_ids":selection.chats.iter().map(|chat| &chat.id).collect::<Vec<_>>()}))
}
