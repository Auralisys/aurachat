//! The migration path run for real against the Firestore emulator, and the entry point of
//! `desktop/scripts/migration-v3.ps1`. Both call the same engine functions as the app commands.
//!
//! - `emulator_rehearsal` (ignored: needs `FIRESTORE_EMULATOR_HOST`) loads `firestore.rules` and runs the
//!   whole cycle on synthetic accounts, once as the emulator's admin and once as the signed-in user, so the
//!   rules judge every write of the engine and of `sync.rs`. It also races two computers and checks isolation.
//! - `operation` (ignored) runs ONE operation named by `AURACHAT_MIGRATION_OP` on the emulator, or on the real
//!   account only after every confirmation of [`gate_start`] / [`gate_uid`]. The real account is never
//!   reached by a test run: those tests are ignored, and the script asks for the confirmations explicitly.
//!
//! This is the library code, not the release binary and not the Tauri command wrappers (no `account_lock`,
//! no `running_chats`, no sync loop to stop): the app must be closed before a write operation, see [`app_running`].
use super::cycle_tests::{messages_a, messages_b, messages_d, standard_tree, text};
use super::*;
use crate::llm::ChatMessage;
use crate::store::Store;
use crate::sync::Pass;
use base64::Engine;
use std::collections::HashSet;
use std::sync::Arc;

const PROJECT: &str = "demo-aurachat";
const TOKEN: &str = "AURACHAT_EMULATOR_TOKEN";

fn run<F: std::future::Future>(future: F) -> F::Output { tauri::async_runtime::block_on(future) }

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op { Status, Preflight, Migrate, ListBackups, VerifyBackup, VerifyDownload, RollbackPreview, Rollback }

impl Op {
    fn parse(name: &str) -> Result<Op, String> {
        Ok(match name {
            "status" => Op::Status,
            "preflight" => Op::Preflight,
            "migrate" => Op::Migrate,
            "list-backups" => Op::ListBackups,
            "verify-backup" => Op::VerifyBackup,
            "verify-download" => Op::VerifyDownload,
            "rollback-preview" => Op::RollbackPreview,
            "rollback" => Op::Rollback,
            other => return Err(format!("unknown_operation: {other}")),
        })
    }

    /// Operations that change the account.
    fn writes(self) -> bool { matches!(self, Op::Migrate | Op::Rollback) }

    /// Operations that only read files of this computer: no network, no sign-in.
    fn local_only(self) -> bool { matches!(self, Op::ListBackups | Op::VerifyBackup) }
}

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn process_env(name: &str) -> Option<String> { std::env::var(name).ok().filter(|v| !v.is_empty()) }

fn flag(env: Env, name: &str) -> bool { env(name).as_deref() == Some("1") }

/// First gate, before any network access. Against the emulator everything is allowed; against the real
/// account every operation needs `AURACHAT_MIGRATION_ALLOW_REAL=1` and a write also `AURACHAT_MIGRATION_EXECUTE=1`.
fn gate_start(op: Op, emulator: bool, env: Env) -> Result<(), String> {
    if op.local_only() {
        return if emulator || env("AURACHAT_MIGRATION_UID").is_some() { Ok(()) } else { Err("uid_required".into()) };
    }
    if emulator { return Ok(()); }
    if !flag(env, "AURACHAT_MIGRATION_ALLOW_REAL") { return Err("real_account_not_allowed".into()); }
    if op.writes() && !flag(env, "AURACHAT_MIGRATION_EXECUTE") { return Err("execute_not_confirmed".into()); }
    Ok(())
}

/// Second gate, once the sign-in says whose account this is: a write must name that very account.
fn gate_uid(op: Op, emulator: bool, env: Env, uid: &str) -> Result<(), String> {
    if emulator || !op.writes() { return Ok(()); }
    if env("AURACHAT_MIGRATION_CONFIRM_UID").as_deref() == Some(uid) { Ok(()) } else { Err("uid_not_confirmed".into()) }
}

fn local_host(host: &str) -> bool {
    let host = host.trim();
    matches!(host.rsplit_once(':').map_or(host, |(name, _)| name), "127.0.0.1" | "localhost" | "[::1]")
}

/// Whether `FIRESTORE_EMULATOR_HOST` redirects the run; a host that is not this computer is refused.
fn emulator_mode() -> Result<bool, String> {
    match firestore::emulator_host() {
        None => Ok(false),
        Some(host) if local_host(&host) => Ok(true),
        Some(host) => Err(format!("emulator_host_not_local: {host}")),
    }
}

/// What one run of the process listing returned: the exit status matters as much as the text.
struct Listing { code: Option<i32>, stdout: String, stderr: String }

/// `tasklist` prints "INFO: No tasks are running..." on stdout and exits 0 when nothing matches; any other exit
/// status, or silence, means the check itself failed, which is never read as "the app is not running".
fn tasklist_verdict(listing: &Listing) -> Result<bool, String> {
    let failed = |why: String| Err(format!("app_check_failed: {why}"));
    match listing.code {
        Some(0) if listing.stdout.trim().is_empty() => failed("tasklist printed nothing".into()),
        Some(0) => Ok(listing.stdout.to_lowercase().contains("aurachat.exe")),
        Some(code) => failed(format!("tasklist exited with {code}: {}", listing.stderr.trim())),
        None => failed("tasklist was stopped before it finished".into()),
    }
}

/// `pgrep` exits 0 when a process matches and 1 when none does; 2 and above are errors.
fn pgrep_verdict(code: Option<i32>) -> Result<bool, String> {
    match code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        Some(code) => Err(format!("app_check_failed: pgrep exited with {code}")),
        None => Err("app_check_failed: pgrep was stopped before it finished".into()),
    }
}

