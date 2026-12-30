//! Read-only registry of the external coding sessions (Codex, Claude Code, Copilot CLI) found on
//! this computer. Every row is derived from the tools' own files, which are only ever read: the
//! registry can be dropped and rebuilt at any time. Status, errors and usage limits come from plain
//! parsing of what the tools wrote; no model is involved.
pub(crate) mod sources;
pub(crate) mod util;
pub mod dossier;
#[cfg(test)]
pub(crate) mod tests;

use crate::data::Project;
use crate::localdb::{sql, LocalDb};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sources::{FileMark, Found, Track, CLAUDE, CODEX, COPILOT};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};
use util::{git_origin, home_dir, normalize_origin, normalize_path, now_ms, DAY_MS};

/// Applied at every open of `aurachat.db`. It must also run over the first draft of `ext_sessions`
/// (which had no `read_to`): `ensure` replaces that table, whose rows are all derived.
pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS ext_sessions(
  id TEXT PRIMARY KEY, source TEXT NOT NULL, native_id TEXT NOT NULL, path TEXT,
  cwd TEXT, repo_origin TEXT, project_key TEXT NOT NULL DEFAULT '', project_id TEXT,
  title TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'conclusa', last_user_text TEXT, last_error TEXT,
  locked INTEGER NOT NULL DEFAULT 0, read_to INTEGER NOT NULL DEFAULT 0, file_size INTEGER NOT NULL DEFAULT 0,
  file_mtime INTEGER NOT NULL DEFAULT 0, head TEXT NOT NULL DEFAULT '', track TEXT NOT NULL DEFAULT '{}',
  meta TEXT NOT NULL DEFAULT '{}', history TEXT, size_bytes INTEGER NOT NULL DEFAULT 0,
  scanned_at INTEGER NOT NULL DEFAULT 0, UNIQUE(source, native_id));
CREATE INDEX IF NOT EXISTS ext_sessions_project ON ext_sessions(project_id, updated_at);
CREATE VIRTUAL TABLE IF NOT EXISTS ext_sessions_fts USING fts5(text, session_id UNINDEXED,
  tokenize='unicode61 remove_diacritics 2');
