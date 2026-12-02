//! Read-only half of the v2 -> v3 migration: what an account contains, what a run would change, and
//! whether the live account or a backup still matches what a run expects. Nothing here writes to
//! Firestore or to disk.
use super::*;
use sha2::{Digest, Sha256};

/// Documents by path relative to `users/{uid}`, reduced to what a comparison needs (see [`normal`]).
pub(super) type Shape = BTreeMap<String, Value>;

/// Relay collections from before v3: live clients rewrite them all the time and they are not history.
const IGNORED: [&str; 4] = ["devices", "notifications", "phones", "companion"];
/// The fields of a project document that carry its content; timestamps are set by each run.
const PROJECT_FIELDS: [&str; 5] = ["name", "folders_by_device", "repo_origins", "order", "deleted_at"];
const SAMPLES: usize = 20;
const MAX_WARNINGS: usize = 50;
const ACTIVE_MS: i64 = 60_000;

/// `users/{uid}/a/b` -> `a/b`.
pub(super) fn relative<'a>(uid: &str, path: &'a str) -> Option<&'a str> {
    path.strip_prefix("users/")?.strip_prefix(uid)?.strip_prefix('/')
}

fn area(rel: &str) -> &str {
    let parts: Vec<&str> = rel.split('/').collect();
    match parts.as_slice() {
        ["conversations", _] => "chats",
        ["conversations", _, "messages", _] => "messages",
        ["conversations", _, "messages", _, "parts", _] => "parts",
        [collection, ..] => *collection,
        [] => "?",
    }
}

