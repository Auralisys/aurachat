//! Super agents: persistent local agents with identity, versioned profile, memory, org chart and
//! inter-agent messages. Every UI command and model tool goes through the services of this module,
//! which validate identity, relations, mandates and permissions before writing `aurachat.db`.
use rusqlite::OptionalExtension;
use tauri::Manager;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS agents(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT NOT NULL DEFAULT '',
  avatar_text TEXT NOT NULL DEFAULT '', avatar_color TEXT NOT NULL DEFAULT '#8B5CF6',
  model TEXT, reports_to TEXT, report_cadence TEXT NOT NULL DEFAULT 'on_task',
  active_profile_version_id TEXT, budget TEXT NOT NULL DEFAULT '{}',
  state TEXT NOT NULL DEFAULT 'active', position INTEGER NOT NULL DEFAULT 0,
  last_used_at INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
  deleted_at INTEGER, remote_update_time TEXT);
CREATE INDEX IF NOT EXISTS agents_boss ON agents(reports_to);
CREATE TABLE IF NOT EXISTS agent_profile_versions(
  id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, version INTEGER NOT NULL, state TEXT NOT NULL,
  rules TEXT NOT NULL DEFAULT '[]', compiled TEXT NOT NULL DEFAULT '', author TEXT NOT NULL,
  source_refs TEXT NOT NULL DEFAULT '[]', mandate_id TEXT, diff TEXT NOT NULL DEFAULT '[]',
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
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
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
CREATE TABLE IF NOT EXISTS grill_nodes(
  id TEXT PRIMARY KEY, chat_id TEXT NOT NULL, agent_id TEXT, parent_id TEXT, question TEXT NOT NULL, title TEXT,
  options TEXT NOT NULL DEFAULT '[]', recommended TEXT, why TEXT, answer TEXT, state TEXT NOT NULL DEFAULT 'open',
  round INTEGER NOT NULL DEFAULT 1, source_message_id TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS grill_nodes_chat ON grill_nodes(chat_id, round);
CREATE INDEX IF NOT EXISTS grill_nodes_agent ON grill_nodes(agent_id);
"#;

/// Fails when the agent cannot act: deleted, unknown, paused or stopped. Checked by the backend
/// before every privileged action, whatever the model was told.
pub fn ensure_running(app: &tauri::AppHandle, owner: &str, agent: &str) -> Result<(), String> {
    let state = app.state::<crate::AppState>();
    let db = state.store.db(owner)?;
    let status: Option<(String, Option<i64>)> = db.read(|c| c.query_row(
        "SELECT state, deleted_at FROM agents WHERE id=?1", [agent], |r| Ok((r.get(0)?, r.get(1)?))).optional())?;
    match status {
        Some((state, None)) if state == "active" => Ok(()),
        Some((state, None)) if state == "paused" => Err("agent_paused".into()),
        Some((_, None)) => Err("agent_stopped".into()),
        _ => Err("agent_not_found".into()),
    }
}

/// Outbox kinds owned by this module. Only identity documents (`users/{uid}/agents/{id}`) go to
/// Firestore, so phones show names and avatars; profiles, memory and journal stay in `aurachat.db`.
pub fn syncs(kind: &str) -> bool { kind == "agent" }

pub async fn push(fs: &crate::firestore::Firestore, auth: &crate::config::FirestoreAuth, uid: &str,
    db: &crate::localdb::LocalDb, key: &str) -> Result<Option<()>, String> {
    let Some(("agent", id)) = key.split_once(':') else { return Ok(None) };
    let row = db.read(|c| c.query_row("SELECT name, role, avatar_text, avatar_color, reports_to, state, position, last_used_at, created_at, updated_at, deleted_at
        FROM agents WHERE id=?1", [id], |r| Ok(serde_json::json!({"name":r.get::<_, String>(0)?,"role":r.get::<_, String>(1)?,
        "avatar_text":r.get::<_, String>(2)?,"avatar_color":r.get::<_, String>(3)?,"reports_to":r.get::<_, Option<String>>(4)?,
        "state":r.get::<_, String>(5)?,"position":r.get::<_, i64>(6)?,"last_used_at":r.get::<_, i64>(7)?,"created_at":r.get::<_, i64>(8)?,
        "updated_at":r.get::<_, i64>(9)?,"deleted_at":r.get::<_, Option<i64>>(10)?}))).optional())?;
    let Some(value) = row else { return Ok(None) };
    let mask: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    let mut write = crate::firestore::update_write(auth, &format!("users/{uid}/agents/{id}"), &value, None)?;
    write["updateMask"] = serde_json::json!({"fieldPaths":mask});
    write["updateTransforms"] = serde_json::json!([{"fieldPath":"synced_at","setToServerValue":"REQUEST_TIME"}]);
    let result = fs.commit(auth, vec![write]).await?;
    let time = result["writeResults"][0]["updateTime"].as_str().map(str::to_string);
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agents SET remote_update_time=?2 WHERE id=?1", rusqlite::params![id, time])).map(|_| ()))?;
    Ok(Some(()))
}