/// Runs a listing command; a program that cannot even start is a failed check, not an empty listing.
fn probe(program: &str, args: &[&str]) -> Result<Listing, String> {
    let output = std::process::Command::new(program).args(args).output().map_err(|e| format!("app_check_failed: could not run {program}: {e}"))?;
    Ok(Listing { code: output.status.code(), stdout: String::from_utf8_lossy(&output.stdout).into(), stderr: String::from_utf8_lossy(&output.stderr).into() })
}

/// A running AuraChat keeps its sync loop and its cache open. When the check itself fails the run is blocked.
fn app_running() -> Result<bool, String> {
    #[cfg(windows)]
    { tasklist_verdict(&probe("tasklist", &["/FI", "IMAGENAME eq aurachat.exe", "/NH"])?) }
    #[cfg(not(windows))]
    { pgrep_verdict(probe("pgrep", &["-x", "aurachat"])?.code) }
}

fn default_config_dir(emulator: bool) -> Result<PathBuf, String> {
    if emulator { return Ok(std::env::temp_dir().join("aurachat-migration-rehearsal")); }
    std::env::var("APPDATA").map(|dir| PathBuf::from(dir).join("dev.aurachat.desktop")).map_err(|_| "config_dir_required".to_string())
}

fn connect(emulator: bool, config_dir: &Path, env: Env) -> Result<(Arc<Firestore>, FirestoreAuth, String), String> {
    let fs = Arc::new(Firestore::new());
    if emulator {
        let uid = env("AURACHAT_MIGRATION_UID").unwrap_or_else(|| "rehearsal".into());
        let auth = FirestoreAuth { project_id: PROJECT.into(), api_key: "emulator".into(), email: String::new(), password: String::new(),
            refresh_token: String::new(), uid: uid.clone() };
        return Ok((fs, auth, uid));
    }
    let auth = crate::config::AppConfig::load(config_dir).firestore_auth();
    if !auth.configured() { return Err("firebase_not_configured".into()); }
    run(fs.id_token(&auth))?;
    let uid = fs.uid().ok_or("login_required")?;
    if env("AURACHAT_MIGRATION_UID").is_some_and(|expected| expected != uid) { return Err("uid_mismatch".into()); }
    Ok((fs, auth, uid))
}

fn to_json<T: serde::Serialize>(value: T) -> Result<Value, String> { serde_json::to_value(value).map_err(|e| e.to_string()) }

/// Checks before anything is read or written: the confirmations, then (writes outside the emulator only) that
/// AuraChat is closed on this computer. A failed check is a refusal, never a pass.
fn preconditions(op: Op, emulator: bool, env: Env, app: &dyn Fn() -> Result<bool, String>) -> Result<(), String> {
    gate_start(op, emulator, env)?;
    if op.writes() && !emulator && app()? { return Err("app_running".into()); }
    Ok(())
}

/// One operation of the script, with the same engine calls as the Tauri commands.
fn operate(op: Op, env: Env) -> Result<Value, String> {
    let emulator = emulator_mode()?;
    preconditions(op, emulator, env, &app_running)?;
    let config_dir = match env("AURACHAT_MIGRATION_CONFIG_DIR") { Some(dir) => PathBuf::from(dir), None => default_config_dir(emulator)? };
    let backups = config_dir.join("migration-backups");
    let named = env("AURACHAT_MIGRATION_BACKUP");
    if op.local_only() {
        let uid = env("AURACHAT_MIGRATION_UID").unwrap_or_else(|| "rehearsal".into());
        return match op {
            Op::ListBackups => to_json(list_backups(&backups, &uid)),
            _ => to_json(verify_backup(&backup_for(&backups, &uid, named)?, &uid)?),
        };
    }
    let (fs, auth, uid) = connect(emulator, &config_dir, env)?;
    gate_uid(op, emulator, env, &uid)?;
    let device = crate::companion::identity().0;
    run(async {
        match op {
            Op::Status => to_json(status(&fs, &auth, &uid).await?),
            Op::Preflight => to_json(preflight(&fs, &auth, &uid, &backups, Some(&device)).await?),
            Op::Migrate => to_json(migrate(&fs, &auth, &uid, &backups).await?),
            Op::VerifyDownload => to_json(verify_download(&fs, &auth, &uid).await?),
            Op::RollbackPreview => to_json(rollback_preview(&fs, &auth, &uid, &backup_for(&backups, &uid, named)?).await?),
            Op::Rollback => {
                let path = backup_for(&backups, &uid, named)?;
                let done = rollback(&fs, &auth, &uid, &path, flag(env, "AURACHAT_MIGRATION_ACCEPT_LOSS")).await?;
                forget_sync(&*Store::new(&config_dir).db(&uid)?)?;
                to_json(done)
            }
            Op::ListBackups | Op::VerifyBackup => unreachable!("local operations return above"),
        }
    })
}

/// What a computer that signs in now downloads, compared with the account: the same pull as the product.
#[derive(Debug, Clone, serde::Serialize)]
pub(super) struct Download { pub(super) projects: usize, pub(super) conversations: usize, pub(super) messages: usize, pub(super) mismatches: Vec<String> }

async fn pull_into_memory(fs: &Firestore, auth: &FirestoreAuth, uid: &str) -> Result<Store, String> {
    let store = Store::memory(uid);
    let db = store.db(uid)?;
    let pass = Pass { fs, auth, uid, db: &db, device: "verify-download".into(), running: Box::new(|| HashSet::new()), emit: Box::new(|_, _| {}) };
    crate::sync::pull(&pass, true).await?;
    Ok(store)
}

