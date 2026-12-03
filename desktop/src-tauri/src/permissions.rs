use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::{Path, PathBuf}, process::{Command, Stdio}};
use tauri::{Emitter, Manager};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode { #[default] Ask, Auto, Full }

// Chats without a project share one saved mode under this key. Document IDs cannot be `__x__`, so it never
// collides with a project, and full access stays reserved for projects.
pub const CHAT_KEY: &str = "__chats__";

// Reference and computer grants belong to a chat in this app session, never to the saved project.
// Each lasts until the app session ends (`None`) or until a time in milliseconds (`ten_minutes`).
type ChatKey = (String, String, String);
#[derive(Default)]
pub struct ReferenceAccess(BTreeMap<ChatKey, Vec<(PathBuf, Option<u64>)>>, BTreeMap<ChatKey, Option<u64>>);
fn live(until: Option<u64>, now: u64) -> bool { until.is_none_or(|until| until > now) }
/// Whether a grant until `a` lasts at least as long as one until `b`.
fn outlasts(a: Option<u64>, b: Option<u64>) -> bool { match (a, b) { (None, _) => true, (Some(_), None) => false, (Some(a), Some(b)) => a >= b } }
impl ReferenceAccess {
    pub fn allows_computer(&self, owner: &str, project: &str, conversation: &str) -> bool {
        let now = crate::data::now_millis();
        self.1.get(&(owner.into(), project.into(), conversation.into())).is_some_and(|until| live(*until, now))
    }
    pub fn grant_computer(&mut self, owner: &str, project: &str, conversation: &str) { self.grant_computer_until(owner, project, conversation, None); }
    pub fn grant_computer_until(&mut self, owner: &str, project: &str, conversation: &str, until: Option<u64>) {
        let now = crate::data::now_millis();
        let current = self.1.entry((owner.into(), project.into(), conversation.into())).or_insert(until);
        if !live(*current, now) || outlasts(until, *current) { *current = until; }
    }
    pub fn allows(&self, owner: &str, project: &str, conversation: &str, path: &Path) -> bool {
        let now = crate::data::now_millis();
        self.0.get(&(owner.into(), project.into(), conversation.into()))
            .is_some_and(|paths| paths.iter().any(|(root, until)| live(*until, now) && path.starts_with(root)))
    }
    pub fn grant(&mut self, owner: &str, project: &str, conversation: &str, path: PathBuf) { self.grant_until(owner, project, conversation, path, None); }
    pub fn grant_until(&mut self, owner: &str, project: &str, conversation: &str, path: PathBuf, until: Option<u64>) {
        let now = crate::data::now_millis();
        let paths = self.0.entry((owner.into(), project.into(), conversation.into())).or_default();
        paths.retain(|(_, until)| live(*until, now));
        if paths.iter().any(|(root, held)| path.starts_with(root) && outlasts(*held, until)) {return;}
        paths.retain(|(root, held)| !(root.starts_with(&path) && outlasts(until, *held)));
        paths.push((path, until));
    }
    pub fn clear(&mut self) {self.0.clear();self.1.clear();}
    pub fn retain_chats(&mut self, owner: &str, data: &crate::data::ChatData) {
        self.0.retain(|(uid, project, conversation), _| uid != owner ||
            data.projects.iter().any(|p| p.id == *project && p.conversations.iter().any(|c| c.id == *conversation)));
        self.1.retain(|(uid, project, conversation), _| uid != owner ||
            (project == CHAT_KEY && data.conversations.iter().any(|c| c.id == *conversation)) ||
            data.projects.iter().any(|p| p.id == *project && p.conversations.iter().any(|c| c.id == *conversation)));
    }
}

/// Saved modes of each signed-in account, keyed by scope: `project:{id}`, `chats` or `agent:{id}`.
/// The source is the `permissions` table of the account's `aurachat.db`; this is its in-memory copy.
#[derive(Default)]
pub struct Permissions(BTreeMap<String, BTreeMap<String, Mode>>);
impl Permissions {
    /// The pre-v3 `action-permissions.json`, read once per account for the migration and kept for rollback.
    pub fn legacy(dir: &Path) -> Result<BTreeMap<String, BTreeMap<String, Mode>>, String> {
        match std::fs::read(dir.join("action-permissions.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        }
    }
    pub fn scope(project: &str) -> String {
        if project == CHAT_KEY { "chats".into() } else { format!("project:{project}") }
    }
    pub fn agent_scope(agent: &str) -> String { format!("agent:{agent}") }
    /// Loads the account's modes, importing the legacy file the first time the database is opened.
    pub fn load_account(&mut self, uid: &str, db: &crate::localdb::LocalDb, config_dir: &Path) -> Result<(), String> {
        if db.meta("permissions_imported")?.is_none() {
            let legacy = Self::legacy(config_dir)?.remove(uid).unwrap_or_default();
            db.write(|tx| {
                for (project, mode) in legacy {
                    let mode = if project == CHAT_KEY && mode == Mode::Full { Mode::Auto } else { mode };
                    tx.execute("INSERT OR IGNORE INTO permissions(scope,mode,updated_at) VALUES(?1,?2,?3)",
                        rusqlite::params![Self::scope(&project), mode_name(mode), crate::data::now_millis() as i64]).map_err(|e| e.to_string())?;
                }
                tx.execute("INSERT OR REPLACE INTO meta(key,value) VALUES('permissions_imported','1')", []).map_err(|e| e.to_string())?;
                Ok(())
            })?;
        }
        let rows: Vec<(String, String)> = db.read(|c| {
            let mut statement = c.prepare("SELECT scope, mode FROM permissions")?;
            let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })?;
        self.0.insert(uid.into(), rows.into_iter().filter_map(|(scope, mode)| Some((scope, serde_json::from_value(serde_json::json!(mode)).ok()?))).collect());
        Ok(())
    }
    pub fn loaded(&self, uid: &str) -> bool { self.0.contains_key(uid) }
    pub fn forget(&mut self, uid: &str) { self.0.remove(uid); }
    pub fn get(&self, uid: &str, project: &str) -> Mode { self.get_scope(uid, &Self::scope(project)) }
    pub fn get_scope(&self, uid: &str, scope: &str) -> Mode {
        // An agent's mode is only a ceiling: never set, the chat's or project's mode decides alone.
        let unset = if scope.starts_with("agent:") { Mode::Full } else { Mode::Ask };
        match self.0.get(uid).and_then(|p|p.get(scope)).copied().unwrap_or(unset) {
            Mode::Full if scope == "chats" => Mode::Auto,
            mode => mode,
        }
    }
    pub fn set(&mut self, db: &crate::localdb::LocalDb, uid: &str, project: &str, mode: Mode) -> Result<(), String> {
        self.set_scope(db, uid, &Self::scope(project), mode)
    }
    /// Only the user changes a mode; agents' messages never reach this path.
    pub fn set_scope(&mut self, db: &crate::localdb::LocalDb, uid: &str, scope: &str, mode: Mode) -> Result<(), String> {
        if scope == "chats" && mode == Mode::Full { return Err("full_access_requires_project".into()); }
        db.write(|tx| tx.execute("INSERT INTO permissions(scope,mode,updated_at) VALUES(?1,?2,?3) ON CONFLICT(scope) DO UPDATE SET mode=excluded.mode, updated_at=excluded.updated_at",
            rusqlite::params![scope, mode_name(mode), crate::data::now_millis() as i64]).map(|_| ()).map_err(|e| e.to_string()))?;
        self.0.entry(uid.into()).or_default().insert(scope.into(), mode);
        Ok(())
    }
    pub fn remove_scope(&mut self, db: &crate::localdb::LocalDb, uid: &str, scope: &str) -> Result<(), String> {
        db.write(|tx| tx.execute("DELETE FROM permissions WHERE scope=?1", [scope]).map(|_| ()).map_err(|e| e.to_string()))?;
        if let Some(modes) = self.0.get_mut(uid) { modes.remove(scope); }
        Ok(())
    }
}

fn mode_name(mode: Mode) -> &'static str { match mode { Mode::Ask => "ask", Mode::Auto => "auto", Mode::Full => "full" } }

#[derive(Clone)]
pub struct Execution { pub app: tauri::AppHandle, pub owner: String, pub project: String, pub conversation: String, pub turn_id:String, pub intent:String, pub agent_id:Option<String>, pub cancellation:Option<std::sync::Arc<crate::agent_runs::Cancellation>>,
    /// Super agent working in this chat: the stricter of its own `agent:{id}` mode (no limit until the
    /// user sets one) and the chat's scope applies, never the boss's: the hierarchy does not transfer permissions.
    pub super_agent:Option<String> }
impl Execution {
    pub fn mode(&self) -> Result<Mode, String> {
        let state = self.app.state::<crate::AppState>();
        if state.firestore.uid().as_deref() != Some(&self.owner) { return Err("session_changed".into()); }
        if self.cancellation.as_ref().is_some_and(|c|c.is_cancelled()) {return Err("agent_cancelled".into());}
        if self.agent_id.as_ref().is_some_and(|id|self.app.state::<crate::agent_runs::AgentRuns>().cancelled(id)) { return Err("agent_cancelled".into()); }
        if let Some(agent) = &self.super_agent {
            crate::super_agents::ensure_running(&self.app, &self.owner, agent)?;
            let permissions = state.permissions.lock().unwrap();
            return Ok(permissions.get_scope(&self.owner, &Permissions::agent_scope(agent)).min(permissions.get(&self.owner, &self.project)));
        }
        let mode = state.permissions.lock().unwrap().get(&self.owner, &self.project); Ok(mode)
    }
    pub fn approve(&self, action:serde_json::Value, routine:bool)->Result<(),String> {
        crate::approvals::approve(self,action,routine)
    }
    pub fn reference(&self, path: &Path) -> Result<(), String> {
        self.mode()?;
        if self.conversation.is_empty() {return Err("Temporary reference access requires a chat.".into());}
        if self.app.state::<crate::approvals::Approvals>().reference_denied(&self.owner, &self.conversation, &self.turn_id, path) {
            return Err("Reference access was denied in this turn. Do not retry through a parent, child or alias path.".into());
        }
        let state = self.app.state::<crate::AppState>();
        if state.reference_access.lock().unwrap().allows(&self.owner, &self.project, &self.conversation, path) {return Ok(());}
        let scope = crate::approvals::approve_scoped(self, serde_json::json!({"kind":"reference_access","path":path,"is_directory":path.is_dir(),"access":"read","scope":"chat_session"}), false)?;
        self.mode()?;
        if let Some(until) = scope.grant_until(crate::data::now_millis()) {
            state.reference_access.lock().unwrap().grant_until(&self.owner, &self.project, &self.conversation, path.to_path_buf(), until);
        }
        Ok(())
    }
    /// The user's consent to see and use the desktop, asked once per chat in this app session.
    pub fn computer(&self) -> Result<(), String> {
        self.mode()?;
        if self.conversation.is_empty() {return Err("computer_requires_chat".into());}
        let state = self.app.state::<crate::AppState>();
        if state.reference_access.lock().unwrap().allows_computer(&self.owner, &self.project, &self.conversation) {return Ok(());}
        let scope = crate::approvals::approve_scoped(self, serde_json::json!({"kind":"computer","scope":"chat_session"}), false)?;
        self.mode()?;
        if let Some(until) = scope.grant_until(crate::data::now_millis()) {
            state.reference_access.lock().unwrap().grant_computer_until(&self.owner, &self.project, &self.conversation, until);
        }
        Ok(())
    }
    pub fn list_commands(&self) -> Result<serde_json::Value, String> {
        self.mode()?;
        let shells = self.app.state::<std::sync::Arc<crate::managed_shells::Shells>>();
        let shells: Vec<_> = shells.list(&self.owner, &self.conversation).into_iter().map(|shell| serde_json::json!({
            "id":shell.id,"command":shell.command,"cwd":shell.cwd,"status":shell.status,"exit_code":shell.exit_code,"started_at":shell.started_at,"finished_at":shell.finished_at,
        })).collect();
        Ok(serde_json::json!({"shells":shells}))
    }
    pub fn stop_command(&self, id: &str) -> Result<serde_json::Value, String> {
        self.mode()?;
        let shells = self.app.state::<std::sync::Arc<crate::managed_shells::Shells>>();
        serde_json::to_value(shells.stop(&self.owner, &self.conversation, id)?).map_err(|e|e.to_string())
    }
    pub fn command(&self, cwd: &Path, program: &str, arguments: &[String]) -> Result<serde_json::Value, String> {
        let trusted_git = std::env::var_os("ProgramFiles").map(std::path::PathBuf::from).map(|p|p.join("Git/cmd/git.exe")).filter(|p|p.is_file());
        let routine = routine_command(program, arguments) && trusted_git.is_some();
        self.approve(serde_json::json!({"kind":"command","path":cwd,"program":program,"arguments":arguments}), routine)?;
        let mut command = if routine { Command::new(trusted_git.unwrap()) } else { Command::new(program) };
        if routine { command.args(["--no-optional-locks", "-c", "core.fsmonitor=false"]); }
        command.args(arguments).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)] { use std::os::windows::process::CommandExt; command.creation_flags(0x08000000); }
        let child = command.spawn().map_err(|e|e.to_string())?;
        let shells = self.app.state::<std::sync::Arc<crate::managed_shells::Shells>>();
        let app = self.app.clone();
        let snapshot = shells.track(self.owner.clone(), self.conversation.clone(), self.agent_id.clone(), serde_json::json!({"program":program,"arguments":arguments}).to_string(), cwd.display().to_string(), child, move |snapshot| { let _ = app.emit("shell-activity", snapshot); });
        if self.mode().is_err() { let _=shells.stop(&self.owner,&self.conversation,&snapshot.id);return Err("agent_cancelled".into()); }
        // Return long-running processes to the model; the user can inspect and stop them in Shell.
        for _ in 0..150 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if let Some(current) = shells.list(&self.owner, &self.conversation).into_iter().find(|s|s.id == snapshot.id) {
                if current.status != "running" { return serde_json::to_value(current).map_err(|e|e.to_string()); }
            }
        }
        Ok(serde_json::json!({"id":snapshot.id,"status":"running","message":"Use inspect_project_command to check output. Do not launch the command again."}))
    }
    pub fn inspect(&self, id: &str) -> Result<serde_json::Value, String> {
        self.mode()?;
        let shells = self.app.state::<std::sync::Arc<crate::managed_shells::Shells>>();
        let snapshot = shells.list(&self.owner, &self.conversation).into_iter().find(|s|s.id == id).ok_or("shell_not_found")?;
        serde_json::to_value(snapshot).map_err(|e|e.to_string())
    }
}