fn digest(fields: &Value) -> Value {
    let hash = Sha256::digest(serde_json::to_vec(fields).unwrap_or_default());
    json!(hash.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// Nulls are the same as absent fields, and `synced_at` is stamped by every v3 write.
fn clean(mut fields: Fields) -> Fields {
    fields.retain(|key, value| !value.is_null() && key != "synced_at");
    fields
}

fn project_content(fields: Fields) -> Value {
    let mut fields = clean(fields);
    fields.retain(|key, _| PROJECT_FIELDS.contains(&key.as_str()));
    Value::Object(fields)
}

/// A document in the form two states of the account are compared in: chats and projects field by
/// field, everything else (messages, parts, agents) by a hash of its fields.
pub(super) fn normal(rel: &str, entry: &Value) -> Result<Value, String> {
    let parts: Vec<&str> = rel.split('/').collect();
    Ok(match parts.as_slice() {
        ["conversations", _] => Value::Object(clean(fields_of(entry).map_err(|e| format!("unreadable_document: {rel}: {e}"))?)),
        ["projects", _] => project_content(fields_of(entry).map_err(|e| format!("unreadable_document: {rel}: {e}"))?),
        _ => digest(&entry["fields"]),
    })
}

pub(super) fn shape(uid: &str, documents: &[Value]) -> Result<Shape, String> {
    let root = format!("users/{uid}");
    let mut shape = Shape::new();
    for entry in documents {
        let path = entry["path"].as_str().ok_or("invalid_backup")?;
        let Some(rel) = relative(uid, path) else {
            if path == root { continue; }
            return Err("invalid_backup".into());
        };
        if IGNORED.contains(&rel.split('/').next().unwrap_or("")) { continue; }
        shape.insert(rel.to_string(), normal(rel, entry)?);
    }
    Ok(shape)
}

/// Where two states of the account differ, by kind of document.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Drift { pub total: usize, pub by_area: BTreeMap<String, usize>, pub samples: Vec<String> }

impl Drift {
    fn add(&mut self, kind: &str, rel: &str) {
        self.total += 1;
        *self.by_area.entry(area(rel).to_string()).or_default() += 1;
        if self.samples.len() < SAMPLES { self.samples.push(format!("{kind} {rel}")); }
    }

    pub fn summary(&self) -> String {
        let areas: Vec<String> = self.by_area.iter().map(|(area, n)| format!("{area} {n}")).collect();
        format!("{} document(s) differ ({}); e.g. {}", self.total, areas.join(", "), self.samples.iter().take(3).cloned().collect::<Vec<_>>().join(", "))
    }
}

/// `want` against `now`. A path in `optional` may be missing and one in `alt` may hold that
/// version instead: both are the states a rollback passes through when it is interrupted.
pub(super) fn compare(want: &Shape, alt: &Shape, optional: &BTreeSet<String>, now: &Shape) -> Drift {
    let mut drift = Drift::default();
    for (rel, expected) in want {
        match now.get(rel) {
            None if !optional.contains(rel) => drift.add("removed", rel),
            Some(found) if found != expected && alt.get(rel) != Some(found) => drift.add("changed", rel),
            _ => {}
        }
    }
    for rel in now.keys().filter(|rel| !want.contains_key(*rel)) { drift.add("added", rel); }
    drift
}

/// The v2 index of a backup, as stored (decoded).
pub(super) fn backup_tree_value(uid: &str, documents: &[Value]) -> Result<Value, String> {
    let root = format!("users/{uid}");
    let entry = documents.iter().find(|d| d["path"] == root.as_str()).ok_or("invalid_backup")?;
    fields_of(entry)?.remove("tree").ok_or_else(|| "invalid_backup".into())
}

pub(super) fn backup_tree(uid: &str, documents: &[Value]) -> Result<ChatData, String> {
    ChatData::from_v2(&backup_tree_value(uid, documents)?)
}

/// What the account must look like after a migration of `documents`, and what a rollback restores.
pub(super) struct After {
    pub tree: ChatData,
    /// Decoded chat documents of `documents`.
    pub existing: BTreeMap<String, Fields>,
    /// The migrated account.
    pub migrated: Shape,
    /// `documents` as they are.
    pub backup: Shape,
    /// Chats of the index that had no document: a migration creates them empty.
    pub created: BTreeSet<String>,
}

pub(super) fn after(uid: &str, documents: &[Value], tree: ChatData) -> Result<After, String> {
    let existing = collection_fields(uid, documents, "conversations")?;
    let backup = shape(uid, documents)?;
    let mut migrated = backup.clone();
    migrated.retain(|rel, _| !rel.starts_with("projects/"));
    for (order, project) in tree.projects.iter().enumerate() {
        let document = project_document(project, order, 0);
        migrated.insert(format!("projects/{}", project.id), project_content(document.as_object().cloned().unwrap_or_default()));
    }
    let mut created = BTreeSet::new();
    for (project, chat) in placed(&tree) {
        let have = existing.get(&chat.id);
        let (patch, _) = conversation_patch(chat, project, have);
        let mut fields = have.cloned().unwrap_or_default();
        fields.extend(patch.as_object().cloned().unwrap_or_default());
        if have.is_none() { created.insert(chat.id.clone()); }
        migrated.insert(format!("conversations/{}", chat.id), Value::Object(clean(fields)));
    }
    Ok(After { tree, existing, migrated, backup, created })
}

fn message_index(id: &str) -> Option<usize> {
    (id.len() == 13 && id.starts_with('m') && id[1..].bytes().all(|b| b.is_ascii_digit())).then(|| id[1..].parse().ok()).flatten()
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Preflight {
    /// `v2` (ready unless blocked), `v3`, `empty`, `missing` or `unsupported`.
    pub schema: String,
    pub ready: bool,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub projects: usize,
    pub conversations: usize,
    pub documents: usize,
    pub messages: usize,
    pub parts: usize,
    /// Documents per kind: chats, messages, parts, projects, agents, devices...
    pub collections: BTreeMap<String, usize>,
    /// Writes and commits a run would send, the marker and the phone copy included.
    pub writes: usize,
    pub commits: usize,
    pub active_devices: usize,
    /// Exact size of the backup file a run would write.
    pub backup_bytes: u64,
    pub backup_dir: String,
}

fn blocker_schema(code: &str) -> &'static str {
    match code {
        "already_migrated" => "v3",
        "nothing_to_migrate" => "empty",
        "user_not_found" => "missing",
        _ => "unsupported",
    }
}

fn dir_problem(dir: &Path) -> Option<String> {
    let mut at = dir;
    loop {
        match std::fs::metadata(at) {
            Ok(meta) if meta.is_dir() => return None,
            Ok(_) => return Some(format!("{} exists and is not a folder", at.display())),
            Err(_) => match at.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => at = parent,
                _ => return None,
            },
        }
    }
}

/// Reads the account (the same walk a run starts with) and reports what a run would do and what
/// stands in its way. It writes nothing, locally or remotely; free disk space is not checked.
pub async fn preflight(fs: &Firestore, auth: &FirestoreAuth, uid: &str, backup_dir: &Path, own_device: Option<&str>) -> Result<Preflight, String> {
    let mut report = Preflight { backup_dir: backup_dir.display().to_string(), ..Preflight::default() };
    if let Some(problem) = dir_problem(backup_dir) { report.blockers.push(format!("backup_dir_unusable: {problem}")); }
    let tree = match read_index(fs, auth, uid).await? {
        Index::Blocked(code) => {
            report.schema = blocker_schema(&code).into();
            report.blockers.push(if report.schema == "unsupported" { format!("unsupported_tree: {code}") } else { code });
            return Ok(report);
        }
        Index::V2 { tree, .. } => tree,
    };
    report.schema = "v2".into();
    let documents = export(fs, auth, uid).await?;
    let plan = after(uid, &documents, tree)?;
    report.projects = plan.tree.projects.len();
    report.conversations = plan.tree.conversations_all().count();
    report.documents = documents.len();
    let now = crate::data::now_millis() as i64;
    let mut warnings = survey(uid, &documents, &plan, own_device, now, &mut report);
    let writes = migration_writes(auth, uid, &plan.tree, &plan.existing, now)?.len() + stale_projects(auth, uid, &documents, &plan.tree).len() + 2;
    report.writes = writes;
    report.commits = (writes - 2).div_ceil(COMMIT_CHUNK) + 2;
    report.backup_bytes = backup_size(uid, pristine(uid, &documents), &documents)?;
    let earlier = list_backups(backup_dir, uid).len();
    if earlier > 0 { warnings.push(format!("{earlier} earlier backup(s) of this account are in {}", backup_dir.display())); }
    if warnings.len() > MAX_WARNINGS {
        let more = warnings.len() - MAX_WARNINGS;
        warnings.truncate(MAX_WARNINGS);
        warnings.push(format!("...and {more} more"));
    }
    report.warnings = warnings;
    report.ready = report.blockers.is_empty();
    Ok(report)
}

/// Counts the account by kind of document and lists what looks inconsistent. Messages are only
/// backed up, never touched, so these are warnings.
fn survey(uid: &str, documents: &[Value], plan: &After, own_device: Option<&str>, now: i64, report: &mut Preflight) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut ids: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    // (chat, message) -> (parts declared by the header, parts found)
    let mut chunks: BTreeMap<(&str, &str), (Option<i64>, usize)> = BTreeMap::new();
    let mut leftovers = (0usize, 0usize);
    for entry in documents {
        let Some(rel) = entry["path"].as_str().and_then(|p| relative(uid, p)) else { continue };
        *report.collections.entry(area(rel).to_string()).or_default() += 1;
        let parts: Vec<&str> = rel.split('/').collect();
        match parts.as_slice() {
            ["conversations", _] if entry["fields"].get("synced_at").is_some() => leftovers.1 += 1,
            ["projects", _] => leftovers.0 += 1,
            ["conversations", chat, "messages", message] => {
                ids.entry(chat).or_default().insert(message);
                if entry["fields"]["chunked"]["booleanValue"] == true {
                    let declared = entry["fields"]["part_count"]["integerValue"].as_str().and_then(|n| n.parse().ok());
                    chunks.entry((chat, message)).or_default().0 = Some(declared.unwrap_or(-1));
                }
            }
            ["conversations", chat, "messages", message, "parts", _] => chunks.entry((chat, message)).or_default().1 += 1,
            ["devices", id] if Some(*id) != own_device => {
                let seen = &entry["fields"]["last_seen"];
                let seen = seen["integerValue"].as_str().and_then(|n| n.parse::<i64>().ok()).or_else(|| seen["doubleValue"].as_f64().map(|n| n as i64));
                if seen.is_some_and(|t| now.saturating_sub(t) < ACTIVE_MS) { report.active_devices += 1; }
            }
            _ => {}
        }
    }
    report.messages = report.collections.get("messages").copied().unwrap_or(0);
    report.parts = report.collections.get("parts").copied().unwrap_or(0);
    if report.active_devices > 0 {
        warnings.push(format!("{} other device(s) were active in the last minute: close AuraChat on every other device before migrating", report.active_devices));
    }
    if leftovers.0 > 0 || leftovers.1 > 0 {
        warnings.push(format!("a previous run left {} project(s) and {} chat(s) already carrying v3 fields: a run starts from there and its backup will not be the pristine v2 state", leftovers.0, leftovers.1));
    }
    for id in plan.created.iter() { warnings.push(format!("chat {id} is in the index but has no document: a run creates it empty")); }
    for id in plan.existing.keys().filter(|id| !plan.tree.find_conversation(id).is_some()) {
        warnings.push(format!("chat {id} has a document but is not in the index: it stays as it is and v3 will not list it"));
    }
    // Messages under a chat document that does not exist are never listed, so they cannot be reported here.
    for (chat, fields) in &plan.existing {
        let count = fields.get("message_count").and_then(Value::as_i64);
        let found = ids.get(chat.as_str());
        let Some(count) = count else {
            warnings.push(format!("chat {chat} has no message_count (a first save that never finished?): v3 skips it until it has one"));
            continue;
        };
        let count = count.max(0) as usize;
        let present = found.map_or(0, |f| f.iter().filter_map(|id| message_index(id)).filter(|&i| i < count).count());
        let missing = count - present;
        let extra = found.map_or(0, BTreeSet::len) - present;
        if missing > 0 { warnings.push(format!("chat {chat}: {missing} of {count} message(s) are missing")); }
        if extra > 0 { warnings.push(format!("chat {chat}: {extra} message document(s) beyond message_count or with an unexpected id")); }
    }
    for ((chat, message), (declared, found)) in chunks {
        if declared != Some(found as i64) { warnings.push(format!("chat {chat} {message}: header declares {} part(s), {found} found", declared.map_or("?".into(), |n| n.to_string()))); }
    }
    warnings
}

