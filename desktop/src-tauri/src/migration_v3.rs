//! One-off move of an account from the v2 index in `users/{uid}.tree` to the v3 collections.
//! Prerequisite for [`migrate`] and [`rollback`]: AuraChat closed on EVERY device of the account, before the run
//! and until it ends. Nothing here is atomic across devices, and the periodic re-read of the marker by v3 clients
//! is not a protection during the cutover. Messages are never touched: the migration
//! writes `projects/{id}`, patches only the metadata of each chat, verifies everything and then
//! replaces the index with the `{"schema_version":3}` marker, which old apps refuse to load.
//!
//! The same engine serves the app commands and `desktop/scripts/migration-v3.ps1`:
//! - [`preflight`] reads the account and reports what a run would do and what blocks it; it writes nothing.
//! - [`migrate`] backs the account up, patches it, compares it with the backup again and only then flips the marker.
//! - [`rollback_preview`] / [`rollback`] restore the backup; a rollback that would lose writes made in v3
//!   is refused unless the caller accepts the loss.
//! `inspect` holds the read-only comparison logic shared by all of them.
use crate::config::FirestoreAuth;
use crate::data::{ChatData, Conversation, Project};
use crate::firestore::{self, Firestore};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet}, io::Write, path::{Path, PathBuf}};

mod inspect;
#[cfg(test)]
mod cycle_tests;
#[cfg(test)]
mod rehearsal;
pub use inspect::{default_backup, preflight, Drift, Preflight};
// Used by the tests and the script harness; the app commands restore the default backup and do not list or verify.
#[cfg(test)]
pub use inspect::{list_backups, verify_backup, BackupInfo, BackupReport};

type Fields = serde_json::Map<String, Value>;

const BACKUP_FORMAT: &str = "aurachat-history-backup";
const COMMIT_CHUNK: usize = 400;

/// Metadata fields a v2 chat document gets from the index (plan, migration step 3).
const PATCHED: [&str; 7] = ["project_id", "title", "title_state", "model", "linked_from", "epoch", "rewritten_from"];

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Status { pub schema: String, pub projects: usize, pub conversations: usize }

pub async fn status(fs: &Firestore, auth: &FirestoreAuth, uid: &str) -> Result<Status, String> {
    Ok(match crate::sync::marker(fs, auth, uid).await? {
        crate::sync::Marker::V3 => Status { schema: "v3".into(), projects: 0, conversations: 0 },
        crate::sync::Marker::Absent(_) => Status { schema: "empty".into(), projects: 0, conversations: 0 },
        crate::sync::Marker::Legacy(tree) => match ChatData::from_v2(&tree) {
            Ok(tree) => Status { schema: "v2".into(), projects: tree.projects.len(), conversations: tree.conversations_all().count() },
            Err(_) => Status { schema: "unsupported".into(), projects: 0, conversations: 0 },
        },
    })
}

/// Collections that can sit below a document. `listCollectionIds` is refused to everyone but an admin
/// (a signed-in user gets "Metadata operations require admin credentials"), so the export walks the tree
/// the product writes: a collection outside this table is neither backed up nor reported.
fn subcollections(path: &str) -> &'static [&'static str] {
    match path.split('/').collect::<Vec<_>>().as_slice() {
        [_, _] => &["conversations", "projects", "agents", "devices", "notifications", "phones", "companion"],
        [_, _, "conversations", _] => &["messages"],
        [_, _, "conversations", _, "messages", _] => &["parts"],
        [_, _, "devices", _] => &["approvals", "questions", "live_turns", "requests", "preferences"],
        [_, _, "notifications", _] => &["deliveries"],
        _ => &[],
    }
}