CREATE TABLE IF NOT EXISTS ext_text(id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, len INTEGER NOT NULL, text TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS ext_text_session ON ext_text(session_id, id);
CREATE VIRTUAL TABLE IF NOT EXISTS ext_text_fts USING fts5(text, content='ext_text', content_rowid='id',
  tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER IF NOT EXISTS ext_text_ai AFTER INSERT ON ext_text BEGIN
  INSERT INTO ext_text_fts(rowid, text) VALUES(new.id, new.text); END;
CREATE TRIGGER IF NOT EXISTS ext_text_ad AFTER DELETE ON ext_text BEGIN
  INSERT INTO ext_text_fts(ext_text_fts, rowid, text) VALUES('delete', old.id, old.text); END;
CREATE TABLE IF NOT EXISTS ext_events(
  id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, kind TEXT NOT NULL, detail TEXT NOT NULL,
  observed_at INTEGER NOT NULL, handled_at INTEGER);
CREATE INDEX IF NOT EXISTS ext_events_session ON ext_events(session_id, observed_at);
CREATE TABLE IF NOT EXISTS ext_quotas(
  source TEXT NOT NULL, win TEXT NOT NULL, used_percent REAL, resets_at INTEGER, credits REAL, plan TEXT,
  observed_at INTEGER NOT NULL DEFAULT 0, verified INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(source, win));
"#;

pub const BLOCKED: &str = "bloccata_limite";
pub const INTERRUPTED: &str = "interrotta";
pub const RUNNING: &str = "in_corso";
pub const DONE: &str = "conclusa";
pub const SOURCES: [&str; 3] = [CODEX, CLAUDE, COPILOT];
pub const CHANGED_EVENT: &str = "ext-sessions-changed";
/// A turn without news for this long, and without a live lock, is considered interrupted.
const LIVE_MS: i64 = 10 * 60_000;
/// Blocks older than this (and with no future reset) are recorded but not announced.
const FRESH_BLOCK_MS: i64 = 7 * DAY_MS;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExtError {
    pub code: String,
    pub message: String,
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quota {
    pub source: String,
    /// `5h`, `7d`, `credits` or `unknown`.
    pub window: String,
    pub used_percent: Option<f64>,
    pub resets_at: Option<i64>,
    pub credits: Option<f64>,
    pub plan: Option<String>,
    pub observed_at: i64,
    /// The values were written by the tool itself and are still current; otherwise they are unknown.
    pub verified: bool,
}

impl Quota {
    pub fn unknown(source: &str) -> Self {
        Self { source: source.into(), window: "unknown".into(), used_percent: None, resets_at: None, credits: None, plan: None,
            observed_at: 0, verified: false }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExtSession {
    /// `codex:<thread>`, `claude:<uuid>` or `copilot:<id>`.
    pub id: String,
    pub source: String,
    pub title: String,
    /// Empty when unknown.
    pub cwd: String,
    /// Normalized git origin (`host/owner/repo`) or, without one, the normalized folder.
    pub project_key: String,
    pub project_id: Option<String>,
    pub started_at: i64,
    pub updated_at: i64,
    pub status: String,
    pub last_user_text: Option<String>,
    pub error: Option<ExtError>,
    pub size_bytes: i64,
}

/// `AURACHAT_EXT_REGISTRY=0` turns the registry off: no watcher, empty lists, no PM actions.
pub fn enabled() -> bool {
    std::env::var("AURACHAT_EXT_REGISTRY").map_or(true, |value| value.trim() != "0")
}

/// Replaces the first draft of `ext_sessions` (rows are derived, nothing is lost).
pub fn ensure(db: &LocalDb) -> Result<(), String> {
    if db.read(|c| Ok(util::columns(c, "ext_sessions")))?.contains("read_to") { return Ok(()); }
    db.write(|tx| {
        sql(tx.execute_batch("DROP TABLE IF EXISTS ext_sessions; DROP TABLE IF EXISTS ext_sessions_fts;
            DROP TABLE IF EXISTS ext_text; DROP TABLE IF EXISTS ext_text_fts;"))?;
        sql(tx.execute_batch(SCHEMA))
    })
}

/// Where each tool keeps its records.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    pub codex: Option<PathBuf>,
    pub claude: Option<PathBuf>,
    pub copilot: Option<PathBuf>,
}

impl Roots {
    pub fn detect() -> Self {
        let home = home_dir();
        let env = |key: &str| std::env::var_os(key).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
        Self {
            codex: env("CODEX_HOME").or_else(|| home.as_ref().map(|h| h.join(".codex"))),
            claude: env("CLAUDE_CONFIG_DIR").or_else(|| home.as_ref().map(|h| h.join(".claude"))),
            copilot: home.as_ref().map(|h| h.join(".copilot")),
        }
    }

    pub fn of(&self, source: &str) -> Option<&Path> {
        match source { CODEX => self.codex.as_deref(), CLAUDE => self.claude.as_deref(), COPILOT => self.copilot.as_deref(), _ => None }
    }

    /// Folders to watch, with whether to watch them recursively.
    fn watch_targets(&self) -> Vec<(PathBuf, bool)> {
        let mut targets = Vec::new();
        if let Some(root) = &self.codex {
            targets.push((root.clone(), false));
            targets.push((root.join("sessions"), true));
            targets.push((root.join("thread-writer-locks"), false));
        }
        if let Some(root) = &self.claude { targets.push((root.join("projects"), true)); }
        if let Some(root) = &self.copilot {
            targets.push((root.clone(), false));
            targets.push((root.join("session-state"), true));
        }
        targets
    }
}

/// Links sessions to AuraChat projects: same git origin first, then the deepest project folder
/// of this computer containing the session's folder.
pub struct ProjectIndex { origins: Vec<(String, String)>, folders: Vec<(String, String)> }

impl ProjectIndex {
    pub fn new(projects: &[Project]) -> Self {
        let mut origins = Vec::new();
        let mut folders = Vec::new();
        for project in projects {
            for origin in &project.repo_origins {
                let key = normalize_origin(origin);
                if !key.is_empty() { origins.push((key, project.id.clone())); }
            }
            for folder in &project.source_folders {
                let key = normalize_path(folder);
                if !key.is_empty() { folders.push((key, project.id.clone())); }
            }
        }
        Self { origins, folders }
    }

    /// `origin` is already normalized.
    pub fn find(&self, origin: Option<&str>, cwd: &str) -> Option<String> {
        if let Some(origin) = origin.filter(|o| !o.is_empty()) {
            if let Some((_, id)) = self.origins.iter().find(|(key, _)| key == origin) { return Some(id.clone()); }
        }
        if cwd.trim().is_empty() { return None; }
        let path = normalize_path(cwd);
        self.folders.iter()
            .filter(|(folder, _)| path == *folder || path.starts_with(&format!("{}/", folder.trim_end_matches('/'))))
            .max_by_key(|(folder, _)| folder.len())
            .map(|(_, id)| id.clone())
    }
}

/// Status of a session from what its tool wrote.
pub fn status_of(track: &Track, locked: bool, now: i64) -> &'static str {
    if track.limit { BLOCKED }
    else if locked || (track.open && now - track.updated_at < LIVE_MS) { RUNNING }
    else if track.aborted || track.open || track.error.is_some() { INTERRUPTED }
    else { DONE }
}

/// Everything stored for one session: the public view plus where reading stopped.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    session: ExtSession,
    native_id: String,
    path: Option<String>,
    origin: Option<String>,
    locked: bool,
    mark: FileMark,
    track: Track,
    meta: Track,
    history: Option<Track>,
}

const SESSION_COLUMNS: &str = "s.id, s.source, s.title, s.cwd, s.project_key, s.project_id, s.started_at, s.updated_at, s.status, \
    s.last_user_text, s.last_error, s.size_bytes";
const ROW_COLUMNS: &str = "s.id, s.source, s.title, s.cwd, s.project_key, s.project_id, s.started_at, s.updated_at, s.status, \
    s.last_user_text, s.last_error, s.size_bytes, s.native_id, s.path, s.repo_origin, s.locked, s.read_to, s.file_size, \
    s.file_mtime, s.head, s.track, s.meta, s.history";

fn session_of(r: &rusqlite::Row) -> rusqlite::Result<ExtSession> {
    Ok(ExtSession {
        id: r.get(0)?, source: r.get(1)?, title: r.get(2)?, cwd: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
        project_key: r.get(4)?, project_id: r.get(5)?, started_at: r.get(6)?, updated_at: r.get(7)?, status: r.get(8)?,
        last_user_text: r.get(9)?, error: r.get::<_, Option<String>>(10)?.and_then(|t| serde_json::from_str(&t).ok()),
        size_bytes: r.get(11)?,
    })
}

fn row_of(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let track = |i: usize| -> rusqlite::Result<Option<Track>> { Ok(r.get::<_, Option<String>>(i)?.and_then(|t| serde_json::from_str(&t).ok())) };
    Ok(Row {
        session: session_of(r)?, native_id: r.get(12)?, path: r.get(13)?, origin: r.get(14)?, locked: r.get::<_, i64>(15)? != 0,
        mark: FileMark { offset: r.get::<_, i64>(16)?.max(0) as u64, size: r.get::<_, i64>(17)?.max(0) as u64, mtime: r.get(18)?, head: r.get(19)? },
        track: track(20)?.unwrap_or_default(), meta: track(21)?.unwrap_or_default(), history: track(22)?,
    })
}

fn load_rows(db: &LocalDb) -> Result<HashMap<String, Row>, String> {
    db.read(|c| {
        let mut statement = c.prepare(&format!("SELECT {ROW_COLUMNS} FROM ext_sessions s"))?;
        let rows = statement.query_map([], row_of)?;
        rows.map(|row| row.map(|row| (row.session.id.clone(), row))).collect()
    })
}

fn to_json<T: Serialize>(value: &T) -> Result<String, String> { serde_json::to_string(value).map_err(|e| e.to_string()) }

fn write_row(tx: &rusqlite::Connection, row: &Row, now: i64) -> Result<(), String> {
    let s = &row.session;
    let error = s.error.as_ref().map(to_json).transpose()?;
    let history = row.history.as_ref().map(to_json).transpose()?;
    sql(tx.execute("INSERT OR REPLACE INTO ext_sessions(id, source, native_id, path, cwd, repo_origin, project_key, project_id, title,
        started_at, updated_at, status, last_user_text, last_error, locked, read_to, file_size, file_mtime, head, track, meta, history,
        size_bytes, scanned_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24)",
        params![s.id, s.source, row.native_id, row.path, (!s.cwd.is_empty()).then_some(&s.cwd), row.origin, s.project_key, s.project_id,
            s.title, s.started_at, s.updated_at, s.status, s.last_user_text, error, row.locked as i64, row.mark.offset as i64,
            row.mark.size as i64, row.mark.mtime, row.mark.head, to_json(&row.track)?, to_json(&row.meta)?, history, s.size_bytes, now]))?;
    sql(tx.execute("DELETE FROM ext_sessions_fts WHERE session_id=?1", [&s.id]))?;
    let first = row.track.first_user.as_deref().or(row.meta.first_user.as_deref()).unwrap_or("");
    let text = [s.title.as_str(), first, s.last_user_text.as_deref().unwrap_or(""), &s.cwd, &s.project_key].join("\n");
    sql(tx.execute("INSERT INTO ext_sessions_fts(text, session_id) VALUES(?1, ?2)", params![text, s.id]))?;
    if row.track.reread { sql(tx.execute("DELETE FROM ext_text WHERE session_id=?1", [&s.id]))?; }
    if !row.track.said.is_empty() {
        for piece in &row.track.said {
            sql(tx.execute("INSERT INTO ext_text(session_id, len, text) VALUES(?1, ?2, ?3)", params![s.id, piece.len() as i64, piece]))?;
        }
        // Only the newest TEXT_KEEP bytes of each conversation stay searchable.
        let mut kept = 0usize;
        let old: Vec<i64> = {
            let mut statement = sql(tx.prepare("SELECT id, len FROM ext_text WHERE session_id=?1 ORDER BY id DESC"))?;
            let rows = sql(statement.query_map([&s.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))))?;
            let rows: Vec<(i64, i64)> = sql(rows.collect())?;
            rows.into_iter().filter(|(_, len)| { kept += *len as usize; kept > sources::TEXT_KEEP }).map(|(id, _)| id).collect()
        };
        for id in old { sql(tx.execute("DELETE FROM ext_text WHERE id=?1", [id]))?; }
    }
    Ok(())
}

fn title_of(track: &Track, meta: &Track, cwd: &str, native_id: &str) -> String {
    track.title.as_ref().filter(|_| track.title_custom)
        .or(meta.title.as_ref()).or(track.title.as_ref()).cloned()
        .or_else(|| track.first_user.as_ref().or(meta.first_user.as_ref()).map(|t| util::oneline(t, 80)))
        .or_else(|| cwd.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().map(str::to_string))
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| native_id.to_string())
}

/// Folds what the listing found with what was read before, reading only the new transcript bytes.
fn derive(found: Found, previous: Option<&Row>, index: &ProjectIndex, origins: &mut HashMap<String, Option<String>>,
    quotas: &mut Vec<Quota>, now: i64) -> Row {
    let Found { id, source, native_id, transcript, meta, history: listed_history, history_checked, lock } = found;
    let path = transcript.as_ref().map(|p| p.to_string_lossy().into_owned());
    let same = previous.filter(|p| p.path.is_some() && p.path == path && p.track.indexed);
    let mut track = same.map(|p| p.track.clone()).unwrap_or_default();
    let mut mark = same.map(|p| p.mark.clone()).unwrap_or_default();
    let history = if history_checked { listed_history } else { previous.and_then(|p| p.history.clone()) };
    match &transcript {
        Some(file) => match sources::read_appended(file, same.map(|p| &p.mark), &mut track, quotas, sources::handler(source)) {
            Ok(Some(next)) => mark = next,
            Ok(None) => {}
            // Unreadable for now (being replaced, permissions): keep what was known.
            Err(_) => if let Some(previous) = previous { return previous.clone(); } else { mark = FileMark::default(); },
        },
        None => track = if history_checked { history.clone().unwrap_or_default() }
            else { previous.map(|p| p.track.clone()).or_else(|| history.clone()).unwrap_or_default() },
    }
    let cwd = track.cwd.clone().or_else(|| meta.cwd.clone()).unwrap_or_default();
    let origin = track.origin.clone().or_else(|| meta.origin.clone()).filter(|o| !o.trim().is_empty()).or_else(|| {
        if cwd.trim().is_empty() { return None; }
        origins.entry(normalize_path(&cwd)).or_insert_with(|| git_origin(Path::new(&cwd))).clone()
    });
    let origin_key = origin.as_deref().map(normalize_origin).filter(|k| !k.is_empty());
    let project_key = origin_key.clone().unwrap_or_else(|| if cwd.trim().is_empty() { String::new() } else { normalize_path(&cwd) });
    let started_at = [meta.started_at, track.started_at].into_iter().filter(|t| *t > 0).min().unwrap_or(0);
    let session = ExtSession {
        title: title_of(&track, &meta, &cwd, &native_id),
        project_id: index.find(origin_key.as_deref(), &cwd),
        started_at,
        updated_at: meta.updated_at.max(track.updated_at).max(started_at),
        status: status_of(&track, lock, now).into(),
        last_user_text: track.last_user_text.clone().or_else(|| meta.last_user_text.clone()),
        error: track.error.clone(),
        size_bytes: mark.size as i64,
        id, source: source.into(), cwd, project_key,
    };
    Row { session, native_id, path, origin, locked: lock, mark, track, meta, history }
}

#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    /// Sessions added, changed or removed (what the UI must refresh).
    pub changed: Vec<String>,
    /// Sessions that just got blocked by a usage limit (new, recent events only).
    pub blocked: Vec<ExtSession>,
    pub sessions: usize,
}