/// Read-only: downloads the account into a throwaway cache and checks that every live chat arrives with all
/// the messages its document counts. Chats without `synced_at` (never migrated) are not part of a v3 account.
/// Any mismatch is an error that carries the whole report, so a caller can never read a failed check as a pass.
pub(super) async fn verify_download(fs: &Firestore, auth: &FirestoreAuth, uid: &str) -> Result<Download, String> {
    let report = download_report(fs, auth, uid).await?;
    if report.mismatches.is_empty() { return Ok(report); }
    Err(format!("download_verification_failed: {}", serde_json::to_string(&report).map_err(|e| e.to_string())?))
}

async fn download_report(fs: &Firestore, auth: &FirestoreAuth, uid: &str) -> Result<Download, String> {
    let remote = export(fs, auth, uid).await?;
    let live = |fields: &Fields| fields.contains_key("synced_at") && fields.get("deleted_at").is_none_or(Value::is_null);
    let chats: BTreeMap<String, Fields> = collection_fields(uid, &remote, "conversations")?.into_iter().filter(|(_, f)| live(f)).collect();
    let projects = collection_fields(uid, &remote, "projects")?.values().filter(|f| live(f)).count();
    let store = pull_into_memory(fs, auth, uid).await?;
    let tree = store.load_tree(uid)?;
    let mut mismatches = vec![];
    if tree.projects.len() != projects { mismatches.push(format!("projects: {} downloaded, {projects} on the account", tree.projects.len())); }
    if tree.conversations_all().count() != chats.len() {
        mismatches.push(format!("chats: {} downloaded, {} on the account", tree.conversations_all().count(), chats.len()));
    }
    let mut messages = 0;
    for (id, fields) in &chats {
        let Some(chat) = tree.find_conversation(id) else { mismatches.push(format!("chat {id} was not downloaded")); continue };
        if fields.get("title").and_then(Value::as_str) != Some(chat.title.as_str()) { mismatches.push(format!("chat {id}: the title differs")); }
        let loaded = store.load_conversation(uid, id)?;
        let expected = fields.get("message_count").and_then(Value::as_i64).unwrap_or(0) as usize;
        if loaded.messages.len() != expected { mismatches.push(format!("chat {id}: {} messages downloaded, {expected} on the account", loaded.messages.len())); }
        messages += loaded.messages.len();
    }
    Ok(Download { projects: tree.projects.len(), conversations: tree.conversations_all().count(), messages, mismatches })
}

// --- emulator rehearsal ---------------------------------------------------------------------------

struct Rig { fs: Arc<Firestore>, auth: FirestoreAuth, uid: String, dir: PathBuf }

impl Rig {
    fn new(uid: &str) -> Rig {
        let dir = std::env::temp_dir().join(format!("aurachat-rehearsal-{}-{uid}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let auth = FirestoreAuth { project_id: PROJECT.into(), api_key: "emulator".into(), email: String::new(), password: String::new(),
            refresh_token: String::new(), uid: uid.into() };
        Rig { fs: Arc::new(Firestore::new()), auth, uid: uid.into(), dir }
    }

    fn at(&self, rest: &str) -> String { if rest.is_empty() { format!("users/{}", self.uid) } else { format!("users/{}/{rest}", self.uid) } }
}

impl Drop for Rig {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); }
}

fn set_token(token: Option<String>) {
    match token { Some(token) => std::env::set_var(TOKEN, token), None => std::env::remove_var(TOKEN) }
}

/// A Firebase ID token the emulator accepts without a signature: the rules see `request.auth.uid == uid`.
fn jwt(uid: &str) -> String {
    let part = |value: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string());
    let now = crate::data::now_millis() as i64 / 1000;
    format!("{}.{}.", part(json!({"alg":"none","kid":"fake-kid"})), part(json!({"iss":format!("https://securetoken.google.com/{PROJECT}"),
        "aud":PROJECT,"iat":now,"exp":now + 3600,"auth_time":now,"user_id":uid,"sub":uid,"firebase":{"identities":{},"sign_in_provider":"custom"}})))
}

fn emulator_url(path: &str) -> String {
    format!("http://{}/emulator/v1/projects/{PROJECT}{path}", firestore::emulator_host().expect("FIRESTORE_EMULATOR_HOST").trim())
}

fn load_rules() {
    let rules = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../firestore.rules")).expect("firestore.rules");
    let body = json!({"rules":{"files":[{"name":"firestore.rules","content":rules}]}});
    let response = run(reqwest::Client::new().put(emulator_url(":securityRules")).json(&body).send()).expect("emulator");
    assert!(response.status().is_success(), "the emulator refused firestore.rules: {}", response.status());
}

fn clear_data() {
    let response = run(reqwest::Client::new().delete(emulator_url("/databases/(default)/documents")).send()).expect("emulator");
    assert!(response.status().is_success(), "the emulator could not be cleared: {}", response.status());
}

/// Every document of the account with its raw fields, read as the admin so that the rules never hide anything.
fn snapshot(rig: &Rig) -> BTreeMap<String, Value> {
    let held = std::env::var(TOKEN).ok();
    set_token(None);
    let documents = run(export(&rig.fs, &rig.auth, &rig.uid));
    set_token(held);
    documents.expect("snapshot").into_iter().map(|d| (d["path"].as_str().unwrap().to_string(), d["fields"].clone())).collect()
}

fn fields_in(snapshot: &BTreeMap<String, Value>, path: &str) -> Fields {
    fields_of(&json!({"fields":snapshot.get(path).unwrap_or_else(|| panic!("{path} is missing"))})).unwrap()
}

