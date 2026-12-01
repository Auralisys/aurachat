//! Firestore v3 copy of `aurachat.db`. Local writes enqueue an outbox row in the same transaction;
//! this task pushes each entity's current state with a precondition, then pulls only documents whose
//! `synced_at` moved past the saved cursor. Opening a chat never reads the cloud.
use crate::config::FirestoreAuth;
use crate::firestore::{self, Firestore};
use crate::llm::ChatMessage;
use crate::localdb::{enqueue, sql, LocalDb, NOTIFY};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}};
use tauri::{Emitter, Manager};

pub const SCHEMA_VERSION: u64 = 3;
const LOOP_SECS: u64 = 20;
const PAGE: usize = 300;
const DAY_MS: i64 = 86_400_000;
const TOMBSTONE_RETENTION_MS: i64 = 30 * DAY_MS;
const MAX_BACKOFF_MS: i64 = 10 * 60_000;

static LOOPS: Mutex<BTreeMap<String, Arc<AtomicBool>>> = Mutex::new(BTreeMap::new());
static PULL_NOW: AtomicBool = AtomicBool::new(false);

/// Asks the background task for an immediate pull, e.g. when the window comes back to the foreground.
pub fn wake() { PULL_NOW.store(true, Ordering::SeqCst); NOTIFY.notify_one(); }

/// What `users/{uid}.tree` says about the account's history layout.
#[derive(Debug, Clone, PartialEq)]
pub enum Marker {
    V3,
    /// v2 index (or older): the explicit migration has not run yet.
    Legacy(Value),
    /// No history yet; `Some(updateTime)` when the user document exists.
    Absent(Option<String>),
}

pub async fn marker(fs: &Firestore, auth: &FirestoreAuth, uid: &str) -> Result<Marker, String> {
    let Some(doc) = fs.get_document_fields(auth, &format!("users/{uid}"), &["tree"]).await? else { return Ok(Marker::Absent(None)); };
    let version = firestore::version(&doc)?.to_string();
    if doc.get("fields").and_then(|f| f.get("tree")).is_none() { return Ok(Marker::Absent(Some(version))); }
    let tree = firestore::document_fields(&doc)?.remove("tree").unwrap_or(Value::Null);
    if tree.get("schema_version").and_then(Value::as_u64) == Some(SCHEMA_VERSION) { Ok(Marker::V3) } else { Ok(Marker::Legacy(tree)) }
}

/// Writes the v3 marker on an account without history. Old apps stop at it instead of writing a v2 index.
pub async fn write_marker(fs: &Firestore, auth: &FirestoreAuth, uid: &str, precondition: Value) -> Result<(), String> {
    let mut write = firestore::update_write(auth, &format!("users/{uid}"), &json!({"tree":{"schema_version":SCHEMA_VERSION}}), None)?;
    write["updateMask"] = json!({"fieldPaths":["tree"]});
    write["currentDocument"] = precondition;
    fs.commit(auth, vec![write]).await.map(|_| ())
}

/// First open on this computer downloads the account; later opens only start the background task.
pub async fn open(app: &tauri::AppHandle, uid: &str, auth: &FirestoreAuth) -> Result<(), String> {
    let state = app.state::<crate::AppState>();
    let db = state.store.db(uid)?;
    if db.meta("sync_ready")?.is_none() {
        match marker(&state.firestore, auth, uid).await? {
            Marker::V3 => {}
            Marker::Legacy(_) => return Err("history_migration_required".into()),
            Marker::Absent(version) => {
                let precondition = match version { Some(time) => json!({"updateTime":time}), None => json!({"exists":false}) };
                match write_marker(&state.firestore, auth, uid, precondition).await {
                    // Another device wrote first: read again what it wrote.
                    Err(e) if e == "conversation_conflict" => if marker(&state.firestore, auth, uid).await? != Marker::V3 { return Err("history_migration_required".into()); },
                    other => other?,
                }
            }
        }
        let _ = app.emit("sync-progress", json!({"phase":"download"}));
        pull(app, &state.firestore, auth, uid, &db, true).await?;
        db.set_meta("sync_ready", "1")?;
    }
    start(app, uid);
    Ok(())
}

pub fn stop(uid: &str) {
    if let Some(flag) = LOOPS.lock().unwrap().remove(uid) { flag.store(true, Ordering::SeqCst); }
    NOTIFY.notify_waiters();
}

fn start(app: &tauri::AppHandle, uid: &str) {
    let flag = Arc::new(AtomicBool::new(false));
    {
        let mut loops = LOOPS.lock().unwrap();
        if loops.contains_key(uid) { return; }
        loops.insert(uid.into(), flag.clone());
    }
    let (app, uid) = (app.clone(), uid.to_string());
    tauri::async_runtime::spawn(async move {
        let mut last_pull = 0u64;
        let mut checked_marker = false;
        while !flag.load(Ordering::SeqCst) {
            match tick(&app, &uid, &mut last_pull, &mut checked_marker).await {
                Ok(Some(status)) => { let _ = app.emit("sync-status", status); }
                Ok(None) => {}
                Err(error) if error == "session_changed" => break,
                Err(error) => { let _ = app.emit("sync-status", json!({"owner":uid,"error":error})); }
            }
            let _ = tokio::time::timeout(std::time::Duration::from_secs(LOOP_SECS), NOTIFY.notified()).await;
        }
        LOOPS.lock().unwrap().retain(|owner, running| owner != &uid || !Arc::ptr_eq(running, &flag));
    });
}

