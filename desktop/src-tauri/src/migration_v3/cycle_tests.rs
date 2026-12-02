//! The whole v2 -> v3 cycle (preflight, backup, migration, checks, rollback) against the in-memory
//! Firestore, with synthetic accounts only: interruptions, repeated runs, chunked messages and
//! attachments, inconsistent accounts and clients writing while a run is in progress.
//! This is the fake, not an emulator or production: `rehearsal.rs` runs the same cycle on the emulator.
use super::*;
use crate::firestore_fake::{Fake, Hook, HookFuture};
use crate::llm::ChatMessage;
use crate::store::Store;
use crate::sync::{marker, Marker, Pass};
use std::collections::HashSet;
use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};

const UID: &str = "u";
static FOLDERS: AtomicUsize = AtomicUsize::new(0);

fn run<F: std::future::Future>(future: F) -> F::Output { tauri::async_runtime::block_on(future) }

fn auth() -> FirestoreAuth {
    FirestoreAuth { project_id: "proj".into(), api_key: "k".into(), email: String::new(), password: String::new(), refresh_token: String::new(), uid: UID.into() }
}

pub(super) fn msg(value: Value) -> ChatMessage { serde_json::from_value(value).unwrap() }
pub(super) fn text(role: &str, content: &str) -> ChatMessage { msg(json!({"role":role,"content":content})) }
fn fails<T: std::fmt::Debug>(result: Result<T, String>) -> String { result.unwrap_err() }

fn hook(mut f: impl FnMut(usize, &[Value]) -> Result<(), String> + Send + 'static) -> Hook {
    Box::new(move |n: usize, writes: &[Value]| -> HookFuture { let result = f(n, writes); Box::pin(async move { result }) })
}

fn patch_write(auth: &FirestoreAuth, path: &str, fields: Value, stamp: bool) -> Value {
    let mask: Vec<String> = fields.as_object().unwrap().keys().cloned().collect();
    let write = firestore::update_write(auth, path, &fields, None).unwrap();
    if stamp { return with_synced_at(write, mask); }
    let mut write = write;
    write["updateMask"] = json!({"fieldPaths":mask});
    write
}

fn is_tree_write(writes: &[Value]) -> bool { writes.len() == 1 && writes[0]["updateMask"]["fieldPaths"] == json!(["tree"]) }

struct World { fake: Arc<Fake>, fs: Firestore, auth: FirestoreAuth, dir: PathBuf }

impl Drop for World {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); }
}

impl World {
    fn new() -> Self {
        let fake = Arc::new(Fake::default());
        let dir = std::env::temp_dir().join(format!("aurachat-cycle-{}-{}", std::process::id(), FOLDERS.fetch_add(1, Ordering::SeqCst)));
        World { fs: Firestore::with_fake(fake.clone()), fake, auth: auth(), dir }
    }

    fn chat_path(id: &str) -> String { format!("users/u/conversations/{id}") }

    fn put(&self, path: &str, fields: Value) {
        self.fake.apply(vec![firestore::update_write(&self.auth, path, &fields, None).unwrap()]).unwrap();
    }

    /// Changes only the named top-level fields; `stamp` also moves `synced_at`, as every v3 write does.
    fn patch(&self, path: &str, fields: Value, stamp: bool) {
        self.fake.apply(vec![patch_write(&self.auth, path, fields, stamp)]).unwrap();
    }

    fn remove(&self, path: &str) {
        self.fake.apply(vec![json!({"delete":firestore::document_name(&self.auth, path)})]).unwrap();
    }

    fn message_writes(&self, id: &str, from: usize, messages: &[ChatMessage]) -> Vec<Value> {
        let mut writes = vec![];
        for (i, message) in messages.iter().enumerate() {
            writes.extend(run(self.fs.replace_message_writes(&self.auth, &Self::chat_path(id), from + i, message)).unwrap());
        }
        writes
    }

    /// A v2 chat document with its messages, written by the same code the product uses.
    fn chat(&self, id: &str, extra: Value, messages: &[ChatMessage]) {
        let mut doc = json!({"title":id,"type":"chat","created_at":1,"updated_at":2,"message_count":messages.len(),"context_tokens":0});
        doc.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
        self.put(&Self::chat_path(id), doc);
        self.fake.apply(self.message_writes(id, 0, messages)).unwrap();
    }

    /// Every document under the account with its raw fields (no update times).
    fn raw(&self) -> BTreeMap<String, Value> {
        run(export(&self.fs, &self.auth, UID)).unwrap().into_iter().map(|d| (d["path"].as_str().unwrap().to_string(), d["fields"].clone())).collect()
    }