/// A v2 account as the first release wrote it, plus the relay documents a real account carries.
fn seed(rig: &Rig) {
    set_token(None);
    let now = crate::data::now_millis() as i64;
    let put = |path: String, fields: Value| firestore::update_write(&rig.auth, &path, &fields, None).unwrap();
    let mut writes = vec![put(rig.at(""), json!({"tree":standard_tree(),"config":{"theme":"dark"}}))];
    for (id, messages, extra) in [("a", messages_a(), json!({"usage":{"input_tokens":10}})), ("b", messages_b(), json!({})), ("d", messages_d(), json!({}))] {
        let mut doc = json!({"title":id,"type":"chat","created_at":1,"updated_at":2,"message_count":messages.len(),"context_tokens":0});
        doc.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap());
        writes.push(put(rig.at(&format!("conversations/{id}")), doc));
        for (i, message) in messages.iter().enumerate() {
            writes.extend(run(rig.fs.replace_message_writes(&rig.auth, &rig.at(&format!("conversations/{id}")), i, message)).unwrap());
        }
    }
    for (path, fields) in [("devices/pc", json!({"last_seen":now})), ("devices/phone", json!({"last_seen":now})), ("devices/phone/questions/q1", json!({"text":"ok?"})),
        ("notifications/n1", json!({"title":"fatto"})), ("notifications/n1/deliveries/d1", json!({"ok":true})), ("phones/ph1", json!({"token":"fake-token"})),
        ("companion/state", json!({"projects":[{"id":"p"}]}))] {
        writes.push(put(rig.at(path), fields));
    }
    run(commit_all(&rig.fs, &rig.auth, writes)).unwrap();
}

const RELAY: [&str; 6] = ["devices/pc", "devices/phone", "devices/phone/questions/q1", "notifications/n1", "notifications/n1/deliveries/d1", "phones/ph1"];

fn values(messages: Vec<ChatMessage>) -> Vec<Value> { messages.iter().map(|m| serde_json::to_value(m).unwrap()).collect() }

fn layout(store: &Store, uid: &str) -> (Vec<(Option<String>, String, String)>, BTreeMap<String, Vec<Value>>) {
    let tree = store.load_tree(uid).unwrap();
    let mut layout: Vec<(Option<String>, String, String)> = tree.projects.iter()
        .flat_map(|p| p.conversations.iter().map(move |c| (Some(p.id.clone()), c.id.clone(), c.title.clone())))
        .chain(tree.conversations.iter().map(|c| (None, c.id.clone(), c.title.clone()))).collect();
    layout.sort();
    let messages = layout.iter().map(|(_, id, _)| (id.clone(), values(store.load_conversation(uid, id).unwrap().messages))).collect();
    (layout, messages)
}

/// What every computer must download from the migrated seed account.
fn expected_download() -> (Vec<(Option<String>, String, String)>, BTreeMap<String, Vec<Value>>) {
    (vec![(None, "b".into(), "Beta".into()), (None, "c".into(), "Senza documento".into()), (None, "d".into(), "Grande".into()), (Some("p".into()), "a".into(), "Alfa".into())],
        BTreeMap::from([("a".to_string(), values(messages_a())), ("b".to_string(), values(messages_b())), ("c".to_string(), vec![]), ("d".to_string(), values(messages_d()))]))
}

fn downloaded(rig: &Rig) -> (Vec<(Option<String>, String, String)>, BTreeMap<String, Vec<Value>>) {
    layout(&run(pull_into_memory(&rig.fs, &rig.auth, &rig.uid)).unwrap(), &rig.uid)
}

fn schema(rig: &Rig) -> String { run(status(&rig.fs, &rig.auth, &rig.uid)).unwrap().schema }

/// Changes only `message_count` of a chat, as the admin, to make the account disagree with its own messages.
fn set_message_count(rig: &Rig, id: &str, count: i64) {
    let held = std::env::var(TOKEN).ok();
    set_token(None);
    let mut write = firestore::update_write(&rig.auth, &rig.at(&format!("conversations/{id}")), &json!({"message_count":count}), None).unwrap();
    write["updateMask"] = json!({"fieldPaths":["message_count"]});
    let done = run(commit_all(&rig.fs, &rig.auth, vec![write]));
    set_token(held);
    done.unwrap();
}