async fn tick(app: &tauri::AppHandle, uid: &str, last_pull: &mut u64, checked_marker: &mut bool) -> Result<Option<Value>, String> {
    let state = app.state::<crate::AppState>();
    if state.firestore.uid().as_deref() != Some(uid) { return Err("session_changed".into()); }
    let auth = crate::firebase_auth(&state)?;
    let db = state.store.db(uid)?;
    if !*checked_marker {
        // A rollback to v2 made elsewhere must stop this computer from writing v3 documents.
        if marker(&state.firestore, &auth, uid).await? != Marker::V3 {
            stop(uid);
            let _ = app.emit("history-migration-required", json!({"owner":uid}));
            return Err("history_migration_required".into());
        }
        *checked_marker = true;
    }
    let pushed = push(app, &state.firestore, &auth, uid, &db).await?;
    let now = crate::data::now_millis();
    let mut changed = false;
    if pushed > 0 || PULL_NOW.swap(false, Ordering::SeqCst) || now.saturating_sub(*last_pull) >= LOOP_SECS * 1000 - 500 {
        changed = pull(app, &state.firestore, &auth, uid, &db, false).await?;
        *last_pull = now;
        purge(&state.firestore, &auth, uid, &db).await?;
    }
    if changed { refresh_ui(app, uid).await?; }
    let pending: i64 = db.read(|c| c.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0)))?;
    Ok((pushed > 0 || changed).then(|| json!({"owner":uid,"pending":pending,"pushed":pushed,"pulled":changed})))
}

/// Updates the cached sidebar after a pull, keeping loaded histories whose revision did not move.
async fn refresh_ui(app: &tauri::AppHandle, uid: &str) -> Result<(), String> {
    let state = app.state::<crate::AppState>();
    let _save = state.history_save_lock.lock().await;
    if state.firestore.uid().as_deref() != Some(uid) { return Ok(()); }
    let local = state.data.lock().unwrap().clone();
    let tree = state.store.refreshed(uid, &local)?;
    *state.data.lock().unwrap() = tree;
    let _ = app.emit("data-changed", json!({"owner":uid}));
    Ok(())
}

// ===== Push =====

#[derive(Debug, Clone)]
pub(crate) struct ConversationRow {
    pub id: String, pub project_id: Option<String>, pub agent_id: Option<String>, pub kind: String, pub title: String,
    pub title_state: Option<String>, pub model: Option<String>, pub linked_from: Option<String>, pub created_at: i64,
    pub updated_at: i64, pub context_tokens: i64, pub usage: Option<String>, pub message_count: i64, pub epoch: i64,
    pub rewritten_from: Option<i64>, pub deleted_at: Option<i64>, pub writer_device: Option<String>,
    pub remote_update_time: Option<String>, pub remote_message_count: i64, pub remote_epoch: i64,
}

pub(crate) fn conversation_row(c: &Connection, id: &str) -> rusqlite::Result<Option<ConversationRow>> {
    c.query_row("SELECT id, project_id, agent_id, type, title, title_state, model, linked_from, created_at, updated_at, context_tokens,
        usage, message_count, epoch, rewritten_from, deleted_at, writer_device, remote_update_time, remote_message_count, remote_epoch
        FROM conversations WHERE id=?1", [id], |r| Ok(ConversationRow {
        id: r.get(0)?, project_id: r.get(1)?, agent_id: r.get(2)?, kind: r.get(3)?, title: r.get(4)?, title_state: r.get(5)?,
        model: r.get(6)?, linked_from: r.get(7)?, created_at: r.get(8)?, updated_at: r.get(9)?, context_tokens: r.get(10)?,
        usage: r.get(11)?, message_count: r.get(12)?, epoch: r.get(13)?, rewritten_from: r.get(14)?, deleted_at: r.get(15)?,
        writer_device: r.get(16)?, remote_update_time: r.get(17)?, remote_message_count: r.get(18)?, remote_epoch: r.get(19)? })).optional()
}

const CONVERSATION_FIELDS: [&str; 16] = ["project_id", "agent_id", "type", "linked_from", "title", "title_state", "model", "created_at",
    "updated_at", "message_count", "context_tokens", "usage", "epoch", "rewritten_from", "writer_device", "deleted_at"];

/// The `conversations/{id}` document of a local row (synced_at is added by the server).
pub(crate) fn conversation_document(row: &ConversationRow) -> Value {
    json!({"project_id":row.project_id,"agent_id":row.agent_id,"type":row.kind,"linked_from":row.linked_from,"title":row.title,
        "title_state":row.title_state,"model":row.model,"created_at":row.created_at,"updated_at":row.updated_at,
        "message_count":row.message_count,"context_tokens":row.context_tokens,
        "usage":row.usage.as_deref().and_then(|u| serde_json::from_str::<Value>(u).ok()).unwrap_or(Value::Null),
        "epoch":row.epoch,"rewritten_from":row.rewritten_from,"writer_device":crate::companion::identity().0,"deleted_at":row.deleted_at})
}

fn synced(mut write: Value, mask: &[String]) -> Value {
    write["updateMask"] = json!({"fieldPaths":mask});
    write["updateTransforms"] = json!([{"fieldPath":"synced_at","setToServerValue":"REQUEST_TIME"}]);
    write
}

fn precondition(remote_update_time: &Option<String>) -> Value {
    match remote_update_time { Some(time) => json!({"updateTime":time}), None => json!({"exists":false}) }
}

/// Encodes one message as its `m{seq}` header plus `parts/` when it exceeds one document.
pub(crate) fn message_writes(auth: &FirestoreAuth, chat: &str, seq: usize, epoch: i64, message: &ChatMessage) -> Result<(Vec<Value>, usize), String> {
    let mut value = firestore::message_value(seq, message)?;
    value["epoch"] = json!(epoch);
    let serialized = serde_json::to_string(&value).map_err(|e| e.to_string())?;
    if serialized.len() <= firestore::MAX_MESSAGE_BYTES {
        return Ok((vec![firestore::update_write(auth, &firestore::message_path(chat, seq), &value, None)?], 0));
    }
    let chunks = firestore::chunk_string(&serialized, firestore::MESSAGE_CHUNK_BYTES);
    let mut writes = vec![firestore::update_write(auth, &firestore::message_path(chat, seq), &json!({"sequence":seq,"epoch":epoch,"chunked":true,"part_count":chunks.len()}), None)?];
    for (part, chunk) in chunks.iter().enumerate() {
        writes.push(firestore::update_write(auth, &firestore::part_path(chat, seq, part), &json!({"data":chunk}), None)?);
    }
    Ok((writes, chunks.len()))
}