    fn doc(&self, path: &str) -> Option<Value> { self.fake.document(&firestore::document_name(&self.auth, path)) }
    fn fields(&self, path: &str) -> Fields { firestore::document_fields(&self.doc(path).unwrap()).unwrap() }
    fn state(&self) -> Marker { run(marker(&self.fs, &self.auth, UID)).unwrap() }
    fn is_v3(&self) -> bool { self.state() == Marker::V3 }
    fn is_v2(&self) -> bool { matches!(self.state(), Marker::Legacy(_)) }
    fn commits(&self) -> usize { self.fake.commits() }

    fn preflight(&self) -> Preflight { run(preflight(&self.fs, &self.auth, UID, &self.dir, Some("pc"))).unwrap() }
    fn migrate(&self) -> Result<Outcome, String> { run(migrate(&self.fs, &self.auth, UID, &self.dir)) }
    fn preview(&self, backup: &str) -> Rollback { run(rollback_preview(&self.fs, &self.auth, UID, Path::new(backup))).unwrap() }
    fn rollback(&self, backup: &str, accept_loss: bool) -> Result<Rollback, String> { run(rollback(&self.fs, &self.auth, UID, Path::new(backup), accept_loss)) }
}

pub(super) fn standard_tree() -> Value {
    json!({"schema_version":2,"project_order":["p"],
        "projects":{"p":{"name":"Progetto","source_folders":[],"source_folders_by_device":{"pc":["C:\\repo"]},"conversation_ids":["a"]}},
        "standalone_conversation_ids":["b","c","d"],
        "conversations":{
            "a":{"title":"Alfa","title_state":"manual","model":"m","created_at":1,"updated_at":2,"context_tokens":3},
            "b":{"title":"Beta","linked_from":"a","created_at":4,"updated_at":5,"context_tokens":0},
            "c":{"title":"Senza documento","created_at":6,"updated_at":7,"context_tokens":0},
            "d":{"title":"Grande","created_at":8,"updated_at":9,"context_tokens":1}}})
}

pub(super) fn messages_a() -> Vec<ChatMessage> {
    vec![text("user", "ciao"), text("assistant", "risposta"),
        msg(json!({"role":"user","content":"guarda","attachments":[
            {"name":"note.txt","content":"testo","mime_type":"text/plain"},
            {"name":"i.png","mime_type":"image/png","data":"aGVsbG8="}]}))]
}

pub(super) fn messages_b() -> Vec<ChatMessage> { vec![text("user", "beta"), text("assistant", "beta risposta")] }

/// The second message is split into `parts/` documents.
pub(super) fn messages_d() -> Vec<ChatMessage> { vec![text("user", "grande"), text("assistant", &"x".repeat(firestore::MAX_MESSAGE_BYTES + 100))] }

/// Project `p` with chat `a` (attachments), standalone `b`, `c` (in the index, no document) and `d` (a chunked
/// message), plus the relay documents of a real account.
fn standard() -> World {
    let w = World::new();
    w.put("users/u", json!({"tree":standard_tree(),"config":{"theme":"dark"}}));
    w.chat("a", json!({"usage":{"input_tokens":10}}), &messages_a());
    w.chat("b", json!({}), &messages_b());
    w.chat("d", json!({}), &messages_d());
    let now = crate::data::now_millis() as i64;
    w.put("users/u/devices/pc", json!({"last_seen":now}));
    w.put("users/u/devices/phone", json!({"last_seen":now}));
    w.put("users/u/devices/phone/questions/q1", json!({"text":"ok?"}));
    w.put("users/u/notifications/n1", json!({"title":"fatto"}));
    w.put("users/u/notifications/n1/deliveries/d1", json!({"ok":true}));
    w.put("users/u/phones/ph1", json!({"token":"fake-token"}));
    w.put("users/u/companion/state", json!({"projects":[{"id":"p"}]}));
    w
}

/// `n` standalone chats without messages, written directly so the account needs several commits.
fn bulk(n: usize) -> World {
    let w = World::new();
    let mut conversations = serde_json::Map::new();
    let mut ids = vec![];
    let mut writes = vec![];
    for i in 0..n {
        let id = format!("x{i:03}");
        conversations.insert(id.clone(), json!({"title":id,"created_at":1,"updated_at":2,"context_tokens":0}));
        writes.push(firestore::update_write(&w.auth, &World::chat_path(&id),
            &json!({"title":id,"type":"chat","created_at":1,"updated_at":2,"message_count":0,"context_tokens":0}), None).unwrap());
        ids.push(id);
    }
    let tree = json!({"schema_version":2,"project_order":["p"],"projects":{"p":{"name":"P","source_folders":[],"conversation_ids":[]}},
        "standalone_conversation_ids":ids,"conversations":conversations});
    writes.push(firestore::update_write(&w.auth, "users/u", &json!({"tree":tree}), None).unwrap());
    w.fake.apply(writes).unwrap();
    w
}