/// The whole cycle on one account. `enforced` signs in as the user, so the rules judge every call.
fn cycle(uid: &str, enforced: bool) {
    let who = if enforced { "user with rules" } else { "admin" };
    let rig = Rig::new(uid);
    seed(&rig);
    let original = snapshot(&rig);
    set_token(enforced.then(|| jwt(uid)));

    // 1. Preflight reads everything and writes nothing.
    let plan = run(preflight(&rig.fs, &rig.auth, uid, &rig.dir, Some("pc"))).unwrap_or_else(|e| panic!("{who}: preflight: {e}"));
    assert!(plan.ready, "{who}: {:?}", plan.blockers);
    assert_eq!((plan.schema.as_str(), plan.projects, plan.conversations, plan.messages, plan.parts), ("v2", 1, 4, 7, 2), "{who}");
    assert_eq!(plan.active_devices, 1, "{who}");
    assert_eq!(snapshot(&rig), original, "{who}: a preflight wrote");
    assert!(!rig.dir.exists(), "{who}: a preflight must not create the backup folder");
    assert_eq!(schema(&rig), "v2");

    // 2. Migration: pristine backup, v3 marker, relay documents untouched, messages untouched.
    let done = run(migrate(&rig.fs, &rig.auth, uid, &rig.dir)).unwrap_or_else(|e| panic!("{who}: migrate: {e}"));
    assert!(done.pristine && done.warnings.is_empty(), "{who}: {:?}", done.warnings);
    assert_eq!((done.projects, done.conversations), (1, 4), "{who}");
    let report = verify_backup(Path::new(&done.backup), uid).unwrap();
    assert_eq!((report.pristine, report.messages, report.parts), (Some(true), 7, 2), "{who}");
    assert_eq!(schema(&rig), "v3");
    let migrated = snapshot(&rig);
    for (path, fields) in &original {
        if path.contains("/messages/") || path.contains("/parts/") { assert_eq!(migrated.get(path), Some(fields), "{who}: {path} must not change"); }
    }
    for path in RELAY { assert_eq!(migrated.get(&rig.at(path)), original.get(&rig.at(path)), "{who}: {path}"); }
    assert!(!migrated.contains_key(&rig.at("companion/state")), "{who}: the old phone copy is deleted");

    // 3. A fresh computer downloads exactly the seed, attachments and chunked message included.
    let check = run(verify_download(&rig.fs, &rig.auth, uid)).unwrap();
    assert!(check.mismatches.is_empty(), "{who}: {:?}", check.mismatches);
    assert_eq!((check.projects, check.conversations, check.messages), (1, 4, 7), "{who}");
    assert_eq!(downloaded(&rig), expected_download(), "{who}");

    // 4. The preview writes nothing and says the rollback is lossless.
    let preview = run(rollback_preview(&rig.fs, &rig.auth, uid, Path::new(&done.backup))).unwrap();
    assert!(!preview.executed && preview.lossless, "{who}: {:?}", preview.drift);
    assert_eq!(snapshot(&rig), migrated, "{who}: a preview wrote");

    // 5. Rollback gives the original account back, byte for byte, and cannot run twice.
    let back = run(rollback(&rig.fs, &rig.auth, uid, Path::new(&done.backup), false)).unwrap_or_else(|e| panic!("{who}: rollback: {e}"));
    assert!(back.executed && back.lossless, "{who}: {:?}", back.drift);
    assert_eq!(snapshot(&rig), original, "{who}: the account is back");
    assert_eq!(schema(&rig), "v2");
    assert_eq!(run(rollback(&rig.fs, &rig.auth, uid, Path::new(&done.backup), false)).unwrap_err(), "not_migrated");

    // 6. The cycle can start again and gives the same account.
    run(migrate(&rig.fs, &rig.auth, uid, &rig.dir)).unwrap_or_else(|e| panic!("{who}: second migrate: {e}"));
    assert_eq!(list_backups(&rig.dir, uid).len(), 2, "{who}");
    assert_eq!(downloaded(&rig), expected_download(), "{who}");

    // 7. A v3 computer works: it downloads, edits and pushes through the product's own sync code.
    let computer = Store::memory(uid);
    let db = computer.db(uid).unwrap();
    let pass = || Pass { fs: &rig.fs, auth: &rig.auth, uid, db: &db, device: "B".into(), running: Box::new(|| HashSet::new()), emit: Box::new(|_, _| {}) };
    run(crate::sync::pull(&pass(), true)).unwrap();
    db.set_meta("sync_ready", "1").unwrap();
    let tree = computer.load_tree(uid).unwrap();
    let mut chat = computer.load_conversation(uid, "a").unwrap();
    chat.messages.push(text("user", "scritto in v3"));
    computer.save_conversation(uid, &chat, &tree).unwrap();
    computer.edit_conversation(uid, "b", |c| c.title = "Beta v3".into()).unwrap();
    let mut tree = computer.load_tree(uid).unwrap();
    tree.conversations.insert(0, Conversation::new("n", "Nuova"));
    let tree = computer.save_tree(uid, &tree).unwrap();
    let mut fresh = computer.load_conversation(uid, "n").unwrap();
    fresh.messages = vec![text("user", "nuova")];
    computer.save_conversation(uid, &fresh, &tree).unwrap();
    let pushed = run(crate::sync::push(&pass())).unwrap();
    let refused: Vec<String> = db.read(|c| { let mut s = c.prepare("SELECT key || ' ' || coalesce(last_error,'') FROM outbox")?; let r = s.query_map([], |r| r.get(0))?; r.collect() }).unwrap();
    assert!(pushed >= 1 && refused.is_empty(), "{who}: v3 writes were refused: {refused:?}");
    let in_v3 = snapshot(&rig);
    assert_eq!(fields_in(&in_v3, &rig.at("conversations/a"))["message_count"], 4, "{who}");
    assert_eq!(fields_in(&in_v3, &rig.at("conversations/b"))["title"], "Beta v3", "{who}");
    assert!(in_v3.contains_key(&rig.at("conversations/n")), "{who}");

    // 8. A rollback now would lose those writes: previewed, refused, and only done on explicit consent.
    let backup = default_backup(&rig.dir, uid).unwrap();
    let preview = run(rollback_preview(&rig.fs, &rig.auth, uid, &backup)).unwrap();
    assert!(!preview.lossless && preview.drift.total > 0, "{who}: {:?}", preview.drift);
    let refusal = run(rollback(&rig.fs, &rig.auth, uid, &backup, false)).unwrap_err();
    assert!(refusal.starts_with("rollback_has_v3_writes"), "{who}: {refusal}");
    assert_eq!(snapshot(&rig), in_v3, "{who}: a refused rollback wrote");
    let back = run(rollback(&rig.fs, &rig.auth, uid, &backup, true)).unwrap_or_else(|e| panic!("{who}: lossy rollback: {e}"));
    assert!(back.executed && !back.lossless && back.tombstoned == 1, "{who}: {:?}", back.drift);
    assert_eq!(schema(&rig), "v2");
    let restored = snapshot(&rig);
    assert_eq!(fields_in(&restored, &rig.at("conversations/b"))["title"], fields_in(&original, &rig.at("conversations/b"))["title"], "{who}: the v2 title is back");
    assert_eq!(fields_in(&restored, &rig.at("conversations/a"))["message_count"], 4, "{who}: the message written in v3 is kept");
    assert!(restored.contains_key(&rig.at("conversations/a/messages/m000000000003")), "{who}");
    assert!(!fields_in(&restored, &rig.at("conversations/n"))["deleted_at"].is_null(), "{who}: the chat made in v3 is tombstoned");
    assert!(!restored.keys().any(|p| p.starts_with(&rig.at("projects/"))), "{who}: v3 projects are gone");
    println!("REHEARSAL {who}: ok, lossy rollback drift {}", back.drift.summary());
}