static SCANNING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Incremental scan: only bytes appended since the previous scan are read.
pub fn scan(db: &LocalDb, roots: &Roots, projects: &[Project], now: i64) -> Result<ScanReport, String> {
    run_scan(db, roots, projects, now, false)
}

/// Forgets every derived row and reads everything again (block events are kept, so a rebuild
/// never announces the same block twice).
pub fn rebuild(db: &LocalDb, roots: &Roots, projects: &[Project], now: i64) -> Result<ScanReport, String> {
    run_scan(db, roots, projects, now, true)
}

fn run_scan(db: &LocalDb, roots: &Roots, projects: &[Project], now: i64, fresh: bool) -> Result<ScanReport, String> {
    let _scanning = SCANNING.lock().unwrap_or_else(|e| e.into_inner());
    ensure(db)?;
    let mut stored = load_rows(db)?;
    let old_ids: Vec<String> = stored.keys().cloned().collect();
    if fresh { stored.clear(); }
    let index = ProjectIndex::new(projects);
    let mut origins = HashMap::new();
    let mut quotas = Vec::new();
    let mut rows = Vec::new();
    let mut listed = HashSet::new();
    let mut complete = HashSet::new();
    for source in SOURCES {
        let Some(root) = roots.of(source) else { continue };
        let needed = |id: &str, updated: i64| stored.get(id).is_none_or(|row| row.path.is_some() || row.meta.updated_at != updated);
        let listing = match source {
            CODEX => sources::list_codex(root, &needed),
            CLAUDE => sources::list_claude(root),
            _ => sources::list_copilot(root, &needed),
        };
        if listing.complete { complete.insert(source); }
        for found in listing.found {
            if !listed.insert(found.id.clone()) { continue; }
            let previous = stored.get(&found.id);
            rows.push(derive(found, previous, &index, &mut origins, &mut quotas, now));
        }
    }
    let deleted: Vec<String> = stored.values()
        .filter(|row| !listed.contains(&row.session.id) && complete.contains(row.session.source.as_str()))
        .map(|row| row.session.id.clone()).collect();
    let upserts: Vec<&Row> = rows.iter().filter(|row| stored.get(&row.session.id) != Some(*row)).collect();
    let mut changed: Vec<String> = if fresh {
        let mut all: Vec<String> = old_ids;
        all.extend(rows.iter().map(|r| r.session.id.clone()));
        all.sort();
        all.dedup();
        all
    } else {
        rows.iter().filter(|row| stored.get(&row.session.id).map(|s| &s.session) != Some(&row.session))
            .map(|row| row.session.id.clone()).chain(deleted.iter().cloned()).collect()
    };
    changed.sort();
    quotas.sort_by_key(|q| q.observed_at);
    let blocked_rows: Vec<&Row> = rows.iter().filter(|row| row.session.status == BLOCKED).collect();
    let (blocked, sessions) = db.write(|tx| {
        if fresh { sql(tx.execute_batch("DELETE FROM ext_sessions; DELETE FROM ext_sessions_fts; DELETE FROM ext_text; DELETE FROM ext_quotas;"))?; }
        for id in &deleted {
            sql(tx.execute("DELETE FROM ext_sessions WHERE id=?1", [id]))?;
            sql(tx.execute("DELETE FROM ext_sessions_fts WHERE session_id=?1", [id]))?;
            sql(tx.execute("DELETE FROM ext_text WHERE session_id=?1", [id]))?;
        }
        for row in &upserts { write_row(tx, row, now)?; }
        for q in &quotas {
            sql(tx.execute("INSERT INTO ext_quotas(source, win, used_percent, resets_at, credits, plan, observed_at, verified)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(source, win) DO UPDATE SET used_percent=excluded.used_percent,
                resets_at=excluded.resets_at, credits=excluded.credits, plan=excluded.plan, observed_at=excluded.observed_at,
                verified=excluded.verified WHERE excluded.observed_at >= ext_quotas.observed_at",
                params![q.source, q.window, q.used_percent, q.resets_at, q.credits, q.plan, q.observed_at, q.verified as i64]))?;
        }
        let mut blocked = Vec::new();
        for row in &blocked_rows {
            let at = if row.track.blocked_at > 0 { row.track.blocked_at } else { row.session.updated_at };
            let known: bool = sql(tx.query_row("SELECT EXISTS(SELECT 1 FROM ext_events WHERE session_id=?1 AND kind='blocked'
                AND json_extract(detail, '$.blocked_at')=?2)", params![row.session.id, at], |r| r.get(0)))?;
            if known { continue; }
            let detail = json!({"blocked_at": at, "error": row.session.error});
            sql(tx.execute("INSERT INTO ext_events(session_id, kind, detail, observed_at) VALUES(?1, 'blocked', ?2, ?3)",
                params![row.session.id, detail.to_string(), now]))?;
            let resets = row.session.error.as_ref().and_then(|e| e.resets_at);
            if at > now - FRESH_BLOCK_MS || resets.is_some_and(|r| r > now) { blocked.push(row.session.clone()); }
        }
        let sessions: i64 = sql(tx.query_row("SELECT count(*) FROM ext_sessions", [], |r| r.get(0)))?;
        Ok((blocked, sessions as usize))
    })?;
    Ok(ScanReport { changed, blocked, sessions })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub query: Option<String>,
    pub source: Option<String>,
    pub status: Option<String>,
    pub project_id: Option<String>,
    pub limit: Option<usize>,
}

/// Words of `text` as prefix terms that must all match; `None` when it holds no word.
pub fn fts_query(text: &str) -> Option<String> {
    let terms: Vec<String> = text.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).take(16)
        .map(|t| format!("\"{t}\"*")).collect();
    (!terms.is_empty()).then(|| terms.join(" AND "))
}

