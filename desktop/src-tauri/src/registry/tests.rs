//! Registry tests over fixture copies of the tools' formats in temporary folders: the real
//! `~/.codex`, `~/.claude` and `~/.copilot` are never read.
use super::sources::*;
use super::util::*;
use super::*;
use crate::data::{ChatData, Project};
use crate::localdb::LocalDb;
use crate::store::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Held by every test that reads or changes `AURACHAT_EXT_REGISTRY`.
pub(crate) static ENV_LOCK: Mutex<()> = Mutex::new(());

/// The kill-switch under `ENV_LOCK`, restored on drop.
pub(crate) struct Switch { _lock: MutexGuard<'static, ()>, old: Option<OsString> }

impl Switch {
    /// Takes the lock with the registry on.
    pub fn on() -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let switch = Self { _lock: lock, old: std::env::var_os("AURACHAT_EXT_REGISTRY") };
        switch.set(None);
        switch
    }

    pub fn set(&self, value: Option<&str>) {
        match value { Some(value) => std::env::set_var("AURACHAT_EXT_REGISTRY", value), None => std::env::remove_var("AURACHAT_EXT_REGISTRY") }
    }
}

impl Drop for Switch {
    fn drop(&mut self) {
        match &self.old { Some(value) => std::env::set_var("AURACHAT_EXT_REGISTRY", value), None => std::env::remove_var("AURACHAT_EXT_REGISTRY") }
    }
}

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("aurachat-reg-{tag}-{}-{}", std::process::id(), SEQUENCE.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path { &self.0 }
}

impl Drop for TempDir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

pub(crate) fn ms(text: &str) -> i64 { parse_iso_ms(text).unwrap() }

/// The fixed "now" of every fixture: 2 December 2026, 12:00 UTC.
pub(crate) fn now() -> i64 { ms("2026-12-02T12:00:00Z") }

fn secs(text: &str) -> i64 { ms(text) / 1000 }

pub(crate) fn write_lines(path: &Path, lines: &[Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(path, text).unwrap();
}

pub(crate) fn append_raw(path: &Path, text: &str) {
    std::fs::OpenOptions::new().append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

pub(crate) fn append_lines(path: &Path, lines: &[Value]) {
    append_raw(path, &lines.iter().map(|line| format!("{line}\n")).collect::<String>());
}

/// Every file under `dir` with its bytes and modification time.
pub(crate) fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, i64)> {
    fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, (Vec<u8>, i64)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() { walk(&path, out); continue; }
            let meta = std::fs::metadata(&path).unwrap();
            out.insert(path.clone(), (std::fs::read(&path).unwrap(), mtime_ms(&meta)));
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, &mut out);
    out
}

fn project(id: &str, name: &str, folders: &[&str], origins: &[&str]) -> Project {
    Project { id: id.into(), name: name.into(), source_folders: folders.iter().map(|f| f.to_string()).collect(), folders_by_device: BTreeMap::new(),
        repo_origins: origins.iter().map(|o| o.to_string()).collect(), conversations: vec![] }
}

pub(crate) fn projects() -> Vec<Project> {
    vec![
        project("p-widget", "Widget", &[], &["https://github.com/acme/widget.git"]),
        project("p-gadget", "Gadget", &[], &["git@github.com:acme/gadget.git"]),
        project("p-work", "Lavoro", &[r"C:\fixture-aurachat\work"], &[]),
        project("p-shop", "Negozio", &[r"\\?\C:\Fixture-Aurachat\Work\Shop\"], &[]),
    ]
}

pub(crate) fn store_with_projects(uid: &str) -> Store {
    let store = Store::memory(uid);
    let mut tree = ChatData { projects: projects(), conversations: vec![] };
    tree.bind_device_folders();
    store.save_tree(uid, &tree).unwrap();
    store
}

pub(crate) const CODEX_UUID: &str = "0199aaaa-bbbb-4ccc-8ddd-eeeeffff0001";
pub(crate) const CODEX_ID: &str = "codex:0199aaaa-bbbb-4ccc-8ddd-eeeeffff0001";
pub(crate) const CLAUDE_UUID: &str = "6f1c2d3e-4a5b-4c6d-8e9f-0a1b2c3d4e5f";
pub(crate) const CLAUDE_ID: &str = "claude:6f1c2d3e-4a5b-4c6d-8e9f-0a1b2c3d4e5f";
pub(crate) const SESS_A: &str = "copilot:sess-a";
pub(crate) const SESS_B: &str = "copilot:sess-b";
pub(crate) const SESS_C: &str = "copilot:sess-c";
pub(crate) const SESS_D: &str = "copilot:sess-d";
pub(crate) const USAGE_LIMIT: &str = "You've hit your usage limit. Upgrade to Pro or try again later.";

pub(crate) fn codex_user(text: &str, at: &str) -> Vec<Value> {
    vec![
        json!({"timestamp": at, "type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]}}),
        json!({"timestamp": at, "type": "event_msg", "payload": {"type": "user_message", "message": text, "images": []}}),
    ]
}

pub(crate) fn codex_event(at: &str, payload: Value) -> Value { json!({"timestamp": at, "type": "event_msg", "payload": payload}) }

/// A Codex rollout: a finished first turn, then a second one stopped by the usage limit.
fn codex_lines() -> Vec<Value> {
    let mut lines = vec![
        json!({"timestamp": "2026-12-02T10:00:00.000Z", "type": "session_meta", "payload": {"id": CODEX_UUID, "timestamp": "2026-12-02T10:00:00.000Z",
            "cwd": r"C:\fixture-aurachat\widget", "originator": "codex_cli_rs", "cli_version": "0.63.0",
            "git": {"commit_hash": "abc123", "branch": "main", "repository_url": "https://github.com/acme/widget.git"}}}),
        json!({"timestamp": "2026-12-02T10:00:01.000Z", "type": "response_item", "payload": {"type": "message", "role": "user",
            "content": [{"type": "input_text", "text": "<environment_context>\n  <cwd>C:\\fixture-aurachat\\widget</cwd>\n</environment_context>"}]}}),
    ];
    lines.extend(codex_user("Implementa il parser JSON", "2026-12-02T10:00:05.000Z"));
    lines.push(codex_event("2026-12-02T10:01:00.000Z", json!({"type": "agent_message", "message": "Ho deciso di usare serde_json per il parser."})));
    lines.push(json!({"timestamp": "2026-12-02T10:01:00.000Z", "type": "response_item", "payload": {"type": "message", "role": "assistant",
        "content": [{"type": "output_text", "text": "Ho deciso di usare serde_json per il parser."}]}}));
    lines.push(json!({"timestamp": "2026-12-02T10:02:00.000Z", "type": "response_item", "payload": {"type": "custom_tool_call", "status": "completed",
        "call_id": "call_1", "name": "apply_patch", "input": "*** Begin Patch\n*** Add File: src/parser.rs\n+pub fn parse() {}\n*** End Patch\n"}}));
    lines.push(codex_event("2026-12-02T10:03:00.000Z", json!({"type": "exec_command_end", "call_id": "call_2", "command": ["cargo", "test"],
        "exit_code": 1, "stdout": "", "stderr": "error[E0425]"})));
    lines.push(codex_event("2026-12-02T10:04:00.000Z", json!({"type": "task_complete", "last_agent_message": "Ho deciso di usare serde_json per il parser."})));
    lines.extend(codex_user("Aggiungi i test del parser", "2026-12-02T11:29:00.000Z"));
    lines.push(codex_event("2026-12-02T11:29:30.000Z", json!({"type": "token_count", "info": null, "rate_limits": {
        "primary": {"used_percent": 100.0, "window_minutes": 300, "resets_at": secs("2026-12-02T15:00:00Z")},
        "secondary": {"used_percent": 40.0, "window_minutes": 10080, "resets_at": secs("2026-12-08T09:00:00Z")},
        "credits": {"has_credits": false, "unlimited": false, "balance": "0"}, "plan_type": "plus"}})));
    lines.push(codex_event("2026-12-02T11:30:00.000Z", json!({"type": "error", "message": USAGE_LIMIT, "codex_error_info": "usage_limit_exceeded"})));
    lines
}

/// A Claude Code transcript blocked by the session limit, with a side chain and a custom title.
fn claude_lines() -> Vec<Value> {
    let cwd = r"C:\fixture-aurachat\work\shop\api";
    let line = |kind: &str, at: &str, message: Value| json!({"type": kind, "timestamp": at, "cwd": cwd, "sessionId": CLAUDE_UUID,
        "isSidechain": false, "userType": "external", "version": "2.0.50", "gitBranch": "main", "message": message});
    let mut sidechain = line("user", "2026-12-02T10:33:00.000Z", json!({"role": "user", "content": "Sidechain segreto"}));
    sidechain["isSidechain"] = json!(true);
    let mut error = line("assistant", "2026-12-02T11:00:00.000Z", json!({"role": "assistant", "model": "<synthetic>",
        "content": [{"type": "text", "text": "You've hit your session limit · resets 9pm (Europe/Rome)"}]}));
    error["isApiErrorMessage"] = json!(true);
    error["error"] = json!("rate_limit");
    vec![
        line("user", "2026-12-02T10:30:00.000Z", json!({"role": "user", "content": "Correggi il bug del carrello"})),
        line("assistant", "2026-12-02T10:31:00.000Z", json!({"role": "assistant", "content": [
            {"type": "text", "text": "Abbiamo optato per un controllo lato server."},
            {"type": "tool_use", "id": "toolu_1", "name": "Edit", "input": {"file_path": "src/cart.ts", "old_string": "a", "new_string": "b"}}]})),
        line("user", "2026-12-02T10:32:00.000Z", json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}]})),
        sidechain,
        json!({"type": "custom-title", "customTitle": "Bug carrello", "sessionId": CLAUDE_UUID}),
        line("user", "2026-12-02T10:59:00.000Z", json!({"role": "user", "content": "Aggiungi un test per il carrello"})),
        error,
    ]
}