/// Two computers migrate the same account at once, each with its own backup folder.
fn race(uid: &str, round: usize) {
    let rig = Rig::new(uid);
    seed(&rig);
    let original = snapshot(&rig);
    set_token(Some(jwt(uid)));
    let runs: Vec<_> = (0..2).map(|n| {
        let (fs, auth, uid, dir) = (Arc::new(Firestore::new()), rig.auth.clone(), uid.to_string(), rig.dir.join(format!("pc{n}")));
        tauri::async_runtime::spawn(async move { migrate(&fs, &auth, &uid, &dir).await })
    }).collect();
    let results: Vec<Result<Outcome, String>> = runs.into_iter().map(|r| run(r).unwrap()).collect();
    let wins = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(wins, 1, "round {round}: {results:?}");
    for lost in results.iter().filter_map(|r| r.as_ref().err()) {
        assert!(matches!(lost.as_str(), "migration_tree_changed" | "already_migrated"), "round {round}: the losing run ended with {lost}");
    }
    assert_eq!(schema(&rig), "v3", "round {round}");
    // At least the first computer to read the account holds its original state.
    let pristine: Vec<PathBuf> = (0..2).filter_map(|n| default_backup(&rig.dir.join(format!("pc{n}")), uid))
        .filter(|path| verify_backup(path, uid).is_ok_and(|r| r.pristine == Some(true))).collect();
    assert!(!pristine.is_empty(), "round {round}: no pristine backup");
    let preview = run(rollback_preview(&rig.fs, &rig.auth, uid, &pristine[0])).unwrap();
    assert!(preview.lossless, "round {round}: {:?}", preview.drift);
    run(rollback(&rig.fs, &rig.auth, uid, &pristine[0], false)).unwrap();
    assert_eq!(snapshot(&rig), original, "round {round}: the account is back after the race");
    println!("REHEARSAL race {round}: one winner, losers {:?}, {} pristine backup(s)", results.iter().filter_map(|r| r.as_ref().err()).collect::<Vec<_>>(), pristine.len());
}

/// Another user cannot read, check or migrate the account.
fn isolation(uid: &str) {
    let rig = Rig::new(uid);
    seed(&rig);
    let original = snapshot(&rig);
    set_token(Some(jwt("intruder")));
    let attempts = [run(status(&rig.fs, &rig.auth, uid)).map(|_| ()), run(preflight(&rig.fs, &rig.auth, uid, &rig.dir, None)).map(|_| ()),
        run(migrate(&rig.fs, &rig.auth, uid, &rig.dir)).map(|_| ())];
    for attempt in attempts {
        let error = attempt.unwrap_err();
        assert!(error.contains("403") || error.contains("PERMISSION_DENIED"), "{error}");
    }
    assert_eq!(snapshot(&rig), original);
    assert!(list_backups(&rig.dir, uid).is_empty());
    println!("REHEARSAL isolation: ok");
}

/// The operations of `migration-v3.ps1` one after the other, as the user signed in with the rules enforced.
fn operations(uid: &str) {
    fn op(name: &str, pairs: &[(&str, &str)]) -> Result<Value, String> { operate(Op::parse(name)?, &vars(pairs)) }
    let rig = Rig::new(uid);
    seed(&rig);
    let original = snapshot(&rig);
    set_token(Some(jwt(uid)));
    let config = rig.dir.join("config");
    let config_dir = config.display().to_string();
    let base = [("AURACHAT_MIGRATION_UID", uid), ("AURACHAT_MIGRATION_CONFIG_DIR", config_dir.as_str())];

    assert_eq!(op("status", &base).unwrap()["schema"], "v2");
    let plan = op("preflight", &base).unwrap();
    assert_eq!((plan["ready"].as_bool(), plan["schema"].as_str()), (Some(true), Some("v2")), "{plan}");
    assert_eq!(snapshot(&rig), original, "a preflight wrote");
    assert!(!config.join("migration-backups").exists(), "a preflight must not create the backup folder");
    assert_eq!(op("list-backups", &base).unwrap(), json!([]));

    let done = op("migrate", &base).unwrap();
    assert_eq!((done["pristine"].as_bool(), done["conversations"].as_u64()), (Some(true), Some(4)), "{done}");
    let name = Path::new(done["backup"].as_str().unwrap()).file_name().unwrap().to_str().unwrap().to_string();
    assert_eq!(op("status", &base).unwrap()["schema"], "v3");
    let check = op("verify-download", &base).unwrap();
    assert_eq!(check["mismatches"], json!([]), "{check}");
    assert_eq!(check["messages"], 7);

    // A download that does not match the account is an error that keeps the details, so the script exits non-zero.
    set_message_count(&rig, "b", 3);
    let failed = op("verify-download", &base).unwrap_err();
    assert!(failed.starts_with("download_verification_failed: "), "{failed}");
    assert!(failed.contains("chats: 3 downloaded, 4 on the account") && failed.contains("chat b was not downloaded"), "{failed}");
    set_message_count(&rig, "b", 2);
    assert_eq!(op("verify-download", &base).unwrap()["mismatches"], json!([]));
    assert_eq!(op("list-backups", &base).unwrap().as_array().map(Vec::len), Some(1));
    let named = [base[0], base[1], ("AURACHAT_MIGRATION_BACKUP", name.as_str())];
    assert_eq!(op("verify-backup", &named).unwrap()["pristine"], true);
    let preview = op("rollback-preview", &named).unwrap();
    assert_eq!((preview["executed"].as_bool(), preview["lossless"].as_bool()), (Some(false), Some(true)), "{preview}");

    // The cache of this computer says it is in sync; a rollback makes the next v3 start download everything again.
    Store::new(&config).db(uid).unwrap().set_meta("sync_ready", "1").unwrap();
    let outside = [base[0], base[1], ("AURACHAT_MIGRATION_BACKUP", "../history-v2-x-1.json")];
    assert_eq!(op("rollback", &outside).unwrap_err(), "invalid_backup");
    assert_eq!(op("status", &base).unwrap()["schema"], "v3", "a refused rollback changed nothing");
    let back = op("rollback", &named).unwrap();
    assert_eq!((back["executed"].as_bool(), back["lossless"].as_bool()), (Some(true), Some(true)), "{back}");
    assert_eq!(snapshot(&rig), original, "the account is back");
    assert_eq!(Store::new(&config).db(uid).unwrap().meta("sync_ready").unwrap(), None);
    assert_eq!(op("rollback", &named).unwrap_err(), "not_migrated");
    println!("REHEARSAL operations: ok");
}

