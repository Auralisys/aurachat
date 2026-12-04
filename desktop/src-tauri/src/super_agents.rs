//! Super agents: persistent local agents with identity, versioned profile, memory, org chart and
//! inter-agent messages. Every UI command and model tool goes through the services of this module,
//! which validate identity, relations, mandates and permissions before writing `aurachat.db`.
//! The services live in the `super_agents/` submodules; Tauri commands are in `commands`, model
//! tools in `tools`, turn hooks in `runtime` and the timer scheduler in `timers`.
use rusqlite::OptionalExtension;
use tauri::Manager;

mod validate;
mod org;
mod agents;
pub(crate) use agents::mark_read;
mod profile;
mod memory;
mod mandates;
mod messages;
mod project_chats;
mod board;
pub(crate) mod tasks;
pub(crate) mod mentions;
pub(crate) mod assign;
mod review;
mod checks;
pub(crate) mod clients;
pub(crate) mod sessions;
mod packages;
pub mod runtime;
pub mod tools;
pub mod timers;
pub mod commands;
#[cfg(test)]
mod tests;

// Contract §4.6 entry point for the PM and mobile workers (wired at merge).
#[allow(unused_imports)]
pub use runtime::post_to_direct_chat;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS agents(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL DEFAULT '',
  avatar_text TEXT NOT NULL DEFAULT '', avatar_color TEXT NOT NULL DEFAULT '#8B5CF6',
  avatar_url TEXT NOT NULL DEFAULT '', intro TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '[]',
  model TEXT, reports_to TEXT, report_cadence TEXT NOT NULL DEFAULT 'on_task',
  active_profile_version_id TEXT, budget TEXT NOT NULL DEFAULT '{}',
  state TEXT NOT NULL DEFAULT 'active', activity TEXT NOT NULL DEFAULT '{"kind":"idle"}',
  position INTEGER NOT NULL DEFAULT 0, unread INTEGER NOT NULL DEFAULT 0,
  direct_chat_id TEXT, training_chat_id TEXT,
  last_used_at INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  deleted_at INTEGER, remote_update_time TEXT);
CREATE INDEX IF NOT EXISTS agents_boss ON agents(reports_to);
CREATE TABLE IF NOT EXISTS agent_profile_versions(
  id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, version INTEGER NOT NULL, state TEXT NOT NULL,
  rules TEXT NOT NULL DEFAULT '[]', compiled TEXT NOT NULL DEFAULT '', author TEXT NOT NULL,
  source_refs TEXT NOT NULL DEFAULT '[]', mandate_id TEXT, diff TEXT NOT NULL DEFAULT '[]',
  base_version INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL, applied_at INTEGER, UNIQUE(agent_id, version));
CREATE TABLE IF NOT EXISTS agent_examples(
  id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, prompt TEXT NOT NULL, expected TEXT NOT NULL,
  observed TEXT, model TEXT, profile_version INTEGER, status TEXT NOT NULL DEFAULT 'pending',
  source_ref TEXT, created_at INTEGER NOT NULL, run_at INTEGER);
CREATE TABLE IF NOT EXISTS agent_memory(
  id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, project_id TEXT, kind TEXT NOT NULL DEFAULT 'fact',
  body TEXT NOT NULL, source_ref TEXT, observed_at INTEGER NOT NULL, expires_at INTEGER,
  superseded_by TEXT, fts_rowid INTEGER);
CREATE INDEX IF NOT EXISTS agent_memory_agent ON agent_memory(agent_id, project_id);
CREATE VIRTUAL TABLE IF NOT EXISTS agent_memory_fts USING fts5(body, agent_id UNINDEXED, memory_id UNINDEXED,
  tokenize='unicode61 remove_diacritics 2');
CREATE TABLE IF NOT EXISTS agent_messages(
  id TEXT PRIMARY KEY, from_agent TEXT, to_agent TEXT, kind TEXT NOT NULL, body TEXT NOT NULL,
  task_id TEXT, hop INTEGER NOT NULL DEFAULT 0, chain TEXT NOT NULL DEFAULT '[]',
  created_at INTEGER NOT NULL, read_at INTEGER);