fn batches(writes: Vec<Value>) -> Result<Vec<Vec<Value>>, String> {
    let mut out: Vec<Vec<Value>> = vec![];
    let (mut current, mut bytes) = (vec![], 0usize);
    for write in writes {
        let size = serde_json::to_vec(&write).map_err(|e| e.to_string())?.len();
        if !current.is_empty() && (current.len() >= 400 || bytes + size > 8 * 1024 * 1024) { out.push(std::mem::take(&mut current)); bytes = 0; }
        bytes += size; current.push(write);
    }
    if !current.is_empty() { out.push(current); }
    Ok(out)
}

fn update_time_of(result: &Value, index: usize) -> Option<String> {
    result["writeResults"].get(index).and_then(|w| w["updateTime"].as_str()).or(result["commitTime"].as_str()).map(str::to_string)
}

/// Sends every due outbox row; returns how many entities were written.
async fn push(app: &tauri::AppHandle, fs: &Firestore, auth: &FirestoreAuth, uid: &str, db: &LocalDb) -> Result<usize, String> {
    let now = crate::data::now_millis() as i64;
    let due: Vec<(String, i64, i64)> = db.read(|c| {
        let mut s = c.prepare("SELECT key, version, attempts FROM outbox WHERE next_attempt_at<=?1 ORDER BY key LIKE 'project:%' DESC, enqueued_at LIMIT 50")?;
        let rows = s.query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?; rows.collect()
    })?;
    let mut pushed = 0;
    for (key, version, attempts) in due {
        let result = match key.split_once(':') {
            Some(("project", id)) => push_project(fs, auth, uid, db, id).await,
            Some(("conversation", id)) => push_conversation(app, fs, auth, uid, db, id).await,
            Some((kind, _)) if crate::super_agents::syncs(kind) => crate::super_agents::push(app, fs, auth, uid, db, &key).await,
            _ => Ok(None),
        };
        match result {
            Ok(_) => {
                db.write(|tx| sql(tx.execute("DELETE FROM outbox WHERE key=?1 AND version=?2", params![key, version])).map(|_| ()))?;
                pushed += 1;
            }
            // The merged or remote state is already stored; a merge enqueued it again.
            Err(error) if error == "conversation_conflict_resolved" => {}
            Err(error) if error == "login_required" || error == "session_changed" => return Err(error),
            Err(error) => {
                let delay = (5_000i64 << attempts.min(7)).min(MAX_BACKOFF_MS);
                db.write(|tx| sql(tx.execute("UPDATE outbox SET attempts=attempts+1, next_attempt_at=?2, last_error=?3 WHERE key=?1",
                    params![key, now + delay, error])).map(|_| ()))?;
            }
        }
    }
    Ok(pushed)
}

async fn push_project(fs: &Firestore, auth: &FirestoreAuth, uid: &str, db: &LocalDb, id: &str) -> Result<Option<()>, String> {
    let row = db.read(|c| c.query_row("SELECT name, folders_by_device, repo_origins, position, created_at, updated_at, deleted_at FROM projects WHERE id=?1",
        [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?, r.get::<_, Option<i64>>(6)?))).optional())?;
    let Some((name, folders, origins, order, created_at, updated_at, deleted_at)) = row else { return Ok(None) };
    let device = crate::companion::identity().0;
    let folders: BTreeMap<String, Vec<String>> = serde_json::from_str(&folders).unwrap_or_default();
    let mine = folders.get(&device).cloned().unwrap_or_default();
    let origins: Value = serde_json::from_str(&origins).unwrap_or(json!([]));
    let value = json!({"name":name,"repo_origins":origins,"order":order,"created_at":created_at,"updated_at":updated_at,"deleted_at":deleted_at,
        "folders_by_device":{device.clone():mine}});
    // Each computer writes only its own folders: the others' links are never overwritten.
    let mask: Vec<String> = ["name", "repo_origins", "order", "created_at", "updated_at", "deleted_at"].iter().map(|f| f.to_string())
        .chain(std::iter::once(format!("folders_by_device.`{}`", device.replace('\\', "\\\\").replace('`', "\\`")))).collect();
    let write = synced(firestore::update_write(auth, &format!("users/{uid}/projects/{id}"), &value, None)?, &mask);
    let result = fs.commit(auth, vec![write]).await?;
    let time = update_time_of(&result, 0);
    db.write(|tx| sql(tx.execute("UPDATE projects SET remote_update_time=?2 WHERE id=?1", params![id, time])).map(|_| ()))?;
    Ok(Some(()))
}