/// What a computer that signs in after the migration downloads: the layout and every message.
fn downloaded(w: &World) -> (Vec<(Option<String>, String, String)>, BTreeMap<String, Vec<Value>>) {
    let store = Store::memory("u");
    let db = store.db("u").unwrap();
    let pass = Pass { fs: &w.fs, auth: &w.auth, uid: "u", db: &db, device: "B".into(), running: Box::new(|| HashSet::new()), emit: Box::new(|_, _| {}) };
    run(crate::sync::pull(&pass, true)).unwrap();
    let tree = store.load_tree("u").unwrap();
    let mut layout: Vec<(Option<String>, String, String)> = tree.projects.iter()
        .flat_map(|p| p.conversations.iter().map(move |c| (Some(p.id.clone()), c.id.clone(), c.title.clone())))
        .chain(tree.conversations.iter().map(|c| (None, c.id.clone(), c.title.clone()))).collect();
    layout.sort();
    let messages = layout.iter().map(|(_, id, _)| {
        let chat = store.load_conversation("u", id).unwrap();
        (id.clone(), chat.messages.iter().map(|m| serde_json::to_value(m).unwrap()).collect())
    }).collect();
    (layout, messages)
}

fn values(messages: Vec<ChatMessage>) -> Vec<Value> { messages.iter().map(|m| serde_json::to_value(m).unwrap()).collect() }

#[test]
fn preflight_reads_the_account_and_writes_nothing() {
    let w = standard();
    let before = w.raw();
    let report = w.preflight();
    assert_eq!(w.commits(), 0);
    assert_eq!(w.raw(), before);
    assert!(!w.dir.exists(), "a preflight must not create the backup folder");
    assert_eq!((report.schema.as_str(), report.ready), ("v2", true));
    assert_eq!((report.projects, report.conversations, report.messages, report.parts), (1, 4, 7, 2));
    // 1 project + 4 chats, then the marker and the phone copy.
    assert_eq!((report.writes, report.commits, report.active_devices), (7, 3, 1));
    assert_eq!((report.collections["chats"], report.collections["devices"], report.collections["notifications"]), (3, 3, 2));
    assert!(report.backup_bytes > 0);
    assert!(report.warnings.iter().any(|x| x.contains("chat c is in the index but has no document")), "{:?}", report.warnings);
    assert!(report.warnings.iter().any(|x| x.contains("1 other device(s) were active")), "{:?}", report.warnings);
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    // The computer running the migration is not "another device".
    assert_eq!(run(preflight(&w.fs, &w.auth, UID, &w.dir, None)).unwrap().active_devices, 2);
    assert_eq!(w.commits(), 0);
}

#[test]
fn the_cycle_restores_the_account_exactly() {
    let w = standard();
    let before = w.raw();
    let plan = w.preflight();
    let done = w.migrate().unwrap();
    assert!(done.pristine);
    assert!(done.warnings.is_empty(), "{:?}", done.warnings);
    assert_eq!((done.projects, done.conversations), (1, 4));
    assert_eq!(w.commits(), plan.commits);
    assert_eq!(std::fs::metadata(&done.backup).unwrap().len(), plan.backup_bytes);

    let report = verify_backup(Path::new(&done.backup), UID).unwrap();
    assert_eq!((report.pristine, report.projects, report.conversations, report.messages, report.parts), (Some(true), 1, 4, 7, 2));
    assert_eq!(default_backup(&w.dir, UID), Some(PathBuf::from(&done.backup)));

    assert!(w.is_v3());
    assert_eq!(run(status(&w.fs, &w.auth, UID)).unwrap().schema, "v3");
    let migrated = w.raw();
    for (path, fields) in &before {
        if path.contains("/messages/") || path.contains("/parts/") { assert_eq!(migrated.get(path), Some(fields), "{path} must not change"); }
    }
    for path in ["users/u/devices/pc", "users/u/devices/phone/questions/q1", "users/u/notifications/n1/deliveries/d1", "users/u/phones/ph1"] {
        assert_eq!(migrated.get(path), before.get(path), "{path}");
    }
    assert_eq!(migrated["users/u"]["config"], before["users/u"]["config"]);
    assert!(!migrated.contains_key("users/u/companion/state"), "the old phone copy is deleted");
    assert_eq!(w.fields("users/u/projects/p")["name"], "Progetto");
    for id in ["a", "b", "c", "d"] { assert!(w.fields(&World::chat_path(id)).contains_key("synced_at"), "{id}"); }
    assert_eq!(w.fields("users/u/conversations/a")["usage"], json!({"input_tokens":10}));
    assert_eq!(w.fields("users/u/conversations/a")["project_id"], "p");
    assert_eq!(w.fields("users/u/conversations/c")["message_count"], 0);

    let commits = w.commits();
    let preview = w.preview(&done.backup);
    assert_eq!(w.commits(), commits, "a preview writes nothing");
    assert_eq!((preview.executed, preview.lossless, preview.writes), (false, true, 7));
    assert_eq!((preview.restored_chats, preview.deleted_projects, preview.deleted_empty_chats, preview.tombstoned), (3, 1, 1, 0));

    let back = w.rollback(&done.backup, false).unwrap();
    assert_eq!((back.executed, back.lossless, back.pristine_backup), (true, true, Some(true)));
    assert_eq!((back.restored_chats, back.deleted_projects, back.deleted_empty_chats, back.tombstoned), (3, 1, 1, 0));
    assert_eq!(w.raw(), before, "the account is back byte for byte");
    assert!(w.is_v2());
    assert_eq!(run(status(&w.fs, &w.auth, UID)).unwrap().schema, "v2");
    assert_eq!(fails(w.rollback(&done.backup, false)), "not_migrated");
    assert_eq!(fails(run(rollback_preview(&w.fs, &w.auth, UID, Path::new(&done.backup)))), "not_migrated");
    assert_eq!(fails(w.migrate().and_then(|_| w.migrate())), "already_migrated");
    assert!(w.is_v3(), "and the cycle can start again");
    assert!(w.preview(&list_backups(&w.dir, UID)[0].path).lossless);
}

