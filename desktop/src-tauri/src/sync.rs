//! Firestore v3 copy of `aurachat.db`. Local writes enqueue an outbox row in the same transaction;
//! this task pushes each entity's current state with a precondition, then pulls only documents whose
//! `synced_at` moved past the saved cursor. Opening a chat never reads the cloud.
use crate::config::FirestoreAuth;
use crate::firestore::{self, Firestore};
use crate::llm::ChatMessage;
use crate::localdb::{enqueue, sql, LocalDb, NOTIFY};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, HashSet}, sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex}};
use tauri::{Emitter, Manager};

pub(crate) mod rows;

pub const SCHEMA_VERSION: u64 = 3;
const LOOP_SECS: u64 = 20;
const PAGE: usize = 300;
const DAY_MS: i64 = 86_400_000;
const TOMBSTONE_RETENTION_MS: i64 = 30 * DAY_MS;
const MAX_BACKOFF_MS: i64 = 10 * 60_000;
/// A `writing` lock older than this (on the writer's clock) belongs to a device that stopped
/// mid-rewrite: a device holding the locked version takes it over.
const LEASE_MS: i64 = 15 * 60_000;
/// Devices without the locked version wait longer, so a device that has it can repair the chat whole.
const ORPHAN_MS: i64 = 2 * LEASE_MS;
/// One commit must finish within the 20 s HTTP timeout even on a slow uplink.
const BATCH_BYTES: usize = 2 * 1024 * 1024;

/// One sync pass over an account: its database, the Firestore client and the app hooks, kept apart
/// so tests can run several devices against one in-memory Firestore.
pub(crate) struct Pass<'a> {
    pub fs: &'a Firestore,
    pub auth: &'a FirestoreAuth,
    pub uid: &'a str,
    pub db: &'a LocalDb,
    pub device: String,
    /// Chats with a turn in progress: a pull must not overwrite them.
    pub running: Box<dyn Fn() -> HashSet<String> + Send + Sync + 'a>,
    pub emit: Box<dyn Fn(&str, Value) + Send + Sync + 'a>,
}

impl<'a> Pass<'a> {
    fn of(app: &'a tauri::AppHandle, fs: &'a Firestore, auth: &'a FirestoreAuth, uid: &'a str, db: &'a LocalDb) -> Self {
        Pass { fs, auth, uid, db, device: crate::companion::identity().0,
            running: Box::new(move || app.state::<crate::AppState>().running_chats.lock().unwrap().clone()),
            emit: Box::new(move |event, payload| { let _ = app.emit(event, payload); }) }
    }

    fn emit(&self, event: &str, payload: Value) { (self.emit)(event, payload) }
}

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
        pull(&Pass::of(app, &state.firestore, auth, uid, &db), true).await?;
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
        let mut marker_checked_at = None;
        while !flag.load(Ordering::SeqCst) {
            // Dictation-only mode keeps the network quiet; opening the window wakes this loop.
            let result = if crate::tray_mode::active() { Ok(None) } else { tick(&app, &uid, &mut last_pull, &mut marker_checked_at).await };
            match result {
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

async fn tick(app: &tauri::AppHandle, uid: &str, last_pull: &mut u64, marker_checked_at: &mut Option<u64>) -> Result<Option<Value>, String> {
    let state = app.state::<crate::AppState>();
    if state.firestore.uid().as_deref() != Some(uid) { return Err("session_changed".into()); }
    let auth = crate::firebase_auth(&state)?;
    let db = state.store.db(uid)?;
    let pass = Pass::of(app, &state.firestore, &auth, uid, &db);
    if let Err(error) = still_v3(&pass, marker_checked_at, crate::data::now_millis()).await {
        if error == "history_migration_required" {
            stop(uid);
            let _ = app.emit("history-migration-required", json!({"owner":uid}));
        }
        return Err(error);
    }
    let pushed = push(&pass).await?;
    let now = crate::data::now_millis();
    let mut changed = false;
    if pushed > 0 || PULL_NOW.swap(false, Ordering::SeqCst) || now.saturating_sub(*last_pull) >= LOOP_SECS * 1000 - 500 {
        changed = pull(&pass, false).await?;
        *last_pull = now;
        purge(&pass).await?;
    }
    if changed { refresh_ui(app, uid).await?; }
    let pending: i64 = db.read(|c| c.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0)))?;
    Ok((pushed > 0 || changed).then(|| json!({"owner":uid,"pending":pending,"pushed":pushed,"pulled":changed})))
}

/// A rollback to v2 made on another computer must stop this one from writing v3 documents. The marker is read when
/// the loop starts and then, at most once per loop interval, only while local edits wait to be sent: an idle computer
/// reads nothing, and one that keeps writing stops within an interval.
async fn still_v3(pass: &Pass<'_>, checked_at: &mut Option<u64>, now: u64) -> Result<(), String> {
    if let Some(at) = *checked_at {
        if now.saturating_sub(at) < LOOP_SECS * 1000 - 500 { return Ok(()); }
        let pending: bool = pass.db.read(|c| c.query_row("SELECT EXISTS(SELECT 1 FROM outbox)", [], |r| r.get(0)))?;
        if !pending { return Ok(()); }
    }
    if marker(pass.fs, pass.auth, pass.uid).await? != Marker::V3 { return Err("history_migration_required".into()); }
    *checked_at = Some(now);
    Ok(())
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
    pub origin: Option<String>, pub task_id: Option<String>,
}

pub(crate) fn conversation_row(c: &Connection, id: &str) -> rusqlite::Result<Option<ConversationRow>> {
    c.query_row("SELECT id, project_id, agent_id, type, title, title_state, model, linked_from, created_at, updated_at, context_tokens,
        usage, message_count, epoch, rewritten_from, deleted_at, writer_device, remote_update_time, remote_message_count, remote_epoch, origin, task_id
        FROM conversations WHERE id=?1", [id], |r| Ok(ConversationRow {
        id: r.get(0)?, project_id: r.get(1)?, agent_id: r.get(2)?, kind: r.get(3)?, title: r.get(4)?, title_state: r.get(5)?,
        model: r.get(6)?, linked_from: r.get(7)?, created_at: r.get(8)?, updated_at: r.get(9)?, context_tokens: r.get(10)?,
        usage: r.get(11)?, message_count: r.get(12)?, epoch: r.get(13)?, rewritten_from: r.get(14)?, deleted_at: r.get(15)?,
        writer_device: r.get(16)?, remote_update_time: r.get(17)?, remote_message_count: r.get(18)?, remote_epoch: r.get(19)?,
        origin: r.get(20)?, task_id: r.get(21)? })).optional()
}

const CONVERSATION_FIELDS: [&str; 18] = ["project_id", "agent_id", "origin", "task_id", "type", "linked_from", "title", "title_state", "model", "created_at",
    "updated_at", "message_count", "context_tokens", "usage", "epoch", "rewritten_from", "writer_device", "deleted_at"];

/// Metadata writes list `writing` too, so every complete write removes the rewrite lock.
fn conversation_mask() -> Vec<String> { CONVERSATION_FIELDS.iter().chain(&["writing"]).map(|f| f.to_string()).collect() }