/// Sessions matching `filter`, best matches first when searching, otherwise most recent first.
pub fn list(db: &LocalDb, filter: &Filter) -> Result<Vec<ExtSession>, String> {
    ensure(db)?;
    let limit = filter.limit.unwrap_or(200).clamp(1, 1000);
    let mut values: Vec<String> = Vec::new();
    let mut text = format!("SELECT {SESSION_COLUMNS} FROM ext_sessions s");
    let search = filter.query.as_deref().and_then(fts_query);
    if let Some(query) = &search {
        values.push(query.clone());
        text.push_str(" JOIN (SELECT session_id, min(rank) AS rank FROM (
            SELECT session_id, bm25(ext_sessions_fts) AS rank FROM ext_sessions_fts WHERE ext_sessions_fts MATCH ?1
            UNION ALL SELECT t.session_id, x.rank FROM (SELECT rowid AS id, bm25(ext_text_fts) AS rank FROM ext_text_fts
                WHERE ext_text_fts MATCH ?1) x JOIN ext_text t ON t.id = x.id) GROUP BY session_id) f ON f.session_id = s.id");
    }
    let mut clauses = Vec::new();
    for (column, value) in [("s.source", &filter.source), ("s.status", &filter.status), ("s.project_id", &filter.project_id)] {
        if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            values.push(value.to_string());
            clauses.push(format!("{column} = ?{}", values.len()));
        }
    }
    if !clauses.is_empty() { text.push_str(&format!(" WHERE {}", clauses.join(" AND "))); }
    text.push_str(if search.is_some() { " ORDER BY f.rank, s.updated_at DESC" } else { " ORDER BY s.updated_at DESC" });
    text.push_str(&format!(" LIMIT {limit}"));
    db.read(|c| {
        let mut statement = c.prepare(&text)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), session_of)?;
        rows.collect()
    })
}