pub(crate) fn requires_approval(mode: Mode, routine: bool) -> bool { mode == Mode::Ask || (mode == Mode::Auto && !routine) }

// Deliberately narrow automatic review: arbitrary scripts and Git hooks always need manual approval.
fn routine_command(program: &str, args: &[String]) -> bool {
    program == "git" && matches!(args.iter().map(String::as_str).collect::<Vec<_>>().as_slice(), ["--version"] | ["status", "--short"] | ["status", "--porcelain"] | ["rev-parse", "--show-toplevel"])
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn reference_grants_are_temporary_and_never_shared_with_other_chats() {
        let root = std::env::temp_dir().join("aurachat-reference-scope");
        let mut grants = ReferenceAccess::default();
        grants.grant("u", "p", "c", root.clone());
        assert!(grants.allows("u", "p", "c", &root.join("nested/file.txt")));
        for (owner, project, conversation) in [("other","p","c"),("u","other","c"),("u","p","linked-chat")] {
            assert!(!grants.allows(owner, project, conversation, &root));
        }
        assert!(!grants.allows("u", "p", "c", &root.with_extension("sibling")));
        let data = serde_json::from_value(serde_json::json!({"projects":[{"id":"p","name":"Project","source_folders":[],"conversations":[{"id":"c","title":"Chat","created_at":1,"updated_at":1,"context_tokens":0}]}],"conversations":[]})).unwrap();
        grants.retain_chats("u", &data);
        assert!(grants.allows("u", "p", "c", &root));
        grants.retain_chats("u", &crate::data::ChatData::default());
        assert!(!grants.allows("u", "p", "c", &root));
        grants.grant("u", "p", "c", root.clone());
        grants.clear();
        assert!(!grants.allows("u", "p", "c", &root));
        grants.grant("u", "p", "c", root.join("file.txt"));
        assert!(!grants.allows("u", "p", "c", &root.join("another.txt")));
    }
    #[test] fn computer_grants_follow_their_chat_and_end_with_the_session() {
        let mut grants = ReferenceAccess::default();
        grants.grant_computer("u", "p", "c");grants.grant_computer("u", CHAT_KEY, "solo");grants.grant_computer("u", CHAT_KEY, "deleted");
        assert!(grants.allows_computer("u", "p", "c"));
        for (owner, project, conversation) in [("other","p","c"),("u","p","other"),("u",CHAT_KEY,"c")] {assert!(!grants.allows_computer(owner, project, conversation));}
        let data = serde_json::from_value(serde_json::json!({"projects":[{"id":"p","name":"Project","source_folders":[],"conversations":[{"id":"c","title":"Chat","created_at":1,"updated_at":1,"context_tokens":0}]}],
            "conversations":[{"id":"solo","title":"Chat","created_at":1,"updated_at":1,"context_tokens":0}]})).unwrap();
        grants.retain_chats("u", &data);
        assert!(grants.allows_computer("u", "p", "c") && grants.allows_computer("u", CHAT_KEY, "solo"));
        assert!(!grants.allows_computer("u", CHAT_KEY, "deleted"));
        grants.clear();
        assert!(!grants.allows_computer("u", "p", "c"));
    }
    #[test] fn ten_minute_grants_expire_and_never_shorten_a_longer_one() {
        let root = std::env::temp_dir().join("aurachat-ten-minutes");
        let now = crate::data::now_millis();
        let mut grants = ReferenceAccess::default();
        grants.grant_until("u", "p", "c", root.clone(), Some(now + 600_000));
        assert!(grants.allows("u", "p", "c", &root.join("a.txt")));
        assert!(!grants.allows("u", "p", "other", &root));
        grants.grant_until("u", "p", "c", root.join("old"), Some(now - 1));
        assert!(grants.allows("u", "p", "c", &root.join("old")), "the live parent grant still covers it");
        let mut expired = ReferenceAccess::default();
        expired.grant_until("u", "p", "c", root.clone(), Some(now - 1));
        assert!(!expired.allows("u", "p", "c", &root));
        // A chat-session grant replaces a timed one; a later timed grant never shortens it.
        expired.grant("u", "p", "c", root.clone());
        expired.grant_until("u", "p", "c", root.clone(), Some(now - 1));
        assert!(expired.allows("u", "p", "c", &root));
        grants.grant_computer_until("u", "p", "c", Some(now - 1));
        assert!(!grants.allows_computer("u", "p", "c"));
        grants.grant_computer_until("u", "p", "c", Some(now + 600_000));
        assert!(grants.allows_computer("u", "p", "c"));
        grants.grant_computer_until("u", "p", "c", None);
        grants.grant_computer_until("u", "p", "c", Some(now - 1));
        assert!(grants.allows_computer("u", "p", "c"));
        grants.clear();
        assert!(!grants.allows_computer("u", "p", "c") && !grants.allows("u", "p", "c", &root));
    }
    #[test] fn modes_persist_locally_and_review_fails_closed() {
        let dir = std::env::temp_dir().join(format!("aurachat-permissions-{}",crate::data::now_millis()));std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("action-permissions.json"),r#"{"u":{"__chats__":"full","p":"auto"},"other":{"p":"full"}}"#).unwrap();
        let db = crate::localdb::LocalDb::memory().unwrap();
        let mut permissions = Permissions::default();assert_eq!(permissions.get("u","p"),Mode::Ask);
        permissions.load_account("u",&db,&dir).unwrap();
        assert_eq!(permissions.get("u","p"),Mode::Auto);assert_eq!(permissions.get("u",CHAT_KEY),Mode::Auto);assert_eq!(permissions.get("other","p"),Mode::Ask);
        // The import runs once: later edits of the legacy file are ignored, and the file stays for rollback.
        std::fs::write(dir.join("action-permissions.json"),r#"{"u":{"p":"full"}}"#).unwrap();
        permissions.set(&db,"u","q",Mode::Full).unwrap();
        let mut reloaded = Permissions::default();reloaded.load_account("u",&db,&dir).unwrap();
        assert_eq!(reloaded.get("u","p"),Mode::Auto);assert_eq!(reloaded.get("u","q"),Mode::Full);assert_eq!(reloaded.get("u","other"),Mode::Ask);
        assert!(requires_approval(Mode::Ask,true));assert!(!requires_approval(Mode::Auto,true));assert!(requires_approval(Mode::Auto,false));assert!(!requires_approval(Mode::Full,false));
        assert!(permissions.set(&db,"u",CHAT_KEY,Mode::Full).is_err());
        // An agent never configured does not cap the project's full access; one set by the user does.
        assert_eq!(permissions.get_scope("u","agent:a").min(permissions.get("u","q")),Mode::Full);
        permissions.set_scope(&db,"u",&Permissions::agent_scope("a"),Mode::Ask).unwrap();
        assert_eq!(permissions.get_scope("u","agent:a").min(permissions.get("u","q")),Mode::Ask);
        permissions.remove_scope(&db,"u","agent:a").unwrap();assert_eq!(permissions.get_scope("u","agent:a"),Mode::Full);
        assert!(routine_command("git", &["status".into(),"--short".into()]));
        for args in [vec!["push".into()],vec!["-c".into(),"core.fsmonitor=evil".into(),"status".into()],vec!["commit".into()]] {assert!(!routine_command("git",&args));}
        assert!(!routine_command("powershell", &["git status".into()]));
        std::fs::write(dir.join("action-permissions.json"),"invalid").unwrap();assert!(Permissions::legacy(&dir).is_err());
        std::fs::remove_file(dir.join("action-permissions.json")).unwrap();std::fs::remove_dir(dir).unwrap();
    }
}