fn copilot_line(kind: &str, at: &str, data: Value) -> Value {
    json!({"type": kind, "data": data, "id": format!("{kind}-{at}"), "timestamp": at, "parentId": null})
}

/// Copilot's `session-store.db`: sess-a (with a folder too) and sess-d, known only here.
fn copilot_store(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(r#"
        CREATE TABLE sessions(id TEXT PRIMARY KEY, cwd TEXT, repository TEXT, branch TEXT, summary TEXT, created_at TEXT, updated_at TEXT);
        CREATE TABLE turns(id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL, turn_index INTEGER NOT NULL, user_message TEXT,
            assistant_response TEXT, timestamp TEXT);
        INSERT INTO sessions VALUES('sess-a', 'C:\fixture-aurachat\work\db', NULL, 'main', 'Schema database', '2026-12-02T09:00:00.000Z', '2026-12-02T09:30:00.000Z');
        INSERT INTO sessions VALUES('sess-d', 'C:\fixture-aurachat\work\docs', NULL, NULL, 'Documentazione', '2026-12-01T07:55:00.000Z', '2026-12-01T08:31:00.000Z');
        INSERT INTO turns(session_id, turn_index, user_message, assistant_response, timestamp) VALUES('sess-d', 0, 'Scrivi il README', 'Fatto.', '2026-12-01T08:00:00.000Z');
        INSERT INTO turns(session_id, turn_index, user_message, assistant_response, timestamp) VALUES('sess-d', 1, 'Aggiungi la sezione sulle novità', 'Aggiunta.', '2026-12-01T08:30:00.000Z');
    "#).unwrap();
}

/// Fixture homes of the three tools in one temporary folder, plus a git repository.
pub(crate) struct Fixtures {
    pub dir: TempDir,
    pub roots: Roots,
    pub codex_file: PathBuf,
    pub claude_file: PathBuf,
    pub copilot_lock: PathBuf,
    pub spec: PathBuf,
}

impl Fixtures {
    pub fn new() -> Self {
        let dir = TempDir::new("fx");
        let root = dir.path().to_path_buf();
        let (codex, claude, copilot) = (root.join("codex"), root.join("claude"), root.join("copilot"));

        let codex_file = codex.join("sessions").join("2026").join("12").join("02").join(format!("rollout-2026-12-02T10-00-00-{CODEX_UUID}.jsonl"));
        write_lines(&codex_file, &codex_lines());
        let attachments = codex.join("codex-remote-attachments").join(CODEX_UUID);
        std::fs::create_dir_all(&attachments).unwrap();
        let spec = attachments.join("spec.pdf");
        std::fs::write(&spec, "%PDF-1.4 fixture").unwrap();

        let claude_file = claude.join("projects").join("C--fixture-aurachat-work-shop-api").join(format!("{CLAUDE_UUID}.jsonl"));
        write_lines(&claude_file, &claude_lines());
        write_lines(&claude_file.with_file_name("agent-1234abcd.jsonl"),
            &[json!({"type": "user", "timestamp": "2026-12-02T10:40:00.000Z", "isSidechain": true, "message": {"role": "user", "content": "Sottoagente"}})]);

        let gadget = root.join("gadget");
        std::fs::create_dir_all(gadget.join(".git")).unwrap();
        std::fs::write(gadget.join(".git").join("config"),
            "[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = git@github.com:acme/gadget.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n").unwrap();

        std::fs::create_dir_all(&copilot).unwrap();
        copilot_store(&copilot.join("session-store.db"));
        let state = copilot.join("session-state");
        let a = state.join("sess-a");
        write_lines(&a.join("events.jsonl"), &[
            copilot_line("session.start", "2026-12-02T09:00:00.000Z", json!({"sessionId": "sess-a", "startTime": "2026-12-02T09:00:00.000Z",
                "context": {"cwd": r"C:\fixture-aurachat\work\db"}})),
            copilot_line("user.message", "2026-12-02T09:01:00.000Z", json!({"content": "Crea lo schema del database"})),
            copilot_line("assistant.turn_start", "2026-12-02T09:01:30.000Z", json!({"turnId": "0"})),
            copilot_line("assistant.message", "2026-12-02T09:02:00.000Z", json!({"content": "",
                "toolRequests": [{"toolCallId": "t1", "name": "edit", "arguments": {"path": "schema.sql"}}]})),
            copilot_line("abort", "2026-12-02T09:03:00.000Z", json!({"reason": "user initiated"})),
        ]);
        std::fs::write(a.join("plan.md"), "# Piano\n- schema\n").unwrap();
        std::fs::create_dir_all(a.join("files")).unwrap();
        std::fs::write(a.join("files").join("notes.txt"), "note").unwrap();

        let b = state.join("sess-b");
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("workspace.yaml"), "id: sess-b\ncwd: C:\\fixture-aurachat\\other\\api\nsummary: Refactoring API\nsummary_count: 0\n").unwrap();
        write_lines(&b.join("events.jsonl"), &[
            copilot_line("user.message", "2026-12-02T11:40:00.000Z", json!({"content": "Rifattorizza l'API dei pagamenti"})),
            copilot_line("assistant.turn_start", "2026-12-02T11:40:01.000Z", json!({"turnId": "0"})),
            copilot_line("model.model_call_failure", "2026-12-02T11:41:00.000Z",
                json!({"modelCall": {"status": 429, "errorMessage": "Rate limit exceeded. Please retry later."}})),
        ]);

        let c = state.join("sess-c");
        write_lines(&c.join("events.jsonl"), &[
            copilot_line("session.start", "2026-12-02T11:00:00.000Z", json!({"sessionId": "sess-c", "context": {"cwd": gadget.to_string_lossy()}})),
            copilot_line("user.message", "2026-12-02T11:00:00.000Z", json!({"content": "Aggiungi il logging"})),
            copilot_line("assistant.turn_start", "2026-12-02T11:00:05.000Z", json!({"turnId": "0"})),
        ]);
        let copilot_lock = c.join(format!("inuse.{}.lock", std::process::id()));
        std::fs::write(&copilot_lock, "").unwrap();

        Self { roots: Roots { codex: Some(codex), claude: Some(claude), copilot: Some(copilot) }, dir, codex_file, claude_file, copilot_lock, spec }
    }
}