async fn push_conversation(app: &tauri::AppHandle, fs: &Firestore, auth: &FirestoreAuth, uid: &str, db: &LocalDb, id: &str) -> Result<Option<()>, String> {
    let chat = format!("users/{uid}/conversations/{id}");
    let (row, dirty) = db.read(|c| {
        let row = conversation_row(c, id)?;
        let mut s = c.prepare("SELECT seq, body FROM messages WHERE conversation_id=?1 AND dirty=1 ORDER BY seq")?;
        let dirty = s.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((row, dirty))
    })?;
    let Some(row) = row else { return Ok(None) };
    let meta_path = chat.clone();
    let mask: Vec<String> = CONVERSATION_FIELDS.iter().map(|f| f.to_string()).collect();
    if row.deleted_at.is_some() {
        // An explicit deletion wins over edits made elsewhere; the messages go right away.
        let write = synced(firestore::update_write(auth, &meta_path, &conversation_document(&row), None)?, &mask);
        let result = fs.commit(auth, vec![write]).await?;
        delete_remote_messages(fs, auth, &chat, 0).await?;
        let time = update_time_of(&result, 0);
        db.write(|tx| sql(tx.execute("UPDATE conversations SET remote_update_time=?2, remote_message_count=0 WHERE id=?1", params![id, time])).map(|_| ()))?;
        return Ok(Some(()));
    }
    let mut writes = Vec::new();
    for (seq, body) in &dirty {
        let message: ChatMessage = serde_json::from_str(body).map_err(|e| e.to_string())?;
        let (message_writes, parts) = message_writes(auth, &chat, *seq as usize, row.epoch, &message)?;
        writes.extend(message_writes);
        if parts > 0 && (*seq) < row.remote_message_count {
            for part in fs.list_parts(auth, &chat, *seq as usize).await?.iter().skip(parts) { writes.push(firestore::part_delete(part)?); }
        }
    }
    for seq in row.message_count..row.remote_message_count {
        writes.push(json!({"delete":firestore::document_name(auth, &firestore::message_path(&chat, seq as usize))}));
        for part in fs.list_parts(auth, &chat, seq as usize).await? { writes.push(firestore::part_delete(&part)?); }
    }
    let meta = synced(firestore::update_write(auth, &meta_path, &conversation_document(&row), None)?, &mask);
    let mut meta = meta; meta["currentDocument"] = precondition(&row.remote_update_time);
    let mut groups = batches(writes)?;
    // Small turns commit atomically with their metadata; larger rewrites send messages first.
    let last_fits = groups.last().is_none_or(|g| g.len() < 400);
    let result = if last_fits {
        let mut last = groups.pop().unwrap_or_default();
        for group in groups { fs.commit(auth, group).await?; }
        let index = last.len();
        last.push(meta);
        fs.commit(auth, last).await.map(|r| update_time_of(&r, index))
    } else {
        for group in groups { fs.commit(auth, group).await?; }
        fs.commit(auth, vec![meta]).await.map(|r| update_time_of(&r, 0))
    };
    match result {
        Ok(time) => {
            db.write(|tx| {
                for (seq, body) in &dirty {
                    sql(tx.execute("UPDATE messages SET dirty=0 WHERE conversation_id=?1 AND seq=?2 AND body=?3", params![id, seq, body]))?;
                }
                sql(tx.execute("UPDATE conversations SET remote_update_time=?2, remote_message_count=?3, remote_epoch=?4 WHERE id=?1",
                    params![id, time, row.message_count, row.epoch]))?;
                Ok(())
            })?;
            Ok(Some(()))
        }
        Err(error) if error == "conversation_conflict" => {
            resolve_conflict(app, fs, auth, uid, db, id).await?;
            // The resolved state is pushed again on the next pass, or nothing is left to send.
            Err("conversation_conflict_resolved".into())
        }
        Err(error) => Err(error),
    }
}

async fn delete_remote_messages(fs: &Firestore, auth: &FirestoreAuth, chat: &str, from: usize) -> Result<(), String> {
    let mut writes = Vec::new();
    for message in fs.list_messages(auth, chat).await? {
        let fields = firestore::document_fields(&message).unwrap_or_default();
        if fields.get("sequence").and_then(Value::as_u64).is_some_and(|seq| (seq as usize) < from) { continue; }
        if fields.get("chunked") == Some(&json!(true)) {
            let seq = fields.get("sequence").and_then(Value::as_u64).unwrap_or(0) as usize;
            for part in fs.list_parts(auth, chat, seq).await? { writes.push(firestore::part_delete(&part)?); }
        }
        writes.push(json!({"delete":message["name"].clone()}));
    }
    for group in batches(writes)? { fs.commit(auth, group).await?; }
    Ok(())
}

// ===== Pull =====

fn remote_id(doc: &Value) -> Option<String> { doc["name"].as_str().and_then(|n| n.rsplit('/').next()).map(str::to_string) }

async fn query_changed(fs: &Firestore, auth: &FirestoreAuth, uid: &str, collection: &str, cursor: Option<&str>) -> Result<Vec<Value>, String> {
    let mut documents = Vec::new();
    let mut after: Option<(String, String)> = None;
    loop {
        let mut query = json!({"from":[{"collectionId":collection}],
            "orderBy":[{"field":{"fieldPath":"synced_at"},"direction":"ASCENDING"},{"field":{"fieldPath":"__name__"},"direction":"ASCENDING"}],
            "limit":PAGE});
        if let Some(cursor) = cursor {
            query["where"] = json!({"fieldFilter":{"field":{"fieldPath":"synced_at"},"op":"GREATER_THAN","value":{"timestampValue":cursor}}});
        }
        if let Some((time, name)) = &after {
            query["startAt"] = json!({"values":[{"timestampValue":time},{"referenceValue":name}],"before":false});
        }
        let page = fs.run_query(auth, &format!("users/{uid}"), query).await?;
        let full = page.len() >= PAGE;
        if let Some(last) = page.last() {
            let time = last["fields"]["synced_at"]["timestampValue"].as_str().ok_or("missing_synced_at")?.to_string();
            after = Some((time, last["name"].as_str().unwrap_or_default().to_string()));
        }
        documents.extend(page);
        if !full { break; }
    }
    Ok(documents)
}

fn cursor(db: &LocalDb, key: &str) -> Result<Option<String>, String> {
    db.read(|c| c.query_row("SELECT value FROM sync_state WHERE key=?1", [key], |r| r.get(0)).optional())
}