#[test]
fn an_interrupted_run_keeps_the_index_and_is_repeated_from_its_first_backup() {
    let w = bulk(450);
    let before = w.raw();
    w.fake.set_hook(hook(|n, _| if n == 2 { Err("offline".into()) } else { Ok(()) }));
    assert_eq!(fails(w.migrate()), "offline");
    w.fake.clear_hook();
    assert_eq!(w.commits(), 2);
    assert!(w.is_v2(), "the marker is written last");
    let first = list_backups(&w.dir, UID);
    assert_eq!(first.len(), 1);

    let report = w.preflight();
    assert!(report.ready);
    assert!(report.warnings.iter().any(|x| x.contains("a previous run left 1 project(s) and 399 chat(s)")), "{:?}", report.warnings);
    assert!(report.warnings.iter().any(|x| x.contains("1 earlier backup(s)")), "{:?}", report.warnings);

    let done = w.migrate().unwrap();
    assert!(!done.pristine);
    assert!(done.warnings.iter().any(|x| x.contains("not the original v2 state")), "{:?}", done.warnings);
    assert!(w.is_v3());
    assert_eq!(list_backups(&w.dir, UID).len(), 2);
    let original = default_backup(&w.dir, UID).unwrap();
    assert_eq!(original.display().to_string(), first[0].path);
    assert_ne!(first[0].path, done.backup);
    assert_eq!(w.preview(&done.backup).pristine_backup, Some(false));

    let back = w.rollback(&original.display().to_string(), false).unwrap();
    assert!(back.lossless);
    assert_eq!(w.raw(), before);
}

#[test]
fn a_large_account_is_written_in_chunks_and_an_interrupted_rollback_can_be_repeated() {
    let w = bulk(450);
    let before = w.raw();
    let plan = w.preflight();
    assert_eq!((plan.writes, plan.commits), (453, 4));
    let done = w.migrate().unwrap();
    assert_eq!(w.commits(), plan.commits, "two chunks of writes, the marker and the phone copy");

    let base = w.commits();
    w.fake.set_hook(hook(move |n, _| if n == base + 2 { Err("offline".into()) } else { Ok(()) }));
    assert_eq!(fails(w.rollback(&done.backup, false)), "offline");
    w.fake.clear_hook();
    assert!(w.is_v3(), "the index is restored last");
    assert_ne!(w.raw(), before, "half of the chats are restored, the rest not yet");

    let preview = w.preview(&done.backup);
    assert!(preview.lossless, "a half-done rollback is not drift: {}", preview.drift.summary());
    let back = w.rollback(&done.backup, false).unwrap();
    assert!(back.lossless);
    assert_eq!(w.raw(), before);
    assert!(w.is_v2());
}

#[test]
fn a_rollback_that_fails_on_the_index_leaves_the_marker_and_can_be_repeated() {
    let w = standard();
    let before = w.raw();
    let done = w.migrate().unwrap();
    w.fake.set_hook(hook(|_, writes| if is_tree_write(writes) { Err("offline".into()) } else { Ok(()) }));
    assert_eq!(fails(w.rollback(&done.backup, false)), "offline");
    w.fake.clear_hook();
    assert!(w.is_v3());
    assert!(w.preview(&done.backup).lossless);
    w.rollback(&done.backup, false).unwrap();
    assert_eq!(w.raw(), before);
}

#[test]
fn a_phone_copy_that_cannot_be_deleted_is_a_warning_not_a_failure() {
    let w = standard();
    let before = w.raw();
    w.fake.set_hook(hook(|_, writes| if writes.len() == 1 && writes[0].get("delete").is_some() { Err("offline".into()) } else { Ok(()) }));
    let done = w.migrate().unwrap();
    w.fake.clear_hook();
    assert!(done.warnings.iter().any(|x| x.contains("could not be deleted")), "{:?}", done.warnings);
    assert!(w.is_v3());
    assert!(w.raw().contains_key("users/u/companion/state"));
    w.rollback(&done.backup, false).unwrap();
    assert_eq!(w.raw(), before);
}