/// Every document under `users/{uid}` with its raw Firestore fields, so a restore is exact.
async fn export(fs: &Firestore, auth: &FirestoreAuth, uid: &str) -> Result<Vec<Value>, String> {
    let mut documents = Vec::new();
    let root = format!("users/{uid}");
    let parent = fs.get_document(auth, &root, None).await?.ok_or("user_not_found")?;
    documents.push(backup_entry(&root, &parent));
    let mut pending = vec![root];
    while let Some(path) = pending.pop() {
        for collection in subcollections(&path) {
            let url = firestore::doc_url(&auth.project_id, &format!("{path}/{collection}"));
            for doc in fs.list_documents(auth, &url, &[]).await? {
                let child = format!("{path}/{collection}/{}", doc["name"].as_str().and_then(|n| n.rsplit('/').next()).ok_or("invalid_document_name")?);
                documents.push(backup_entry(&child, &doc));
                if !is_leaf(&child, &doc) { pending.push(child); }
            }
        }
    }
    Ok(documents)
}

/// Messages and their parts never hold subcollections, except the `parts` of a chunked message:
/// not asking for them saves one request per message.
fn is_leaf(path: &str, doc: &Value) -> bool {
    match path.split('/').collect::<Vec<_>>().as_slice() {
        [_, _, "conversations", _, "messages", _] => doc["fields"]["chunked"]["booleanValue"] != true,
        [_, _, "conversations", _, "messages", _, "parts", _] => true,
        _ => false,
    }
}

fn backup_entry(path: &str, doc: &Value) -> Value {
    json!({"path":path,"fields":doc.get("fields").cloned().unwrap_or(json!({})),"update_time":doc["updateTime"].clone()})
}

#[derive(serde::Serialize)]
struct BackupFile<'a> { format: &'static str, version: u32, uid: &'a str, created_at: i64, pristine: bool, documents: &'a [Value] }

struct Counter(u64);