fn set_state(tx: &Connection, key: &str, value: &str) -> Result<(), String> {
    sql(tx.execute("INSERT INTO sync_state(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key, value])).map(|_| ())
}

fn pending(c: &Connection, key: &str) -> rusqlite::Result<bool> {
    c.query_row("SELECT count(*) FROM outbox WHERE key=?1", [key], |r| r.get::<_, i64>(0)).map(|n| n > 0)
}

/// Downloads what changed since the cursors; `full` also forgets chats purged remotely.
async fn pull(app: &tauri::AppHandle, fs: &Firestore, auth: &FirestoreAuth, uid: &str, db: &LocalDb, initial: bool) -> Result<bool, String> {
    let now = crate::data::now_millis() as i64;
    let last_full: i64 = cursor(db, "last_full_pull")?.and_then(|v| v.parse().ok()).unwrap_or(0);
    let full = initial || now - last_full > TOMBSTONE_RETENTION_MS;
    let mut changed = false;
    let projects_cursor = if full { None } else { cursor(db, "cursor:projects")? };
    let projects = query_changed(fs, auth, uid, "projects", projects_cursor.as_deref()).await?;
    db.write(|tx| {
        for doc in &projects {
            changed |= apply_project(tx, doc)?;
            if let Some(time) = doc["fields"]["synced_at"]["timestampValue"].as_str() { set_state(tx, "cursor:projects", time)?; }
        }
        Ok(())
    })?;
    let chats_cursor = if full { None } else { cursor(db, "cursor:conversations")? };
    let conversations = query_changed(fs, auth, uid, "conversations", chats_cursor.as_deref()).await?;
    let running = app.state::<crate::AppState>().running_chats.lock().unwrap().clone();
    let total = conversations.len();
    for (index, doc) in conversations.iter().enumerate() {
        let id = remote_id(doc).ok_or("invalid_document_name")?;
        if crate::data::valid_id(&id).is_err() { continue; }
        let meta = Value::Object(firestore::document_fields(doc)?);
        let update_time = firestore::version(doc)?.to_string();
        let (local, busy) = db.read(|c| Ok((conversation_row(c, &id)?, pending(c, &format!("conversation:{id}"))?)))?;
        let skip = busy || running.contains(&id) || local.as_ref().is_some_and(|l| l.remote_update_time.as_deref() == Some(update_time.as_str()));
        if !skip {
            changed |= download_conversation(fs, auth, uid, db, &id, &meta, &update_time, local.as_ref()).await?;
        }
        if let Some(time) = doc["fields"]["synced_at"]["timestampValue"].as_str() {
            db.write(|tx| set_state(tx, "cursor:conversations", time))?;
        }
        if initial && index % 20 == 19 { let _ = app.emit("sync-progress", json!({"phase":"download","done":index + 1,"total":total})); }
    }
    if full {
        // Chats deleted and purged elsewhere more than 30 days ago are not in the full listing.
        let seen: std::collections::BTreeSet<String> = conversations.iter().filter_map(remote_id).collect();
        let gone: Vec<String> = db.read(|c| {
            let mut s = c.prepare("SELECT id FROM conversations WHERE deleted_at IS NULL AND remote_update_time IS NOT NULL
                AND id NOT IN (SELECT substr(key, 14) FROM outbox WHERE key LIKE 'conversation:%')")?;
            let rows = s.query_map([], |r| r.get::<_, String>(0))?; rows.collect()
        })?;
        let gone: Vec<String> = gone.into_iter().filter(|id| !seen.contains(id) && !running.contains(id)).collect();
        if !gone.is_empty() {
            db.write(|tx| { for id in &gone { forget_conversation(tx, id, now)?; } Ok(()) })?;
            changed = true;
        }
        db.write(|tx| set_state(tx, "last_full_pull", &now.to_string()))?;
    }
    Ok(changed)
}

/// Applies a remote project unless this computer has an unsent change to it.
pub(crate) fn apply_project(tx: &Connection, doc: &Value) -> Result<bool, String> {
    let id = remote_id(doc).ok_or("invalid_document_name")?;
    if crate::data::valid_id(&id).is_err() { return Ok(false); }
    let update_time = firestore::version(doc)?;
    let stored: Option<Option<String>> = sql(tx.query_row("SELECT remote_update_time FROM projects WHERE id=?1", [&id], |r| r.get(0)).optional())?;
    if stored.as_ref().is_some_and(|t| t.as_deref() == Some(update_time)) || sql(pending(tx, &format!("project:{id}")))? { return Ok(false); }
    let f = firestore::document_fields(doc)?;
    let text = |k: &str| f.get(k).and_then(Value::as_str).map(str::to_string);
    let int = |k: &str| f.get(k).and_then(Value::as_i64);
    let folders = f.get("folders_by_device").cloned().filter(Value::is_object).unwrap_or(json!({}));
    let origins = f.get("repo_origins").cloned().filter(Value::is_array).unwrap_or(json!([]));
    sql(tx.execute("INSERT INTO projects(id,name,folders_by_device,repo_origins,position,created_at,updated_at,deleted_at,remote_update_time)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET name=excluded.name, folders_by_device=excluded.folders_by_device,
        repo_origins=excluded.repo_origins, position=excluded.position, created_at=excluded.created_at, updated_at=excluded.updated_at,
        deleted_at=excluded.deleted_at, remote_update_time=excluded.remote_update_time",
        params![id, text("name").unwrap_or_default(), folders.to_string(), origins.to_string(), int("order").unwrap_or(0),
            int("created_at").unwrap_or(0), int("updated_at").unwrap_or(0), int("deleted_at"), update_time]))?;
    Ok(true)
}

/// Which remote messages a device needs: only the tail after an append, from the restart point after
/// one rewrite, everything otherwise.
pub(crate) fn download_from(local: Option<&ConversationRow>, remote_epoch: i64, rewritten_from: Option<i64>) -> usize {
    match local {
        Some(l) if l.deleted_at.is_none() && remote_epoch == l.remote_epoch => l.remote_message_count.max(0) as usize,
        Some(l) if l.deleted_at.is_none() && remote_epoch == l.remote_epoch + 1 => rewritten_from.map_or(0, |r| r.min(l.remote_message_count).max(0) as usize),
        _ => 0,
    }
}

async fn download_conversation(fs: &Firestore, auth: &FirestoreAuth, uid: &str, db: &LocalDb, id: &str, meta: &Value, update_time: &str, local: Option<&ConversationRow>) -> Result<bool, String> {
    if meta.get("deleted_at").and_then(Value::as_i64).is_some() {
        let live = local.is_some_and(|l| l.deleted_at.is_none());
        let deleted = meta["deleted_at"].as_i64().unwrap_or(0);
        db.write(|tx| {
            if live { forget_conversation(tx, id, deleted)?; }
            sql(tx.execute("UPDATE conversations SET remote_update_time=?2 WHERE id=?1", params![id, update_time]))?;
            Ok(())
        })?;
        return Ok(live);
    }
    let epoch = meta.get("epoch").and_then(Value::as_i64).unwrap_or(0);
    let count = meta.get("message_count").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let from = download_from(local, epoch, meta.get("rewritten_from").and_then(Value::as_i64));
    let messages = fetch_messages(fs, auth, &format!("users/{uid}/conversations/{id}"), from, count).await?;
    db.write(|tx| apply_remote_conversation(tx, id, meta, update_time, from, &messages))?;
    Ok(true)
}

/// Reads remote messages `from..count`, reassembling chunked ones.
pub(crate) async fn fetch_messages(fs: &Firestore, auth: &FirestoreAuth, chat: &str, from: usize, count: usize) -> Result<Vec<ChatMessage>, String> {
    if from >= count { return Ok(vec![]); }
    let query = json!({"from":[{"collectionId":"messages"}],
        "where":{"fieldFilter":{"field":{"fieldPath":"sequence"},"op":"GREATER_THAN_OR_EQUAL","value":{"integerValue":from.to_string()}}},
        "orderBy":[{"field":{"fieldPath":"sequence"},"direction":"ASCENDING"}]});
    let mut found: BTreeMap<usize, ChatMessage> = BTreeMap::new();
    for doc in fs.run_query(auth, chat, query).await? {
        let fields = firestore::document_fields(&doc)?;
        let Some(seq) = fields.get("sequence").and_then(Value::as_u64).map(|s| s as usize) else { continue };
        if seq >= count { continue; }
        let value = if fields.get("chunked") == Some(&json!(true)) {
            let mut parts = fs.list_parts(auth, chat, seq).await?;
            parts.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            let expected = fields.get("part_count").and_then(Value::as_u64).unwrap_or(0) as usize;
            if parts.len() < expected { return Err("history_incomplete".into()); }
            let text: String = parts.iter().take(expected).map(|p| firestore::document_fields(p).ok()
                .and_then(|f| f.get("data").and_then(Value::as_str).map(str::to_string)).unwrap_or_default()).collect();
            serde_json::from_str(&text).map_err(|e| e.to_string())?
        } else { Value::Object(fields) };
        found.insert(seq, decode_message(value)?);
    }
    if found.len() != count - from || found.keys().next().copied() != Some(from) { return Err("history_incomplete".into()); }
    Ok(found.into_values().collect())
}

pub(crate) fn decode_message(mut value: Value) -> Result<ChatMessage, String> {
    if let Some(object) = value.as_object_mut() { object.remove("sequence"); object.remove("epoch"); }
    serde_json::from_value(value).map_err(|e| format!("invalid_message: {e}"))
}

fn put_message(tx: &Connection, id: &str, seq: i64, epoch: i64, message: &ChatMessage, dirty: bool) -> Result<(), String> {
    let body = serde_json::to_string(message).map_err(|e| e.to_string())?;
    sql(tx.execute("DELETE FROM messages_fts WHERE rowid=(SELECT fts_rowid FROM messages WHERE conversation_id=?1 AND seq=?2)", params![id, seq]))?;
    sql(tx.execute("INSERT INTO messages_fts(content, conversation_id, seq) VALUES(?1,?2,?3)", params![message.content, id, seq]))?;
    let fts = tx.last_insert_rowid();
    sql(tx.execute("INSERT INTO messages(conversation_id,seq,epoch,body,dirty,fts_rowid) VALUES(?1,?2,?3,?4,?5,?6)
        ON CONFLICT(conversation_id,seq) DO UPDATE SET epoch=excluded.epoch, body=excluded.body, dirty=excluded.dirty, fts_rowid=excluded.fts_rowid",
        params![id, seq, epoch, body, dirty as i64, fts]))?;
    Ok(())
}

fn truncate_messages(tx: &Connection, id: &str, from: i64) -> Result<(), String> {
    sql(tx.execute("DELETE FROM messages_fts WHERE rowid IN (SELECT fts_rowid FROM messages WHERE conversation_id=?1 AND seq>=?2)", params![id, from]))?;
    sql(tx.execute("DELETE FROM messages WHERE conversation_id=?1 AND seq>=?2", params![id, from])).map(|_| ())
}

/// Stores a remote chat as synced: metadata, messages `from..` and the remote markers, without outbox rows.
pub(crate) fn apply_remote_conversation(tx: &Connection, id: &str, meta: &Value, update_time: &str, from: usize, messages: &[ChatMessage]) -> Result<(), String> {
    let text = |k: &str| meta.get(k).and_then(Value::as_str).map(str::to_string);
    let int = |k: &str| meta.get(k).and_then(Value::as_i64);
    let epoch = int("epoch").unwrap_or(0);
    let count = (from + messages.len()) as i64;
    let usage = meta.get("usage").filter(|u| u.is_object()).map(Value::to_string);
    let kind = text("type").filter(|k| crate::data::CONVERSATION_TYPES.contains(&k.as_str())).unwrap_or_else(crate::data::chat_type);
    sql(tx.execute("INSERT INTO conversations(id,project_id,agent_id,type,title,title_state,model,linked_from,created_at,updated_at,context_tokens,usage,
        message_count,epoch,rewritten_from,deleted_at,writer_device,remote_update_time,remote_message_count,remote_epoch,revision)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,NULL,?16,?17,?13,?14,1)
        ON CONFLICT(id) DO UPDATE SET project_id=excluded.project_id, agent_id=excluded.agent_id, type=excluded.type, title=excluded.title,
        title_state=excluded.title_state, model=excluded.model, linked_from=excluded.linked_from, created_at=excluded.created_at,
        updated_at=excluded.updated_at, context_tokens=excluded.context_tokens, usage=excluded.usage, message_count=excluded.message_count,
        epoch=excluded.epoch, rewritten_from=excluded.rewritten_from, deleted_at=NULL, writer_device=excluded.writer_device,
        remote_update_time=excluded.remote_update_time, remote_message_count=excluded.remote_message_count, remote_epoch=excluded.remote_epoch,
        revision=conversations.revision+1",
        params![id, text("project_id"), text("agent_id"), kind, text("title").unwrap_or_default(), text("title_state"), text("model"),
            text("linked_from"), int("created_at").unwrap_or(0), int("updated_at").unwrap_or(0), int("context_tokens").unwrap_or(0), usage,
            count, epoch, int("rewritten_from"), text("writer_device"), update_time]))?;
    truncate_messages(tx, id, if from == 0 { 0 } else { from as i64 })?;
    for (offset, message) in messages.iter().enumerate() { put_message(tx, id, (from + offset) as i64, epoch, message, false)?; }
    Ok(())
}

/// Tombstones a chat locally because it was deleted elsewhere: nothing is sent back.
fn forget_conversation(tx: &Connection, id: &str, deleted_at: i64) -> Result<(), String> {
    truncate_messages(tx, id, 0)?;
    sql(tx.execute("UPDATE conversations SET deleted_at=?2, message_count=0, revision=revision+1 WHERE id=?1", params![id, deleted_at])).map(|_| ())
}

fn save_conflict(tx: &Connection, row: &ConversationRow) -> Result<(), String> {
    let messages = crate::store::read_messages(tx, &row.id)?;
    let body = json!({"conversation":conversation_document(row),"messages":messages}).to_string();
    sql(tx.execute("INSERT INTO sync_conflicts(conversation_id,created_at,body) VALUES(?1,?2,?3)", params![row.id, crate::data::now_millis() as i64, body])).map(|_| ())
}

/// Same epoch on both sides: remote appends come first, then this computer's unsent messages.
pub(crate) fn merge_appends(tx: &Connection, id: &str, meta: &Value, update_time: &str, remote_tail: &[ChatMessage]) -> Result<(), String> {
    let row = sql(conversation_row(tx, id))?.ok_or("conversation_not_found")?;
    let local = crate::store::read_messages(tx, id)?;
    let base = row.remote_message_count.max(0) as usize;
    let unsent: Vec<ChatMessage> = local.get(base..).map(<[ChatMessage]>::to_vec).unwrap_or_default();
    let epoch = row.epoch;
    let remote_count = meta.get("message_count").and_then(Value::as_i64).unwrap_or(0);
    for (offset, message) in remote_tail.iter().enumerate() { put_message(tx, id, (base + offset) as i64, epoch, message, false)?; }
    let start = base + remote_tail.len();
    for (offset, message) in unsent.iter().enumerate() { put_message(tx, id, (start + offset) as i64, epoch, message, true)?; }
    let count = (start + unsent.len()) as i64;
    truncate_messages(tx, id, count)?;
    let text = |k: &str| meta.get(k).and_then(Value::as_str).map(str::to_string);
    sql(tx.execute("UPDATE conversations SET title=coalesce(?2,title), title_state=?3, model=?4, message_count=?5, remote_update_time=?6,
        remote_message_count=?7, updated_at=max(updated_at, ?8), revision=revision+1 WHERE id=?1",
        params![id, text("title"), text("title_state"), text("model"), count, update_time, remote_count,
            meta.get("updated_at").and_then(Value::as_i64).unwrap_or(0)]))?;
    enqueue(tx, &format!("conversation:{id}"))
}

/// A precondition failed: another device wrote this chat since the last sync.
async fn resolve_conflict(app: &tauri::AppHandle, fs: &Firestore, auth: &FirestoreAuth, uid: &str, db: &LocalDb, id: &str) -> Result<(), String> {
    let chat = format!("users/{uid}/conversations/{id}");
    let doc = fs.get_document(auth, &chat, None).await?.ok_or("conversation_not_found")?;
    let meta = Value::Object(firestore::document_fields(&doc)?);
    let update_time = firestore::version(&doc)?.to_string();
    let row = db.read(|c| conversation_row(c, id))?.ok_or("conversation_not_found")?;
    let remote_epoch = meta.get("epoch").and_then(Value::as_i64).unwrap_or(0);
    let remote_count = meta.get("message_count").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let deleted = meta.get("deleted_at").and_then(Value::as_i64);
    if deleted.is_none() && remote_epoch == row.remote_epoch && row.epoch == row.remote_epoch && remote_count >= row.remote_message_count as usize {
        let tail = fetch_messages(fs, auth, &chat, row.remote_message_count.max(0) as usize, remote_count).await?;
        db.write(|tx| merge_appends(tx, id, &meta, &update_time, &tail))?;
        let _ = app.emit("data-changed", json!({"owner":uid,"conversation_id":id}));
        return Ok(());
    }
    // Rewritten on both sides or deleted elsewhere: the remote version wins and this one is kept aside.
    let messages = if deleted.is_some() { vec![] } else { fetch_messages(fs, auth, &chat, 0, remote_count).await? };
    db.write(|tx| {
        save_conflict(tx, &row)?;
        match deleted {
            Some(at) => { forget_conversation(tx, id, at)?; sql(tx.execute("UPDATE conversations SET remote_update_time=?2 WHERE id=?1", params![id, update_time]))?; }
            None => apply_remote_conversation(tx, id, &meta, &update_time, 0, &messages)?,
        }
        sql(tx.execute("DELETE FROM outbox WHERE key=?1", [format!("conversation:{id}")]))?;
        Ok(())
    })?;
    let _ = app.emit("sync-conflict", json!({"owner":uid,"conversation_id":id,"deleted":deleted.is_some()}));
    let _ = app.emit("data-changed", json!({"owner":uid,"conversation_id":id}));
    Ok(())
}

/// Once a day: drops local tombstones older than 30 days and the remote ones this device can see.
async fn purge(fs: &Firestore, auth: &FirestoreAuth, uid: &str, db: &LocalDb) -> Result<(), String> {
    let now = crate::data::now_millis() as i64;
    let last: i64 = cursor(db, "last_purge")?.and_then(|v| v.parse().ok()).unwrap_or(0);
    if now - last < DAY_MS { return Ok(()); }
    let limit = now - TOMBSTONE_RETENTION_MS;
    for collection in ["conversations", "projects"] {
        let query = json!({"from":[{"collectionId":collection}],
            "where":{"fieldFilter":{"field":{"fieldPath":"deleted_at"},"op":"LESS_THAN","value":{"integerValue":limit.to_string()}}},"limit":100});
        let writes: Vec<Value> = fs.run_query(auth, &format!("users/{uid}"), query).await?.iter()
            .filter_map(|doc| Some(json!({"delete":doc["name"].clone(),"currentDocument":{"updateTime":firestore::version(doc).ok()?}}))).collect();
        for group in batches(writes)? {
            match fs.commit(auth, group).await { Err(e) if e == "conversation_conflict" => {}, other => { other?; } }
        }
    }
    db.write(|tx| {
        sql(tx.execute("DELETE FROM conversations WHERE deleted_at IS NOT NULL AND deleted_at<?1 AND id NOT IN (SELECT substr(key,14) FROM outbox WHERE key LIKE 'conversation:%')", [limit]))?;
        sql(tx.execute("DELETE FROM projects WHERE deleted_at IS NOT NULL AND deleted_at<?1 AND id NOT IN (SELECT substr(key,9) FROM outbox WHERE key LIKE 'project:%')", [limit]))?;
        set_state(tx, "last_purge", &now.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{ChatData, Conversation};
    use crate::store::Store;

    fn message(role: &str, content: &str) -> ChatMessage {
        serde_json::from_value(json!({"role":role,"content":content})).unwrap()
    }

    fn row(store: &Store, id: &str) -> ConversationRow { store.db("u").unwrap().read(|c| conversation_row(c, id)).unwrap().unwrap() }

    #[test]
    fn remote_chats_download_only_what_changed_and_merge_appends() {
        let store = Store::memory("u");
        let db = store.db("u").unwrap();
        let meta = json!({"title":"Remote","type":"chat","epoch":0,"message_count":2,"created_at":5,"updated_at":6,"usage":{"input_tokens":3}});
        db.write(|tx| apply_remote_conversation(tx, "r", &meta, "t1", 0, &[message("user", "uno"), message("assistant", "due")])).unwrap();
        let synced = row(&store, "r");
        assert_eq!((synced.remote_message_count, synced.remote_epoch, synced.remote_update_time.as_deref()), (2, 0, Some("t1")));
        let pending: i64 = db.read(|c| c.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))).unwrap();
        assert_eq!(pending, 0, "pulled chats are not sent back");
        assert_eq!(store.load_conversation("u", "r").unwrap().messages.len(), 2);
        assert_eq!(store.search("u", "due", 5).unwrap().len(), 1);
        // An append elsewhere downloads only the tail; one rewrite restarts from its position.
        assert_eq!(download_from(Some(&synced), 0, None), 2);
        assert_eq!(download_from(Some(&synced), 1, Some(1)), 1);
        assert_eq!(download_from(Some(&synced), 3, Some(1)), 0);
        assert_eq!(download_from(None, 0, None), 0);
        // Both sides appended: remote messages first, then the unsent local one, marked dirty again.
        let tree = store.load_tree("u").unwrap();
        let mut chat = store.load_conversation("u", "r").unwrap();
        chat.messages.push(message("user", "locale"));
        store.save_conversation("u", &chat, &tree).unwrap();
        let remote = json!({"title":"Renamed","type":"chat","epoch":0,"message_count":3,"updated_at":9});
        db.write(|tx| merge_appends(tx, "r", &remote, "t2", &[message("assistant", "remota")])).unwrap();
        let merged = store.load_conversation("u", "r").unwrap();
        assert_eq!(merged.messages.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["uno", "due", "remota", "locale"]);
        assert_eq!(merged.title, "Renamed");
        let after = row(&store, "r");
        assert_eq!((after.message_count, after.remote_message_count, after.remote_update_time.as_deref()), (4, 3, Some("t2")));
        let dirty: Vec<i64> = db.read(|c| { let mut s = c.prepare("SELECT seq FROM messages WHERE conversation_id='r' AND dirty=1")?; let r = s.query_map([], |r| r.get(0))?; r.collect() }).unwrap();
        assert_eq!(dirty, [3]);
        // Deleted elsewhere: tombstoned locally without an outbox row.
        db.write(|tx| { sql(tx.execute("DELETE FROM outbox", []))?; forget_conversation(tx, "r", 10) }).unwrap();
        assert!(store.load_tree("u").unwrap().find_conversation("r").is_none());
        let pending: i64 = db.read(|c| c.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))).unwrap();
        assert_eq!(pending, 0);
        let _ = ChatData::default(); let _ = Conversation::new("x", "y");
    }

    #[test]
    fn documents_carry_epochs_and_chunk_large_messages() {
        let auth = FirestoreAuth { api_key: "k".into(), project_id: "p".into(), email: String::new(), password: String::new(), refresh_token: String::new(), uid: "u".into() };
        let big = message("assistant", &"x".repeat(firestore::MAX_MESSAGE_BYTES + 10));
        let (writes, parts) = message_writes(&auth, "users/u/conversations/c", 4, 2, &big).unwrap();
        assert_eq!(parts, 2);
        assert_eq!(writes.len(), 3);
        let header = firestore::document_fields(&writes[0]["update"]).unwrap();
        assert_eq!(header["epoch"], json!(2));
        assert_eq!(header["chunked"], json!(true));
        let (small, none) = message_writes(&auth, "users/u/conversations/c", 0, 1, &message("user", "hi")).unwrap();
        assert_eq!((small.len(), none), (1, 0));
        let decoded = decode_message(json!({"role":"user","content":"hi","sequence":0,"epoch":1})).unwrap();
        assert_eq!(decoded.content, "hi");
        let row = ConversationRow { id: "c".into(), project_id: None, agent_id: Some("a".into()), kind: "training".into(), title: "T".into(),
            title_state: None, model: None, linked_from: None, created_at: 1, updated_at: 2, context_tokens: 0, usage: None, message_count: 3,
            epoch: 1, rewritten_from: Some(1), deleted_at: None, writer_device: None, remote_update_time: None, remote_message_count: 0, remote_epoch: 0 };
        let doc = conversation_document(&row);
        for field in CONVERSATION_FIELDS { assert!(doc.get(field).is_some(), "{field}"); }
        assert_eq!(doc["type"], "training");
        assert_eq!(precondition(&None), json!({"exists":false}));
    }
}