#[test]
fn a_v2_client_saving_the_index_before_the_marker_stops_the_run() {
    let w = standard();
    let mut newer = standard_tree();
    newer["standalone_conversation_ids"].as_array_mut().unwrap().push(json!("e"));
    newer["conversations"]["e"] = json!({"title":"Nuova","created_at":10,"updated_at":11,"context_tokens":0});
    let save = patch_write(&w.auth, "users/u", json!({"tree":newer}), false);
    let fake = w.fake.clone();
    // Commit 2 is the marker: the v2 client wins the race for the index.
    w.fake.set_hook(hook(move |n, _| if n == 2 { fake.apply(vec![save.clone()]).map(|_| ()) } else { Ok(()) }));
    assert_eq!(fails(w.migrate()), "migration_tree_changed");
    w.fake.clear_hook();
    assert!(w.is_v2());

    let done = w.migrate().unwrap();
    assert_eq!(done.conversations, 5);
    assert!(!done.pristine);
    assert!(w.is_v3());
    assert_eq!(w.fields("users/u/conversations/e")["title"], "Nuova");
}

#[test]
fn a_message_saved_by_a_v2_client_during_the_run_is_caught_before_the_marker() {
    let w = standard();
    let mut late = w.message_writes("b", 2, &[text("user", "tardi")]);
    late.push(patch_write(&w.auth, "users/u/conversations/b", json!({"message_count":3}), false));
    let fake = w.fake.clone();
    w.fake.set_hook(hook(move |n, _| if n == 1 { fake.apply(late.clone()).map(|_| ()) } else { Ok(()) }));
    let error = fails(w.migrate());
    w.fake.clear_hook();
    assert!(error.starts_with("migration_verification_failed:"), "{error}");
    assert!(error.contains("chats 1") && error.contains("messages 1"), "{error}");
    assert!(w.is_v2(), "no marker after a failed check");

    let done = w.migrate().unwrap();
    assert!(w.is_v3());
    assert_eq!(w.fields("users/u/conversations/b")["message_count"], 3);
    assert!(w.doc("users/u/conversations/b/messages/m000000000002").is_some());
    assert!(w.preview(&done.backup).lossless);
}

#[test]
fn two_computers_migrating_at_once_end_with_one_migration() {
    let w = standard();
    let before = w.raw();
    let second = w.dir.join("second");
    let fake = w.fake.clone();
    // The second computer runs a whole migration just before the first one writes.
    w.fake.set_hook(Box::new(move |n: usize, _: &[Value]| -> HookFuture {
        let (fake, second) = (fake.clone(), second.clone());
        Box::pin(async move {
            if n != 1 { return Ok(()); }
            let fs = Firestore::with_fake(fake);
            migrate(&fs, &auth(), UID, &second).await.map(|_| ())
        })
    }));
    assert_eq!(fails(w.migrate()), "migration_tree_changed", "the loser stops at the index and changes nothing more");
    w.fake.clear_hook();
    assert!(w.is_v3());
    let first = default_backup(&w.dir, UID).unwrap();
    assert_eq!(verify_backup(&first, UID).unwrap().pristine, Some(true));
    assert!(w.preview(&first.display().to_string()).lossless);
    w.rollback(&first.display().to_string(), false).unwrap();
    assert_eq!(w.raw(), before);
}

#[test]
fn a_fresh_v3_cache_reads_the_migrated_account_with_attachments_and_chunks() {
    let w = standard();
    assert!(downloaded(&w).0.is_empty(), "v2 chats carry no synced_at: a v3 computer sees nothing before the migration");
    let done = w.migrate().unwrap();
    let expected_layout = vec![
        (None, "b".to_string(), "Beta".to_string()), (None, "c".to_string(), "Senza documento".to_string()),
        (None, "d".to_string(), "Grande".to_string()), (Some("p".to_string()), "a".to_string(), "Alfa".to_string())];
    let expected = BTreeMap::from([("a".to_string(), values(messages_a())), ("b".to_string(), values(messages_b())),
        ("c".to_string(), vec![]), ("d".to_string(), values(messages_d()))]);
    let (layout, messages) = downloaded(&w);
    assert_eq!(layout, expected_layout);
    assert_eq!(messages, expected);
    assert_eq!(messages["a"][2]["attachments"][1]["data"], "aGVsbG8=");

    // After a rollback the chats are v2 again (no synced_at) and, once migrated again, the same account comes back.
    w.rollback(&done.backup, false).unwrap();
    assert!(downloaded(&w).0.is_empty());
    w.migrate().unwrap();
    assert_eq!(downloaded(&w), (expected_layout, expected));
}