#[test]
#[ignore = "needs the Firestore emulator: scripts/migration-v3.ps1 rehearse"]
fn emulator_rehearsal() {
    assert!(emulator_mode().unwrap(), "FIRESTORE_EMULATOR_HOST must name the local emulator");
    load_rules();
    clear_data();
    cycle("rh-admin", false);
    cycle("rh-user", true);
    for round in 0..3 { race(&format!("rh-race-{round}"), round); }
    isolation("rh-iso");
    operations("rh-ops");
    set_token(None);
}

#[test]
#[ignore = "run by scripts/migration-v3.ps1"]
fn operation() {
    let result = Op::parse(&process_env("AURACHAT_MIGRATION_OP").unwrap_or_default()).and_then(|op| operate(op, &process_env));
    match result {
        Ok(value) => println!("AURACHAT-MIGRATION RESULT {value}"),
        Err(code) => { println!("AURACHAT-MIGRATION ERROR {}", code.replace('\n', " ")); panic!("{code}"); }
    }
}

// --- checks that need no emulator --------------------------------------------------------------------

fn vars<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name: &str| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
}

#[test]
fn the_real_account_needs_every_confirmation() {
    let err = |result: Result<(), String>| result.unwrap_err();
    assert_eq!(err(gate_start(Op::Status, false, &vars(&[]))), "real_account_not_allowed");
    assert_eq!(err(gate_start(Op::Preflight, false, &vars(&[("AURACHAT_MIGRATION_EXECUTE", "1")]))), "real_account_not_allowed");
    assert_eq!(gate_start(Op::Preflight, false, &vars(&[("AURACHAT_MIGRATION_ALLOW_REAL", "1")])), Ok(()));
    for op in [Op::Migrate, Op::Rollback] {
        assert_eq!(err(gate_start(op, false, &vars(&[]))), "real_account_not_allowed");
        assert_eq!(err(gate_start(op, false, &vars(&[("AURACHAT_MIGRATION_ALLOW_REAL", "1")]))), "execute_not_confirmed");
        assert_eq!(err(gate_start(op, false, &vars(&[("AURACHAT_MIGRATION_ALLOW_REAL", "1"), ("AURACHAT_MIGRATION_EXECUTE", "yes")]))), "execute_not_confirmed");
        assert_eq!(gate_start(op, false, &vars(&[("AURACHAT_MIGRATION_ALLOW_REAL", "1"), ("AURACHAT_MIGRATION_EXECUTE", "1")])), Ok(()));
        assert_eq!(gate_start(op, true, &vars(&[])), Ok(()), "the emulator needs no confirmation");
        assert_eq!(err(gate_uid(op, false, &vars(&[]), "u1")), "uid_not_confirmed");
        assert_eq!(err(gate_uid(op, false, &vars(&[("AURACHAT_MIGRATION_CONFIRM_UID", "u2")]), "u1")), "uid_not_confirmed");
        assert_eq!(gate_uid(op, false, &vars(&[("AURACHAT_MIGRATION_CONFIRM_UID", "u1")]), "u1"), Ok(()));
    }
    assert_eq!(gate_uid(Op::Status, false, &vars(&[]), "u1"), Ok(()), "reading needs no account confirmation");
    // Files of this computer never reach the network, but they must name the account they belong to.
    assert_eq!(err(gate_start(Op::ListBackups, false, &vars(&[]))), "uid_required");
    assert_eq!(gate_start(Op::VerifyBackup, false, &vars(&[("AURACHAT_MIGRATION_UID", "u1")])), Ok(()));
}

fn listing(code: Option<i32>, stdout: &str, stderr: &str) -> Listing { Listing { code, stdout: stdout.into(), stderr: stderr.into() } }

#[test]
fn a_failed_process_check_is_never_read_as_the_app_being_closed() {
    let running = "aurachat.exe                 4242 Console                    1    120.000 KB";
    assert_eq!(tasklist_verdict(&listing(Some(0), running, "")), Ok(true));
    assert_eq!(tasklist_verdict(&listing(Some(0), &running.to_uppercase(), "")), Ok(true));
    assert_eq!(tasklist_verdict(&listing(Some(0), "INFO: No tasks are running which match the specified criteria.", "")), Ok(false));
    // The failures the old check turned into "closed": an error status with an empty stdout, silence, no status.
    let rejected = tasklist_verdict(&listing(Some(1), "", "ERROR: Invalid argument/option - 'FOO'.")).unwrap_err();
    assert!(rejected.starts_with("app_check_failed: ") && rejected.contains("exited with 1") && rejected.contains("Invalid argument"), "{rejected}");
    assert!(tasklist_verdict(&listing(Some(0), "  \r\n", "")).unwrap_err().starts_with("app_check_failed"));
    assert!(tasklist_verdict(&listing(None, "", "")).unwrap_err().starts_with("app_check_failed"));
    assert!(tasklist_verdict(&listing(Some(1), running, "")).is_err(), "an error status wins over the text");

    assert_eq!(pgrep_verdict(Some(0)), Ok(true));
    assert_eq!(pgrep_verdict(Some(1)), Ok(false), "pgrep exits 1 when no process matches");
    for bad in [Some(2), Some(3), Some(127), None] {
        assert!(pgrep_verdict(bad).unwrap_err().starts_with("app_check_failed: pgrep"), "{bad:?}");
    }
}