/// `projects/*` documents a run must delete because the index has no such project.
pub(super) fn stale_projects(auth: &FirestoreAuth, uid: &str, documents: &[Value], tree: &ChatData) -> Vec<Value> {
    let prefix = format!("users/{uid}/projects/");
    documents.iter().filter_map(|d| d["path"].as_str()).filter_map(|path| {
        let id = path.strip_prefix(&prefix).filter(|id| !id.contains('/'))?;
        (!tree.projects.iter().any(|p| p.id == id)).then(|| json!({"delete":firestore::document_name(auth, path)}))
    }).collect()
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct BackupInfo { pub path: String, pub bytes: u64, pub created_at: i64 }

/// The backups of `uid` in `dir`, oldest first. Only file names are read.
pub fn list_backups(dir: &Path, uid: &str) -> Vec<BackupInfo> {
    let prefix = format!("history-v2-{uid}-");
    let mut found: Vec<BackupInfo> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let created_at = name.strip_prefix(&prefix)?.strip_suffix(".json")?.parse().ok()?;
        Some(BackupInfo { path: entry.path().display().to_string(), bytes: entry.metadata().ok()?.len(), created_at })
    }).collect();
    found.sort_by_key(|b| b.created_at);
    found
}

/// The backup a rollback should use when none is named: the newest one that holds the original v2
/// state (a run that was interrupted and repeated leaves a later, non-pristine one), else the newest.
pub fn default_backup(dir: &Path, uid: &str) -> Option<PathBuf> {
    let found = list_backups(dir, uid);
    let pristine = found.iter().rev().find(|b| load_backup(Path::new(&b.path), uid).is_ok_and(|l| l.pristine == Some(true)));
    pristine.or(found.last()).map(|b| PathBuf::from(&b.path))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct BackupReport {
    pub path: String,
    pub bytes: u64,
    pub created_at: i64,
    /// Whether the backup holds the account as v2 left it (`None`: written before the flag existed).
    pub pristine: Option<bool>,
    pub documents: usize,
    pub projects: usize,
    pub conversations: usize,
    pub messages: usize,
    pub parts: usize,
}

/// Checks a backup file without touching Firestore: format, account, paths, the v2 index and every
/// chat document must be readable, so that a restore from it can be planned.
pub fn verify_backup(path: &Path, uid: &str) -> Result<BackupReport, String> {
    let backup = load_backup(path, uid)?;
    let mut seen = BTreeSet::new();
    let mut report = BackupReport { path: path.display().to_string(), bytes: std::fs::metadata(path).map_err(|e| e.to_string())?.len(),
        created_at: backup.created_at, pristine: backup.pristine, documents: backup.documents.len(), projects: 0, conversations: 0, messages: 0, parts: 0 };
    for entry in &backup.documents {
        let doc = entry["path"].as_str().ok_or("invalid_backup")?;
        if !seen.insert(doc) { return Err(format!("invalid_backup: duplicate document {doc}")); }
        if doc != format!("users/{uid}") && relative(uid, doc).is_none() { return Err(format!("invalid_backup: {doc} is outside users/{uid}")); }
        if !entry["fields"].is_object() { return Err(format!("invalid_backup: {doc} has no fields")); }
        match area(relative(uid, doc).unwrap_or("")) {
            "messages" => report.messages += 1,
            "parts" => report.parts += 1,
            _ => {}
        }
    }
    let tree = backup_tree(uid, &backup.documents).map_err(|e| format!("invalid_backup: {e}"))?;
    report.projects = tree.projects.len();
    report.conversations = tree.conversations_all().count();
    after(uid, &backup.documents, tree).map_err(|e| format!("invalid_backup: {e}"))?;
    Ok(report)
}