impl Write for Counter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> { self.0 += buf.len() as u64; Ok(buf.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// Exact size of the file [`write_backup`] would produce.
fn backup_size(uid: &str, pristine: bool, documents: &[Value]) -> Result<u64, String> {
    let mut size = Counter(0);
    let created_at = crate::data::now_millis() as i64;
    serde_json::to_writer_pretty(&mut size, &BackupFile { format: BACKUP_FORMAT, version: 1, uid, created_at, pristine, documents }).map_err(|e| e.to_string())?;
    Ok(size.0)
}

/// Whether `documents` are the account as v2 left it: no project and no chat document carries v3 fields.
fn pristine(uid: &str, documents: &[Value]) -> bool {
    let projects = format!("users/{uid}/projects/");
    let chats = format!("users/{uid}/conversations/");
    !documents.iter().any(|d| {
        let path = d["path"].as_str().unwrap_or("");
        path.starts_with(&projects) || (path.strip_prefix(&chats).is_some_and(|id| !id.contains('/')) && d["fields"].get("synced_at").is_some())
    })
}

/// Writes the backup with `create_new`, flushes it and reads it back before anything changes remotely.
pub fn write_backup(dir: &Path, uid: &str, documents: &[Value], pristine: bool) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut created_at = crate::data::now_millis() as i64;
    let first = created_at;
    // The name carries the time; two runs in the same millisecond take the next free one instead of overwriting.
    let (path, file) = loop {
        let path = dir.join(format!("history-v2-{uid}-{created_at}.json"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => break (path, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && created_at < first + 1000 => created_at += 1,
            Err(e) => return Err(e.to_string()),
        }
    };
    let written = (|| -> Result<(), String> {
        let mut out = std::io::BufWriter::new(file);
        serde_json::to_writer_pretty(&mut out, &BackupFile { format: BACKUP_FORMAT, version: 1, uid, created_at, pristine, documents }).map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
        out.get_ref().sync_all().map_err(|e| e.to_string())
    })();
    let verified = written.and_then(|_| load_backup(&path, uid)).and_then(|read| if read.documents == documents { Ok(()) } else { Err("backup_verification_failed".into()) });
    if let Err(e) = verified {
        // A half-written file must never be taken for a backup.
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

pub struct Backup {
    pub documents: Vec<Value>,
    /// `None` for a backup written before the flag existed.
    pub pristine: Option<bool>,
    pub created_at: i64,
}

pub fn load_backup(path: &Path, uid: &str) -> Result<Backup, String> {
    let mut body: Value = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?).map_err(|e| format!("invalid_backup: {e}"))?;
    if body["format"] != BACKUP_FORMAT || body["uid"] != uid { return Err("invalid_backup".into()); }
    let Value::Array(documents) = body["documents"].take() else { return Err("invalid_backup".into()) };
    Ok(Backup { documents, pristine: body["pristine"].as_bool(), created_at: body["created_at"].as_i64().unwrap_or(0) })
}

#[cfg(test)]
pub fn read_backup(path: &Path, uid: &str) -> Result<Vec<Value>, String> { load_backup(path, uid).map(|b| b.documents) }

/// The backup an app command may restore: the one named, else the newest holding the original v2
/// state. It must sit directly in `dir` (a bare file name is looked up there), so the command cannot be
/// turned into a way to upload any file.
pub fn backup_for(dir: &Path, uid: &str, named: Option<String>) -> Result<PathBuf, String> {
    let path = match named {
        Some(name) if is_file_name(&name) => dir.join(name),
        Some(path) => PathBuf::from(path),
        None => default_backup(dir, uid).ok_or("no_backup")?,
    };
    if path.parent().map(|p| p != dir).unwrap_or(true) { return Err("invalid_backup".into()); }
    Ok(path)
}

fn is_file_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!((parts.next(), parts.next()), (Some(std::path::Component::Normal(_)), None))
}

/// After a rollback the local cache of this computer must download the account again, as it does
/// after a migration: the restored chats carry no `synced_at` for an incremental pull to find.
pub fn forget_sync(db: &crate::localdb::LocalDb) -> Result<(), String> {
    db.write(|tx| crate::localdb::sql(tx.execute_batch("DELETE FROM meta WHERE key='sync_ready'; DELETE FROM sync_state;")))
}

fn fields_of(entry: &Value) -> Result<Fields, String> {
    firestore::document_fields(&json!({"fields":entry["fields"].clone()}))
}

/// The decoded documents of `users/{uid}/{collection}`; one that cannot be read is an error, never a missing document.
fn collection_fields(uid: &str, documents: &[Value], collection: &str) -> Result<BTreeMap<String, Fields>, String> {
    let prefix = format!("users/{uid}/{collection}/");
    let mut found = BTreeMap::new();
    for entry in documents {
        let Some(id) = entry["path"].as_str().and_then(|p| p.strip_prefix(&prefix)).filter(|id| !id.contains('/')) else { continue };
        found.insert(id.to_string(), fields_of(entry).map_err(|e| format!("unreadable_document: {collection}/{id}: {e}"))?);
    }
    Ok(found)
}

/// Every chat of the index with the project that holds it.
fn placed(tree: &ChatData) -> impl Iterator<Item = (Option<&str>, &Conversation)> {
    tree.conversations.iter().map(|c| (None, c))
        .chain(tree.projects.iter().flat_map(|p| p.conversations.iter().map(move |c| (Some(p.id.as_str()), c))))
}

pub(crate) fn project_document(project: &Project, order: usize, now: i64) -> Value {
    json!({"name":project.name,"folders_by_device":project.folders_by_device,"repo_origins":project.repo_origins,"order":order,
        "created_at":now,"updated_at":now,"deleted_at":null})
}

/// What each chat document must contain after step 3; `existing` are the fields already stored.
pub(crate) fn conversation_patch(c: &Conversation, project: Option<&str>, existing: Option<&serde_json::Map<String, Value>>) -> (Value, Vec<String>) {
    let mut value = json!({"project_id":project,"title":c.title,"title_state":c.title_state,"model":c.model,"linked_from":c.linked_from,
        "epoch":0,"rewritten_from":null});
    let mut mask: Vec<String> = PATCHED.iter().map(|f| f.to_string()).collect();
    if existing.is_none() {
        // Chats never written in v2 had no document: they become complete empty chats.
        for (field, v) in [("type", json!(c.kind)), ("created_at", json!(c.created_at)), ("updated_at", json!(c.updated_at)),
            ("message_count", json!(0)), ("context_tokens", json!(c.context_tokens)), ("agent_id", Value::Null), ("deleted_at", Value::Null)] {
            value[field] = v; mask.push(field.into());
        }
    } else {
        for (field, v) in [("type", json!(c.kind)), ("agent_id", Value::Null), ("deleted_at", Value::Null)] {
            if existing.is_some_and(|e| !e.contains_key(field)) { value[field] = v; mask.push(field.into()); }
        }
    }
    (value, mask)
}

fn with_synced_at(mut write: Value, mask: Vec<String>) -> Value {
    write["updateMask"] = json!({"fieldPaths":mask});
    write["updateTransforms"] = json!([{"fieldPath":"synced_at","setToServerValue":"REQUEST_TIME"}]);
    write
}

/// Writes of steps 2 and 3 for a v2 index and the chat documents found in the backup.
pub(crate) fn migration_writes(auth: &FirestoreAuth, uid: &str, tree: &ChatData, existing: &BTreeMap<String, serde_json::Map<String, Value>>, now: i64) -> Result<Vec<Value>, String> {
    let mut writes = Vec::new();
    for (order, project) in tree.projects.iter().enumerate() {
        let value = project_document(project, order, now);
        let mask = value.as_object().unwrap().keys().cloned().collect();
        writes.push(with_synced_at(firestore::update_write(auth, &format!("users/{uid}/projects/{}", project.id), &value, None)?, mask));
    }
    for (project, c) in placed(tree) {
        let (value, mask) = conversation_patch(c, project, existing.get(&c.id));
        writes.push(with_synced_at(firestore::update_write(auth, &format!("users/{uid}/conversations/{}", c.id), &value, None)?, mask));
    }
    Ok(writes)
}

/// Step 4: the documents read back must match the index field by field, and no message count moved.
pub(crate) fn verify(tree: &ChatData, existing: &BTreeMap<String, serde_json::Map<String, Value>>, projects: &BTreeMap<String, serde_json::Map<String, Value>>,
    chats: &BTreeMap<String, serde_json::Map<String, Value>>) -> Result<(), String> {
    for (order, project) in tree.projects.iter().enumerate() {
        let stored = projects.get(&project.id).ok_or("migration_verification_failed")?;
        let expected = project_document(project, order, 0);
        for field in ["name", "folders_by_device", "repo_origins", "order"] {
            if stored.get(field) != expected.get(field) { return Err(format!("migration_verification_failed: project {} {field}", project.id)); }
        }
        if !stored.contains_key("synced_at") { return Err("migration_verification_failed".into()); }
    }
    for (project, c) in placed(tree) {
        let stored = chats.get(&c.id).ok_or("migration_verification_failed")?;
        let (expected, _) = conversation_patch(c, project, existing.get(&c.id));
        for (field, value) in expected.as_object().unwrap() {
            if stored.get(field).unwrap_or(&Value::Null) != value { return Err(format!("migration_verification_failed: chat {} {field}", c.id)); }
        }
        let before = if existing.contains_key(&c.id) { existing[&c.id].get("message_count").cloned() } else { Some(json!(0)) };
        if stored.get("message_count").cloned() != before || !stored.contains_key("synced_at") {
            return Err(format!("migration_verification_failed: chat {} messages", c.id));
        }
    }
    Ok(())
}

async fn commit_all(fs: &Firestore, auth: &FirestoreAuth, writes: Vec<Value>) -> Result<(), String> {
    for chunk in writes.chunks(COMMIT_CHUNK) { fs.commit(auth, chunk.to_vec()).await?; }
    Ok(())
}

/// What the account's index allows: a v2 tree to migrate, or the reason it cannot be migrated.
enum Index {
    V2 { version: String, tree: ChatData },
    Blocked(String),
}

fn index_of(fields: Option<Fields>, version: &str) -> Index {
    let Some(mut fields) = fields else { return Index::Blocked("user_not_found".into()) };
    let Some(tree) = fields.remove("tree") else { return Index::Blocked("nothing_to_migrate".into()) };
    if tree.get("schema_version").and_then(Value::as_u64) == Some(crate::sync::SCHEMA_VERSION) { return Index::Blocked("already_migrated".into()); }
    match ChatData::from_v2(&tree) {
        Ok(tree) => Index::V2 { version: version.into(), tree },
        Err(e) => Index::Blocked(e),
    }
}

async fn read_index(fs: &Firestore, auth: &FirestoreAuth, uid: &str) -> Result<Index, String> {
    crate::data::valid_id(uid)?;
    let Some(parent) = fs.get_document(auth, &format!("users/{uid}"), None).await? else { return Ok(index_of(None, "")) };
    let fields = if parent.get("fields").is_some() { firestore::document_fields(&parent)? } else { Fields::new() };
    Ok(index_of(Some(fields), firestore::version(&parent)?))
}

fn update_time(entry: &Value) -> Result<&str, String> { entry["update_time"].as_str().ok_or_else(|| "missing_document_version".into()) }

#[derive(Debug, serde::Serialize)]
pub struct Outcome {
    pub backup: String,
    pub projects: usize,
    pub conversations: usize,
    /// Whether the backup is the account as v2 left it; false when an earlier, interrupted run had already written v3 documents.
    pub pristine: bool,
    pub warnings: Vec<String>,
}

/// Steps 1-6 of the plan. Fails before the marker if anything does not verify; the index stays v2.
/// A run that was interrupted (or failed a check) can simply be started again: the writes are idempotent.
pub async fn migrate(fs: &Firestore, auth: &FirestoreAuth, uid: &str, backup_dir: &Path) -> Result<Outcome, String> {
    if let Index::Blocked(code) = read_index(fs, auth, uid).await? { return Err(code); }
    let documents = export(fs, auth, uid).await?;
    // The index is read again from the export, so backup, writes and marker precondition describe the same version.
    let (version, tree) = match index_of(Some(fields_of(&documents[0])?), update_time(&documents[0])?) {
        Index::V2 { version, tree } => (version, tree),
        Index::Blocked(code) => return Err(code),
    };
    let plan = inspect::after(uid, &documents, tree)?;
    let pristine = pristine(uid, &documents);
    let backup = write_backup(backup_dir, uid, &documents, pristine)?;
    let mut writes = inspect::stale_projects(auth, uid, &documents, &plan.tree);
    writes.extend(migration_writes(auth, uid, &plan.tree, &plan.existing, crate::data::now_millis() as i64)?);
    commit_all(fs, auth, writes).await?;
    // Compare the whole account, not only what was written: a v2 client writing in the meantime shows up here.
    let current = export(fs, auth, uid).await?;
    let drift = inspect::compare(&plan.migrated, &inspect::Shape::new(), &BTreeSet::new(), &inspect::shape(uid, &current)?);
    if drift.total > 0 { return Err(format!("migration_verification_failed: {}", drift.summary())); }
    verify(&plan.tree, &plan.existing, &collection_fields(uid, &current, "projects")?, &collection_fields(uid, &current, "conversations")?)?;
    let marker = firestore::field_write(auth, &format!("users/{uid}"), "tree", &json!({"schema_version":crate::sync::SCHEMA_VERSION}), &version)?;
    fs.commit(auth, vec![marker]).await.map_err(|e| if e == "conversation_conflict" { "migration_tree_changed".into() } else { e })?;
    // The phone reads the collections now; its old published copy would only go stale. The account is migrated
    // by now, so a failure here is reported but must not make the run look failed.
    let mut warnings = Vec::new();
    if let Err(e) = fs.relay_delete(auth, &format!("users/{uid}/companion/state")).await {
        warnings.push(format!("migrated, but the old phone copy users/{uid}/companion/state could not be deleted ({e}): it is harmless and is replaced by the next publish"));
    }
    if !pristine { warnings.push("an earlier run had already written v3 documents: this backup is not the original v2 state, keep the first backup too".to_string()); }
    Ok(Outcome { backup: backup.display().to_string(), projects: plan.tree.projects.len(), conversations: plan.tree.conversations_all().count(), pristine, warnings })
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Rollback {
    /// False for a preview: nothing was written.
    pub executed: bool,
    /// True when the account still is what the migration left, so the restore loses nothing.
    pub lossless: bool,
    pub writes: usize,
    pub restored_chats: usize,
    pub deleted_projects: usize,
    pub deleted_empty_chats: usize,
    pub tombstoned: usize,
    pub pristine_backup: Option<bool>,
    /// What changed in the account since the migration; empty when `lossless`.
    pub drift: Drift,
}

/// What [`rollback`] would do with this backup, and what it would lose. Writes nothing.
pub async fn rollback_preview(fs: &Firestore, auth: &FirestoreAuth, uid: &str, backup: &Path) -> Result<Rollback, String> {
    restore(fs, auth, uid, backup, false, false).await
}

/// Restores the v2 index and the chat documents from a backup and removes the v3 projects.
///
/// Refused with `rollback_has_v3_writes` when anything in the account changed since the migration
/// (a chat or message written in v3, a new chat, an edited title) unless `accept_loss`: then the
/// chat documents go back to the backup, but messages written meanwhile stay, and each restored chat
/// takes the current `message_count` so v2 apps load the whole chat instead of failing with
/// `incomplete_conversation`. Chats created in v3 are tombstoned. The v2 index is written last, after
/// the account was read back, so an interrupted rollback leaves the v3 marker and can be run again.
pub async fn rollback(fs: &Firestore, auth: &FirestoreAuth, uid: &str, backup: &Path, accept_loss: bool) -> Result<Rollback, String> {
    restore(fs, auth, uid, backup, accept_loss, true).await
}

async fn restore(fs: &Firestore, auth: &FirestoreAuth, uid: &str, backup: &Path, accept_loss: bool, execute: bool) -> Result<Rollback, String> {
    inspect::verify_backup(backup, uid)?;
    let backup = load_backup(backup, uid)?;
    let invalid = |e: String| if e.starts_with("invalid_backup") { e } else { format!("invalid_backup: {e}") };
    let tree_value = inspect::backup_tree_value(uid, &backup.documents).map_err(invalid)?;
    let tree = ChatData::from_v2(&tree_value).map_err(invalid)?;
    if crate::sync::marker(fs, auth, uid).await? != crate::sync::Marker::V3 { return Err("not_migrated".into()); }
    let plan = inspect::after(uid, &backup.documents, tree)?;
    let documents = export(fs, auth, uid).await?;
    let now = inspect::shape(uid, &documents)?;
    let current = collection_fields(uid, &documents, "conversations")?;
    let root = format!("users/{uid}");
    let chats = format!("{root}/conversations/");

    // The rollback is interrupted-safe: a chat already restored or a project already deleted is not drift.
    let mut optional: BTreeSet<String> = plan.migrated.keys().filter(|rel| rel.starts_with("projects/")).cloned().collect();
    optional.extend(plan.created.iter().map(|id| format!("conversations/{id}")));
    let drift = inspect::compare(&plan.migrated, &plan.backup, &optional, &now);

    let mut writes = Vec::new();
    let mut restored = inspect::Shape::new();
    for entry in &backup.documents {
        let path = entry["path"].as_str().ok_or("invalid_backup")?;
        let chat = path.strip_prefix(&chats).filter(|id| !id.contains('/'));
        if chat.is_none() && path != format!("{root}/companion/state") { continue; }
        let mut fields = entry["fields"].clone();
        if let Some(id) = chat {
            crate::data::valid_id(id)?;
            if let Some(count) = current.get(id).and_then(|c| c.get("message_count")).and_then(Value::as_u64) {
                fields["message_count"] = json!({"integerValue":count.to_string()});
            }
            let rel = format!("conversations/{id}");
            restored.insert(rel.clone(), inspect::normal(&rel, &json!({"path":path,"fields":fields}))?);
        }
        writes.push(json!({"update":{"name":firestore::document_name(auth, path),"fields":fields}}));
    }
    let restored_chats = restored.len();

    let projects: Vec<String> = now.keys().filter(|rel| rel.starts_with("projects/") && rel.matches('/').count() == 1).cloned().collect();
    for rel in &projects { writes.push(json!({"delete":firestore::document_name(auth, &format!("{root}/{rel}"))})); }

    // A chat the migration created empty goes away again, but only if nobody wrote to it since.
    let mut emptied = Vec::new();
    for id in &plan.created {
        let rel = format!("conversations/{id}");
        let children = format!("{chats}{id}/");
        let used = documents.iter().any(|d| d["path"].as_str().is_some_and(|p| p.starts_with(&children)));
        if now.get(&rel).is_some() && now.get(&rel) == plan.migrated.get(&rel) && !used {
            writes.push(json!({"delete":firestore::document_name(auth, &format!("{chats}{id}"))}));
            emptied.push(rel);
        }
    }

    // Chats created in v3 are not in the v2 index, so v2 would never list them: they stay as tombstones.
    let indexed: BTreeSet<&str> = placed(&plan.tree).map(|(_, c)| c.id.as_str()).collect();
    let mut tombstoned = Vec::new();
    let stamp = crate::data::now_millis() as i64;
    for (id, fields) in &current {
        if plan.existing.contains_key(id) || indexed.contains(id.as_str()) || fields.get("deleted_at").is_some_and(|v| !v.is_null()) { continue; }
        let mut write = firestore::update_write(auth, &format!("{chats}{id}"), &json!({"deleted_at":stamp}), None)?;
        write["updateMask"] = json!({"fieldPaths":["deleted_at"]});
        writes.push(write);
        tombstoned.push(id.clone());
    }

    let mut report = Rollback { executed: false, lossless: drift.total == 0, writes: writes.len() + 1, restored_chats, deleted_projects: projects.len(),
        deleted_empty_chats: emptied.len(), tombstoned: tombstoned.len(), pristine_backup: backup.pristine, drift };
    if !execute { return Ok(report); }
    if !report.lossless && !accept_loss { return Err(format!("rollback_has_v3_writes: {}", report.drift.summary())); }

    commit_all(fs, auth, writes).await?;

    // Read the account back before the index flips: until then the marker is still there and a failure can be run again.
    let documents = export(fs, auth, uid).await?;
    let mut found = inspect::shape(uid, &documents)?;
    let want = if report.lossless {
        let mut want = plan.backup.clone();
        want.retain(|rel, _| !rel.starts_with("projects/"));
        want
    } else {
        let mut want = now.clone();
        for rel in projects.iter().chain(&emptied) { want.remove(rel); }
        want.extend(restored);
        for id in &tombstoned { want.remove(&format!("conversations/{id}")); found.remove(&format!("conversations/{id}")); }
        want
    };
    let left = inspect::compare(&want, &inspect::Shape::new(), &BTreeSet::new(), &found);
    if left.total > 0 { return Err(format!("rollback_verification_failed: {}", left.summary())); }
    let stored = collection_fields(uid, &documents, "conversations")?;
    if tombstoned.iter().any(|id| !stored.get(id).and_then(|c| c.get("deleted_at")).is_some_and(|v| !v.is_null())) {
        return Err("rollback_verification_failed: tombstone".into());
    }

    let parent = &documents[0];
    if fields_of(parent)?.get("tree").and_then(|t| t.get("schema_version")).and_then(Value::as_u64) != Some(crate::sync::SCHEMA_VERSION) { return Err("not_migrated".into()); }
    fs.commit(auth, vec![firestore::field_write(auth, &root, "tree", &tree_value, update_time(parent)?)?]).await
        .map_err(|e| if e == "conversation_conflict" { "rollback_tree_changed".to_string() } else { e })?;
    let back = fs.get_document(auth, &root, Some("tree")).await?.ok_or("user_not_found")?;
    if firestore::document_fields(&back)?.remove("tree").as_ref() != Some(&tree_value) { return Err("rollback_verification_failed: tree".into()); }
    report.executed = true;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v2_tree() -> Value {
        json!({"schema_version":2,"project_order":["p"],"projects":{"p":{"name":"Progetto","source_folders":[],"source_folders_by_device":{"pc":["C:\\repo"]},"conversation_ids":["a"]}},
            "standalone_conversation_ids":["b"],
            "conversations":{"a":{"title":"A","title_state":"manual","model":"m","created_at":1,"updated_at":2,"context_tokens":3},
                "b":{"title":"B","linked_from":"a","created_at":4,"updated_at":5,"context_tokens":0}}})
    }

    fn auth() -> FirestoreAuth {
        FirestoreAuth { project_id: "proj".into(), api_key: "k".into(), email: String::new(), password: String::new(), refresh_token: String::new(), uid: "u".into() }
    }

    #[test]
    fn migration_patches_only_metadata_and_verifies_every_field() {
        let tree = ChatData::from_v2(&v2_tree()).unwrap();
        let mut existing = BTreeMap::new();
        existing.insert("a".to_string(), json!({"title":"A","message_count":7,"usage":{"input_tokens":1}}).as_object().unwrap().clone());
        let writes = migration_writes(&auth(), "u", &tree, &existing, 10).unwrap();
        assert_eq!(writes.len(), 3);
        assert!(writes[0]["update"]["name"].as_str().unwrap().ends_with("users/u/projects/p"));
        // The existing chat keeps message_count and usage: they are outside the mask.
        let mask: Vec<&str> = writes[2]["updateMask"]["fieldPaths"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert!(writes[2]["update"]["name"].as_str().unwrap().ends_with("conversations/a"));
        assert!(!mask.contains(&"message_count") && !mask.contains(&"usage") && mask.contains(&"epoch") && mask.contains(&"project_id"));
        assert_eq!(writes[2]["updateTransforms"][0]["fieldPath"], "synced_at");
        // A chat without a v2 document becomes a complete empty one.
        let created: Vec<&str> = writes[1]["updateMask"]["fieldPaths"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert!(created.contains(&"message_count") && created.contains(&"created_at"));

        let decode = |w: &Value| { let mut m = firestore::document_fields(&w["update"]).unwrap(); m.insert("synced_at".into(), json!("t")); m };
        let projects = BTreeMap::from([("p".to_string(), decode(&writes[0]))]);
        let mut chats = BTreeMap::from([("b".to_string(), decode(&writes[1]))]);
        let mut a = decode(&writes[2]); a.insert("message_count".into(), json!(7));
        chats.insert("a".into(), a.clone());
        verify(&tree, &existing, &projects, &chats).unwrap();
        a.insert("message_count".into(), json!(6));
        chats.insert("a".into(), a);
        assert!(verify(&tree, &existing, &projects, &chats).unwrap_err().contains("chat a messages"));
    }

    #[test]
    fn backups_are_verified_and_bound_to_the_account() {
        let dir = std::env::temp_dir().join(format!("aurachat-migration-{}", crate::data::now_millis()));
        let documents = vec![json!({"path":"users/u","fields":{"tree":{"stringValue":"x"}},"update_time":"t"})];
        let path = write_backup(&dir, "u", &documents, true).unwrap();
        assert_eq!(read_backup(&path, "u").unwrap(), documents);
        assert_eq!(read_backup(&path, "other").unwrap_err(), "invalid_backup");
        let _ = std::fs::remove_dir_all(dir);
    }
}
