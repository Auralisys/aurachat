//! One-off move of an account from the v2 index in `users/{uid}.tree` to the v3 collections.
//! Run with AuraChat closed on every other device. Messages are never touched: the migration
//! writes `projects/{id}`, patches only the metadata of each chat, verifies everything and then
//! replaces the index with the `{"schema_version":3}` marker, which old apps refuse to load.
use crate::config::FirestoreAuth;
use crate::data::{ChatData, Conversation, Project};
use crate::firestore::{self, Firestore};
use serde_json::{json, Value};
use std::{collections::BTreeMap, io::Write, path::{Path, PathBuf}};

const BACKUP_FORMAT: &str = "aurachat-history-backup";
const MAX_DEPTH: usize = 8;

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

/// Every document under `users/{uid}` with its raw Firestore fields, so a restore is exact.
async fn export(fs: &Firestore, auth: &FirestoreAuth, uid: &str) -> Result<Vec<Value>, String> {
    let mut documents = Vec::new();
    let root = format!("users/{uid}");
    let parent = fs.get_document(auth, &root, None).await?.ok_or("user_not_found")?;
    documents.push(backup_entry(&root, &parent));
    let mut pending = vec![(root, 0usize)];
    while let Some((path, depth)) = pending.pop() {
        if depth >= MAX_DEPTH { return Err("backup_too_deep".into()); }
        for collection in fs.list_collection_ids(auth, &path).await? {
            let url = firestore::doc_url(&auth.project_id, &format!("{path}/{collection}"));
            for doc in fs.list_documents(auth, &url, &[]).await? {
                let child = format!("{path}/{collection}/{}", doc["name"].as_str().and_then(|n| n.rsplit('/').next()).ok_or("invalid_document_name")?);
                documents.push(backup_entry(&child, &doc));
                pending.push((child, depth + 1));
            }
        }
    }
    Ok(documents)
}

fn backup_entry(path: &str, doc: &Value) -> Value {
    json!({"path":path,"fields":doc.get("fields").cloned().unwrap_or(json!({})),"update_time":doc["updateTime"].clone()})
}

/// Writes the backup with `create_new`, flushes it and reads it back before anything changes remotely.
pub fn write_backup(dir: &Path, uid: &str, documents: &[Value]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("history-v2-{uid}-{}.json", crate::data::now_millis()));
    let body = json!({"format":BACKUP_FORMAT,"version":1,"uid":uid,"created_at":crate::data::now_millis(),"documents":documents});
    let bytes = serde_json::to_vec_pretty(&body).map_err(|e| e.to_string())?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    let read = read_backup(&path, uid)?;
    if read.len() != documents.len() || read != documents { return Err("backup_verification_failed".into()); }
    Ok(path)
}

pub fn read_backup(path: &Path, uid: &str) -> Result<Vec<Value>, String> {
    let body: Value = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?).map_err(|e| format!("invalid_backup: {e}"))?;
    if body["format"] != BACKUP_FORMAT || body["uid"] != uid { return Err("invalid_backup".into()); }
    body["documents"].as_array().cloned().ok_or_else(|| "invalid_backup".into())
}