#[test]
fn preflight_reports_inconsistencies_and_a_run_leaves_the_messages_alone() {
    let w = World::new();
    w.put("users/u", json!({"tree":{"schema_version":2,"project_order":["p"],
        "projects":{"p":{"name":"P","source_folders":[],"conversation_ids":["a"]}},
        "standalone_conversation_ids":["b","c","k","y"],
        "conversations":{"a":{"title":"A","created_at":1,"updated_at":2,"context_tokens":0},"b":{"title":"B","created_at":1,"updated_at":2,"context_tokens":0},
            "c":{"title":"C","created_at":1,"updated_at":2,"context_tokens":0},"k":{"title":"K","created_at":1,"updated_at":2,"context_tokens":0},
            "y":{"title":"Y","created_at":1,"updated_at":2,"context_tokens":0}}}}));
    // a: m2 is missing. b: m5 is beyond message_count. c: no document. k: a header declaring 3 parts but 2 exist.
    // y: no message_count. z: a document the index does not list.
    w.chat("a", json!({"message_count":3}), &[text("user", "uno"), text("assistant", "due")]);
    w.chat("b", json!({}), &[text("user", "uno")]);
    w.fake.apply(w.message_writes("b", 5, &[text("user", "fuori")])).unwrap();
    w.put("users/u/conversations/k", json!({"title":"k","type":"chat","created_at":1,"updated_at":2,"message_count":1,"context_tokens":0}));
    w.put("users/u/conversations/k/messages/m000000000000", json!({"sequence":0,"chunked":true,"part_count":3}));
    w.put("users/u/conversations/k/messages/m000000000000/parts/p000000", json!({"data":"x"}));
    w.put("users/u/conversations/k/messages/m000000000000/parts/p000001", json!({"data":"y"}));
    w.put("users/u/conversations/y", json!({"title":"y","type":"chat","created_at":1,"updated_at":2,"context_tokens":0}));
    w.chat("z", json!({}), &[text("user", "orfana")]);
    w.put("users/u/strange/s1", json!({"x":1}));
    let before = w.raw();

    let report = w.preflight();
    assert!(report.ready, "inconsistencies are reported, they do not stop a run: {:?}", report.blockers);
    let said = |needle: &str| assert!(report.warnings.iter().any(|x| x.contains(needle)), "missing {needle:?} in {:?}", report.warnings);
    said("chat a: 1 of 3 message(s) are missing");
    said("chat b: 1 message document(s) beyond message_count");
    said("chat c is in the index but has no document");
    said("chat k m000000000000: header declares 3 part(s), 2 found");
    said("chat y has no message_count");
    said("chat z has a document but is not in the index");

    let done = w.migrate().unwrap();
    let migrated = w.raw();
    for (path, fields) in &before {
        if path.contains("/messages/") || path.contains("/parts/") || path.contains("/strange/") { assert_eq!(migrated.get(path), Some(fields), "{path}"); }
    }
    let saved = super::load_backup(Path::new(&done.backup), "u").unwrap();
    assert!(saved.documents.iter().any(|d| d["path"] == "users/u/conversations/z"));
    assert!(!saved.documents.iter().any(|d| d["path"].as_str().is_some_and(|p| p.contains("/strange/"))), "only the collections the product writes are exported: listCollectionIds is admin-only");
    assert!(w.is_v3());
    assert!(!w.fields("users/u/conversations/y").contains_key("message_count"), "message_count is never invented for an existing chat");
    assert!(!w.fields("users/u/conversations/z").contains_key("synced_at"), "a chat outside the index is left alone");
    w.rollback(&done.backup, false).unwrap();
    assert_eq!(w.raw(), before);
}

