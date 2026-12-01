//! Read-only registry of the external coding sessions (Codex, Claude Code, Copilot CLI) found on
//! this computer. Every row is derived from the providers' own files and can be rebuilt at any time.

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS ext_sessions(
  id TEXT PRIMARY KEY, provider TEXT NOT NULL, native_id TEXT NOT NULL, path TEXT NOT NULL,
  cwd TEXT, repo_origin TEXT, project_id TEXT, title TEXT, model TEXT,
  started_at INTEGER, updated_at INTEGER, status TEXT NOT NULL DEFAULT 'unknown',
  last_error TEXT, quota TEXT, offset INTEGER NOT NULL DEFAULT 0, file_size INTEGER NOT NULL DEFAULT 0,
  file_mtime INTEGER NOT NULL DEFAULT 0, scanned_at INTEGER NOT NULL DEFAULT 0, UNIQUE(provider, native_id));
CREATE INDEX IF NOT EXISTS ext_sessions_project ON ext_sessions(project_id, updated_at);
CREATE VIRTUAL TABLE IF NOT EXISTS ext_sessions_fts USING fts5(text, session_id UNINDEXED,
  tokenize='unicode61 remove_diacritics 2');
CREATE TABLE IF NOT EXISTS ext_events(
  id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, kind TEXT NOT NULL, detail TEXT NOT NULL,
  observed_at INTEGER NOT NULL, handled_at INTEGER);
CREATE INDEX IF NOT EXISTS ext_events_session ON ext_events(session_id, observed_at);
"#;