#[test]
fn the_process_listing_reports_a_command_that_fails_or_cannot_start() {
    let missing = probe("aurachat-no-such-program-4f1c", &[]).err().expect("a missing program is an error");
    assert!(missing.starts_with("app_check_failed: could not run aurachat-no-such-program-4f1c"), "{missing}");
    #[cfg(windows)]
    let failing = probe("cmd", &["/C", "exit 5"]).unwrap();
    #[cfg(not(windows))]
    let failing = probe("sh", &["-c", "exit 5"]).unwrap();
    assert_eq!(failing.code, Some(5));
    assert!(tasklist_verdict(&failing).unwrap_err().contains("exited with 5"));
    assert!(pgrep_verdict(failing.code).is_err());
}

#[cfg(windows)]
#[test]
fn tasklist_itself_rejecting_its_filter_blocks_instead_of_passing() {
    let rejected = probe("tasklist", &["/FI", "NO_SUCH_FIELD eq x", "/NH"]).unwrap();
    assert_ne!(rejected.code, Some(0), "tasklist reports a bad filter with a failing status");
    assert!(rejected.stdout.trim().is_empty(), "and prints nothing on stdout, which the old check read as 'not running'");
    assert!(tasklist_verdict(&rejected).unwrap_err().starts_with("app_check_failed: tasklist exited with"));
    assert!(app_running().is_ok(), "the real check works on this computer");
}

#[test]
fn a_write_outside_the_emulator_needs_a_successful_closed_check() {
    let closed = || Ok(false);
    let open = || Ok(true);
    let broken = || Err("app_check_failed: tasklist exited with 1".to_string());
    let unreachable = || -> Result<bool, String> { panic!("the process check must not run") };
    let real = vars(&[("AURACHAT_MIGRATION_ALLOW_REAL", "1"), ("AURACHAT_MIGRATION_EXECUTE", "1")]);
    for op in [Op::Migrate, Op::Rollback] {
        assert_eq!(preconditions(op, false, &real, &closed), Ok(()));
        assert_eq!(preconditions(op, false, &real, &open), Err("app_running".into()));
        assert_eq!(preconditions(op, false, &real, &broken), Err("app_check_failed: tasklist exited with 1".into()), "a failed check blocks the write");
        assert_eq!(preconditions(op, false, &vars(&[]), &unreachable), Err("real_account_not_allowed".into()), "the confirmations come first");
        assert_eq!(preconditions(op, true, &vars(&[]), &unreachable), Ok(()), "the emulator never looks at the real app");
    }
    for op in [Op::Status, Op::Preflight, Op::VerifyDownload, Op::RollbackPreview] {
        assert_eq!(preconditions(op, false, &vars(&[("AURACHAT_MIGRATION_ALLOW_REAL", "1")]), &unreachable), Ok(()), "reading does not need the app closed");
    }
}

#[test]
fn operations_and_hosts_are_parsed_strictly() {
    assert_eq!(Op::parse("rollback-preview"), Ok(Op::RollbackPreview));
    assert!(Op::parse("rollback-now").unwrap_err().starts_with("unknown_operation"));
    assert!(Op::parse("").is_err());
    assert!(Op::Migrate.writes() && Op::Rollback.writes() && !Op::RollbackPreview.writes() && !Op::VerifyDownload.writes());
    for host in ["127.0.0.1:8186", "localhost:8080", "[::1]:8186"] { assert!(local_host(host), "{host}"); }
    for host in ["firestore.googleapis.com:443", "10.0.0.5:8186", "127.0.0.1.example.com:80", "localhost.example.com:80"] { assert!(!local_host(host), "{host}"); }
}

#[test]
fn a_rollback_can_only_name_a_backup_of_the_backup_folder() {
    let dir = std::env::temp_dir().join(format!("aurachat-backup-names-{}", std::process::id()));
    let name = "history-v2-u-5.json";
    assert_eq!(backup_for(&dir, "u", Some(name.into())).unwrap(), dir.join(name));
    assert_eq!(backup_for(&dir, "u", Some(dir.join(name).display().to_string())).unwrap(), dir.join(name));
    assert_eq!(backup_for(&dir, "u", None).unwrap_err(), "no_backup");
    for outside in ["../history-v2-u-5.json", "sub/history-v2-u-5.json", "C:\\Windows\\win.ini", "/etc/passwd", ".."] {
        assert_eq!(backup_for(&dir, "u", Some(outside.into())).unwrap_err(), "invalid_backup", "{outside}");
    }
}

#[test]
fn forgetting_the_sync_makes_the_next_start_download_everything() {
    let db = crate::localdb::LocalDb::memory().unwrap();
    db.set_meta("sync_ready", "1").unwrap();
    db.set_meta("unrelated", "keep").unwrap();
    db.write(|tx| crate::localdb::sql(tx.execute("INSERT INTO sync_state(key, value) VALUES('cursor', '5')", [])).map(|_| ())).unwrap();
    forget_sync(&db).unwrap();
    assert_eq!(db.meta("sync_ready").unwrap(), None);
    assert_eq!(db.meta("unrelated").unwrap().as_deref(), Some("keep"));
    let rows: i64 = db.read(|c| c.query_row("SELECT count(*) FROM sync_state", [], |r| r.get(0))).unwrap();
    assert_eq!(rows, 0);
}