#[test]
fn a_rollback_after_new_v3_writes_is_refused_unless_the_loss_is_accepted() {
    let w = standard();
    let done = w.migrate().unwrap();
    let chat_a = World::chat_path("a");

    // What v3 clients do: append to a, edit b, use the empty chat c, create n, and add a Super agent.
    w.fake.apply(crate::sync::message_writes(&w.auth, &chat_a, 3, 0, &text("user", "dopo")).unwrap().0).unwrap();
    w.patch(&chat_a, json!({"message_count":4,"updated_at":99}), true);
    w.patch("users/u/conversations/b", json!({"title":"Beta 2"}), true);
    w.fake.apply(crate::sync::message_writes(&w.auth, &World::chat_path("c"), 0, 0, &text("user", "in c")).unwrap().0).unwrap();
    w.patch("users/u/conversations/c", json!({"message_count":1}), true);
    w.patch("users/u/conversations/n", json!({"title":"Nuova","type":"chat","project_id":null,"created_at":50,"updated_at":50,"message_count":1,"context_tokens":0}), true);
    w.fake.apply(crate::sync::message_writes(&w.auth, &World::chat_path("n"), 0, 0, &text("user", "solo v3")).unwrap().0).unwrap();
    w.put("users/u/agents/ag1", json!({"name":"Revisore"}));

    let commits = w.commits();
    let preview = w.preview(&done.backup);
    assert!(!preview.executed && !preview.lossless);
    assert_eq!((preview.drift.total, preview.drift.by_area["chats"], preview.drift.by_area["messages"], preview.drift.by_area["agents"]), (8, 4, 3, 1), "{}", preview.drift.summary());
    let error = fails(w.rollback(&done.backup, false));
    assert!(error.starts_with("rollback_has_v3_writes: 8 document(s) differ"), "{error}");
    assert_eq!(w.commits(), commits, "a refused rollback writes nothing");
    assert!(w.is_v3());

    let back = w.rollback(&done.backup, true).unwrap();
    assert_eq!((back.executed, back.lossless), (true, false));
    assert_eq!((back.restored_chats, back.deleted_projects, back.deleted_empty_chats, back.tombstoned), (3, 1, 0, 1));
    assert!(w.is_v2());
    assert_eq!(w.fields("users/u/conversations/a")["message_count"], 4, "v2 loads the message appended in v3 instead of failing");
    assert_eq!(w.fields("users/u/conversations/a")["updated_at"], 2);
    assert!(w.doc("users/u/conversations/a/messages/m000000000003").is_some(), "messages written in v3 are kept");
    assert_eq!(w.fields("users/u/conversations/b")["title"], "b");
    assert!(w.fields("users/u/conversations/n")["deleted_at"].as_i64().is_some(), "a chat created in v3 is tombstoned");
    assert!(w.fields("users/u/conversations/c").get("deleted_at").is_none_or(Value::is_null), "an indexed chat is never tombstoned");
    assert!(w.doc("users/u/conversations/c/messages/m000000000000").is_some(), "a created chat that was used is kept");
    assert!(w.doc("users/u/agents/ag1").is_some(), "v3-only documents stay");
    assert!(w.doc("users/u/projects/p").is_none());
    assert_eq!(run(w.fs.get_document(&w.auth, "users/u", Some("tree"))).unwrap().map(|d| firestore::document_fields(&d).unwrap()["tree"].clone()), Some(standard_tree()));
    assert_eq!(fails(w.rollback(&done.backup, true)), "not_migrated");
}

#[test]
fn relay_documents_changing_after_the_migration_are_not_drift() {
    let w = standard();
    let before = w.raw();
    let done = w.migrate().unwrap();
    w.patch("users/u/devices/pc", json!({"last_seen":123}), false);
    w.put("users/u/devices/laptop", json!({"last_seen":5}));
    w.put("users/u/notifications/n2", json!({"title":"altro"}));
    w.remove("users/u/phones/ph1");
    w.put("users/u/companion/state", json!({"projects":[]}));
    let preview = w.preview(&done.backup);
    assert!(preview.lossless, "{}", preview.drift.summary());
    w.rollback(&done.backup, false).unwrap();
    let after = w.raw();
    assert_eq!(after["users/u/companion/state"], before["users/u/companion/state"], "the phone copy of v2 comes back");
    assert!(after.contains_key("users/u/notifications/n2") && after.contains_key("users/u/devices/laptop"), "relay documents are not history: they stay");
    assert!(!after.contains_key("users/u/phones/ph1"));
}

#[test]
fn a_legacy_json_string_index_is_migrated_and_comes_back_equal() {
    let w = standard();
    w.patch("users/u", json!({"tree":standard_tree().to_string()}), false);
    assert!(w.raw()["users/u"]["tree"].get("stringValue").is_some());
    let done = w.migrate().unwrap();
    assert!(w.is_v3());
    w.rollback(&done.backup, false).unwrap();
    assert!(w.raw()["users/u"]["tree"].get("mapValue").is_some(), "it is stored as a map from now on");
    assert_eq!(w.state(), Marker::Legacy(standard_tree()));
}

#[test]
fn accounts_that_cannot_be_migrated_say_why_and_stay_untouched() {
    let w = World::new();
    let blocked = |w: &World, code: &str, schema: &str| {
        let report = w.preflight();
        assert_eq!((report.schema.as_str(), report.ready, report.blockers.clone()), (schema, false, vec![code.to_string()]));
        assert_eq!(fails(w.migrate()), code.rsplit(": ").next().unwrap());
        assert_eq!(w.commits(), 0);
        assert!(!w.dir.exists(), "nothing is backed up for an account that is not migrated");
    };
    blocked(&w, "user_not_found", "missing");
    w.put("users/u", json!({"config":{"theme":"dark"}}));
    blocked(&w, "nothing_to_migrate", "empty");
    w.patch("users/u", json!({"tree":{"schema_version":3}}), false);
    blocked(&w, "already_migrated", "v3");
    w.patch("users/u", json!({"tree":{"schema_version":1}}), false);
    blocked(&w, "unsupported_tree: history_migration_required", "unsupported");
    assert_eq!(run(status(&w.fs, &w.auth, UID)).unwrap().schema, "unsupported");

    // A chat document that cannot be decoded is reported by name instead of being skipped.
    let w = standard();
    w.fake.apply(vec![json!({"update":{"name":firestore::document_name(&w.auth, "users/u/conversations/a"),"fields":{"title":{"weirdValue":"x"}}}})]).unwrap();
    let error = fails(run(preflight(&w.fs, &w.auth, UID, &w.dir, None)));
    assert!(error.starts_with("unreadable_document: conversations/a"), "{error}");
    assert!(fails(w.migrate()).starts_with("unreadable_document: conversations/a"));
    assert_eq!(w.commits(), 0);
    assert!(!w.dir.exists());
}