/// The `conversations/{id}` document of a local row (synced_at is added by the server).
pub(crate) fn conversation_document(row: &ConversationRow, device: &str) -> Value {
    json!({"project_id":row.project_id,"agent_id":row.agent_id,"type":row.kind,"linked_from":row.linked_from,"title":row.title,
        "origin":row.origin,"task_id":row.task_id,"title_state":row.title_state,"model":row.model,"created_at":row.created_at,"updated_at":row.updated_at,
        "message_count":row.message_count,"context_tokens":row.context_tokens,
        "usage":row.usage.as_deref().and_then(|u| serde_json::from_str::<Value>(u).ok()).unwrap_or(Value::Null),
        "epoch":row.epoch,"rewritten_from":row.rewritten_from,"writer_device":device,"deleted_at":row.deleted_at})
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

const BATCH: usize = 400;

fn batches(writes: Vec<Value>, capacity: usize) -> Result<Vec<Vec<Value>>, String> {
    let mut out: Vec<Vec<Value>> = vec![];
    let (mut current, mut bytes) = (vec![], 0usize);
    for write in writes {
        let size = serde_json::to_vec(&write).map_err(|e| e.to_string())?.len();
        if !current.is_empty() && (current.len() >= capacity || bytes + size > BATCH_BYTES) { out.push(std::mem::take(&mut current)); bytes = 0; }
        bytes += size; current.push(write);
    }
    if !current.is_empty() { out.push(current); }
    Ok(out)
}

fn update_time_of(result: &Value, index: usize) -> Option<String> {
    result["writeResults"].get(index).and_then(|w| w["updateTime"].as_str()).or(result["commitTime"].as_str()).map(str::to_string)
}

/// Sends every due outbox row; returns how many entities were written.
pub(crate) async fn push(p: &Pass<'_>) -> Result<usize, String> {
    let db = p.db;
    let now = crate::data::now_millis() as i64;
    let due: Vec<(String, i64, i64)> = db.read(|c| {
        let mut s = c.prepare("SELECT key, version, attempts FROM outbox WHERE next_attempt_at<=?1 AND key NOT LIKE 'row:%' ORDER BY key LIKE 'project:%' DESC, enqueued_at LIMIT 50")?;
        let rows = s.query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?; rows.collect()
    })?;
    let mut pushed = 0;
    for (key, version, attempts) in due {
        let result = match key.split_once(':') {
            Some(("project", id)) => push_project(p, id).await,
            Some(("conversation", id)) => push_conversation(p, id).await,
            Some((kind, _)) if crate::super_agents::syncs(kind) => crate::super_agents::push(p.fs, p.auth, p.uid, db, &key).await,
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
    Ok(pushed + rows::push(p).await?)
}

async fn push_project(p: &Pass<'_>, id: &str) -> Result<Option<()>, String> {
    let (fs, auth, uid, db) = (p.fs, p.auth, p.uid, p.db);
    let row = db.read(|c| c.query_row("SELECT name, folders_by_device, repo_origins, position, created_at, updated_at, deleted_at FROM projects WHERE id=?1",
        [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?, r.get::<_, Option<i64>>(6)?))).optional())?;
    let Some((name, folders, origins, order, created_at, updated_at, deleted_at)) = row else { return Ok(None) };
    let device = p.device.clone();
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

fn lease_key(id: &str) -> String { format!("push_lease:{id}") }

/// Messages `from..count` that an unfinished multi-batch push of this computer may have written, and
/// when that push took its lock: retries keep that time, so a push that never completes goes stale.
#[derive(Clone, Copy)]
struct Lease { from: i64, count: i64, at: i64 }

fn lease(c: &Connection, id: &str) -> rusqlite::Result<Option<Lease>> {
    let value: Option<String> = c.query_row("SELECT value FROM sync_state WHERE key=?1", [lease_key(id)], |r| r.get(0)).optional()?;
    Ok(value.and_then(|v| {
        let mut parts = v.split(',').map(|n| n.parse::<i64>().ok());
        let (from, count) = (parts.next()??, parts.next()??);
        Some(Lease { from, count, at: parts.next().flatten().unwrap_or_else(|| crate::data::now_millis() as i64) })
    }))
}

fn set_lease(tx: &Connection, id: &str, l: Lease) -> Result<(), String> { set_state(tx, &lease_key(id), &format!("{},{},{}", l.from, l.count, l.at)) }

/// The `writing` map of a chat's metadata.
struct Lock { device: String, epoch: i64, from: i64, count: i64, at: i64 }

fn lock_of(meta: &Value) -> Option<Lock> {
    let lock = meta.get("writing").filter(|w| w.is_object())?;
    let int = |k: &str| lock.get(k).and_then(Value::as_i64).unwrap_or(0);
    Some(Lock { device: lock.get("device").and_then(Value::as_str).unwrap_or_default().to_string(),
        epoch: int("epoch"), from: int("from"), count: int("count"), at: int("at") })
}

fn clear_state(tx: &Connection, key: &str) -> Result<(), String> { sql(tx.execute("DELETE FROM sync_state WHERE key=?1", [key])).map(|_| ()) }

async fn push_conversation(p: &Pass<'_>, id: &str) -> Result<Option<()>, String> {
    for _ in 0..3 {
        match push_conversation_once(p, id).await {
            Err(error) if error == "conversation_conflict" => match resolve_conflict(p, id).await? {
                Resolution::Retry => continue,
                // The merged or remote state is stored: a merge is sent on the next pass, otherwise nothing is left.
                Resolution::Resolved => return Err("conversation_conflict_resolved".into()),
            },
            other => return other,
        }
    }
    Err("conversation_conflict".into())
}

/// Sends the dirty messages with the metadata. A push that fits one commit is atomic. A larger one
/// opens every earlier batch with a `writing` lock on the metadata under the same precondition: no
/// message is written over a version this computer has not seen, and readers wait for the last batch.
async fn push_conversation_once(p: &Pass<'_>, id: &str) -> Result<Option<()>, String> {
    let (fs, auth, uid, db) = (p.fs, p.auth, p.uid, p.db);
    let chat = format!("users/{uid}/conversations/{id}");
    let (row, dirty, lease) = db.read(|c| {
        let row = conversation_row(c, id)?;
        let mut s = c.prepare("SELECT seq, body FROM messages WHERE conversation_id=?1 AND dirty=1 ORDER BY seq")?;
        let dirty = s.query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((row, dirty, lease(c, id)?))
    })?;
    let Some(row) = row else { return Ok(None) };
    let mut meta = synced(firestore::update_write(auth, &chat, &conversation_document(&row, &p.device), None)?, &conversation_mask());
    if row.deleted_at.is_some() {
        // An explicit deletion wins over edits made elsewhere; the messages go right away.
        let result = fs.commit(auth, vec![meta]).await?;
        delete_remote_messages(p, &chat, 0).await?;
        let time = update_time_of(&result, 0);
        db.write(|tx| {
            sql(tx.execute("UPDATE conversations SET remote_update_time=?2, remote_message_count=0 WHERE id=?1", params![id, time]))?;
            clear_state(tx, &lease_key(id))
        })?;
        return Ok(Some(()));
    }
    // An unfinished earlier attempt may have written past the current end: those messages go too.
    let stale_end = row.remote_message_count.max(lease.map_or(0, |l| l.count));
    let mut writes = Vec::new();
    for (seq, body) in &dirty {
        let message: ChatMessage = serde_json::from_str(body).map_err(|e| e.to_string())?;
        let (message_writes, parts) = message_writes(auth, &chat, *seq as usize, row.epoch, &message)?;
        writes.extend(message_writes);
        if parts > 0 && *seq < stale_end {
            for part in fs.list_parts(auth, &chat, *seq as usize).await?.iter().skip(parts) { writes.push(firestore::part_delete(part)?); }
        }
    }
    for seq in row.message_count..stale_end {
        writes.push(json!({"delete":firestore::document_name(auth, &firestore::message_path(&chat, seq as usize))}));
        for part in fs.list_parts(auth, &chat, seq as usize).await? { writes.push(firestore::part_delete(&part)?); }
    }
    // One slot per batch stays free for the lock or the metadata.
    let mut groups = batches(writes, BATCH - 1)?;
    let mut last = groups.pop().unwrap_or_default();
    let mut base = row.remote_update_time.clone();
    if !groups.is_empty() {
        let from = dirty.first().map_or(row.message_count, |d| d.0).min(row.message_count);
        let range = match lease {
            Some(l) => Lease { from: l.from.min(from), count: l.count.max(row.message_count), at: l.at },
            None => Lease { from, count: row.message_count, at: crate::data::now_millis() as i64 },
        };
        db.write(|tx| set_lease(tx, id, range))?;
        for group in groups {
            let lock = json!({"writing":{"device":p.device,"epoch":row.epoch,"from":range.from,"count":range.count,"at":range.at}});
            // `synced_at` moves too: every device sees the lock and can repair it if this push never ends.
            let mut guard = synced(firestore::update_write(auth, &chat, &lock, None)?, &["writing".to_string()]);
            guard["currentDocument"] = precondition(&base);
            let result = fs.commit(auth, std::iter::once(guard).chain(group).collect()).await?;
            base = update_time_of(&result, 0);
        }
    }
    meta["currentDocument"] = precondition(&base);
    let index = last.len();
    last.push(meta);
    let time = update_time_of(&fs.commit(auth, last).await?, index);
    db.write(|tx| {
        for (seq, body) in &dirty {
            sql(tx.execute("UPDATE messages SET dirty=0 WHERE conversation_id=?1 AND seq=?2 AND body=?3", params![id, seq, body]))?;
        }
        sql(tx.execute("UPDATE conversations SET remote_update_time=?2, remote_message_count=?3, remote_epoch=?4 WHERE id=?1",
            params![id, time, row.message_count, row.epoch]))?;
        clear_state(tx, &lease_key(id))
    })?;
    Ok(Some(()))
}

async fn delete_remote_messages(p: &Pass<'_>, chat: &str, from: usize) -> Result<(), String> {
    let (fs, auth) = (p.fs, p.auth);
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
    for group in batches(writes, BATCH)? { fs.commit(auth, group).await?; }
    Ok(())
}

// ===== Pull =====

fn remote_id(doc: &Value) -> Option<String> { doc["name"].as_str().and_then(|n| n.rsplit('/').next()).map(str::to_string) }

async fn query_changed(p: &Pass<'_>, collection: &str, cursor: Option<&str>) -> Result<Vec<Value>, String> {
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
        let page = p.fs.run_query(p.auth, &format!("users/{}", p.uid), query).await?;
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
pub(crate) async fn pull(p: &Pass<'_>, initial: bool) -> Result<bool, String> {
    let db = p.db;
    let now = crate::data::now_millis() as i64;
    let last_full: i64 = cursor(db, "last_full_pull")?.and_then(|v| v.parse().ok()).unwrap_or(0);
    let full = initial || now - last_full > TOMBSTONE_RETENTION_MS;
    let mut changed = false;
    let projects_cursor = if full { None } else { cursor(db, "cursor:projects")? };
    let projects = query_changed(p, "projects", projects_cursor.as_deref()).await?;
    db.write(|tx| {
        for doc in &projects {
            changed |= apply_project(tx, doc)?;
            if let Some(time) = doc["fields"]["synced_at"]["timestampValue"].as_str() { set_state(tx, "cursor:projects", time)?; }
        }
        Ok(())
    })?;
    rows::pull(p, full).await?;
    let chats_cursor = if full { None } else { cursor(db, "cursor:conversations")? };
    let conversations = query_changed(p, "conversations", chats_cursor.as_deref()).await?;
    let running = (p.running)();
    let total = conversations.len();
    let mut seen = HashSet::new();
    for (index, doc) in conversations.iter().enumerate() {
        let id = remote_id(doc).ok_or("invalid_document_name")?;
        if crate::data::valid_id(&id).is_err() { continue; }
        seen.insert(id.clone());
        let meta = Value::Object(firestore::document_fields(doc)?);
        let update_time = firestore::version(doc)?.to_string();
        let (local, busy) = db.read(|c| Ok((conversation_row(c, &id)?, pending(c, &format!("conversation:{id}"))?)))?;
        changed |= receive(p, &id, &meta, &update_time, local.as_ref(), busy || running.contains(&id)).await?;
        if let Some(time) = doc["fields"]["synced_at"]["timestampValue"].as_str() {
            db.write(|tx| set_state(tx, "cursor:conversations", time))?;
        }
        if initial && index % 20 == 19 { p.emit("sync-progress", json!({"phase":"download","done":index + 1,"total":total})); }
    }
    // Versions skipped earlier are behind the cursor: read them again once the chat is free.
    let deferred: Vec<String> = db.read(|c| {
        let mut s = c.prepare("SELECT substr(key, 20) FROM sync_state WHERE key LIKE 'defer:conversation:%'")?;
        let rows = s.query_map([], |r| r.get::<_, String>(0))?; rows.collect()
    })?;
    for id in deferred.into_iter().filter(|id| !seen.contains(id) && !running.contains(id)) {
        let (local, busy) = db.read(|c| Ok((conversation_row(c, &id)?, pending(c, &format!("conversation:{id}"))?)))?;
        if busy { continue; }
        let Some(doc) = p.fs.get_document(p.auth, &format!("users/{}/conversations/{id}", p.uid), None).await? else {
            db.write(|tx| clear_state(tx, &defer_key(&id)))?;
            continue;
        };
        let meta = Value::Object(firestore::document_fields(&doc)?);
        let update_time = firestore::version(&doc)?.to_string();
        changed |= receive(p, &id, &meta, &update_time, local.as_ref(), false).await?;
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

fn defer_key(id: &str) -> String { format!("defer:conversation:{id}") }

/// The remote history cannot be read consistently right now; a later pass tries again.
fn deferrable(error: &str) -> bool { matches!(error, "history_incomplete" | "history_inconsistent" | "history_changed" | "conversation_locked") }

/// Downloads a remote chat version, or remembers it when the chat is in use here or its history is
/// being rewritten: the cursor moves on without losing the change.
async fn receive(p: &Pass<'_>, id: &str, meta: &Value, update_time: &str, local: Option<&ConversationRow>, in_use: bool) -> Result<bool, String> {
    let key = defer_key(id);
    if local.is_some_and(|l| l.remote_update_time.as_deref() == Some(update_time)) {
        p.db.write(|tx| clear_state(tx, &key))?;
        return Ok(false);
    }
    if in_use {
        p.db.write(|tx| set_state(tx, &key, update_time))?;
        return Ok(false);
    }
    match download_conversation(p, id, meta, update_time, local).await {
        Ok(changed) => { p.db.write(|tx| clear_state(tx, &key))?; Ok(changed) }
        Err(error) if deferrable(&error) => { p.db.write(|tx| set_state(tx, &key, update_time))?; Ok(false) }
        Err(error) => Err(error),
    }
}

async fn download_conversation(p: &Pass<'_>, id: &str, meta: &Value, update_time: &str, local: Option<&ConversationRow>) -> Result<bool, String> {
    let db = p.db;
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
    // Only a lock: the first push of this chat has not finished.
    if meta.get("message_count").is_none() { return Ok(false); }
    let epoch = meta.get("epoch").and_then(Value::as_i64).unwrap_or(0);
    let count = meta.get("message_count").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    if let Some(lock) = lock_of(meta).filter(|l| l.from < count as i64) {
        // This computer's own lock with nothing left to send here is abandoned too.
        let age = if lock.device == p.device { i64::MAX } else { crate::data::now_millis() as i64 - lock.at };
        if age < LEASE_MS { return Err("conversation_locked".into()); }
        if holds_version(local, meta) {
            db.write(|tx| take_over(tx, id, meta, update_time, &lock))?;
            return Ok(false);
        }
        if age < ORPHAN_MS { return Err("conversation_locked".into()); }
        repair_from_prefix(p, id, meta, update_time, &lock).await?;
        return Ok(true);
    }
    let from = download_from(local, epoch, meta.get("rewritten_from").and_then(Value::as_i64));
    let messages = read_history(p, &format!("users/{}/conversations/{id}", p.uid), meta, update_time, from, count).await?;
    db.write(|tx| apply_remote_conversation(tx, id, meta, update_time, from, &messages))?;
    Ok(true)
}

/// The local copy is exactly the remote version a lock was taken on: same epoch, same length.
fn holds_version(local: Option<&ConversationRow>, meta: &Value) -> bool {
    let int = |k: &str| meta.get(k).and_then(Value::as_i64).unwrap_or(0);
    local.is_some_and(|l| l.deleted_at.is_none() && l.remote_epoch == int("epoch") && l.remote_message_count == int("message_count").max(0))
}

/// Takes over the stale lock of a device that stopped mid-rewrite: everything from the intact part on
/// is written again on a newer epoch, and the push deletes whatever the abandoned one left past the end.
fn take_over(tx: &Connection, id: &str, meta: &Value, update_time: &str, lock: &Lock) -> Result<(), String> {
    let row = sql(conversation_row(tx, id))?.ok_or("conversation_not_found")?;
    let remote_epoch = meta.get("epoch").and_then(Value::as_i64).unwrap_or(0);
    let remote_count = meta.get("message_count").and_then(Value::as_i64).unwrap_or(0).max(0);
    let unsent_rewrite = if row.epoch > row.remote_epoch { row.rewritten_from } else { None };
    let restart = lock.from.min(remote_count).min(unsent_rewrite.unwrap_or(i64::MAX)).clamp(0, row.message_count);
    let epoch = row.epoch.max(remote_epoch).max(lock.epoch) + 1;
    sql(tx.execute("UPDATE messages SET dirty=1, epoch=?3 WHERE conversation_id=?1 AND seq>=?2", params![id, restart, epoch]))?;
    sql(tx.execute("UPDATE conversations SET epoch=?2, rewritten_from=?3, remote_update_time=?4 WHERE id=?1", params![id, epoch, restart, update_time]))?;
    let count = lock.count.max(remote_count);
    let held = sql(lease(tx, id))?;
    set_lease(tx, id, Lease { from: held.map_or(restart, |l| l.from.min(restart)), count: held.map_or(count, |l| l.count.max(count)),
        at: crate::data::now_millis() as i64 })?;
    clear_state(tx, &defer_key(id))?;
    let key = format!("conversation:{id}");
    if sql(pending(tx, &key))? { Ok(()) } else { enqueue(tx, &key) }
}

/// Without the locked version, only the part before the lock is known to be intact: that part replaces
/// the local copy and the lock is taken over so the chat ends there. Nothing is lost: unsent work here
/// and the remote messages after the intact part, as found, are kept aside as conflict copies.
async fn repair_from_prefix(p: &Pass<'_>, id: &str, meta: &Value, update_time: &str, lock: &Lock) -> Result<(), String> {
    let count = meta.get("message_count").and_then(Value::as_i64).unwrap_or(0).max(0);
    let end = lock.from.clamp(0, count);
    let chat = format!("users/{}/conversations/{id}", p.uid);
    let messages = read_range(p, &chat, meta, update_time, 0, end as usize).await?;
    // The rest mixes the old version with the abandoned rewrite, so its epochs are not checked; every
    // message that still reads whole is kept, the ones the rewrite left broken cannot be.
    let rest: Vec<ChatMessage> = fetch_found(p.fs, p.auth, &chat, end as usize, count as usize, i64::MAX).await?.into_values().flatten().collect();
    let saved = p.db.write(|tx| {
        let mut saved = !rest.is_empty();
        if let Some(row) = sql(conversation_row(tx, id))?.filter(|r| r.deleted_at.is_none()) {
            let dirty: bool = sql(tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE conversation_id=?1 AND dirty=1)", [id], |r| r.get(0)))?;
            if dirty || row.epoch != row.remote_epoch || row.message_count != row.remote_message_count { save_conflict(tx, &row, &p.device)?; saved = true; }
        }
        if !rest.is_empty() {
            let found: Vec<ChatMessage> = messages.iter().chain(&rest).cloned().collect();
            let mut conversation = meta.clone();
            if let Some(fields) = conversation.as_object_mut() { fields.remove("writing"); fields.insert("message_count".into(), json!(found.len())); }
            insert_conflict(tx, id, &conversation, &found)?;
        }
        let mut prefix = meta.clone();
        prefix["message_count"] = json!(end);
        apply_remote_conversation(tx, id, &prefix, update_time, 0, &messages)?;
        take_over(tx, id, meta, update_time, lock)?;
        Ok(saved)
    })?;
    if saved { p.emit("sync-conflict", json!({"owner":p.uid,"conversation_id":id,"deleted":false})); }
    Ok(())
}

/// Reads messages `from..count` of the version `update_time`, refusing while a push rewrites them.
async fn read_history(p: &Pass<'_>, chat: &str, meta: &Value, update_time: &str, from: usize, count: usize) -> Result<Vec<ChatMessage>, String> {
    // A push in progress (or abandoned) rewrites messages before `count`; appends past it do not matter.
    if lock_of(meta).is_some_and(|l| l.from < count as i64) { return Err("conversation_locked".into()); }
    read_range(p, chat, meta, update_time, from, count).await
}

/// Every message write commits together with a metadata write, so an unchanged version after
/// reading means the messages belong to it.
async fn read_range(p: &Pass<'_>, chat: &str, meta: &Value, update_time: &str, from: usize, count: usize) -> Result<Vec<ChatMessage>, String> {
    if from >= count { return Ok(vec![]); }
    let epoch = meta.get("epoch").and_then(Value::as_i64).unwrap_or(0);
    let messages = fetch_messages(p.fs, p.auth, chat, from, count, epoch).await?;
    let check = p.fs.get_document_fields(p.auth, chat, &["epoch"]).await?.ok_or("history_changed")?;
    if firestore::version(&check)? != update_time { return Err("history_changed".into()); }
    Ok(messages)
}

/// Remote messages `from..count` as found, by sequence: `None` for one whose parts are missing or do not
/// decode. A message newer than `max_epoch` belongs to a rewrite that has not finished.
async fn fetch_found(fs: &Firestore, auth: &FirestoreAuth, chat: &str, from: usize, count: usize, max_epoch: i64) -> Result<BTreeMap<usize, Option<ChatMessage>>, String> {
    let mut found = BTreeMap::new();
    if from >= count { return Ok(found); }
    let query = json!({"from":[{"collectionId":"messages"}],
        "where":{"fieldFilter":{"field":{"fieldPath":"sequence"},"op":"GREATER_THAN_OR_EQUAL","value":{"integerValue":from.to_string()}}},
        "orderBy":[{"field":{"fieldPath":"sequence"},"direction":"ASCENDING"}]});
    for doc in fs.run_query(auth, chat, query).await? {
        let fields = firestore::document_fields(&doc)?;
        let Some(seq) = fields.get("sequence").and_then(Value::as_u64).map(|s| s as usize) else { continue };
        if seq >= count { continue; }
        if fields.get("epoch").and_then(Value::as_i64).unwrap_or(0) > max_epoch { return Err("history_inconsistent".into()); }
        let value = if fields.get("chunked") == Some(&json!(true)) {
            let mut parts = fs.list_parts(auth, chat, seq).await?;
            parts.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
            let expected = fields.get("part_count").and_then(Value::as_u64).unwrap_or(0) as usize;
            // Parts split across the batches of a write can be missing or from two versions.
            (parts.len() >= expected).then(|| parts.iter().take(expected).map(|p| firestore::document_fields(p).ok()
                .and_then(|f| f.get("data").and_then(Value::as_str).map(str::to_string)).unwrap_or_default()).collect::<String>())
                .and_then(|text| serde_json::from_str(&text).ok())
        } else { Some(Value::Object(fields)) };
        found.insert(seq, value.and_then(|v| decode_message(v).ok()));
    }
    Ok(found)
}

/// Reads remote messages `from..count`, reassembling chunked ones. A message that does not read whole
/// belongs to a write that has not finished: the version is deferred, never applied half done.
pub(crate) async fn fetch_messages(fs: &Firestore, auth: &FirestoreAuth, chat: &str, from: usize, count: usize, max_epoch: i64) -> Result<Vec<ChatMessage>, String> {
    if from >= count { return Ok(vec![]); }
    let found = fetch_found(fs, auth, chat, from, count, max_epoch).await?;
    if found.len() != count - from || found.keys().next().copied() != Some(from) { return Err("history_incomplete".into()); }
    found.into_values().collect::<Option<Vec<_>>>().ok_or_else(|| "history_inconsistent".to_string())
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

/// Stores a remote chat as synced; only newly inferred legacy provenance needs an outgoing edit.
pub(crate) fn apply_remote_conversation(tx: &Connection, id: &str, meta: &Value, update_time: &str, from: usize, messages: &[ChatMessage]) -> Result<(), String> {
    let text = |k: &str| meta.get(k).and_then(Value::as_str).map(str::to_string);
    let int = |k: &str| meta.get(k).and_then(Value::as_i64);
    let epoch = int("epoch").unwrap_or(0);
    let count = (from + messages.len()) as i64;
    let usage = meta.get("usage").filter(|u| u.is_object()).map(Value::to_string);
    let kind = text("type").filter(|k| crate::data::CONVERSATION_TYPES.contains(&k.as_str())).unwrap_or_else(crate::data::chat_type);
    sql(tx.execute("INSERT INTO conversations(id,project_id,agent_id,type,title,title_state,model,linked_from,created_at,updated_at,context_tokens,usage,
        message_count,epoch,rewritten_from,deleted_at,writer_device,remote_update_time,remote_message_count,remote_epoch,revision,origin,task_id)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,NULL,?16,?17,?13,?14,1,?18,?19)
        ON CONFLICT(id) DO UPDATE SET project_id=excluded.project_id, agent_id=excluded.agent_id, type=excluded.type, title=excluded.title,
        title_state=excluded.title_state, model=excluded.model, linked_from=excluded.linked_from, created_at=excluded.created_at,
        updated_at=excluded.updated_at, context_tokens=excluded.context_tokens, usage=excluded.usage, message_count=excluded.message_count,
        epoch=excluded.epoch, rewritten_from=excluded.rewritten_from, deleted_at=NULL, writer_device=excluded.writer_device,
        remote_update_time=excluded.remote_update_time, remote_message_count=excluded.remote_message_count, remote_epoch=excluded.remote_epoch,
        origin=coalesce(excluded.origin,conversations.origin), task_id=coalesce(excluded.task_id,conversations.task_id), revision=conversations.revision+1",
        params![id, text("project_id"), text("agent_id"), kind, text("title").unwrap_or_default(), text("title_state"), text("model"),
            text("linked_from"), int("created_at").unwrap_or(0), int("updated_at").unwrap_or(0), int("context_tokens").unwrap_or(0), usage,
            count, epoch, int("rewritten_from"), text("writer_device"), update_time, text("origin"), text("task_id")]))?;
    truncate_messages(tx, id, if from == 0 { 0 } else { from as i64 })?;
    for (offset, message) in messages.iter().enumerate() { put_message(tx, id, (from + offset) as i64, epoch, message, false)?; }
    if from == 0 && !messages.is_empty() && meta["origin"].is_null() && meta["agent_id"].is_string() {
        crate::localdb::infer_legacy_chat_origin(tx, id)?;
    }
    Ok(())
}

/// Tombstones a chat locally because it was deleted elsewhere: nothing is sent back.
fn forget_conversation(tx: &Connection, id: &str, deleted_at: i64) -> Result<(), String> {
    truncate_messages(tx, id, 0)?;
    sql(tx.execute("UPDATE conversations SET deleted_at=?2, message_count=0, revision=revision+1 WHERE id=?1", params![id, deleted_at])).map(|_| ())
}

fn save_conflict(tx: &Connection, row: &ConversationRow, device: &str) -> Result<(), String> {
    let messages = crate::store::read_messages(tx, &row.id)?;
    insert_conflict(tx, &row.id, &conversation_document(row, device), &messages)
}

fn insert_conflict(tx: &Connection, id: &str, conversation: &Value, messages: &[ChatMessage]) -> Result<(), String> {
    let body = json!({"conversation":conversation,"messages":messages}).to_string();
    sql(tx.execute("INSERT INTO sync_conflicts(conversation_id,created_at,body) VALUES(?1,?2,?3)", params![id, crate::data::now_millis() as i64, body])).map(|_| ())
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
        remote_message_count=?7, updated_at=max(updated_at, ?8), origin=coalesce(?9,origin), task_id=coalesce(?10,task_id), revision=revision+1 WHERE id=?1",
        params![id, text("title"), text("title_state"), text("model"), count, update_time, remote_count,
            meta.get("updated_at").and_then(Value::as_i64).unwrap_or(0),text("origin"),text("task_id")]))?;
    enqueue(tx, &format!("conversation:{id}"))
}

pub(crate) enum Resolution { Retry, Resolved }

/// A precondition failed: another device wrote this chat since the last sync.
async fn resolve_conflict(p: &Pass<'_>, id: &str) -> Result<Resolution, String> {
    let (fs, auth, uid, db) = (p.fs, p.auth, p.uid, p.db);
    let chat = format!("users/{uid}/conversations/{id}");
    let doc = fs.get_document(auth, &chat, None).await?;
    let row = db.read(|c| conversation_row(c, id))?.ok_or("conversation_not_found")?;
    let now = crate::data::now_millis() as i64;
    // Missing remotely: deleted and purged elsewhere, so it is treated as deleted.
    let (meta, update_time) = match &doc {
        Some(doc) => (Value::Object(firestore::document_fields(doc)?), Some(firestore::version(doc)?.to_string())),
        None => (json!({"deleted_at":now}), None),
    };
    let remote_epoch = meta.get("epoch").and_then(Value::as_i64).unwrap_or(0);
    let remote_count = meta.get("message_count").and_then(Value::as_i64).unwrap_or(0).max(0);
    if let Some(lock) = lock_of(&meta) {
        let time = update_time.clone().unwrap_or_default();
        if lock.device == p.device {
            // This computer's own unfinished push: continue from the version its lock created.
            db.write(|tx| sql(tx.execute("UPDATE conversations SET remote_update_time=?2 WHERE id=?1", params![id, update_time])).map(|_| ()))?;
            return Ok(Resolution::Retry);
        }
        let age = now - lock.at;
        if age < LEASE_MS { return Err("conversation_locked".into()); }
        // The other device stopped mid-rewrite: its range is written again on a newer epoch.
        if holds_version(Some(&row), &meta) {
            db.write(|tx| take_over(tx, id, &meta, &time, &lock))?;
            return Ok(Resolution::Retry);
        }
        // A version this computer never saw was completed before the lock: it is not overwritten.
        if age < ORPHAN_MS { return Err("conversation_locked".into()); }
        repair_from_prefix(p, id, &meta, &time, &lock).await?;
        p.emit("data-changed", json!({"owner":uid,"conversation_id":id}));
        return Ok(Resolution::Retry);
    }
    let deleted = meta.get("deleted_at").and_then(Value::as_i64);
    let time = update_time.as_deref().unwrap_or_default();
    if deleted.is_none() && remote_epoch == row.remote_epoch && row.epoch == row.remote_epoch && remote_count >= row.remote_message_count {
        let tail = read_history(p, &chat, &meta, time, row.remote_message_count.max(0) as usize, remote_count as usize).await?;
        db.write(|tx| merge_appends(tx, id, &meta, time, &tail))?;
        p.emit("data-changed", json!({"owner":uid,"conversation_id":id}));
        return Ok(Resolution::Resolved);
    }
    // Rewritten on both sides or deleted elsewhere: the remote version wins and this one is kept aside.
    let messages = if deleted.is_some() { vec![] } else { read_history(p, &chat, &meta, time, 0, remote_count as usize).await? };
    db.write(|tx| {
        save_conflict(tx, &row, &p.device)?;
        sql(tx.execute("DELETE FROM outbox WHERE key=?1", [format!("conversation:{id}")]))?;
        match deleted {
            Some(at) => { forget_conversation(tx, id, at)?; sql(tx.execute("UPDATE conversations SET remote_update_time=?2 WHERE id=?1", params![id, update_time]))?; }
            None => apply_remote_conversation(tx, id, &meta, time, 0, &messages)?,
        }
        clear_state(tx, &lease_key(id))?;
        clear_state(tx, &defer_key(id))
    })?;
    p.emit("sync-conflict", json!({"owner":uid,"conversation_id":id,"deleted":deleted.is_some()}));
    p.emit("data-changed", json!({"owner":uid,"conversation_id":id}));
    Ok(Resolution::Resolved)
}

/// Once a day: drops local tombstones older than 30 days and the remote ones this device can see.
async fn purge(p: &Pass<'_>) -> Result<(), String> {
    let (fs, auth, uid, db) = (p.fs, p.auth, p.uid, p.db);
    let now = crate::data::now_millis() as i64;
    let last: i64 = cursor(db, "last_purge")?.and_then(|v| v.parse().ok()).unwrap_or(0);
    if now - last < DAY_MS { return Ok(()); }
    let limit = now - TOMBSTONE_RETENTION_MS;
    for collection in ["conversations", "projects"] {
        let query = json!({"from":[{"collectionId":collection}],
            "where":{"fieldFilter":{"field":{"fieldPath":"deleted_at"},"op":"LESS_THAN","value":{"integerValue":limit.to_string()}}},"limit":100});
        let writes: Vec<Value> = fs.run_query(auth, &format!("users/{uid}"), query).await?.iter()
            .filter_map(|doc| Some(json!({"delete":doc["name"].clone(),"currentDocument":{"updateTime":firestore::version(doc).ok()?}}))).collect();
        for group in batches(writes, BATCH)? {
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
    fn agent_project_origin_roundtrips_without_hiding_assigned_chats() {
        let store = Store::memory("u");
        let db = store.db("u").unwrap();
        let meta = json!({"title":"Work","project_id":"p","agent_id":"a"});
        let mut opening = message("user", "[Compito aperto da A dalla sua chat diretta, non scritto dall'utente]\n\nLavoro");
        let user_copy = opening.clone();
        opening.author = Some(crate::llm::MessageAuthor { agent_id: "a".into(), ..Default::default() });
        db.write(|tx| {
            sql(tx.execute("INSERT INTO projects(id,name) VALUES('p','Project')", []))?;
            sql(tx.execute("INSERT INTO agent_tasks(id,agent_id,title,kind,created_at,updated_at) VALUES('t','a','Work','objective',1,1)", []))?;
            sql(tx.execute("INSERT INTO agent_task_events(task_id,kind,actor,body,created_at) VALUES('t','project','a','legacy',1)", []))?;
            apply_remote_conversation(tx, "legacy", &meta, "1", 0, &[opening])?;
            apply_remote_conversation(tx, "assigned", &meta, "1", 0, &[user_copy])?;
            apply_remote_conversation(tx, "new", &json!({"project_id":"p","agent_id":"a","origin":"agent","task_id":"t"}), "1", 0, &[])?;
            // Partial metadata from older clients cannot turn a child back into a user chat.
            apply_remote_conversation(tx, "new", &meta, "2", 0, &[])
        }).unwrap();
        let tree = store.load_tree("u").unwrap();
        for id in ["legacy", "new"] {
            let chat = tree.find_conversation(id).unwrap();
            assert_eq!((chat.origin.as_deref(), chat.task_id.as_deref()), (Some("agent"), Some("t")));
            let doc = conversation_document(&row(&store, id), "pc");
            assert_eq!((&doc["origin"], &doc["task_id"]), (&json!("agent"), &json!("t")));
        }
        assert!(tree.find_conversation("assigned").unwrap().origin.is_none());
        let detail = db.read(|c| Ok(crate::super_agents::tasks::detail(c,"t",&Default::default()))).unwrap().unwrap();
        let links = detail["chat_links"].as_array().unwrap();
        assert_eq!(links.len(),2);
        assert!(links.iter().any(|link| link["conversation_id"]=="legacy" && link["title"]=="Work" && link["state"].is_null()));
        let pending: Vec<String> = db.read(|c| c.prepare("SELECT key FROM outbox").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())).unwrap();
        assert_eq!(pending, ["conversation:legacy"]);
        let mut stale_ui = tree;
        let child = stale_ui.find_conversation_mut("new").unwrap();
        child.origin = None;
        child.task_id = None;
        child.title = "Renamed".into();
        let refreshed = store.save_tree("u", &stale_ui).unwrap();
        let renamed = refreshed.find_conversation("new").unwrap();
        assert_eq!((renamed.title.as_str(), renamed.origin.as_deref(), renamed.task_id.as_deref()), ("Renamed", Some("agent"), Some("t")));
    }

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
            epoch: 1, rewritten_from: Some(1), deleted_at: None, writer_device: None, remote_update_time: None, remote_message_count: 0, remote_epoch: 0,
            origin: None, task_id: None };
        let doc = conversation_document(&row, "pc");
        for field in CONVERSATION_FIELDS { assert!(doc.get(field).is_some(), "{field}"); }
        assert_eq!(doc["type"], "training");
        assert_eq!(precondition(&None), json!({"exists":false}));
    }

    // ===== Several devices against one in-memory Firestore =====

    use crate::firestore_fake::Fake;

    const META: &str = "projects/p/databases/(default)/documents/users/u/conversations/c";

    fn auth() -> FirestoreAuth {
        FirestoreAuth { api_key: "k".into(), project_id: "p".into(), email: String::new(), password: String::new(), refresh_token: String::new(), uid: "u".into() }
    }

    fn run<F: std::future::Future>(future: F) -> F::Output { tauri::async_runtime::block_on(future) }

    fn texts(prefix: &str, n: usize) -> Vec<ChatMessage> {
        (0..n).map(|i| message(if i % 2 == 0 { "user" } else { "assistant" }, &format!("{prefix}{i}"))).collect()
    }

    fn contents(messages: &[ChatMessage]) -> Vec<String> { messages.iter().map(|m| m.content.clone()).collect() }

    struct Device { store: Store, db: Arc<LocalDb>, fs: Firestore, auth: FirestoreAuth, name: String, running: Arc<Mutex<HashSet<String>>> }

    impl Device {
        fn new(fake: &Arc<Fake>, name: &str) -> Arc<Self> {
            let store = Store::memory("u");
            let db = store.db("u").unwrap();
            Arc::new(Device { store, db, fs: Firestore::with_fake(fake.clone()), auth: auth(), name: name.into(), running: Arc::default() })
        }

        fn pass(&self) -> Pass<'_> {
            let running = self.running.clone();
            Pass { fs: &self.fs, auth: &self.auth, uid: "u", db: &self.db, device: self.name.clone(),
                running: Box::new(move || running.lock().unwrap().clone()), emit: Box::new(|_, _| {}) }
        }

        async fn sync_push(&self) -> usize { push(&self.pass()).await.unwrap() }
        async fn sync_pull(&self, initial: bool) -> bool { pull(&self.pass(), initial).await.unwrap() }

        /// Saves `messages` as the whole history of chat `c`, as a finished turn does.
        fn write(&self, messages: Vec<ChatMessage>) {
            let mut tree = self.store.load_tree("u").unwrap();
            if tree.find_conversation("c").is_none() {
                tree.conversations.insert(0, Conversation::new("c", "Chat"));
                tree = self.store.save_tree("u", &tree).unwrap();
            }
            let mut chat = self.store.load_conversation("u", "c").unwrap();
            chat.messages = messages;
            self.store.save_conversation("u", &chat, &tree).unwrap();
        }

        fn history(&self) -> Vec<String> {
            self.store.load_conversation("u", "c").map(|c| contents(&c.messages)).unwrap_or_default()
        }

        fn outbox_error(&self) -> Option<Option<String>> {
            self.db.read(|c| c.query_row("SELECT last_error FROM outbox WHERE key='conversation:c'", [], |r| r.get(0)).optional()).unwrap()
        }

        /// Ends the retry backoff, as time passing would.
        fn due(&self) { self.db.write(|tx| sql(tx.execute("UPDATE outbox SET next_attempt_at=0", [])).map(|_| ())).unwrap() }

        /// Leaves an edit unsent, as after a network error.
        fn backoff(&self) { self.db.write(|tx| sql(tx.execute("UPDATE outbox SET next_attempt_at=?1", [i64::MAX])).map(|_| ())).unwrap() }

        fn conflicts(&self) -> Vec<Vec<String>> {
            let bodies: Vec<String> = self.db.read(|c| { let mut s = c.prepare("SELECT body FROM sync_conflicts ORDER BY id")?; let r = s.query_map([], |r| r.get(0))?; r.collect() }).unwrap();
            bodies.iter().map(|b| {
                let body: Value = serde_json::from_str(b).unwrap();
                body["messages"].as_array().unwrap().iter().map(|m| m["content"].as_str().unwrap().to_string()).collect()
            }).collect()
        }

        fn deferred(&self) -> i64 {
            self.db.read(|c| c.query_row("SELECT count(*) FROM sync_state WHERE key LIKE 'defer:%'", [], |r| r.get(0))).unwrap()
        }
    }

    /// The remote chat as a phone would read it: epoch, the first `message_count` messages, the lock.
    fn remote(fake: &Fake) -> (i64, Vec<String>, bool) {
        let meta = firestore::document_fields(&fake.document(META).expect("remote chat")).unwrap();
        let count = meta["message_count"].as_i64().unwrap();
        let messages = (0..count).map(|seq| {
            let doc = fake.document(&format!("{META}/messages/m{seq:012}")).unwrap_or_else(|| panic!("m{seq} missing"));
            firestore::document_fields(&doc).unwrap()["content"].as_str().unwrap().to_string()
        }).collect();
        (meta["epoch"].as_i64().unwrap(), messages, meta.contains_key("writing"))
    }

    async fn settle(devices: &[&Arc<Device>]) {
        for _ in 0..4 {
            for device in devices { device.due(); device.sync_push().await; }
            for device in devices { device.sync_pull(false).await; }
        }
    }

    /// Both devices synced on 450 messages; A then rewrites all of them (two batches), B appends one.
    fn rewrite_and_append() -> (Arc<Fake>, Arc<Device>, Arc<Device>, Vec<String>, Vec<String>) {
        let fake = Arc::new(Fake::default());
        let (a, b) = (Device::new(&fake, "A"), Device::new(&fake, "B"));
        let original = texts("o", 450);
        a.write(original.clone());
        run(async { assert_eq!(a.sync_push().await, 1); b.sync_pull(true).await; });
        assert_eq!(b.history(), contents(&original));
        let rewritten = texts("a", 450);
        a.write(rewritten.clone());
        let mut appended = original.clone();
        appended.push(message("user", "b-append"));
        b.write(appended.clone());
        (fake, a, b, contents(&rewritten), contents(&appended))
    }

    /// Runs `action` inside A's second commit, i.e. between its first and its last batch.
    fn at_second_commit(fake: &Fake, action: impl Fn() -> crate::firestore_fake::HookFuture + Send + 'static) {
        let mut calls = 0;
        fake.set_hook(Box::new(move |_, _| { calls += 1; if calls == 2 { action() } else { Box::pin(async { Ok(()) }) } }));
    }

    #[test]
    fn an_append_pushed_during_a_multibatch_rewrite_never_mixes_histories() {
        let (fake, a, b, rewritten, appended) = rewrite_and_append();
        let other = b.clone();
        at_second_commit(&fake, move || { let other = other.clone(); Box::pin(async move { other.sync_push().await; Ok(()) }) });
        run(a.sync_push());
        fake.clear_hook();
        let b_waited = b.outbox_error();
        run(settle(&[&a, &b]));
        let (_, remote_history, locked) = remote(&fake);
        assert!(remote_history == rewritten || remote_history == appended, "remote history mixes both versions");
        assert!(!locked);
        assert_eq!(a.history(), remote_history);
        assert_eq!(b.history(), remote_history);
        // A held the chat: B waited, then took A's rewrite and kept its own version aside.
        assert_eq!(b_waited, Some(Some("conversation_locked".into())));
        assert_eq!(remote_history, rewritten);
        assert_eq!(b.conflicts(), [appended]);
    }

    #[test]
    fn a_rewrite_based_on_a_stale_version_writes_no_message() {
        let (fake, a, b, rewritten, appended) = rewrite_and_append();
        run(b.sync_push());
        run(a.sync_push());
        let (_, remote_history, _) = remote(&fake);
        assert_eq!(remote_history, appended, "A's first batch overwrote B's version");
        run(settle(&[&a, &b]));
        assert_eq!(a.history(), appended);
        assert_eq!(a.conflicts(), [rewritten]);
        assert_eq!(b.history(), appended);
    }

    #[test]
    fn an_interrupted_rewrite_is_never_read_half_done_and_resumes() {
        let (fake, a, _b, rewritten, _) = rewrite_and_append();
        at_second_commit(&fake, || Box::pin(async { Err("network".to_string()) }));
        run(a.sync_push());
        fake.clear_hook();
        assert_eq!(a.outbox_error(), Some(Some("network".into())));
        let d = Device::new(&fake, "D");
        run(d.sync_pull(true));
        let original = contents(&texts("o", 450));
        let seen = d.history();
        assert!(seen.is_empty() || seen == original || seen == rewritten, "a new device read a half-written rewrite");
        // A comes back, recognises its own lock and finishes; D then gets the whole rewrite.
        a.due();
        run(a.sync_push());
        assert_eq!(a.outbox_error(), None);
        let (epoch, remote_history, locked) = remote(&fake);
        assert_eq!((epoch, locked), (1, false));
        assert_eq!(remote_history, rewritten);
        run(d.sync_pull(false));
        assert_eq!(d.history(), rewritten);
        assert_eq!(d.deferred(), 0);
    }

    #[test]
    fn a_fresh_lock_makes_writers_wait_and_a_stale_one_is_taken_over() {
        let (fake, a, b, rewritten, appended) = rewrite_and_append();
        at_second_commit(&fake, || Box::pin(async { Err("network".to_string()) }));
        run(a.sync_push());
        fake.clear_hook();
        run(b.sync_push());
        assert_eq!(b.outbox_error(), Some(Some("conversation_locked".into())), "B wrote into A's unfinished rewrite");
        // A never comes back: once the lock is older than the lease, B rewrites the chat on a new epoch.
        let old = crate::data::now_millis() as i64 - LEASE_MS - 60_000;
        fake.apply(vec![json!({"update":{"name":META,"fields":{"writing":{"mapValue":{"fields":{"at":{"integerValue":old.to_string()}}}}}},
            "updateMask":{"fieldPaths":["writing.at"]}})]).unwrap();
        b.due();
        run(b.sync_push());
        assert_eq!(b.outbox_error(), None);
        let (epoch, remote_history, locked) = remote(&fake);
        assert_eq!((epoch, locked), (2, false));
        assert_eq!(remote_history, appended);
        // A returns later: the remote wins and A's rewrite is kept aside.
        run(settle(&[&a, &b]));
        assert_eq!(a.history(), appended);
        assert_eq!(a.conflicts(), [rewritten]);
        assert_eq!(remote(&fake).1, appended);
    }

    /// Dates the remote lock `ms` back, as if its device had stopped that long ago.
    fn age_lock(fake: &Fake, ms: i64) {
        let at = crate::data::now_millis() as i64 - ms;
        fake.apply(vec![json!({"update":{"name":META,"fields":{"writing":{"mapValue":{"fields":{"at":{"integerValue":at.to_string()}}}}}},
            "updateMask":{"fieldPaths":["writing.at"]}})]).unwrap();
    }

    /// `base` with every message from the 10th on replaced: a two-batch rewrite that starts at 10.
    fn rewritten_from_ten(base: &[ChatMessage]) -> Vec<ChatMessage> {
        base[..10].iter().cloned().chain(texts("a", base.len()).into_iter().skip(10)).collect()
    }

    fn fails_at_second_commit(fake: &Fake) { at_second_commit(fake, || Box::pin(async { Err("network".to_string()) })); }

    #[test]
    fn a_device_behind_waits_and_never_overwrites_a_version_it_has_not_seen() {
        let fake = Arc::new(Fake::default());
        let (a, b, c) = (Device::new(&fake, "A"), Device::new(&fake, "B"), Device::new(&fake, "C"));
        a.write(texts("o", 450));
        run(async { a.sync_push().await; b.sync_pull(true).await; c.sync_pull(true).await; });
        // C completes V1; B never sees it. A starts V2 from message 10 and stops after one batch.
        let v1 = texts("c", 450);
        c.write(v1.clone());
        run(async { c.sync_push().await; a.sync_pull(false).await; });
        assert_eq!(a.history(), contents(&v1));
        fails_at_second_commit(&fake);
        a.write(rewritten_from_ten(&v1));
        run(a.sync_push());
        fake.clear_hook();
        let mut mine = texts("o", 450);
        mine.push(message("user", "b-append"));
        b.write(mine.clone());
        let mine = contents(&mine);
        // Past the lease B still waits: only a device holding V1 can rewrite the locked part safely.
        age_lock(&fake, LEASE_MS + 60_000);
        run(b.sync_push());
        assert_eq!(b.outbox_error(), Some(Some("conversation_locked".into())));
        let (epoch, history, locked) = remote(&fake);
        assert_eq!((epoch, locked), (1, true), "B overwrote V1 with a version based on V0");
        assert_eq!(history[..10], contents(&v1)[..10]);
        // Nobody repaired it: B ends the chat at the intact part of V1 and keeps the rest aside.
        age_lock(&fake, ORPHAN_MS + 60_000);
        b.due();
        run(b.sync_push());
        assert_eq!(b.outbox_error(), None);
        let v1_prefix = contents(&v1)[..10].to_vec();
        assert_eq!(remote(&fake), (3, v1_prefix.clone(), false));
        assert_eq!(b.history(), v1_prefix);
        let conflicts = b.conflicts();
        assert_eq!(conflicts.len(), 2);
        assert_eq!(conflicts[0], mine);
        assert_eq!((conflicts[1].len(), &conflicts[1][..10], conflicts[1][10].as_str(), conflicts[1][449].as_str()), (450, &v1_prefix[..], "a10", "c449"));
        // A comes back: the remote wins and its rewrite is kept aside, not lost.
        run(settle(&[&a, &b]));
        assert_eq!(a.history(), v1_prefix);
        assert_eq!(a.conflicts(), [contents(&rewritten_from_ten(&v1))]);
    }

    #[test]
    fn a_reader_holding_the_version_repairs_a_stale_lock_and_new_devices_import_the_chat() {
        let fake = Arc::new(Fake::default());
        let (a, b) = (Device::new(&fake, "A"), Device::new(&fake, "B"));
        let original = texts("o", 450);
        a.write(original.clone());
        run(async { a.sync_push().await; b.sync_pull(true).await; });
        fails_at_second_commit(&fake);
        a.write(rewritten_from_ten(&original));
        run(a.sync_push());
        fake.clear_hook();
        let d = Device::new(&fake, "D");
        run(async { b.sync_pull(false).await; d.sync_pull(true).await; });
        assert_eq!((b.deferred(), d.deferred()), (1, 1));
        assert!(d.history().is_empty());
        age_lock(&fake, LEASE_MS + 60_000);
        run(d.sync_pull(false));
        assert_eq!(d.deferred(), 1, "a device without the version cut the chat while one holding it could repair it");
        // B only reads this chat, but it holds the locked version: it takes the lock over instead of waiting forever.
        run(async { b.sync_pull(false).await; b.sync_push().await; });
        assert_eq!(b.outbox_error(), None);
        assert_eq!(remote(&fake), (2, contents(&original), false));
        run(d.sync_pull(false));
        assert_eq!(d.history(), contents(&original));
        assert_eq!((b.deferred(), d.deferred()), (0, 0));
        run(settle(&[&a, &b, &d]));
        assert_eq!(a.history(), contents(&original));
        assert_eq!(a.conflicts(), [contents(&rewritten_from_ten(&original))]);
    }

    #[test]
    fn a_new_device_alone_repairs_an_orphaned_lock_without_losing_messages() {
        let fake = Arc::new(Fake::default());
        let a = Device::new(&fake, "A");
        let original = texts("o", 450);
        a.write(original.clone());
        run(a.sync_push());
        fails_at_second_commit(&fake);
        a.write(rewritten_from_ten(&original));
        run(a.sync_push());
        fake.clear_hook();
        let d = Device::new(&fake, "D");
        age_lock(&fake, LEASE_MS + 60_000);
        run(d.sync_pull(true));
        assert_eq!(d.deferred(), 1);
        age_lock(&fake, ORPHAN_MS + 60_000);
        run(async { d.sync_pull(false).await; d.sync_push().await; });
        let prefix = contents(&original)[..10].to_vec();
        assert_eq!(remote(&fake), (2, prefix.clone(), false));
        assert_eq!(d.history(), prefix);
        assert_eq!(d.deferred(), 0);
        // The part after the intact one, as found: A's first batch, then the untouched original messages.
        let kept = d.conflicts();
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].len(), kept[0][10].as_str(), kept[0][408].as_str(), kept[0][409].as_str()), (450, "a10", "a408", "o409"));
    }

    /// A rewrites from message 10 and turns message 20 into a four-part one; the push stops after the
    /// first batch, which ends after the second part. `garbage` gives the missing parts a foreign tail.
    fn abandoned_chunked_rewrite(garbage: bool) -> (Arc<Fake>, Vec<ChatMessage>, Vec<ChatMessage>) {
        let fake = Arc::new(Fake::default());
        let a = Device::new(&fake, "A");
        let original = texts("o", 450);
        a.write(original.clone());
        run(a.sync_push());
        let mut rewrite = rewritten_from_ten(&original);
        rewrite[20].content = format!("a20{}", "x".repeat(2_200_000));
        fails_at_second_commit(&fake);
        a.write(rewrite.clone());
        run(a.sync_push());
        fake.clear_hook();
        let parts = |n: usize| fake.document(&format!("{META}/messages/m{:012}/parts/p{n:06}", 20)).is_some();
        assert_eq!((parts(0), parts(1), parts(2)), (true, true, false), "the batches no longer split message 20");
        if garbage {
            fake.apply((2..4).map(|n| json!({"update":{"name":format!("{META}/messages/m{:012}/parts/p{n:06}", 20),
                "fields":{"data":{"stringValue":"\"}]oops"}}}})).collect()).unwrap();
        }
        (fake, original, rewrite)
    }

    fn repairs_an_abandoned_chunked_rewrite(garbage: bool) {
        let (fake, original, rewrite) = abandoned_chunked_rewrite(garbage);
        let d = Device::new(&fake, "D");
        age_lock(&fake, ORPHAN_MS + 60_000);
        run(async { d.sync_pull(true).await; d.sync_push().await; });
        let prefix = contents(&original)[..10].to_vec();
        assert_eq!(remote(&fake), (2, prefix.clone(), false));
        assert_eq!(d.history(), prefix);
        assert!(fake.document(&format!("{META}/messages/m{:012}/parts/p000000", 20)).is_none());
        // Everything after the intact part that still reads whole is kept; only the broken message is not.
        let kept = d.conflicts();
        assert_eq!(kept.len(), 1);
        let expected: Vec<String> = contents(&rewrite[..20]).into_iter().chain(contents(&original[21..])).collect();
        assert_eq!(kept[0], expected);
    }

    #[test]
    fn a_chunked_message_cut_by_an_abandoned_rewrite_loses_nothing_else() { repairs_an_abandoned_chunked_rewrite(false); }

    #[test]
    fn a_chunked_message_mixing_two_versions_never_stops_the_pull() { repairs_an_abandoned_chunked_rewrite(true); }

    #[test]
    fn a_push_that_keeps_failing_keeps_the_time_of_its_lock() {
        let (fake, a, _b, _, _) = rewrite_and_append();
        let lock_at = |fake: &Fake| firestore::document_fields(&fake.document(META).unwrap()).unwrap()["writing"]["at"].as_i64();
        // Every attempt writes its first batch and fails on the last one.
        fake.set_hook(Box::new(|_: usize, writes: &[Value]| -> crate::firestore_fake::HookFuture {
            let last = writes.iter().any(|w| w["update"]["name"] == META
                && w["updateMask"]["fieldPaths"].as_array().is_some_and(|p| p.iter().any(|f| f == "message_count")));
            Box::pin(async move { if last { Err("network".to_string()) } else { Ok(()) } })
        }));
        run(a.sync_push());
        let first = lock_at(&fake);
        assert!(first.is_some());
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            a.due();
            run(a.sync_push());
            assert_eq!(a.outbox_error(), Some(Some("network".into())));
            assert_eq!(lock_at(&fake), first, "a retry refreshed the lock, so it would never go stale");
        }
        fake.clear_hook();
    }

    #[test]
    fn a_change_skipped_while_the_chat_runs_arrives_after_the_turn() {
        let fake = Arc::new(Fake::default());
        let (a, b) = (Device::new(&fake, "A"), Device::new(&fake, "B"));
        let mut history = texts("o", 2);
        a.write(history.clone());
        run(async { a.sync_push().await; b.sync_pull(true).await; });
        b.running.lock().unwrap().insert("c".into());
        history.push(message("user", "a-append"));
        a.write(history.clone());
        run(a.sync_push());
        run(b.sync_pull(false));
        assert_eq!(b.history().len(), 2, "a running chat is not overwritten");
        // The turn ends without writing anything: the next delta pull must still bring A's message.
        b.running.lock().unwrap().clear();
        run(b.sync_pull(false));
        assert_eq!(b.history(), contents(&history), "the skipped change was lost");
        assert_eq!(b.deferred(), 0);
    }

    #[test]
    fn a_change_skipped_while_an_edit_is_unsent_is_merged_with_it() {
        let fake = Arc::new(Fake::default());
        let (a, b) = (Device::new(&fake, "A"), Device::new(&fake, "B"));
        let base = texts("o", 2);
        a.write(base.clone());
        run(async { a.sync_push().await; b.sync_pull(true).await; });
        let mut mine = base.clone();
        mine.push(message("user", "b-append"));
        b.write(mine);
        b.backoff();
        let mut theirs = base.clone();
        theirs.push(message("user", "a-append"));
        a.write(theirs);
        run(a.sync_push());
        run(b.sync_pull(false));
        assert_eq!(b.history().last().map(String::as_str), Some("b-append"), "an unsent edit is not overwritten");
        run(settle(&[&a, &b]));
        let expected = ["o0", "o1", "a-append", "b-append"].map(String::from).to_vec();
        assert_eq!(b.history(), expected);
        assert_eq!(a.history(), expected);
        assert_eq!(remote(&fake).1, expected);
        assert_eq!(b.deferred(), 0);
    }

    #[test]
    fn a_rollback_made_elsewhere_stops_the_next_push() {
        let fake = Arc::new(Fake::default());
        let a = Device::new(&fake, "A");
        run(write_marker(&a.fs, &a.auth, "u", json!({"exists":false}))).unwrap();
        let mut checked = None;
        run(still_v3(&a.pass(), &mut checked, 1_000)).unwrap();
        assert_eq!(checked, Some(1_000));
        // Another computer rolls the account back to the v2 index while this one keeps running.
        let mut rollback = firestore::update_write(&a.auth, "users/u", &json!({"tree":{"schema_version":2}}), None).unwrap();
        rollback["updateMask"] = json!({"fieldPaths":["tree"]});
        run(a.fs.commit(&a.auth, vec![rollback])).unwrap();
        run(still_v3(&a.pass(), &mut checked, 60_000)).expect("nothing to send: the marker is not read");
        a.write(texts("o", 1));
        assert_eq!(run(still_v3(&a.pass(), &mut checked, 60_000)), Err("history_migration_required".into()));
    }

    fn outbox(d: &Device) -> Vec<String> {
        d.db.read(|c| c.prepare("SELECT key FROM outbox ORDER BY key").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())).unwrap()
    }

    fn count(d: &Device, query: &str) -> i64 { d.db.read(|c| c.query_row(query, [], |r| r.get(0))).unwrap() }

    fn exec(d: &Device, script: &str) { d.db.write(|tx| sql(tx.execute_batch(script))).unwrap() }

    #[test]
    fn agents_and_clients_reach_the_other_computer() {
        let fake = Arc::new(Fake::default());
        let (a, b) = (Device::new(&fake, "pc-a"), Device::new(&fake, "pc-b"));
        exec(&a, "INSERT INTO agents(id,name,tags,created_at,updated_at) VALUES('ag','Bea','[\"x/y\"]',1,1);
            INSERT INTO agent_memory_fts(body,agent_id,memory_id) VALUES('ama il blu','ag','m1');
            INSERT INTO agent_memory(id,agent_id,body,observed_at,fts_rowid) VALUES('m1','ag','ama il blu',1,last_insert_rowid());
            INSERT INTO agent_follows(agent_id,conversation_id,updated_at) VALUES('ag','c/1',1);
            INSERT INTO clients(id,name,created_at,updated_at) VALUES('cl','Rossi',1,1);
            INSERT INTO client_traits(id,client_id,aspect,body,observed_at) VALUES('tr','cl','decisions','decide in fretta',1);
            INSERT INTO agent_tasks(id,agent_id,title,created_at,updated_at) VALUES('t','ag','Locale',1,1);");
        assert_eq!(outbox(&a).len(), 5, "board tasks stay on this computer: {:?}", outbox(&a));
        // Runtime state does not travel.
        exec(&a, "UPDATE agents SET activity='{\"kind\":\"busy\"}', unread=3, last_used_at=9 WHERE id='ag'");
        assert_eq!(run(a.sync_push()), 5);
        assert!(outbox(&a).is_empty());

        run(b.sync_pull(false));
        assert_eq!(count(&b, "SELECT count(*) FROM agents WHERE id='ag' AND name='Bea' AND tags='[\"x/y\"]' AND unread=0 AND last_used_at=0"), 1);
        assert_eq!(count(&b, "SELECT count(*) FROM agent_follows WHERE conversation_id='c/1'"), 1);
        assert_eq!(count(&b, "SELECT count(*) FROM client_traits WHERE body='decide in fretta'"), 1);
        assert_eq!(count(&b, "SELECT count(*) FROM agent_tasks"), 0);
        assert_eq!(count(&b, "SELECT count(*) FROM agent_memory_fts JOIN agent_memory m ON m.fts_rowid=agent_memory_fts.rowid WHERE agent_memory_fts MATCH 'blu'"), 1);
        assert!(outbox(&b).is_empty(), "applied rows are not sent back");

        // Edits and deletes travel back; a superseded memory leaves the search index.
        exec(&b, "UPDATE clients SET name='Rossi Srl', updated_at=2 WHERE id='cl';
            DELETE FROM agent_follows WHERE agent_id='ag';
            DELETE FROM agent_memory_fts WHERE rowid=(SELECT fts_rowid FROM agent_memory WHERE id='m1');
            UPDATE agent_memory SET superseded_by='m2', fts_rowid=NULL WHERE id='m1';");
        assert_eq!(run(b.sync_push()), 3);
        run(a.sync_pull(false));
        assert_eq!(count(&a, "SELECT count(*) FROM clients WHERE name='Rossi Srl'"), 1);
        assert_eq!(count(&a, "SELECT count(*) FROM agent_follows"), 0);
        assert_eq!(count(&a, "SELECT count(*) FROM agent_memory_fts"), 0);
        assert_eq!(count(&a, "SELECT count(*) FROM agents WHERE unread=3 AND last_used_at=9"), 1, "local columns are kept");
        assert!(outbox(&a).is_empty());

        // An unsent local change wins over the remote row until it is pushed.
        exec(&b, "UPDATE clients SET role='titolare' WHERE id='cl'");
        exec(&a, "UPDATE clients SET role='socio' WHERE id='cl'");
        run(a.sync_push());
        run(b.sync_pull(false));
        assert_eq!(count(&b, "SELECT count(*) FROM clients WHERE role='titolare'"), 1);
        run(b.sync_push());
        run(a.sync_pull(false));
        assert_eq!(count(&a, "SELECT count(*) FROM clients WHERE role='titolare'"), 1);
    }

    #[test]
    fn rows_written_before_the_upgrade_are_sent_once() {
        let a = Device::new(&Arc::new(Fake::default()), "pc-a");
        exec(&a, "INSERT INTO sync_applying VALUES(1); INSERT INTO clients(id,name,created_at,updated_at) VALUES('old','Bianchi',1,1); DELETE FROM sync_applying;");
        assert!(outbox(&a).is_empty());
        a.db.write(|tx| sql(rows::backfill(tx))).unwrap();
        a.db.write(|tx| sql(rows::backfill(tx))).unwrap();
        assert_eq!(outbox(&a), ["row:clients:[\"old\"]"]);
    }
}