/// Fixtures scanned once into the account `u`, whose tree holds `projects()`.
pub(crate) struct Scanned { pub fx: Fixtures, pub store: Store, pub db: Arc<LocalDb> }

pub(crate) fn scanned() -> Scanned {
    let fx = Fixtures::new();
    let store = store_with_projects("u");
    let db = store.db("u").unwrap();
    scan(&db, &fx.roots, &projects(), now()).unwrap();
    Scanned { fx, store, db }
}

fn ids(sessions: &[ExtSession]) -> Vec<&str> { sessions.iter().map(|s| s.id.as_str()).collect() }

fn blocked_events(db: &LocalDb) -> Vec<(String, i64)> {
    db.read(|c| {
        let mut statement = c.prepare("SELECT session_id, json_extract(detail, '$.blocked_at') FROM ext_events WHERE kind='blocked' ORDER BY id")?;
        let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }).unwrap()
}

/// Wall-clock time of `at` in this computer's zone, as ms since local midnight.
fn local_clock(at: i64) -> i64 { (at + local_offset_ms(at)).rem_euclid(DAY_MS) }

#[test]
fn scan_reads_the_three_tools_incrementally_and_read_only() {
    let fx = Fixtures::new();
    let db = LocalDb::memory().unwrap();
    let before = snapshot(fx.dir.path());
    let report = scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(snapshot(fx.dir.path()), before, "the tools' files must stay untouched");
    let copilot = fx.roots.copilot.as_ref().unwrap();
    for leftover in ["session-store.db-wal", "session-store.db-shm", "session-store.db-journal"] { assert!(!copilot.join(leftover).exists()); }

    assert_eq!(report.sessions, 6);
    assert_eq!(report.changed, [CLAUDE_ID, CODEX_ID, SESS_A, SESS_B, SESS_C, SESS_D]);
    let mut blocked = ids(&report.blocked);
    blocked.sort();
    assert_eq!(blocked, [CLAUDE_ID, CODEX_ID, SESS_B]);

    let codex_size = std::fs::metadata(&fx.codex_file).unwrap().len();
    assert_eq!(get(&db, CODEX_ID).unwrap().unwrap(), ExtSession {
        id: CODEX_ID.into(), source: CODEX.into(), title: "Implementa il parser JSON".into(), cwd: r"C:\fixture-aurachat\widget".into(),
        project_key: "github.com/acme/widget".into(), project_id: Some("p-widget".into()), started_at: ms("2026-12-02T10:00:00Z"),
        updated_at: ms("2026-12-02T11:30:00Z"), status: BLOCKED.into(), last_user_text: Some("Aggiungi i test del parser".into()),
        error: Some(ExtError { code: "usage_limit_exceeded".into(), message: USAGE_LIMIT.into(), resets_at: Some(ms("2026-12-02T15:00:00Z")) }),
        size_bytes: codex_size as i64,
    });
    let rows = load_rows(&db).unwrap();
    let codex = &rows[CODEX_ID];
    assert_eq!((codex.mark.offset, codex.mark.size), (codex_size, codex_size));
    assert_eq!(codex.track.blocked_at, ms("2026-12-02T11:29:00Z"));
    assert_eq!(codex.path.as_deref(), fx.codex_file.to_str());

    let claude = get(&db, CLAUDE_ID).unwrap().unwrap();
    assert_eq!((claude.title.as_str(), claude.status.as_str()), ("Bug carrello", BLOCKED));
    assert_eq!((claude.project_key.as_str(), claude.project_id.as_deref()), ("c:/fixture-aurachat/work/shop/api", Some("p-shop")));
    assert_eq!((claude.started_at, claude.updated_at), (ms("2026-12-02T10:30:00Z"), ms("2026-12-02T11:00:00Z")));
    assert_eq!(claude.last_user_text.as_deref(), Some("Aggiungi un test per il carrello"));
    let error = claude.error.unwrap();
    assert_eq!(error.code, "rate_limit");
    let reset = error.resets_at.expect("9pm is a known reset");
    assert!(reset > ms("2026-12-02T11:00:00Z") && reset <= ms("2026-12-02T11:00:00Z") + DAY_MS);
    assert_eq!(local_clock(reset), 21 * 3_600_000);
    assert_eq!(rows[CLAUDE_ID].track.blocked_at, ms("2026-12-02T10:59:00Z"));

    let a = get(&db, SESS_A).unwrap().unwrap();
    assert_eq!((a.title.as_str(), a.status.as_str(), a.project_id.as_deref()), ("Schema database", INTERRUPTED, Some("p-work")));
    assert_eq!((a.started_at, a.updated_at), (ms("2026-12-02T09:00:00Z"), ms("2026-12-02T09:30:00Z")));
    assert_eq!((a.last_user_text.as_deref(), a.error.as_ref()), (Some("Crea lo schema del database"), None));

    let b = get(&db, SESS_B).unwrap().unwrap();
    assert_eq!((b.title.as_str(), b.status.as_str(), b.project_id.as_deref()), ("Refactoring API", BLOCKED, None));
    assert_eq!(b.project_key, "c:/fixture-aurachat/other/api");
    assert_eq!(b.error, Some(ExtError { code: "429".into(), message: "Rate limit exceeded. Please retry later.".into(), resets_at: None }));
    assert_eq!(rows[SESS_B].track.blocked_at, ms("2026-12-02T11:40:01Z"));

    let c = get(&db, SESS_C).unwrap().unwrap();
    assert_eq!((c.title.as_str(), c.status.as_str()), ("Aggiungi il logging", RUNNING));
    assert_eq!((c.project_key.as_str(), c.project_id.as_deref()), ("github.com/acme/gadget", Some("p-gadget")));

    let d = get(&db, SESS_D).unwrap().unwrap();
    assert_eq!((d.title.as_str(), d.status.as_str(), d.project_id.as_deref()), ("Documentazione", DONE, Some("p-work")));
    assert_eq!((d.started_at, d.updated_at, d.size_bytes), (ms("2026-12-01T07:55:00Z"), ms("2026-12-01T08:31:00Z"), 0));
    assert_eq!(d.last_user_text.as_deref(), Some("Aggiungi la sezione sulle novità"));

    let quotas = quotas(&db, now()).unwrap();
    let shape: Vec<(&str, &str, bool)> = quotas.iter().map(|q| (q.source.as_str(), q.window.as_str(), q.verified)).collect();
    assert_eq!(shape, [(CODEX, "5h", true), (CODEX, "7d", true), (CODEX, "credits", true), (CLAUDE, "5h", true), (COPILOT, "unknown", false)]);
    assert_eq!((quotas[0].used_percent, quotas[0].resets_at, quotas[0].plan.as_deref()), (Some(100.0), Some(ms("2026-12-02T15:00:00Z")), Some("plus")));
    assert_eq!((quotas[1].used_percent, quotas[1].resets_at), (Some(40.0), Some(ms("2026-12-08T09:00:00Z"))));
    assert_eq!((quotas[2].credits, quotas[2].used_percent), (Some(0.0), None));
    assert_eq!((quotas[3].used_percent, quotas[3].resets_at), (None, Some(reset)), "Claude never says how much was used");
    assert_eq!(quotas[4], Quota::unknown(COPILOT));
    assert_eq!(blocked_events(&db).len(), 3);

    // Nothing new: nothing changes and no block is announced twice.
    let again = scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert!(again.changed.is_empty() && again.blocked.is_empty(), "{:?}", again.changed);
    assert_eq!(load_rows(&db).unwrap(), rows);
    assert_eq!(blocked_events(&db).len(), 3);

    // The Copilot process went away: the open turn is now interrupted.
    std::fs::remove_file(&fx.copilot_lock).unwrap();
    let unlocked = scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(unlocked.changed, [SESS_C]);
    assert_eq!(get(&db, SESS_C).unwrap().unwrap().status, INTERRUPTED);

    // Codex resumes: only the appended bytes are read and the block is over.
    let mut resumed = codex_user("Riprendi da dove eri rimasto", "2026-12-02T11:58:00.000Z");
    resumed.push(codex_event("2026-12-02T11:58:30.000Z", json!({"type": "agent_message", "message": "Riprendo dai test."})));
    append_lines(&fx.codex_file, &resumed);
    let report = scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(report.changed, [CODEX_ID]);
    let rows = load_rows(&db).unwrap();
    let codex = &rows[CODEX_ID];
    let grown = std::fs::metadata(&fx.codex_file).unwrap().len();
    assert_eq!((codex.mark.offset, codex.mark.size), (grown, grown));
    assert_eq!(codex.track.first_user.as_deref(), Some("Implementa il parser JSON"));
    assert_eq!((codex.session.status.as_str(), codex.session.error.as_ref()), (RUNNING, None));
    assert_eq!(codex.session.last_user_text.as_deref(), Some("Riprendi da dove eri rimasto"));

    // Blocked again: the reset comes from the rate-limit window read before.
    append_lines(&fx.codex_file, &[codex_event("2026-12-02T11:59:00.000Z", json!({"type": "error", "message": USAGE_LIMIT, "codex_error_info": "usage_limit_exceeded"}))]);
    let report = scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!((report.changed.as_slice(), ids(&report.blocked)), (&[CODEX_ID.to_string()][..], vec![CODEX_ID]));
    let codex = get(&db, CODEX_ID).unwrap().unwrap();
    assert_eq!((codex.status.as_str(), codex.error.unwrap().resets_at), (BLOCKED, Some(ms("2026-12-02T15:00:00Z"))));
    assert_eq!(blocked_events(&db).last().unwrap(), &(CODEX_ID.to_string(), ms("2026-12-02T11:58:30Z")));
    assert_eq!(blocked_events(&db).len(), 4);

    // A rebuild from scratch reaches the same state, announcing nothing again.
    let (rows, list_before, quotas_before) = (load_rows(&db).unwrap(), list(&db, &Filter::default()).unwrap(), super::quotas(&db, now()).unwrap());
    let before = snapshot(fx.dir.path());
    let rebuilt = rebuild(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(snapshot(fx.dir.path()), before);
    assert_eq!(rebuilt.changed, [CLAUDE_ID, CODEX_ID, SESS_A, SESS_B, SESS_C, SESS_D]);
    assert!(rebuilt.blocked.is_empty());
    assert_eq!(load_rows(&db).unwrap(), rows);
    assert_eq!(list(&db, &Filter::default()).unwrap(), list_before);
    assert_eq!(super::quotas(&db, now()).unwrap(), quotas_before);
    assert_eq!(blocked_events(&db).len(), 4);
    let fresh = LocalDb::memory().unwrap();
    scan(&fresh, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(load_rows(&fresh).unwrap(), rows, "one full read equals the incremental reads");

    // A deleted transcript removes its session.
    std::fs::remove_file(&fx.claude_file).unwrap();
    let report = scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!((report.changed.as_slice(), report.sessions), (&[CLAUDE_ID.to_string()][..], 5));
    assert_eq!(get(&db, CLAUDE_ID).unwrap(), None);
}

#[test]
fn search_and_filters() {
    let Scanned { db, .. } = scanned();
    let query = |text: &str| list(&db, &Filter { query: Some(text.into()), ..Default::default() }).unwrap();
    assert_eq!(ids(&query("novita")), [SESS_D]);
    assert_eq!(ids(&query("novità")), [SESS_D]);
    assert_eq!(ids(&query("carrello")), [CLAUDE_ID]);
    assert_eq!(ids(&query("parser")), [CODEX_ID]);
    assert_eq!(ids(&query("acme gadget")), [SESS_C]);
    assert!(query("segreto").is_empty(), "side chains are not indexed");
    assert!(query("\"carr OR (").is_empty());
    assert_eq!(query("  ").len(), 6);
    let all = list(&db, &Filter::default()).unwrap();
    assert_eq!(ids(&all), [SESS_B, CODEX_ID, SESS_C, CLAUDE_ID, SESS_A, SESS_D]);
    let filter = |source: Option<&str>, status: Option<&str>, project: Option<&str>, limit: Option<usize>| {
        let filter = Filter { source: source.map(Into::into), status: status.map(Into::into), project_id: project.map(Into::into), limit, query: None };
        ids(&list(&db, &filter).unwrap()).into_iter().map(str::to_string).collect::<Vec<_>>()
    };
    assert_eq!(filter(Some(COPILOT), None, None, None), [SESS_B, SESS_C, SESS_A, SESS_D]);
    assert_eq!(filter(None, Some(BLOCKED), None, None), [SESS_B, CODEX_ID, CLAUDE_ID]);
    assert_eq!(filter(None, None, Some("p-work"), None), [SESS_A, SESS_D]);
    assert_eq!(filter(Some(COPILOT), Some(BLOCKED), None, None), [SESS_B]);
    assert_eq!(filter(None, None, None, Some(2)), [SESS_B, CODEX_ID]);
    let blocked_cart = Filter { query: Some("carrello".into()), status: Some(DONE.into()), ..Default::default() };
    assert!(list(&db, &blocked_cart).unwrap().is_empty());
}

fn texts(db: &LocalDb, id: &str) -> Vec<String> {
    db.read(|c| {
        let mut statement = c.prepare("SELECT text FROM ext_text WHERE session_id=?1 ORDER BY id")?;
        let rows = statement.query_map([id], |r| r.get(0))?;
        rows.collect()
    }).unwrap()
}

fn searched(db: &LocalDb, text: &str) -> Vec<String> {
    list(db, &Filter { query: Some(text.into()), ..Default::default() }).unwrap().into_iter().map(|s| s.id).collect()
}

#[test]
fn conversation_text_is_searched() {
    let Scanned { fx, db, .. } = scanned();
    assert_eq!(searched(&db, "deciso serde"), [CODEX_ID], "an answer of the assistant");
    assert_eq!(searched(&db, "optato server"), [CLAUDE_ID]);
    assert!(searched(&db, "segreto").is_empty(), "side chains stay out of the text too");
    assert!(searched(&db, "deciso optato").is_empty(), "every word in one passage");
    assert_eq!(texts(&db, CODEX_ID), ["Implementa il parser JSON", "Ho deciso di usare serde_json per il parser.", "Aggiungi i test del parser"],
        "messages written twice in a row and the injected context are indexed once");
    assert_eq!(texts(&db, CLAUDE_ID), ["Correggi il bug del carrello", "Abbiamo optato per un controllo lato server.", "Aggiungi un test per il carrello"],
        "tool results and API errors are not conversation");
    assert_eq!(passage(&db, CODEX_ID, "deciso serde").unwrap().as_deref(), Some("Ho [deciso] di usare [serde]_json per il parser."));
    assert_eq!(passage(&db, CODEX_ID, "carrello").unwrap(), None);
    assert!(texts(&db, SESS_D).is_empty(), "sessions known only from a database keep only their metadata");

    // An answer appended later is added, also when its second copy arrives in the next scan.
    let answer = "Passiamo a tokio per l'I/O asincrono.";
    append_lines(&fx.codex_file, &[codex_event("2026-12-02T11:45:00.000Z", json!({"type": "agent_message", "message": answer}))]);
    scan(&db, &fx.roots, &projects(), now()).unwrap();
    append_lines(&fx.codex_file, &[json!({"timestamp": "2026-12-02T11:45:00.000Z", "type": "response_item", "payload": {"type": "message",
        "role": "assistant", "content": [{"type": "output_text", "text": answer}]}})]);
    scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(searched(&db, "tokio asincrono"), [CODEX_ID]);
    assert_eq!(texts(&db, CODEX_ID).len(), 4, "{:?}", texts(&db, CODEX_ID));
    let fresh = LocalDb::memory().unwrap();
    scan(&fresh, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(texts(&fresh, CODEX_ID), texts(&db, CODEX_ID), "one full read equals the incremental reads");

    // A rewritten transcript replaces its text; a deleted one takes it away.
    write_lines(&fx.claude_file, &[json!({"type": "user", "timestamp": "2026-12-02T11:50:00.000Z", "cwd": r"C:\fixture-aurachat\work\shop\api",
        "sessionId": CLAUDE_UUID, "isSidechain": false, "message": {"role": "user", "content": "Ricomincia dal catalogo prodotti"}})]);
    scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(texts(&db, CLAUDE_ID), ["Ricomincia dal catalogo prodotti"]);
    assert!(searched(&db, "optato").is_empty());
    assert_eq!(searched(&db, "catalogo"), [CLAUDE_ID]);
    std::fs::remove_file(&fx.claude_file).unwrap();
    scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert!(texts(&db, CLAUDE_ID).is_empty() && searched(&db, "catalogo").is_empty());

    // Rows stored before the text was indexed are read once more, without new blocking events.
    let (before, blocked) = (texts(&db, CODEX_ID), blocked_events(&db));
    db.write(|tx| crate::localdb::sql(tx.execute_batch("UPDATE ext_sessions SET track=json_remove(track, '$.indexed'); DELETE FROM ext_text;"))).unwrap();
    assert!(searched(&db, "tokio").is_empty());
    scan(&db, &fx.roots, &projects(), now()).unwrap();
    assert_eq!(texts(&db, CODEX_ID), before);
    assert_eq!(searched(&db, "tokio"), [CODEX_ID]);
    assert_eq!(blocked_events(&db), blocked);
    let rows = load_rows(&db).unwrap();
    assert!(rows.values().filter(|r| r.path.is_some()).all(|r| r.track.indexed));
}

#[test]
fn conversation_text_keeps_the_newest_part() {
    let dir = TempDir::new("text");
    let roots = Roots { codex: Some(dir.path().join("codex")), claude: None, copilot: None };
    let file = dir.path().join("codex").join("sessions").join("2026").join("12").join("02").join(format!("rollout-2026-12-02T08-00-00-{CODEX_UUID}.jsonl"));
    let answers = |range: std::ops::Range<usize>| range.map(|n| codex_event("2026-12-02T09:00:00.000Z",
        json!({"type": "agent_message", "message": format!("voce{n:03} {}", "testo ".repeat(500))}))).collect::<Vec<_>>();
    let mut lines = vec![json!({"timestamp": "2026-12-02T08:00:00.000Z", "type": "session_meta",
        "payload": {"id": CODEX_UUID, "timestamp": "2026-12-02T08:00:00.000Z", "cwd": r"C:\fixture-aurachat\widget"}})];
    lines.extend(answers(0..50));
    write_lines(&file, &lines);
    let db = LocalDb::memory().unwrap();
    scan(&db, &roots, &projects(), now()).unwrap();
    assert_eq!(texts(&db, CODEX_ID).len(), 50);
    append_lines(&file, &answers(50..100));
    scan(&db, &roots, &projects(), now()).unwrap();
    // 100 answers of 3007 bytes: the newest 87 fit in 256 KB.
    let kept = texts(&db, CODEX_ID);
    assert_eq!(kept.len(), 87);
    assert!(kept[0].starts_with("voce013 ") && kept[86].starts_with("voce099 "));
    assert!(kept.iter().map(String::len).sum::<usize>() <= TEXT_KEEP);
    assert!(searched(&db, "voce012").is_empty());
    assert_eq!(searched(&db, "voce013"), [CODEX_ID]);
    let fresh = LocalDb::memory().unwrap();
    scan(&fresh, &roots, &projects(), now()).unwrap();
    assert_eq!(texts(&fresh, CODEX_ID), kept, "the same text whether read at once or in two scans");

    // Long messages are split on word or character boundaries, repeated ones are skipped.
    let mut track = Track::default();
    let long = format!("{}fine", "parola ".repeat(1200));
    track.say(&long);
    track.say(&format!("  {long}\n"));
    assert_eq!(track.said.len(), 3);
    assert!(track.said.iter().all(|piece| piece.len() <= 4000));
    assert_eq!(track.said.iter().cloned().collect::<Vec<_>>().join(" "), long);
    let mut track = Track::default();
    let accents = "è".repeat(3000);
    track.say(&accents);
    assert_eq!((track.said.len(), track.said.iter().map(String::as_str).collect::<String>()), (2, accents));
}

#[test]
fn codex_database_threads_history_and_locks() {
    let dir = TempDir::new("codexdb");
    let root = dir.path().join("codex");
    let uuid = |n: u32| format!("0199bbbb-0000-4000-8000-{n:012}");
    let rollout = |n: u32| root.join("sessions").join("2026").join("12").join("02").join(format!("rollout-2026-12-02T08-00-00-{}.jsonl", uuid(n)));
    for n in [1, 2, 4] {
        let mut lines = vec![json!({"timestamp": "2026-12-02T08:00:00.000Z", "type": "session_meta",
            "payload": {"id": uuid(n), "timestamp": "2026-12-02T08:00:00.000Z", "cwd": r"C:\fixture-aurachat\widget"}})];
        lines.extend(codex_user(&format!("Richiesta {n}"), "2026-12-02T11:00:00.000Z"));
        write_lines(&rollout(n), &lines);
    }
    let state = rusqlite::Connection::open(root.join("state_5.sqlite")).unwrap();
    state.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
        source TEXT NOT NULL DEFAULT 'cli', cwd TEXT NOT NULL, title TEXT NOT NULL, archived INTEGER NOT NULL DEFAULT 0, git_origin_url TEXT,
        first_user_message TEXT NOT NULL DEFAULT '', thread_source TEXT)").unwrap();
    let thread = |n: u32, path: &Path, title: &str, archived: i64, origin: Option<&str>, kind: Option<&str>| {
        state.execute("INSERT INTO threads(id, rollout_path, created_at, updated_at, cwd, title, archived, git_origin_url, first_user_message, thread_source)
            VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'Prima richiesta storica', ?9)", rusqlite::params![uuid(n), path.to_string_lossy(),
            secs("2026-12-02T08:00:00Z"), secs("2026-12-02T09:00:00Z"), r"C:\fixture-aurachat\history", title, archived, origin, kind]).unwrap();
    };
    thread(1, &rollout(1), "Archiviato", 1, None, None);
    thread(2, &rollout(2), "Sottoagente", 0, None, Some("subagent"));
    thread(3, &root.join("sessions").join("gone.jsonl"), "Storico", 0, Some("https://github.com/acme/widget"), Some("user"));
    thread(4, &rollout(4), "Thread vivo", 0, None, None);
    drop(state);
    let history = rusqlite::Connection::open(root.join("thread_history_1.sqlite")).unwrap();
    history.execute_batch("CREATE TABLE thread_turns(thread_id TEXT, rollout_ordinal INTEGER, status TEXT, error_json TEXT, started_at INTEGER, completed_at INTEGER);
        CREATE TABLE thread_items(thread_id TEXT, rollout_ordinal INTEGER, item_type TEXT, item_json TEXT, created_at_ms INTEGER);").unwrap();
    let error = json!({"message": "You've hit your usage limit. Try again at Dec 2nd, 2026 5:47 PM.", "codexErrorInfo": "usageLimitExceeded"});
    history.execute("INSERT INTO thread_turns VALUES(?1, 1, 'failed', ?2, ?3, ?4)",
        rusqlite::params![uuid(3), error.to_string(), secs("2026-12-02T08:59:00Z"), secs("2026-12-02T09:00:00Z")]).unwrap();
    for (ordinal, text, at) in [(0, "Prima richiesta storica", "2026-12-02T08:00:00Z"), (1, "Ultima richiesta storica", "2026-12-02T08:59:00Z")] {
        history.execute("INSERT INTO thread_items VALUES(?1, ?2, 'userMessage', ?3, ?4)",
            rusqlite::params![uuid(3), ordinal, json!({"text": text}).to_string(), ms(at)]).unwrap();
    }
    drop(history);
    let lock = root.join("thread-writer-locks").join(format!("{}.lock", uuid(4)));
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(&lock, "").unwrap();

    let roots = Roots { codex: Some(root.clone()), ..Default::default() };
    let db = LocalDb::memory().unwrap();
    let before = snapshot(dir.path());
    let report = scan(&db, &roots, &projects(), now()).unwrap();
    assert_eq!(snapshot(dir.path()), before);
    let (stored, live) = (format!("codex:{}", uuid(3)), format!("codex:{}", uuid(4)));
    assert_eq!(report.changed, [stored.clone(), live.clone()], "archived and subagent threads are left out");

    let old = get(&db, &stored).unwrap().unwrap();
    assert_eq!((old.title.as_str(), old.status.as_str(), old.project_id.as_deref()), ("Storico", BLOCKED, Some("p-widget")));
    assert_eq!((old.started_at, old.updated_at, old.size_bytes), (ms("2026-12-02T08:00:00Z"), ms("2026-12-02T09:00:00Z"), 0));
    assert_eq!(old.last_user_text.as_deref(), Some("Ultima richiesta storica"));
    let error = old.error.unwrap();
    assert_eq!(error.code, "usageLimitExceeded");
    let reset = error.resets_at.unwrap();
    assert_eq!(reset + local_offset_ms(reset), days_from_civil(2026, 12, 2) * DAY_MS + 17 * 3_600_000 + 47 * 60_000);
    assert_eq!(load_rows(&db).unwrap()[&stored].track.first_user.as_deref(), Some("Prima richiesta storica"));
    let running = get(&db, &live).unwrap().unwrap();
    assert_eq!((running.title.as_str(), running.status.as_str()), ("Thread vivo", RUNNING));

    assert!(scan(&db, &roots, &projects(), now()).unwrap().changed.is_empty());

    // The thread moved on in Codex's database: its history is read again.
    let state = rusqlite::Connection::open(root.join("state_5.sqlite")).unwrap();
    state.execute("UPDATE threads SET updated_at=?2 WHERE id=?1", rusqlite::params![uuid(3), secs("2026-12-02T09:10:00Z")]).unwrap();
    drop(state);
    let history = rusqlite::Connection::open(root.join("thread_history_1.sqlite")).unwrap();
    history.execute("INSERT INTO thread_turns VALUES(?1, 2, 'completed', NULL, ?2, ?3)",
        rusqlite::params![uuid(3), secs("2026-12-02T09:05:00Z"), secs("2026-12-02T09:10:00Z")]).unwrap();
    drop(history);
    assert_eq!(scan(&db, &roots, &projects(), now()).unwrap().changed, [stored.clone()]);
    let old = get(&db, &stored).unwrap().unwrap();
    assert_eq!((old.status.as_str(), old.error, old.updated_at), (DONE, None, ms("2026-12-02T09:10:00Z")));

    std::fs::remove_file(&lock).unwrap();
    assert_eq!(scan(&db, &roots, &projects(), now()).unwrap().changed, [live.clone()]);
    assert_eq!(get(&db, &live).unwrap().unwrap().status, INTERRUPTED);
}

fn numbered(track: &mut Track, v: &Value, seen: &mut Vec<Quota>) {
    let n = v["n"].as_i64().unwrap_or(-1);
    track.touch(n + 1);
    seen.push(Quota { observed_at: n, ..Quota::unknown("test") });
}

fn taken(seen: &mut Vec<Quota>) -> Vec<i64> { seen.drain(..).map(|q| q.observed_at).collect() }

#[test]
fn incremental_reading_resumes_and_handles_fragments_truncation_and_rotation() {
    let dir = TempDir::new("read");
    let path = dir.path().join("t.jsonl");
    let (mut track, mut seen) = (Track::default(), Vec::new());
    write_lines(&path, &[json!({"n": 1}), json!({"n": 2})]);
    let first = read_appended(&path, None, &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!((taken(&mut seen), first.offset), (vec![1, 2], first.size));
    assert!(read_appended(&path, Some(&first), &mut track, &mut seen, numbered).unwrap().is_none());

    // A line still being written is left for the next scan.
    append_raw(&path, "{\"n\":3}\n{\"n\":");
    let second = read_appended(&path, Some(&first), &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!((taken(&mut seen), second.offset), (vec![3], first.size + 8));
    assert!(second.offset < second.size);
    assert_eq!(track.started_at, 2, "resuming keeps the track");
    append_raw(&path, "4}\n");
    let third = read_appended(&path, Some(&second), &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!((taken(&mut seen), third.offset), (vec![4], third.size));
    // A final line without newline that is already whole JSON is taken, and never twice.
    append_raw(&path, "{\"n\":5}");
    let fourth = read_appended(&path, Some(&third), &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!((taken(&mut seen), fourth.offset), (vec![5], fourth.size));
    append_raw(&path, "\n{\"n\":6}\n");
    let fifth = read_appended(&path, Some(&fourth), &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!(taken(&mut seen), [6]);
    assert_eq!(track.started_at, 2);

    // Truncated: read again from the start with a fresh track.
    std::fs::write(&path, "{\"n\":7}\n").unwrap();
    let truncated = read_appended(&path, Some(&fifth), &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!((taken(&mut seen), truncated.offset, track.started_at), (vec![7], 8, 8));
    // Replaced by another file of the same size.
    std::fs::write(&path, "{\"n\":8}\n").unwrap();
    let later = std::time::UNIX_EPOCH + std::time::Duration::from_millis((truncated.mtime + 10_000) as u64);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
    let replaced = read_appended(&path, Some(&truncated), &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!((taken(&mut seen), track.started_at), (vec![8], 9));
    // Rotated to a longer file with another beginning.
    std::fs::write(&path, "{\"n\":9}\n{\"n\":10}\n").unwrap();
    read_appended(&path, Some(&replaced), &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!((taken(&mut seen), track.started_at), (vec![9, 10], 10));
    assert!(!track.partial);
}

#[test]
fn huge_transcripts_are_read_by_head_and_tail() {
    let dir = TempDir::new("big");
    let path = dir.path().join("big.jsonl");
    let pad = "x".repeat(1000);
    let text: String = (0..9000).map(|n| format!("{{\"n\":{n},\"pad\":\"{pad}\"}}\n")).collect();
    assert!(text.len() as u64 > BIG);
    std::fs::write(&path, &text).unwrap();
    let (mut track, mut seen) = (Track::default(), Vec::new());
    let mark = read_appended(&path, None, &mut track, &mut seen, numbered).unwrap().unwrap();
    let read = taken(&mut seen);
    assert!(track.partial);
    assert_eq!(mark.offset, mark.size);
    assert_eq!((read.first(), read.last()), (Some(&0), Some(&8999)));
    assert!(read.len() > 4000 && read.len() < 9000, "{}", read.len());
    assert!(read.windows(2).all(|w| w[0] < w[1]), "no line is read twice");
    append_raw(&path, "{\"n\":9000}\n");
    read_appended(&path, Some(&mark), &mut track, &mut seen, numbered).unwrap().unwrap();
    assert_eq!(taken(&mut seen), [9000]);
}

#[test]
fn reset_times_in_the_tools_formats() {
    let rome = |_: i64| 3_600_000;
    let at = ms("2026-12-02T11:00:00Z");
    let reset = |text: &str| parse_reset(text, at, &rome);
    assert_eq!(reset("You've hit your session limit · resets 9pm (Europe/Rome)"), Some(ms("2026-12-02T20:00:00Z")));
    assert_eq!(reset("Limit reached · resets 9:20pm"), Some(ms("2026-12-02T20:20:00Z")));
    assert_eq!(reset("resets 8am"), Some(ms("2026-12-03T07:00:00Z")), "a time already past today is tomorrow");
    assert_eq!(reset("resets 12am"), Some(ms("2026-12-02T23:00:00Z")));
    assert_eq!(reset("Your limit resets Dec 5, 5pm"), Some(ms("2026-12-05T16:00:00Z")));
    assert_eq!(reset("resets Jan 3, 9am"), Some(ms("2027-01-03T08:00:00Z")));
    assert_eq!(reset("You've hit your usage limit. Try again at Dec 2nd, 2026 5:47 PM."), Some(ms("2026-12-02T16:47:00Z")));
    assert_eq!(reset("Limit reached, resets at 3:05 am"), Some(ms("2026-12-03T02:05:00Z")), "the longest key wins");
    assert_eq!(reset("try again at 18:30"), Some(ms("2026-12-02T17:30:00Z")));
    assert_eq!(parse_reset("resets 9pm", at, &|_| -18_000_000), Some(ms("2026-12-03T02:00:00Z")));
    for unknown in ["Rate limit exceeded. Please retry later.", "resets soon", "resets 25:00", USAGE_LIMIT] { assert_eq!(reset(unknown), None, "{unknown}"); }
}

#[test]
fn origins_folders_and_projects() {
    assert_eq!(normalize_origin("https://github.com/Acme/Widget.git"), "github.com/acme/widget");
    assert_eq!(normalize_origin("git@github.com:acme/gadget.git"), "github.com/acme/gadget");
    assert_eq!(normalize_origin("ssh://git@github.com:22/acme/gadget.git/"), "github.com/acme/gadget");
    assert_eq!(normalize_origin("https://user@gitlab.example.com/group/sub/repo"), "gitlab.example.com/group/sub/repo");
    assert_eq!(normalize_path(r"\\?\C:\Fixture\Work\"), "c:/fixture/work");
    assert_eq!(normalize_path(r"C:\"), "c:/");
    assert_eq!(normalize_path(r"\\?\UNC\server\share\dir"), "//server/share/dir");
    assert_eq!(normalize_path("/home/u/repo/"), "/home/u/repo");

    let index = ProjectIndex::new(&projects());
    assert_eq!(index.find(Some("github.com/acme/widget"), r"C:\elsewhere").as_deref(), Some("p-widget"));
    assert_eq!(index.find(Some("github.com/acme/gadget"), r"C:\fixture-aurachat\work\x").as_deref(), Some("p-gadget"), "the origin wins");
    assert_eq!(index.find(Some("github.com/other/x"), "c:/Fixture-AuraChat/work/shop/api").as_deref(), Some("p-shop"), "the deepest folder wins");
    assert_eq!(index.find(None, r"C:\fixture-aurachat\work").as_deref(), Some("p-work"));
    assert_eq!(index.find(None, r"C:\fixture-aurachat\workshop"), None);
    assert_eq!(index.find(None, ""), None);

    let dir = TempDir::new("git");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join(".git").join("worktrees").join("wt")).unwrap();
    std::fs::write(repo.join(".git").join("config"), "[remote \"upstream\"]\n\turl = https://x/y\n[remote \"origin\"]\n\turl = https://github.com/acme/widget.git\n").unwrap();
    std::fs::write(repo.join(".git").join("worktrees").join("wt").join("commondir"), "../..\n").unwrap();
    let deep = repo.join("src").join("deep");
    std::fs::create_dir_all(&deep).unwrap();
    assert_eq!(git_origin(&deep).as_deref(), Some("https://github.com/acme/widget.git"));
    let worktree = dir.path().join("wt");
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::write(worktree.join(".git"), format!("gitdir: {}\n", repo.join(".git").join("worktrees").join("wt").display())).unwrap();
    assert_eq!(git_origin(&worktree).as_deref(), Some("https://github.com/acme/widget.git"));
    let no_origin = dir.path().join("plain");
    std::fs::create_dir_all(no_origin.join(".git")).unwrap();
    std::fs::write(no_origin.join(".git").join("config"), "[remote \"upstream\"]\n\turl = https://x/y\n").unwrap();
    assert_eq!(git_origin(&no_origin), None);
}

#[test]
fn status_title_and_search_terms() {
    let now = now();
    let mut track = Track::default();
    track.user("Fai una cosa", now - 60_000);
    assert_eq!(status_of(&track, false, now), RUNNING);
    assert_eq!(status_of(&track, false, now + 11 * 60_000), INTERRUPTED, "an open turn without news is interrupted");
    assert_eq!(status_of(&track, true, now + DAY_MS), RUNNING, "a live lock keeps it running");
    track.fail(now, "usage_limit_exceeded", USAGE_LIMIT, true, None);
    assert_eq!(status_of(&track, true, now), BLOCKED);
    track.user("Riprova", now + 1000);
    assert_eq!((status_of(&track, false, now + 2000), track.error.is_some()), (BLOCKED, true), "asking again does not lift the limit");
    track.working(now + 3000);
    assert_eq!(status_of(&track, false, now + 4000), RUNNING);
    track.answer(now + 5000);
    assert_eq!(status_of(&track, false, now + 6000), DONE);
    track.fail(now + 7000, "500", "server error", false, None);
    assert_eq!(status_of(&track, false, now + 8000), INTERRUPTED);
    track.user("Ancora", now + 9000);
    track.abort(now + 10_000);
    assert_eq!((status_of(&track, false, now + 11_000), track.error.as_ref()), (INTERRUPTED, None));

    let mut track = Track { first_user: Some("Primo   messaggio\nsu due righe".into()), ..Default::default() };
    let meta = Track { title: Some("Dal database".into()), ..Default::default() };
    assert_eq!(title_of(&track, &Track::default(), "", "n"), "Primo messaggio su due righe");
    assert_eq!(title_of(&track, &meta, "", "n"), "Dal database");
    track.title = Some("Generato".into());
    assert_eq!(title_of(&track, &meta, "", "n"), "Dal database", "the tool's own title wins over a generated one");
    track.title_custom = true;
    assert_eq!(title_of(&track, &meta, "", "n"), "Generato", "a title chosen by the user wins");
    assert_eq!(title_of(&Track::default(), &Track::default(), r"C:\work\shop\", "n"), "shop");
    assert_eq!(title_of(&Track::default(), &Track::default(), "", "native"), "native");

    assert_eq!(fts_query("bug carrello").as_deref(), Some("\"bug\"* AND \"carrello\"*"));
    assert_eq!(fts_query(" \"OR\" (*) ").as_deref(), Some("\"OR\"*"));
    assert_eq!(fts_query(" - * "), None);
}

#[test]
fn quotas_are_never_invented() {
    let db = LocalDb::memory().unwrap();
    assert_eq!(quotas(&db, now()).unwrap(), SOURCES.map(Quota::unknown).to_vec());

    // Claude's error without a reset time: the window is recorded as unverified, with no numbers.
    let mut found = Vec::new();
    let mut track = Track::default();
    claude_line(&mut track, &json!({"type": "assistant", "timestamp": "2026-12-02T11:00:00.000Z", "isApiErrorMessage": true, "error": "rate_limit",
        "message": {"content": [{"type": "text", "text": "API Error: Rate limit reached"}]}}), &mut found);
    assert_eq!(found, [Quota { source: CLAUDE.into(), window: "unknown".into(), used_percent: None, resets_at: None, credits: None, plan: None,
        observed_at: ms("2026-12-02T11:00:00Z"), verified: false }]);
    assert!(track.limit);
    // Codex reports only known windows, and nothing without `rate_limits`.
    let mut codex = Vec::new();
    codex_line(&mut Track::default(), &codex_event("2026-12-02T11:00:00.000Z", json!({"type": "token_count", "info": {}, "rate_limits": null})), &mut codex);
    codex_line(&mut Track::default(), &codex_event("2026-12-02T11:00:00.000Z", json!({"type": "token_count",
        "rate_limits": {"primary": {"used_percent": 10.0, "window_minutes": 60, "resets_at": secs("2026-12-02T12:00:00Z")}}})), &mut codex);
    assert!(codex.is_empty());
    // Copilot writes no quota at all.
    let mut copilot = Vec::new();
    super::sources::copilot_line(&mut Track::default(), &copilot_line("model.model_call_failure", "2026-12-02T11:00:00.000Z",
        json!({"modelCall": {"status": 429, "errorMessage": "quota exceeded"}})), &mut copilot);
    assert!(copilot.is_empty());

    db.write(|tx| crate::localdb::sql(tx.execute_batch(&format!("
        INSERT INTO ext_quotas VALUES('claude', 'unknown', NULL, NULL, NULL, NULL, {observed}, 0);
        INSERT INTO ext_quotas VALUES('codex', '5h', 100, {past}, NULL, 'plus', {observed}, 1);
        INSERT INTO ext_quotas VALUES('codex', 'credits', NULL, NULL, 12.5, 'plus', {observed}, 1);
        INSERT INTO ext_quotas VALUES('copilot', 'premium', 50, {future}, NULL, NULL, {observed}, 1);",
        observed = ms("2026-12-02T11:00:00Z"), past = ms("2026-12-02T11:30:00Z"), future = ms("2026-12-03T00:00:00Z"))))).unwrap();
    let quotas = quotas(&db, now()).unwrap();
    let shape: Vec<(&str, &str, Option<f64>, Option<i64>, bool)> =
        quotas.iter().map(|q| (q.source.as_str(), q.window.as_str(), q.used_percent, q.resets_at, q.verified)).collect();
    assert_eq!(shape, [
        (CODEX, "5h", None, None, false),
        (CODEX, "credits", None, None, true),
        (CLAUDE, "unknown", None, None, false),
        (COPILOT, "premium", Some(50.0), Some(ms("2026-12-03T00:00:00Z")), false),
    ], "a passed reset is unknown again and Copilot is never verified");
    assert_eq!(quotas[1].credits, Some(12.5));
}

#[test]
fn the_first_draft_of_the_table_is_replaced() {
    let db = LocalDb::memory().unwrap();
    db.write(|tx| crate::localdb::sql(tx.execute_batch("DROP TABLE ext_sessions; DROP TABLE ext_sessions_fts;
        CREATE TABLE ext_sessions(id TEXT PRIMARY KEY, source TEXT NOT NULL, native_id TEXT NOT NULL, path TEXT, project_id TEXT,
            updated_at INTEGER NOT NULL DEFAULT 0, \"offset\" INTEGER NOT NULL DEFAULT 0);
        INSERT INTO ext_sessions(id, source, native_id) VALUES('codex:old', 'codex', 'old');"))).unwrap();
    assert!(!db.read(|c| Ok(columns(c, "ext_sessions"))).unwrap().contains("read_to"));
    assert!(list(&db, &Filter::default()).unwrap().is_empty());
    let found = db.read(|c| Ok(columns(c, "ext_sessions"))).unwrap();
    assert!(found.contains("read_to") && !found.contains("offset"));
    let fx = Fixtures::new();
    assert_eq!(scan(&db, &fx.roots, &projects(), now()).unwrap().sessions, 6);
}

#[test]
fn kill_switch() {
    let switch = Switch::on();
    assert!(enabled());
    for (value, on) in [("0", false), (" 0 ", false), ("1", true), ("", true), ("false", true)] {
        switch.set(Some(value));
        assert_eq!(enabled(), on, "{value:?}");
    }
}

#[test]
fn dossiers() {
    let Scanned { fx, db, .. } = scanned();
    assert_eq!(dossier::build(&db, &fx.roots, "codex:missing", now()).unwrap_err(), "session_not_found");

    let codex = dossier::build(&db, &fx.roots, CODEX_ID, now()).unwrap();
    let md = &codex.markdown;
    let spec = fx.spec.to_string_lossy().into_owned();
    let codex_size = std::fs::metadata(&fx.codex_file).unwrap().len();
    for expected in [
        "# Ripresa: Implementa il parser JSON\n".to_string(),
        format!("- **Origine:** Codex · `imported_from: {CODEX_ID}`\n"),
        format!("- **Stato:** bloccata dal limite d'uso fino al {}\n", dossier::when(ms("2026-12-02T15:00:00Z"))),
        format!("- **Cartella:** `{}`\n", r"C:\fixture-aurachat\widget"),
        "- **Progetto:** Widget\n".into(),
        format!("- **Errore:** `usage_limit_exceeded` — {USAGE_LIMIT}\n"),
        "## Obiettivo\n\n> Implementa il parser JSON\n".into(),
        "- 2 richieste dell'utente, 1 risposte, 1 chiamate a strumenti.\n- 1 file toccati, 2 tentativi falliti.\n".into(),
        "## Decisioni e ultimo stato\n\n- Ho deciso di usare serde_json per il parser.\n".into(),
        "**Ultimo stato riferito dall'assistente:**\n\n> Ho deciso di usare serde_json per il parser.\n".into(),
        format!("## Tentativi falliti\n\n- Comando fallito (uscita 1): cargo test\n- Errore: {USAGE_LIMIT}\n"),
        "## File toccati\n\n- `src/parser.rs`\n".into(),
        format!("Cartella non trovata su questo computer: `{}`.", r"C:\fixture-aurachat\widget"),
        "## Richiesta in sospeso\n\n> Aggiungi i test del parser\n".into(),
        format!("## Allegati\n\n- `{spec}`\n"),
        format!("- `{}`: trascrizione, {codex_size} byte, letta per intero\n", fx.codex_file.display()),
        format!("- `{spec}`: allegato\n"),
    ] {
        assert!(md.contains(&expected), "missing {expected:?} in\n{md}");
    }
    assert!(!md.contains("Trascrizione molto grande"));
    assert_eq!(codex.attachments, [spec.clone()]);
    let kinds: Vec<&str> = codex.sources.iter().map(|s| s["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["transcript", "attachment"]);
    assert_eq!(codex.session, get(&db, CODEX_ID).unwrap().unwrap());

    let claude = dossier::build(&db, &fx.roots, CLAUDE_ID, now()).unwrap().markdown;
    assert!(claude.contains("- **Progetto:** Negozio\n") && claude.contains("- Abbiamo optato per un controllo lato server.\n"));
    assert!(claude.contains("## File toccati\n\n- `src/cart.ts`\n") && claude.contains("> Aggiungi un test per il carrello"));
    assert!(!claude.contains("Sidechain segreto"));

    let a = dossier::build(&db, &fx.roots, SESS_A, now()).unwrap();
    let state = fx.roots.copilot.as_ref().unwrap().join("session-state").join("sess-a");
    assert_eq!(a.attachments, [state.join("plan.md").to_string_lossy().into_owned(), state.join("files").join("notes.txt").to_string_lossy().into_owned()]);
    for expected in ["- **Stato:** interrotta\n", "- **Progetto:** Lavoro\n", "- 1 richieste dell'utente, 0 risposte, 1 chiamate a strumenti.\n",
        "- `schema.sql`\n", "- Turno interrotto prima della fine\n", "> Crea lo schema del database"] {
        assert!(a.markdown.contains(expected), "missing {expected:?} in\n{}", a.markdown);
    }

    // Without a transcript the dossier rests on what the tool's database kept.
    let d = dossier::build(&db, &fx.roots, SESS_D, now()).unwrap();
    let store = fx.roots.copilot.as_ref().unwrap().join("session-store.db");
    assert!(d.markdown.contains("## Obiettivo\n\n> Aggiungi la sezione sulle novità\n"), "{}", d.markdown);
    assert!(d.markdown.contains(&format!("- `{}`: database dello strumento\n", store.display())));
    assert!(!d.markdown.contains("## Richiesta in sospeso"), "a finished session has nothing pending");
    assert!(d.attachments.is_empty());
}