fn fields_of(entry: &Value) -> Result<serde_json::Map<String, Value>, String> {
    firestore::document_fields(&json!({"fields":entry["fields"].clone()}))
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
    let placed = tree.conversations.iter().map(|c| (None, c))
        .chain(tree.projects.iter().flat_map(|p| p.conversations.iter().map(move |c| (Some(p.id.as_str()), c))));
    for (project, c) in placed {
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
    let placed = tree.conversations.iter().map(|c| (None, c))
        .chain(tree.projects.iter().flat_map(|p| p.conversations.iter().map(move |c| (Some(p.id.as_str()), c))));
    for (project, c) in placed {
        let stored = chats.get(&c.id).ok_or("migration_verification_failed")?;
        let (expected, _) = conversation_patch(c, project, existing.get(&c.id));
        for (field, value) in expected.as_object().unwrap() {
            if stored.get(field).unwrap_or(&Value::Null) != value { return Err(format!("migration_verification_failed: chat {} {field}", c.id)); }
        }
        let before = existing.get(&c.id).and_then(|e| e.get("message_count")).cloned().unwrap_or(json!(0));
        if stored.get("message_count") != Some(&before) || !stored.contains_key("synced_at") {
            return Err(format!("migration_verification_failed: chat {} messages", c.id));
        }
    }
    Ok(())
}

async fn commit_all(fs: &Firestore, auth: &FirestoreAuth, writes: Vec<Value>) -> Result<(), String> {
    for chunk in writes.chunks(400) { fs.commit(auth, chunk.to_vec()).await?; }
    Ok(())
}

async fn read_collection(fs: &Firestore, auth: &FirestoreAuth, uid: &str, collection: &str) -> Result<BTreeMap<String, serde_json::Map<String, Value>>, String> {
    let url = firestore::doc_url(&auth.project_id, &format!("users/{uid}/{collection}"));
    fs.list_documents(auth, &url, &[]).await?.iter().map(|doc| {
        let id = doc["name"].as_str().and_then(|n| n.rsplit('/').next()).ok_or("invalid_document_name")?.to_string();
        Ok((id, firestore::document_fields(doc).unwrap_or_default()))
    }).collect()
}

#[derive(Debug, serde::Serialize)]
pub struct Outcome { pub backup: String, pub projects: usize, pub conversations: usize }

/// Steps 1-6 of the plan. Fails before the marker if anything does not verify; the index stays v2.
pub async fn migrate(fs: &Firestore, auth: &FirestoreAuth, uid: &str, backup_dir: &Path) -> Result<Outcome, String> {
    crate::data::valid_id(uid)?;
    let parent = fs.get_document(auth, &format!("users/{uid}"), None).await?.ok_or("user_not_found")?;
    let tree_value = firestore::document_fields(&parent)?.remove("tree").ok_or("nothing_to_migrate")?;
    if tree_value.get("schema_version").and_then(Value::as_u64) == Some(crate::sync::SCHEMA_VERSION) { return Err("already_migrated".into()); }
    let tree = ChatData::from_v2(&tree_value)?;
    let documents = export(fs, auth, uid).await?;
    let backup = write_backup(backup_dir, uid, &documents)?;
    let prefix = format!("users/{uid}/conversations/");
    let existing: BTreeMap<String, serde_json::Map<String, Value>> = documents.iter()
        .filter_map(|d| { let id = d["path"].as_str()?.strip_prefix(&prefix)?; (!id.contains('/')).then(|| Some((id.to_string(), fields_of(d).ok()?))).flatten() })
        .collect();
    let now = crate::data::now_millis() as i64;
    commit_all(fs, auth, migration_writes(auth, uid, &tree, &existing, now)?).await?;
    verify(&tree, &existing, &read_collection(fs, auth, uid, "projects").await?, &read_collection(fs, auth, uid, "conversations").await?)?;
    let marker = firestore::field_write(auth, &format!("users/{uid}"), "tree", &json!({"schema_version":crate::sync::SCHEMA_VERSION}), firestore::version(&parent)?)?;
    fs.commit(auth, vec![marker]).await.map_err(|e| if e == "conversation_conflict" { "migration_tree_changed".into() } else { e })?;
    // The phone reads the collections now; its old published copy would only go stale.
    fs.relay_delete(auth, &format!("users/{uid}/companion/state")).await?;
    Ok(Outcome { backup: backup.display().to_string(), projects: tree.projects.len(), conversations: tree.conversations_all().count() })
}

/// Restores the v2 index and the chat documents from a backup and removes the v3 projects.
/// Messages written after the migration stay; each restored chat takes the current `message_count`,
/// so v2 apps load the whole chat instead of failing with `incomplete_conversation`.
pub async fn rollback(fs: &Firestore, auth: &FirestoreAuth, uid: &str, backup: &Path) -> Result<usize, String> {
    let documents = read_backup(backup, uid)?;
    if crate::sync::marker(fs, auth, uid).await? != crate::sync::Marker::V3 { return Err("not_migrated".into()); }
    let root = format!("users/{uid}");
    let current = read_collection(fs, auth, uid, "conversations").await?;
    let parent_entry = documents.iter().find(|d| d["path"] == root.as_str()).ok_or("invalid_backup")?;
    let tree = fields_of(parent_entry)?.remove("tree").ok_or("invalid_backup")?;
    ChatData::from_v2(&tree)?;
    let chat_prefix = format!("{root}/conversations/");
    let mut writes = Vec::new();
    for entry in &documents {
        let path = entry["path"].as_str().ok_or("invalid_backup")?;
        let chat = path.strip_prefix(&chat_prefix).filter(|id| !id.contains('/'));
        if chat.is_none() && path != format!("{root}/companion/state") { continue; }
        let mut fields = entry["fields"].clone();
        if let Some(count) = chat.and_then(|id| current.get(id)).and_then(|c| c.get("message_count")).and_then(Value::as_u64) {
            fields["message_count"] = json!({"integerValue":count.to_string()});
        }
        writes.push(json!({"update":{"name":firestore::document_name(auth, path),"fields":fields}}));
    }
    let known: std::collections::BTreeSet<&str> = documents.iter().filter_map(|d| d["path"].as_str()).collect();
    let url = firestore::doc_url(&auth.project_id, &format!("{root}/projects"));
    for doc in fs.list_documents(auth, &url, &[]).await? {
        writes.push(json!({"delete":doc["name"].clone()}));
    }
    // Chats created only in v3 have no v2 index entry: they would be invisible, so they stay as tombstones.
    for id in current.keys() {
        if !known.contains(format!("{chat_prefix}{id}").as_str()) {
            let mut write = firestore::update_write(auth, &format!("{chat_prefix}{id}"), &json!({"deleted_at":crate::data::now_millis() as i64}), None)?;
            write["updateMask"] = json!({"fieldPaths":["deleted_at"]});
            writes.push(write);
        }
    }
    let count = writes.len();
    commit_all(fs, auth, writes).await?;
    let current = fs.get_document(auth, &root, Some("tree")).await?.ok_or("user_not_found")?;
    fs.commit(auth, vec![firestore::field_write(auth, &root, "tree", &tree, firestore::version(&current)?)?]).await?;
    Ok(count)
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
        let path = write_backup(&dir, "u", &documents).unwrap();
        assert_eq!(read_backup(&path, "u").unwrap(), documents);
        assert_eq!(read_backup(&path, "other").unwrap_err(), "invalid_backup");
        let _ = std::fs::remove_dir_all(dir);
    }
}
