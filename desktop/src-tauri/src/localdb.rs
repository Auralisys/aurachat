//! Local SQLite database `aurachat.db`: the source the UI reads from, written in one transaction
//! together with the outbox row that the sync task later sends to Firestore.
use rusqlite::{Connection, Transaction};
use std::{path::{Path, PathBuf}, sync::Mutex};

pub const CORE_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS projects(
  id TEXT PRIMARY KEY, name TEXT NOT NULL, folders_by_device TEXT NOT NULL DEFAULT '{}',
  repo_origins TEXT NOT NULL DEFAULT '[]', position INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0,
  deleted_at INTEGER, remote_update_time TEXT);
CREATE TABLE IF NOT EXISTS conversations(
  id TEXT PRIMARY KEY, project_id TEXT, agent_id TEXT, type TEXT NOT NULL DEFAULT 'chat',
  title TEXT NOT NULL DEFAULT '', title_state TEXT, model TEXT, linked_from TEXT, origin TEXT, task_id TEXT,
  created_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0,
  context_tokens INTEGER NOT NULL DEFAULT 0, usage TEXT, message_count INTEGER NOT NULL DEFAULT 0,
  epoch INTEGER NOT NULL DEFAULT 0, rewritten_from INTEGER, position INTEGER NOT NULL DEFAULT 0,
  revision INTEGER NOT NULL DEFAULT 1, deleted_at INTEGER, writer_device TEXT,
  remote_update_time TEXT, remote_message_count INTEGER NOT NULL DEFAULT 0, remote_epoch INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS conversations_project ON conversations(project_id, position);
CREATE INDEX IF NOT EXISTS conversations_agent ON conversations(agent_id);
CREATE TABLE IF NOT EXISTS messages(
  conversation_id TEXT NOT NULL, seq INTEGER NOT NULL, epoch INTEGER NOT NULL DEFAULT 0,
  body TEXT NOT NULL, dirty INTEGER NOT NULL DEFAULT 0, fts_rowid INTEGER, PRIMARY KEY(conversation_id, seq)) WITHOUT ROWID;
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(content, conversation_id UNINDEXED, seq UNINDEXED,
  tokenize='unicode61 remove_diacritics 2');
CREATE TABLE IF NOT EXISTS outbox(key TEXT PRIMARY KEY, enqueued_at INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
  next_attempt_at INTEGER NOT NULL DEFAULT 0, last_error TEXT, version INTEGER NOT NULL DEFAULT 1);
CREATE TABLE IF NOT EXISTS sync_state(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS sync_conflicts(id INTEGER PRIMARY KEY AUTOINCREMENT, conversation_id TEXT NOT NULL,
  created_at INTEGER NOT NULL, body TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS permissions(scope TEXT PRIMARY KEY, mode TEXT NOT NULL, updated_at INTEGER NOT NULL);
"#;

/// Every module that owns tables adds its `CREATE ... IF NOT EXISTS` script here.
fn schemas() -> [&'static str; 4] { [CORE_SCHEMA, crate::super_agents::SCHEMA, crate::registry::SCHEMA, crate::usage::SCHEMA] }

/// Columns added after their table shipped: `CREATE TABLE IF NOT EXISTS` never adds them to an existing file.
const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("conversations", "origin", "TEXT"), ("conversations", "task_id", "TEXT"),
    ("agents", "avatar_url", "TEXT NOT NULL DEFAULT ''"), ("agents", "tags", "TEXT NOT NULL DEFAULT '[]'"),
    ("agent_tasks", "parent_id", "TEXT"), ("agent_tasks", "source_ref", "TEXT NOT NULL DEFAULT '{}'"),
    ("agent_tasks", "review", "TEXT NOT NULL DEFAULT 'pending'"), ("agent_tasks", "revision", "INTEGER NOT NULL DEFAULT 1"),
    ("agent_tasks", "plan", "TEXT NOT NULL DEFAULT '[]'"), ("agent_tasks", "activity", "TEXT NOT NULL DEFAULT '{\"kind\":\"idle\"}'"),
    ("agent_tasks", "result", "TEXT NOT NULL DEFAULT ''"), ("agent_tasks", "reviewed_at", "INTEGER"),
    ("agent_tasks", "estimate_minutes", "INTEGER"), ("agent_tasks", "active_ms", "INTEGER NOT NULL DEFAULT 0"),
    ("agent_tasks", "active_since", "INTEGER"), ("agent_tasks", "title_state", "TEXT NOT NULL DEFAULT 'ready'"),
];

pub struct LocalDb { conn: Mutex<Connection>, pub path: PathBuf }

impl LocalDb {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
        let conn = Connection::open(path).map_err(|e| format!("aurachat.db: {e}"))?;
        conn.pragma_update(None, "journal_mode", "WAL").map_err(|e| e.to_string())?;
        conn.pragma_update(None, "synchronous", "NORMAL").map_err(|e| e.to_string())?;
        Self::init(conn, path.into())
    }

    pub fn memory() -> Result<Self, String> {
        Self::init(Connection::open_in_memory().map_err(|e| e.to_string())?, PathBuf::from(":memory:"))
    }

    fn init(conn: Connection, path: PathBuf) -> Result<Self, String> {
        conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
        conn.pragma_update(None, "foreign_keys", "ON").map_err(|e| e.to_string())?;
        for schema in schemas() { conn.execute_batch(schema).map_err(|e| format!("schema: {e}"))?; }
        for (table, column, decl) in ADDED_COLUMNS {
            let has: i64 = conn.query_row(&format!("SELECT count(*) FROM pragma_table_info('{table}') WHERE name=?1"), [column], |r| r.get(0))
                .map_err(|e| format!("schema: {e}"))?;
            if has == 0 { conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}")).map_err(|e| format!("schema: {e}"))?; }
        }
        crate::sync::rows::install(&conn).map_err(|e| format!("schema: {e}"))?;
        let db = Self { conn: Mutex::new(conn), path };
        if db.meta("rows_sync_v1")?.is_none() {
            db.write(|tx| {
                sql(crate::sync::rows::backfill(tx))?;
                sql(tx.execute("INSERT OR IGNORE INTO meta(key,value) VALUES('rows_sync_v1','1')", [])).map(|_| ())
            })?;
        }
        if db.meta("agent_chat_origins_v1")?.is_none() {
            db.write(|tx| {
                let ids = sql(tx.prepare("SELECT id FROM conversations WHERE project_id IS NOT NULL
                    AND type='chat' AND origin IS NULL AND deleted_at IS NULL")
                    .and_then(|mut s| s.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()))?;
                for id in ids { infer_legacy_chat_origin(tx, &id)?; }
                sql(tx.execute("INSERT OR IGNORE INTO meta(key,value) VALUES('agent_chat_origins_v1','1')", []))?;
                Ok(())
            })?;
        }
        Ok(db)
    }

    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        f(&self.conn.lock().unwrap()).map_err(|e| e.to_string())
    }

    /// Runs `f` in one transaction; any error rolls everything back, outbox rows included.
    pub fn write<T>(&self, f: impl FnOnce(&Transaction) -> Result<T, String>) -> Result<T, String> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let value = f(&tx)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(value)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>, String> {
        use rusqlite::OptionalExtension;
        self.read(|c| c.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).optional())
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), String> {
        self.write(|tx| tx.execute("INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key, value])
            .map(|_| ()).map_err(|e| e.to_string()))
    }
}

/// Adds or refreshes the outbox row of an entity; the sync task sends its current state, not a diff.
/// `version` grows on every change, so a push only clears the row if nothing changed meanwhile.
pub fn enqueue(tx: &Connection, key: &str) -> Result<(), String> {
    tx.execute("INSERT INTO outbox(key,enqueued_at,attempts,next_attempt_at,version) VALUES(?1,?2,0,0,1)
        ON CONFLICT(key) DO UPDATE SET enqueued_at=excluded.enqueued_at, attempts=0, next_attempt_at=0, last_error=NULL, version=version+1",
        rusqlite::params![key, crate::data::now_millis() as i64]).map(|_| ()).map_err(|e| e.to_string())?;
    NOTIFY.notify_one();
    Ok(())
}

/// Wakes the sync task as soon as something is enqueued.
pub static NOTIFY: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub fn sql<T>(result: rusqlite::Result<T>) -> Result<T, String> { result.map_err(|e| e.to_string()) }

/// Older gateways wrote no origin flag. Only the structured first-message author AND the
/// open_project_chat envelope identify a child; assignment or a mention alone is not evidence.
pub(crate) fn infer_legacy_chat_origin(tx: &Connection, id: &str) -> Result<(), String> {
    let updated = sql(tx.execute("WITH opener(agent) AS (
            SELECT json_extract(body,'$.author.agent_id') FROM messages WHERE conversation_id=?1 AND seq=0
              AND json_type(body,'$.author.agent_id')='text' AND json_extract(body,'$.author.agent_id')!=''
              AND json_extract(body,'$.role')='user'
              AND coalesce(json_extract(body,'$.author.on_behalf_of_user'),0)=0
              AND coalesce(json_array_length(body,'$.author.via'),0)=0
              AND json_extract(body,'$.content') LIKE '[Compito aperto da % dalla sua chat diretta, non scritto dall''utente]'||char(10,10)||'%')
        UPDATE conversations SET origin='agent', task_id=(
            SELECT min(t.id) FROM agent_task_events e JOIN agent_tasks t ON t.id=e.task_id
            WHERE e.kind='project' AND e.body=?1 AND e.actor=(SELECT agent FROM opener) AND t.parent_id IS NULL
            HAVING count(DISTINCT t.id)=1)
        WHERE id=?1 AND origin IS NULL AND project_id IS NOT NULL AND type='chat' AND deleted_at IS NULL
          AND EXISTS (SELECT 1 FROM opener WHERE id!=agent||'-direct')",
        [id]))?;
    if updated != 0 { enqueue(tx, &format!("conversation:{id}"))?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrading_only_marks_agent_opened_project_chats() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(&CORE_SCHEMA.replace(", origin TEXT, task_id TEXT", "")).unwrap();
        c.execute_batch("INSERT INTO projects(id,name) VALUES('p','P');
            INSERT INTO conversations(id,project_id,agent_id) VALUES('child','p','a'),('released','p',NULL),('assigned','p','a'),('forwarded','p','a'),('a-direct',NULL,'a');").unwrap();
        let content = "[Compito aperto da A dalla sua chat diretta, non scritto dall'utente]\n\nLavoro";
        for (chat, author) in [("child", serde_json::json!({"agent_id":"a"})), ("released", serde_json::json!({"agent_id":"a"})), ("assigned", serde_json::Value::Null),
            ("forwarded", serde_json::json!({"agent_id":"a","on_behalf_of_user":true})), ("a-direct", serde_json::json!({"agent_id":"a"}))] {
            c.execute("INSERT INTO messages(conversation_id,seq,body) VALUES(?1,0,?2)", rusqlite::params![chat,
                serde_json::json!({"role":"user","content":content,"author":author}).to_string()]).unwrap();
        }
        let db = LocalDb::init(c, ":memory:".into()).unwrap();
        let tree = db.read(crate::store::read_tree).unwrap();
        let child = tree.find_conversation("child").unwrap();
        assert_eq!(child.origin.as_deref(), Some("agent"));
        assert!(child.task_id.is_none(), "without an unambiguous project event, do not guess a task for deletion");
        for id in ["assigned", "forwarded", "a-direct"] { assert!(tree.find_conversation(id).unwrap().origin.is_none()); }
        assert_eq!(tree.find_conversation("released").unwrap().origin.as_deref(), Some("agent"), "changing ownership cannot change who opened a chat");
        let outbox = db.read(|c| c.prepare("SELECT key FROM outbox ORDER BY key")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()).unwrap();
        assert_eq!(outbox, ["conversation:child", "conversation:released"]);
    }

    #[test]
    fn task_review_migrates_old_tasks_and_survives_reopening() {
        let dir = std::env::temp_dir().join(crate::super_agents::new_id("aurachat-task-migration-"));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("aurachat.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch("CREATE TABLE agent_tasks(
            id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, from_agent TEXT, title TEXT NOT NULL,
            state TEXT NOT NULL DEFAULT 'queued', project_id TEXT, conversation_id TEXT, note TEXT,
            message_id TEXT, kind TEXT NOT NULL DEFAULT 'message', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
            INSERT INTO agent_tasks(id,agent_id,title,state,created_at,updated_at) VALUES('legacy','a','Consegna precedente','done',1,1);").unwrap();
        drop(old);
        let db = LocalDb::open(&path).unwrap();
        let task = db.read(|c| Ok(crate::super_agents::tasks::get(c, "legacy"))).unwrap().unwrap();
        assert_eq!(task.review, "pending", "past execution success is not human acceptance");
        assert!(task.plan.is_empty());
        db.write(|tx| crate::super_agents::tasks::complete(tx, &crate::super_agents::Actor::User, "legacy", task.revision)).unwrap();
        drop(db);
        let reopened = LocalDb::open(&path).unwrap();
        let task = reopened.read(|c| Ok(crate::super_agents::tasks::get(c, "legacy"))).unwrap().unwrap();
        assert_eq!(task.review, "accepted");
        assert!(task.reviewed_at.is_some());
        assert_eq!(task.title, "Consegna precedente");
        drop(reopened);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_database_uses_wal_and_rolls_back_failed_writes() {
        let dir = std::env::temp_dir().join(format!("aurachat-db-{}", crate::data::now_millis()));
        let db = LocalDb::open(&dir.join("aurachat.db")).unwrap();
        let mode: String = db.read(|c| c.query_row("PRAGMA journal_mode", [], |r| r.get(0))).unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        let failed: Result<(), String> = db.write(|tx| { enqueue(tx, "conversation:a")?; Err("boom".into()) });
        assert!(failed.is_err());
        let rows: i64 = db.read(|c| c.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))).unwrap();
        assert_eq!(rows, 0);
        db.set_meta("k", "v").unwrap();
        assert_eq!(db.meta("k").unwrap().as_deref(), Some("v"));
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