pub fn get(db: &LocalDb, id: &str) -> Result<Option<ExtSession>, String> {
    ensure(db)?;
    db.read(|c| c.query_row(&format!("SELECT {SESSION_COLUMNS} FROM ext_sessions s WHERE s.id=?1"), [id], session_of).optional())
}

/// The passage of session `id`'s requests and answers that best matches `query`, the match in [brackets].
pub fn passage(db: &LocalDb, id: &str, query: &str) -> Result<Option<String>, String> {
    let Some(query) = fts_query(query) else { return Ok(None) };
    db.read(|c| c.query_row("SELECT snippet(ext_text_fts, 0, '[', ']', '…', 12) FROM ext_text_fts WHERE ext_text_fts MATCH ?1
        AND rowid IN (SELECT id FROM ext_text WHERE session_id=?2) ORDER BY rank LIMIT 1", params![query, id], |r| r.get(0)).optional())
}

/// The external sessions an agent following `pm::FOLLOW` shows among its followed chats: blocked,
/// interrupted or running ones updated in the last week, most recent first.
pub(crate) fn followed(c: &rusqlite::Connection, now: i64, limit: usize) -> rusqlite::Result<Vec<serde_json::Value>> {
    if !enabled() { return Ok(vec![]); }
    let mut statement = c.prepare(&format!("SELECT {SESSION_COLUMNS} FROM ext_sessions s WHERE s.status IN (?1, ?2, ?3) AND s.updated_at >= ?4
        ORDER BY s.updated_at DESC LIMIT {limit}"))?;
    let rows = statement.query_map(params![BLOCKED, INTERRUPTED, RUNNING, now - 7 * DAY_MS], session_of)?;
    rows.map(|row| row.map(|s| {
        let state = match s.status.as_str() { BLOCKED => "blocked", INTERRUPTED => "stopped", _ => "running" };
        json!({"conversation_id": s.id, "title": s.title, "tool": dossier::tool_name(&s.source), "state": state, "external": true})
    })).collect()
}

/// A stored session with what the dossier needs to read its sources again.
pub(crate) struct Entry {
    pub session: ExtSession,
    pub native_id: String,
    pub path: Option<PathBuf>,
    pub track: Track,
}

pub(crate) fn entry(db: &LocalDb, id: &str) -> Result<Option<Entry>, String> {
    ensure(db)?;
    let row = db.read(|c| c.query_row(&format!("SELECT {ROW_COLUMNS} FROM ext_sessions s WHERE s.id=?1"), [id], row_of).optional())?;
    Ok(row.map(|row| Entry { session: row.session, native_id: row.native_id, path: row.path.map(PathBuf::from), track: row.track }))
}

/// Usage limits as last written by the tools. A window whose reset already passed, Copilot (which
/// writes none) and any tool never observed are reported as unknown, never estimated.
pub fn quotas(db: &LocalDb, now: i64) -> Result<Vec<Quota>, String> {
    ensure(db)?;
    let stored: Vec<Quota> = db.read(|c| {
        let mut statement = c.prepare("SELECT source, win, used_percent, resets_at, credits, plan, observed_at, verified FROM ext_quotas ORDER BY source, win")?;
        let rows = statement.query_map([], |r| Ok(Quota { source: r.get(0)?, window: r.get(1)?, used_percent: r.get(2)?, resets_at: r.get(3)?,
            credits: r.get(4)?, plan: r.get(5)?, observed_at: r.get(6)?, verified: r.get::<_, i64>(7)? != 0 }))?;
        rows.collect()
    })?;
    let mut out = Vec::new();
    for source in SOURCES {
        let before = out.len();
        for mut quota in stored.iter().filter(|q| q.source == source).cloned() {
            if source == COPILOT { quota.verified = false; }
            if quota.resets_at.is_some_and(|r| r <= now) {
                quota.used_percent = None;
                quota.resets_at = None;
                quota.verified = false;
            }
            out.push(quota);
        }
        if out.len() == before { out.push(Quota::unknown(source)); }
    }
    Ok(out)
}

// ---------------------------------------------------------------- app wiring

fn account(app: &tauri::AppHandle) -> Result<(String, std::sync::Arc<LocalDb>), String> {
    let state = app.state::<crate::AppState>();
    let uid = state.firestore.uid().ok_or("login_required")?;
    let db = state.store.db(&uid)?;
    Ok((uid, db))
}

/// Scans the signed-in account's registry, tells the UI what changed and the PM what got blocked.
pub fn scan_account(app: &tauri::AppHandle, uid: &str, roots: &Roots, fresh: bool) -> Result<ScanReport, String> {
    let db = app.state::<crate::AppState>().store.db(uid)?;
    let projects = db.read(crate::store::read_tree)?.projects;
    let now = now_ms();
    let report = if fresh { rebuild(&db, roots, &projects, now)? } else { scan(&db, roots, &projects, now)? };
    if !report.changed.is_empty() { let _ = app.emit(CHANGED_EVENT, json!({"ids": report.changed})); }
    for session in &report.blocked {
        let posted = crate::pm::on_blocked(app, uid, session, |agent, text, cards| crate::pm::post_direct(app, uid, agent, text, cards));
        if let Err(error) = posted { eprintln!("PM blocked notice for {}: {error}", session.id); }
    }
    let warned = crate::pm::on_quota(app, uid, |agent, text, cards| crate::pm::post_direct(app, uid, agent, text, cards));
    if let Err(error) = warned { eprintln!("PM quota notice: {error}"); }
    Ok(report)
}

async fn blocking<T: Send + 'static>(job: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(job).await.map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ext_sessions(app: tauri::AppHandle, query: Option<String>, source: Option<String>, status: Option<String>,
    project_id: Option<String>, limit: Option<usize>) -> Result<Vec<ExtSession>, String> {
    if !enabled() { return Ok(vec![]); }
    let (_, db) = account(&app)?;
    let filter = Filter { query, source, status, project_id, limit };
    blocking(move || list(&db, &filter)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ext_session_dossier(app: tauri::AppHandle, id: String) -> Result<serde_json::Value, String> {
    if !enabled() { return Err("registry_disabled".into()); }
    let (_, db) = account(&app)?;
    let dossier = blocking(move || dossier::build(&db, &Roots::detect(), &id, now_ms())).await?;
    Ok(json!({"markdown": dossier.markdown, "attachments": dossier.attachments, "sources": dossier.sources}))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ext_quotas(app: tauri::AppHandle) -> Result<Vec<Quota>, String> {
    if !enabled() { return Ok(vec![]); }
    let (_, db) = account(&app)?;
    blocking(move || quotas(&db, now_ms())).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn ext_registry_rebuild(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    if !enabled() { return Err("registry_disabled".into()); }
    let (uid, _) = account(&app)?;
    let handle = app.clone();
    let report = blocking(move || scan_account(&handle, &uid, &Roots::detect(), true)).await?;
    Ok(json!({"sessions": report.sessions}))
}

/// Watches the tools' folders (ReadDirectoryChangesW on Windows: nothing is locked or written) and
/// scans at most every 5 s after a change, plus once a minute for locks and clock-based states.
pub fn start_watcher(app: &tauri::AppHandle) {
    if !enabled() { return; }
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("ext-registry".into()).spawn(move || watch(app));
    if let Err(error) = spawned { eprintln!("External session watcher: {error}"); }
}

fn watch(app: tauri::AppHandle) {
    use notify::{RecursiveMode, Watcher};
    use std::time::{Duration, Instant};
    let roots = Roots::detect();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !matches!(e.kind, notify::EventKind::Access(_))) { let _ = tx.send(()); }
    }).map_err(|e| eprintln!("External session watcher: {e}")).ok();
    let targets = roots.watch_targets();
    let mut watched = HashSet::new();
    let mut last_scan: Option<Instant> = None;
    let mut last_uid: Option<String> = None;
    let mut dirty = true;
    loop {
        let state = app.state::<crate::AppState>();
        if state.quitting.load(std::sync::atomic::Ordering::SeqCst) { return; }
        if let Some(watcher) = watcher.as_mut() {
            for (path, recursive) in &targets {
                if watched.contains(path) || !path.is_dir() { continue; }
                let mode = if *recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
                if watcher.watch(path, mode).is_ok() { watched.insert(path.clone()); }
            }
        }
        let uid = state.firestore.uid();
        if uid != last_uid { dirty = true; }
        let since = last_scan.map(|t| t.elapsed());
        let due = !crate::tray_mode::active() && since.is_none_or(|s| s >= Duration::from_secs(60) || (dirty && s >= Duration::from_secs(5)));
        if due {
            if let Some(uid) = &uid {
                last_scan = Some(Instant::now());
                dirty = false;
                if let Err(error) = scan_account(&app, uid, &roots, false) { eprintln!("External session scan: {error}"); }
            }
            last_uid = uid;
        }
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(()) => { dirty = true; while rx.try_recv().is_ok() {} }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_secs(5)),
        }
    }
}