#[test]
fn a_backup_folder_that_cannot_be_used_stops_the_run_before_any_write() {
    let w = standard();
    std::fs::write(&w.dir, "not a folder").unwrap();
    let report = w.preflight();
    assert!(!report.ready);
    assert!(report.blockers.iter().any(|x| x.starts_with("backup_dir_unusable:")), "{:?}", report.blockers);
    assert!(w.migrate().is_err());
    assert_eq!(w.commits(), 0);
    assert!(w.is_v2());
    std::fs::remove_file(&w.dir).unwrap();
}

#[test]
fn backups_are_found_checked_and_tied_to_their_account() {
    let w = standard();
    let done = w.migrate().unwrap();
    assert!(list_backups(&w.dir, "other").is_empty());
    assert_eq!(fails(verify_backup(Path::new(&done.backup), "other")), "invalid_backup");

    let broken = w.dir.join("history-v2-u-1.json");
    std::fs::write(&broken, "{not json").unwrap();
    std::fs::write(w.dir.join("notes.txt"), "x").unwrap();
    let truncated = w.dir.join("history-v2-u-2.json");
    let bytes = std::fs::read(&done.backup).unwrap();
    std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
    assert!(fails(verify_backup(&broken, UID)).starts_with("invalid_backup"));
    assert!(fails(verify_backup(&truncated, UID)).starts_with("invalid_backup"));
    assert_eq!(list_backups(&w.dir, UID).len(), 3);
    assert_eq!(default_backup(&w.dir, UID), Some(PathBuf::from(&done.backup)), "unreadable files are never chosen over a good backup");

    let mut body: Value = serde_json::from_slice(&bytes).unwrap();
    let first = body["documents"][1].clone();
    body["documents"].as_array_mut().unwrap().push(first);
    let doubled = w.dir.join("history-v2-u-3.json");
    std::fs::write(&doubled, serde_json::to_vec(&body).unwrap()).unwrap();
    assert!(fails(verify_backup(&doubled, UID)).contains("duplicate document"));

    let commits = w.commits();
    for bad in [&broken, &truncated, &doubled] {
        assert!(w.rollback(&bad.display().to_string(), true).unwrap_err().starts_with("invalid_backup"));
    }
    assert_eq!(fails(run(rollback(&w.fs, &w.auth, "other", Path::new(&done.backup), true))), "invalid_backup", "a backup of another account is never applied");
    assert_eq!(w.commits(), commits, "a bad backup is refused before anything is written");
    assert!(w.is_v3());
}

#[test]
fn a_download_that_does_not_match_the_account_is_an_error_with_the_details() {
    let w = standard();
    w.migrate().unwrap();
    let good = run(rehearsal::verify_download(&w.fs, &w.auth, UID)).unwrap();
    assert!(good.mismatches.is_empty());
    assert_eq!(good.messages, 7, "chat a has 3 messages, b has 2 and d has 2; c has no document");

    w.patch("users/u/conversations/b", json!({"message_count":3}), false);
    let error = fails(run(rehearsal::verify_download(&w.fs, &w.auth, UID)));
    assert!(error.starts_with("download_verification_failed: "), "{error}");
    assert!(error.contains("chats: 3 downloaded, 4 on the account") && error.contains("chat b was not downloaded"), "the details of the mismatch are kept: {error}");
    let report: Value = serde_json::from_str(error.trim_start_matches("download_verification_failed: ")).unwrap();
    assert_eq!(report["mismatches"].as_array().unwrap().len(), 2);
    assert_eq!((report["conversations"].as_u64(), report["projects"].as_u64()), (Some(3), Some(1)));

    w.patch("users/u/conversations/b", json!({"message_count":2}), false);
    assert!(run(rehearsal::verify_download(&w.fs, &w.auth, UID)).unwrap().mismatches.is_empty());
    w.remove("users/u/conversations/b/messages/m000000000001");
    let error = fails(run(rehearsal::verify_download(&w.fs, &w.auth, UID)));
    assert!(error.starts_with("download_verification_failed: "), "{error}");
    assert!(error.contains("chat b was not downloaded"), "a chat with a missing message is reported: {error}");
}