CREATE INDEX IF NOT EXISTS agent_messages_to ON agent_messages(to_agent, read_at);
CREATE TABLE IF NOT EXISTS agent_tasks(
  id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, from_agent TEXT, title TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'queued', project_id TEXT, conversation_id TEXT, note TEXT,
  message_id TEXT, kind TEXT NOT NULL DEFAULT 'message',
  parent_id TEXT, source_ref TEXT NOT NULL DEFAULT '{}',
  review TEXT NOT NULL DEFAULT 'pending', revision INTEGER NOT NULL DEFAULT 1,
  plan TEXT NOT NULL DEFAULT '[]', activity TEXT NOT NULL DEFAULT '{"kind":"idle"}',
  result TEXT NOT NULL DEFAULT '', reviewed_at INTEGER,
  estimate_minutes INTEGER, active_ms INTEGER NOT NULL DEFAULT 0, active_since INTEGER,
  title_state TEXT NOT NULL DEFAULT 'ready',
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS agent_tasks_agent ON agent_tasks(agent_id, state, created_at);
CREATE TABLE IF NOT EXISTS agent_task_events(
  id INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL REFERENCES agent_tasks(id) ON DELETE CASCADE,
  kind TEXT NOT NULL, actor TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS agent_task_events_task ON agent_task_events(task_id, created_at);
CREATE TABLE IF NOT EXISTS agent_timers(
  id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, kind TEXT NOT NULL, spec TEXT NOT NULL,
  next_run_at INTEGER NOT NULL, payload TEXT NOT NULL DEFAULT '{}', created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS agent_journal(
  id INTEGER PRIMARY KEY AUTOINCREMENT, agent_id TEXT NOT NULL, actor TEXT NOT NULL, action TEXT NOT NULL,
  request_ref TEXT, authorization TEXT, before_version INTEGER, after_version INTEGER,
  outcome TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '{}', created_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS agent_journal_agent ON agent_journal(agent_id, created_at);
CREATE TABLE IF NOT EXISTS agent_mandates(
  id TEXT PRIMARY KEY, grantee TEXT NOT NULL, scope TEXT NOT NULL, limits TEXT NOT NULL DEFAULT '{}',
  request_ref TEXT NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER, revoked_at INTEGER);
CREATE TABLE IF NOT EXISTS agent_follows(
  agent_id TEXT NOT NULL, conversation_id TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'following',
  updated_at INTEGER NOT NULL, PRIMARY KEY(agent_id, conversation_id));
CREATE TABLE IF NOT EXISTS agent_usage(
  agent_id TEXT NOT NULL, day TEXT NOT NULL, tokens INTEGER NOT NULL DEFAULT 0, cost REAL NOT NULL DEFAULT 0,
  PRIMARY KEY(agent_id, day));
CREATE TABLE IF NOT EXISTS agent_idempotency(key TEXT PRIMARY KEY, result TEXT NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS agent_packages(
  id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, changes TEXT NOT NULL DEFAULT '[]',
  state TEXT NOT NULL DEFAULT 'proposed', errors TEXT NOT NULL DEFAULT '[]', request_ref TEXT,
  author TEXT NOT NULL DEFAULT 'aurachat', created_at INTEGER NOT NULL, decided_at INTEGER);
CREATE TABLE IF NOT EXISTS grill_nodes(
  id TEXT PRIMARY KEY, chat_id TEXT NOT NULL, agent_id TEXT, parent_id TEXT, question TEXT NOT NULL, title TEXT,
  options TEXT NOT NULL DEFAULT '[]', recommended TEXT, why TEXT, answer TEXT, state TEXT NOT NULL DEFAULT 'open',
  round INTEGER NOT NULL DEFAULT 1, source_message_id TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS grill_nodes_chat ON grill_nodes(chat_id, round);
CREATE INDEX IF NOT EXISTS grill_nodes_agent ON grill_nodes(agent_id);
CREATE TABLE IF NOT EXISTS clients(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL DEFAULT '', created_by TEXT,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, deleted_at INTEGER);
CREATE TABLE IF NOT EXISTS client_projects(
  client_id TEXT NOT NULL, project_id TEXT NOT NULL, removed INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL,
  PRIMARY KEY(client_id, project_id));
CREATE INDEX IF NOT EXISTS client_projects_project ON client_projects(project_id);
CREATE TABLE IF NOT EXISTS client_traits(
  id TEXT PRIMARY KEY, client_id TEXT NOT NULL, aspect TEXT NOT NULL, body TEXT NOT NULL, example TEXT NOT NULL DEFAULT '',
  source_ref TEXT, agent_id TEXT, observed_at INTEGER NOT NULL, superseded_by TEXT, removed INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS client_traits_client ON client_traits(client_id, aspect);
CREATE TABLE IF NOT EXISTS client_watch(conversation_id TEXT PRIMARY KEY, seen INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL);
"#;

/// Deepest level of the org chart: an agent directly under the user has depth 1.
pub const MAX_DEPTH: usize = 4;
/// Delivered hops of one chain of inter-agent messages; the next one becomes a question to the user.
pub const MAX_HOPS: i64 = 3;

/// Store and account every service works on; tests use `Store::memory`.
/// `models` are the configured model keys an agent may use (`None` = not checked, e.g. in tests).
pub(crate) struct Ctx<'a> { pub store: &'a crate::store::Store, pub uid: &'a str, pub models: Option<std::collections::BTreeSet<String>> }

impl<'a> Ctx<'a> {
    pub fn new(store: &'a crate::store::Store, uid: &'a str) -> Self { Self { store, uid, models: None } }
    pub fn with_models(mut self, models: impl IntoIterator<Item = String>) -> Self { self.models = Some(models.into_iter().collect()); self }
    pub fn db(&self) -> Result<std::sync::Arc<crate::localdb::LocalDb>, String> { self.store.db(self.uid) }
}

/// Who asks for a write: the user through the UI, or a model turn (a Super agent, or AuraChat itself in
/// the team chat). Only `User` decides; a model write needs an applied proposal or a valid mandate.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Actor { User, Model { agent: Option<String>, conversation: String } }

impl Actor {
    pub fn label(&self) -> String {
        match self { Actor::User => "user".into(), Actor::Model { agent: Some(id), .. } => format!("agent:{id}"), Actor::Model { agent: None, .. } => "aurachat".into() }
    }
    pub fn agent(&self) -> Option<&str> { match self { Actor::Model { agent: Some(id), .. } => Some(id), _ => None } }
    pub fn conversation(&self) -> Option<&str> { match self { Actor::Model { conversation, .. } => Some(conversation), Actor::User => None } }
}

/// What authorizes a write besides the actor: the user's own action, a package or proposal the user
/// applied, or a mandate the user granted. Model turns never produce `User` or `Package` by themselves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Grant { User, Package(String), Mandate(String) }

impl Grant {
    pub fn label(&self) -> String {
        match self { Grant::User => "user".into(), Grant::Package(id) => format!("package:{id}"), Grant::Mandate(id) => format!("mandate:{id}") }
    }
    pub fn mandate(&self) -> Option<&str> { if let Grant::Mandate(id) = self { Some(id) } else { None } }
}

/// One `agent_journal` row, written inside the transaction of the change it records.
pub(crate) struct Entry<'a> {
    pub agent: &'a str, pub actor: String, pub action: &'a str, pub request_ref: Option<&'a serde_json::Value>,
    pub grant: Option<&'a Grant>, pub before: Option<i64>, pub after: Option<i64>, pub outcome: &'a str, pub detail: serde_json::Value,
}

pub(crate) fn journal(tx: &rusqlite::Connection, e: Entry) -> Result<(), String> {
    crate::localdb::sql(tx.execute("INSERT INTO agent_journal(agent_id,actor,action,request_ref,authorization,before_version,after_version,outcome,detail,created_at)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)", rusqlite::params![e.agent, e.actor, e.action, e.request_ref.filter(|r| !r.is_null()).map(|r| r.to_string()),
        e.grant.map(Grant::label), e.before, e.after, e.outcome, e.detail.to_string(), now()])).map(|_| ())
}

/// Result stored for an idempotency key of one operation, if the operation already ran.
pub(crate) fn remembered(c: &rusqlite::Connection, operation: &str, key: Option<&str>) -> Result<Option<serde_json::Value>, String> {
    let Some(key) = key.filter(|k| !k.is_empty()) else { return Ok(None) };
    if key.len() > 200 { return Err("invalid_idempotency_key".into()); }
    let stored: Option<String> = crate::localdb::sql(c.query_row("SELECT result FROM agent_idempotency WHERE key=?1",
        [format!("{operation}:{key}")], |r| r.get(0)).optional())?;
    Ok(stored.map(|s| parse_json(&s)))
}

pub(crate) fn remember(tx: &rusqlite::Connection, operation: &str, key: Option<&str>, result: &serde_json::Value) -> Result<(), String> {
    let Some(key) = key.filter(|k| !k.is_empty()) else { return Ok(()) };
    crate::localdb::sql(tx.execute("INSERT OR REPLACE INTO agent_idempotency(key,result,created_at) VALUES(?1,?2,?3)",
        rusqlite::params![format!("{operation}:{key}"), result.to_string(), now()])).map(|_| ())
}

/// Queues the identity document of an agent for Firestore.
pub(crate) fn enqueue_agent(tx: &rusqlite::Connection, id: &str) -> Result<(), String> { crate::localdb::enqueue(tx, &format!("agent:{id}")) }

/// Local calendar day (`YYYY-MM-DD`) used by daily budgets and usage rows.
pub(crate) fn today() -> String { chrono::Local::now().format("%Y-%m-%d").to_string() }

pub(crate) fn now() -> i64 { crate::data::now_millis() as i64 }

/// Opaque random id shaped like a v4 UUID, with a short prefix (`a_` for agents).
pub(crate) fn new_id(prefix: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut seed = std::collections::hash_map::RandomState::new().build_hasher();
    seed.write_u64(COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    let digest = Sha256::new().chain_update(nanos.to_le_bytes()).chain_update(seed.finish().to_le_bytes())
        .chain_update(std::process::id().to_le_bytes()).finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{prefix}{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

pub(crate) fn parse_json(text: &str) -> serde_json::Value { serde_json::from_str(text).unwrap_or(serde_json::Value::Null) }

/// Ok for an active agent, otherwise `agent_paused`, `agent_stopped` or `agent_not_found`.
pub(crate) fn running_state(db: &crate::localdb::LocalDb, agent: &str) -> Result<(), String> {
    let status: Option<(String, Option<i64>)> = db.read(|c| c.query_row(
        "SELECT state, deleted_at FROM agents WHERE id=?1", [agent], |r| Ok((r.get(0)?, r.get(1)?))).optional())?;
    match status {
        Some((state, None)) if state == "active" => Ok(()),
        Some((state, None)) if state == "paused" => Err("agent_paused".into()),
        Some((_, None)) => Err("agent_stopped".into()),
        _ => Err("agent_not_found".into()),
    }
}

/// Fails when the agent cannot act: deleted, unknown, paused or stopped. Checked by the backend
/// before every privileged action, whatever the model was told.
pub fn ensure_running(app: &tauri::AppHandle, owner: &str, agent: &str) -> Result<(), String> {
    let state = app.state::<crate::AppState>();
    let db = state.store.db(owner)?;
    running_state(&db, agent)
}

/// App setup: the timer scheduler and the waits (approvals, questions) of the agents' turns.
pub fn start(app: tauri::AppHandle) {
    runtime::watch(&app);
    timers::start(app);
}

/// Outbox kinds owned by this module. Only identity documents (`users/{uid}/agents/{id}`) go to
/// Firestore, so phones show names and avatars; profiles, memory and journal stay in `aurachat.db`.
pub fn syncs(kind: &str) -> bool { kind == "agent" }

/// Identity document of an agent as phones see it (never profile, memory or journal content), and
/// whether the agent was deleted.
pub(crate) fn identity_doc(db: &crate::localdb::LocalDb, id: &str) -> Result<Option<(serde_json::Value, bool)>, String> {
    db.read(|c| c.query_row("SELECT name, role, avatar_text, avatar_color, reports_to, state, position, last_used_at, created_at, updated_at, deleted_at, activity, avatar_url, unread
        FROM agents WHERE id=?1", [id], |r| {
        let activity = parse_json(&r.get::<_, String>(11)?);
        Ok((serde_json::json!({"name":r.get::<_, String>(0)?,"role":r.get::<_, String>(1)?,
        "avatar_text":r.get::<_, String>(2)?,"avatar_color":r.get::<_, String>(3)?,"avatar_url":r.get::<_, String>(12)?,"reports_to":r.get::<_, Option<String>>(4)?,
        "state":r.get::<_, String>(5)?,"position":r.get::<_, i64>(6)?,"last_used_at":r.get::<_, i64>(7)?,"created_at":r.get::<_, i64>(8)?,
        "updated_at":r.get::<_, i64>(9)?,"activity":runtime::activity_summary(&activity),"unread":r.get::<_, i64>(13)?,
        "active_chat_ids":agents::active_project_chats(c, id)?}), r.get::<_, Option<i64>>(10)?.is_some()))
    }).optional())
}

pub async fn push(fs: &crate::firestore::Firestore, auth: &crate::config::FirestoreAuth, uid: &str,
    db: &crate::localdb::LocalDb, key: &str) -> Result<Option<()>, String> {
    let Some(("agent", id)) = key.split_once(':') else { return Ok(None) };
    let Some((value, deleted)) = identity_doc(db, id)? else { return Ok(None) };
    let path = format!("users/{uid}/agents/{id}");
    if deleted {
        // Phones lose a deleted agent; the local row stays as the delete record.
        fs.commit(auth, vec![serde_json::json!({"delete":crate::firestore::document_name(auth, &path)})]).await?;
        return Ok(Some(()));
    }
    let mask: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    let mut write = crate::firestore::update_write(auth, &path, &value, None)?;
    write["updateMask"] = serde_json::json!({"fieldPaths":mask});
    write["updateTransforms"] = serde_json::json!([{"fieldPath":"synced_at","setToServerValue":"REQUEST_TIME"}]);
    let result = fs.commit(auth, vec![write]).await?;
    let time = result["writeResults"][0]["updateTime"].as_str().map(str::to_string);
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agents SET remote_update_time=?2 WHERE id=?1", rusqlite::params![id, time])).map(|_| ()))?;
    Ok(Some(()))
}