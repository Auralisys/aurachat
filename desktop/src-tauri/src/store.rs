//! History of each account on the local `aurachat.db`. Reads never touch the network; every write
//! also enqueues the changed entity, which `sync` later sends to Firestore v3.
use crate::data::{now_millis, valid_id, ChatData, Conversation, Project};
use crate::llm::ChatMessage;
use crate::localdb::{enqueue, sql, LocalDb};
use rusqlite::{params, Connection, OptionalExtension};
use std::{collections::{BTreeMap, HashMap}, path::{Path, PathBuf}, sync::{Arc, Mutex}};

pub struct Store { root: PathBuf, dbs: Mutex<HashMap<String, Arc<LocalDb>>> }

#[derive(Debug, Clone, serde::Serialize)]
pub struct SearchHit { pub conversation_id: String, pub title: String, pub seq: i64, pub snippet: String }

impl Store {
    pub fn new(config_dir: &Path) -> Self { Self { root: config_dir.join("accounts"), dbs: Mutex::default() } }

    pub fn db(&self, uid: &str) -> Result<Arc<LocalDb>, String> {
        valid_id(uid)?;
        if let Some(db) = self.dbs.lock().unwrap().get(uid) { return Ok(db.clone()); }
        let db = Arc::new(LocalDb::open(&self.root.join(uid).join("aurachat.db"))?);
        Ok(self.dbs.lock().unwrap().entry(uid.into()).or_insert(db).clone())
    }

    #[cfg(test)]
    pub fn memory(uid: &str) -> Self {
        let store = Self::new(&std::env::temp_dir());
        store.dbs.lock().unwrap().insert(uid.into(), Arc::new(LocalDb::memory().unwrap()));
        store
    }

    /// Closes the database of an account after logout; the file stays on disk for the next login.
    pub fn forget(&self, uid: &str) { self.dbs.lock().unwrap().remove(uid); }

    pub fn load_tree(&self, uid: &str) -> Result<ChatData, String> { let db = self.db(uid)?; db.read(read_tree) }

    /// Current index with the histories of `loaded` kept where the stored revision did not move.
    pub fn refreshed(&self, uid: &str, loaded: &ChatData) -> Result<ChatData, String> {
        let mut tree = self.load_tree(uid)?;
        for source in loaded.conversations_all().filter(|c| c.messages_loaded) {
            if let Some(target) = tree.find_conversation_mut(&source.id) {
                if target.revision == source.revision { target.adopt_history(source); }
            }
        }
        Ok(tree)
    }

    /// Saves sidebar metadata. New chats start empty and messages change only through
    /// `save_conversation`, except feedback, which the sidebar toggles in place.
    pub fn save_tree(&self, uid: &str, desired: &ChatData) -> Result<ChatData, String> { self.save_edit(uid, None, desired) }

    /// Like `save_tree`, but applies only the changes from `base` to `desired` over the stored index,
    /// inside the same transaction, so chats pulled from other devices meanwhile are never reverted.
    pub fn save_edit(&self, uid: &str, base: Option<&ChatData>, desired: &ChatData) -> Result<ChatData, String> {
        desired.index()?;
        let db = self.db(uid)?;
        let saved = db.write(|tx| {
            let desired = match base {
                Some(base) => ChatData::rebase(base, desired, &sql(read_tree(tx))?)?,
                None => desired.clone(),
            };
            save_index(tx, &desired)?;
            Ok(desired)
        })?;
        self.refreshed(uid, &saved)
    }

    /// Edits the stored index in one transaction: the closure sees the current index, never a stale copy.
    pub fn edit_tree(&self, uid: &str, edit: impl FnOnce(&mut ChatData) -> Result<(), String>) -> Result<ChatData, String> {
        let db = self.db(uid)?;
        db.write(|tx| {
            let mut current = sql(read_tree(tx))?;
            edit(&mut current)?;
            current.index()?;
            save_index(tx, &current)
        })?;
        self.load_tree(uid)
    }

    /// Changes the metadata of one chat over the stored index, leaving every other chat as stored.
    pub fn edit_conversation(&self, uid: &str, id: &str, edit: impl FnOnce(&mut Conversation)) -> Result<ChatData, String> {
        self.edit_tree(uid, |tree| { edit(tree.find_conversation_mut(id).ok_or("conversation_not_found")?); Ok(()) })
    }

    /// Removes one chat (tombstone) without touching the rest of the index.
    pub fn delete_conversation(&self, uid: &str, id: &str) -> Result<ChatData, String> {
        let db = self.db(uid)?;
        db.write(|tx| {
            let live: i64 = sql(tx.query_row("SELECT count(*) FROM conversations WHERE id=?1 AND deleted_at IS NULL", [id], |r| r.get(0)))?;
            if live == 0 { return Err("conversation_not_found".into()); }
            tombstone_conversation(tx, id, now_millis() as i64)
        })?;
        self.load_tree(uid)
    }

    pub fn load_conversation(&self, uid: &str, id: &str) -> Result<Conversation, String> {
        valid_id(id)?;
        let db = self.db(uid)?;
        db.read(|c| {
            let tree = read_tree(c)?;
            let mut conversation = match tree.find_conversation(id) { Some(found) => found.clone(), None => return Ok(None) };
            conversation.messages = read_messages(c, id).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
            conversation.messages_loaded = true;
            Ok(Some(conversation))
        })?.ok_or_else(|| "conversation_not_found".into())
    }

    /// Writes a turn: the chat's messages and the index around it, atomically with the outbox row.
    pub fn save_conversation(&self, uid: &str, conversation: &Conversation, tree: &ChatData) -> Result<Conversation, String> {
        valid_id(&conversation.id)?;
        if !conversation.messages_loaded { return Err("conversation_not_loaded".into()); }
        let db = self.db(uid)?;
        let revision = db.write(|tx| {
            let stored: Option<(i64, Option<i64>)> = sql(tx.query_row("SELECT revision, deleted_at FROM conversations WHERE id=?1",
                [&conversation.id], |r| Ok((r.get(0)?, r.get(1)?))).optional())?;
            match stored {
                Some((_, Some(_))) => return Err("conversation_not_found".into()),
                Some((revision, None)) if conversation.revision.as_deref() != Some(revision.to_string().as_str()) => return Err("conversation_conflict".into()),
                None if conversation.revision.is_some() => return Err("conversation_not_found".into()),
                _ => {}
            }
            let mut current = sql(read_tree(tx))?;
            match current.find_conversation_mut(&conversation.id) {
                Some(stored) => *stored = conversation.clone(),
                None => {
                    // A chat created by this caller but not stored yet keeps its place in the caller's tree.
                    match tree.project_of(&conversation.id) {
                        Some(project) => current.projects.iter_mut().find(|p| p.id == project.id).ok_or("project_not_found")?.conversations.insert(0, conversation.clone()),
                        None if tree.find_conversation(&conversation.id).is_some() => current.conversations.insert(0, conversation.clone()),
                        None => return Err("conversation_not_found".into()),
                    }
                }
            }
            current.index()?;
            apply_index(tx, &current)?;
            write_messages(tx, &conversation.id, &conversation.messages)?;
            sql(tx.execute("UPDATE conversations SET usage=?2 WHERE id=?1", params![conversation.id, json(&conversation.usage)?]))?;
            bump(tx, &conversation.id)
        })?;
        let mut saved = conversation.clone();
        saved.revision = Some(revision.to_string());
        Ok(saved)
    }

    /// Compare-and-set of the generated title, so a manual rename made meanwhile always wins.
    pub fn update_auto_title(&self, uid: &str, id: &str, expected_title: &str, expected_state: &str, title: &str, state: &str) -> Result<bool, String> {
        let db = self.db(uid)?;
        db.write(|tx| {
            let changed = sql(tx.execute("UPDATE conversations SET title=?2, title_state=?3 WHERE id=?1 AND title=?4 AND title_state=?5 AND deleted_at IS NULL",
                params![id, title, state, expected_title, expected_state]))?;
            if changed > 0 { enqueue(tx, &format!("conversation:{id}"))?; }
            Ok(changed > 0)
        })
    }

    /// Full-text search over every chat of the account, newest relevant matches first.
    pub fn search(&self, uid: &str, query: &str, limit: usize) -> Result<Vec<SearchHit>, String> {
        search_in(&*self.db(uid)?, query, limit)
    }
}

/// `Store::search` on an open database; `seq` is the index of the message in its chat.
pub fn search_in(db: &LocalDb, query: &str, limit: usize) -> Result<Vec<SearchHit>, String> {
    let terms: Vec<String> = query.split_whitespace().take(12).map(|t| format!("\"{}\"", t.replace('"', "\"\""))).collect();
    if terms.is_empty() { return Ok(vec![]); }
    db.read(|c| {
        let mut statement = c.prepare("SELECT f.conversation_id, c.title, f.seq, snippet(messages_fts, 0, '[', ']', '…', 12)
            FROM messages_fts f JOIN conversations c ON c.id = f.conversation_id
            WHERE messages_fts MATCH ?1 AND c.deleted_at IS NULL ORDER BY rank LIMIT ?2")?;
        let rows = statement.query_map(params![terms.join(" "), limit.min(200) as i64], |r| Ok(SearchHit {
            conversation_id: r.get(0)?, title: r.get(1)?, seq: r.get(2)?, snippet: r.get(3)? }))?;
        rows.collect()
    })
}

fn json<T: serde::Serialize>(value: &T) -> Result<String, String> { serde_json::to_string(value).map_err(|e| e.to_string()) }

fn without_feedback(message: &ChatMessage) -> Result<serde_json::Value, String> {
    let mut value = serde_json::to_value(message).map_err(|e| e.to_string())?;
    if let Some(object) = value.as_object_mut() { object.remove("feedback"); }
    Ok(value)
}

fn bump(tx: &Connection, id: &str) -> Result<i64, String> {
    sql(tx.execute("UPDATE conversations SET revision=revision+1 WHERE id=?1", [id]))?;
    enqueue(tx, &format!("conversation:{id}"))?;
    sql(tx.query_row("SELECT revision FROM conversations WHERE id=?1", [id], |r| r.get(0)))
}

/// Writes a whole sidebar index: metadata of every chat plus feedback toggles on loaded chats.
fn save_index(tx: &Connection, desired: &ChatData) -> Result<(), String> {
    let current = sql(read_tree(tx))?;
    let mut feedback = Vec::new();
    for c in desired.conversations_all() {
        let Some(stored) = current.find_conversation(&c.id) else {
            if !c.messages.is_empty() { return Err("use_save_conversation".into()); }
            continue;
        };
        if !c.messages_loaded { continue; }
        let messages = read_messages(tx, &c.id)?;
        if json(&messages)? == json(&c.messages)? { continue; }
        if stored.revision != c.revision { return Err("conversation_conflict".into()); }
        if messages.len() != c.messages.len() { return Err("use_save_conversation".into()); }
        for (before, after) in messages.iter().zip(&c.messages) {
            if without_feedback(before)? != without_feedback(after)? { return Err("use_save_conversation".into()); }
        }
        feedback.push(c);
    }
    apply_index(tx, desired)?;
    for c in feedback {
        write_messages(tx, &c.id, &c.messages)?;
        bump(tx, &c.id)?;
    }
    Ok(())
}

/// Live index of the account; tombstones and chats whose project is not known yet stay hidden.
pub fn read_tree(c: &Connection) -> rusqlite::Result<ChatData> {
    let mut projects = Vec::new();
    {
        let mut statement = c.prepare("SELECT id, name, folders_by_device, repo_origins FROM projects WHERE deleted_at IS NULL ORDER BY position, created_at, id")?;
        let rows = statement.query_map([], |r| {
            let folders: String = r.get(2)?; let origins: String = r.get(3)?;
            Ok(Project { id: r.get(0)?, name: r.get(1)?, source_folders: vec![],
                folders_by_device: serde_json::from_str(&folders).unwrap_or_default(),
                repo_origins: serde_json::from_str(&origins).unwrap_or_default(), conversations: vec![] })
        })?;
        for row in rows { let mut project = row?; project.resolve_device_folders(); projects.push(project); }
    }
    let mut standalone = Vec::new();
    let mut statement = c.prepare("SELECT id, project_id, agent_id, type, title, title_state, model, linked_from, created_at, updated_at,
        context_tokens, usage, revision, origin, task_id FROM conversations WHERE deleted_at IS NULL ORDER BY position, created_at DESC, id")?;
    let rows = statement.query_map([], |r| {
        let usage: Option<String> = r.get(11)?;
        let mut conversation = Conversation::new(&r.get::<_, String>(0)?, &r.get::<_, String>(4)?);
        conversation.agent_id = r.get(2)?; conversation.kind = r.get(3)?; conversation.title_state = r.get(5)?;
        conversation.model = r.get(6)?; conversation.linked_from = r.get(7)?;
        conversation.created_at = r.get::<_, i64>(8)? as u64; conversation.updated_at = r.get::<_, i64>(9)? as u64;
        conversation.context_tokens = r.get::<_, i64>(10)? as u64;
        conversation.usage = usage.and_then(|u| serde_json::from_str(&u).ok()).unwrap_or_default();
        conversation.revision = Some(r.get::<_, i64>(12)?.to_string());
        conversation.origin = r.get(13)?; conversation.task_id = r.get(14)?;
        conversation.messages_loaded = false;
        Ok((r.get::<_, Option<String>>(1)?, conversation))
    })?;
    for row in rows {
        let (project, conversation) = row?;
        match project {
            None => standalone.push(conversation),
            Some(id) => if let Some(project) = projects.iter_mut().find(|p| p.id == id) { project.conversations.push(conversation); },
        }
    }
    Ok(ChatData { projects, conversations: standalone })
}

pub fn read_messages(c: &Connection, id: &str) -> Result<Vec<ChatMessage>, String> {
    let mut statement = sql(c.prepare("SELECT body FROM messages WHERE conversation_id=?1 ORDER BY seq"))?;
    let bodies = sql(sql(statement.query_map([id], |r| r.get::<_, String>(0)))?.collect::<rusqlite::Result<Vec<_>>>())?;
    bodies.iter().map(|body| serde_json::from_str(body).map_err(|e| format!("invalid_message: {e}"))).collect()
}

/// Upserts projects and chat metadata of `desired` and tombstones what disappeared from the live index.
pub fn apply_index(tx: &Connection, desired: &ChatData) -> Result<(), String> {
    let current = sql(read_tree(tx))?;
    let now = now_millis() as i64;
    for (position, p) in desired.projects.iter().enumerate() {
        let before = current.projects.iter().position(|old| old.id == p.id);
        let unchanged = before.is_some_and(|i| { let old = &current.projects[i]; i == position && old.name == p.name && old.folders_by_device == p.folders_by_device && old.repo_origins == p.repo_origins });
        if unchanged { continue; }
        sql(tx.execute("INSERT INTO projects(id,name,folders_by_device,repo_origins,position,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)
            ON CONFLICT(id) DO UPDATE SET name=excluded.name, folders_by_device=excluded.folders_by_device, repo_origins=excluded.repo_origins,
            position=excluded.position, updated_at=excluded.updated_at, deleted_at=NULL",
            params![p.id, p.name, json(&p.folders_by_device)?, json(&p.repo_origins)?, position as i64, now]))?;
        enqueue(tx, &format!("project:{}", p.id))?;
    }
    for old in current.projects.iter().filter(|old| !desired.projects.iter().any(|p| p.id == old.id)) {
        sql(tx.execute("UPDATE projects SET deleted_at=?2, updated_at=?2 WHERE id=?1", params![old.id, now]))?;
        enqueue(tx, &format!("project:{}", old.id))?;
    }
    let placed = desired.conversations.iter().map(|c| (None, c))
        .chain(desired.projects.iter().flat_map(|p| p.conversations.iter().map(move |c| (Some(p.id.as_str()), c))));
    let mut positions: BTreeMap<Option<&str>, i64> = BTreeMap::new();
    for (project, c) in placed {
        let position = { let next = positions.entry(project).or_default(); *next += 1; *next - 1 };
        let old_project = current.project_of(&c.id).map(|p| p.id.as_str());
        let metadata = |c: &Conversation| (c.title.clone(), c.title_state.clone(), c.model.clone(), c.linked_from.clone(), c.agent_id.clone(), c.kind.clone(), c.created_at, c.updated_at, c.context_tokens, c.origin.clone(), c.task_id.clone());
        match current.find_conversation(&c.id) {
            Some(old) if metadata(old) == metadata(c) && old_project == project => {
                sql(tx.execute("UPDATE conversations SET position=?2 WHERE id=?1", params![c.id, position]))?;
                continue;
            }
            Some(_) => { sql(tx.execute("UPDATE conversations SET project_id=?2, agent_id=?3, type=?4, title=?5, title_state=?6, model=?7, linked_from=?8,
                created_at=?9, updated_at=?10, context_tokens=?11, position=?12, origin=coalesce(?13,origin), task_id=coalesce(?14,task_id) WHERE id=?1",
                params![c.id, project, c.agent_id, c.kind, c.title, c.title_state, c.model, c.linked_from, c.created_at as i64, c.updated_at as i64, c.context_tokens as i64, position, c.origin, c.task_id]))?; }
            None => {
                let tombstoned: bool = sql(tx.query_row("SELECT count(*) FROM conversations WHERE id=?1", [&c.id], |r| r.get::<_, i64>(0)))? > 0;
                if tombstoned { return Err("conversation_not_found".into()); }
                sql(tx.execute("INSERT INTO conversations(id,project_id,agent_id,type,title,title_state,model,linked_from,created_at,updated_at,context_tokens,position,writer_device,origin,task_id)
                    VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                    params![c.id, project, c.agent_id, c.kind, c.title, c.title_state, c.model, c.linked_from, c.created_at as i64, c.updated_at as i64, c.context_tokens as i64, position, crate::companion::identity().0, c.origin, c.task_id]))?;
            }
        }
        enqueue(tx, &format!("conversation:{}", c.id))?;
    }
    for old in current.conversations_all().filter(|old| desired.find_conversation(&old.id).is_none()) {
        tombstone_conversation(tx, &old.id, now)?;
    }
    Ok(())
}

pub fn tombstone_conversation(tx: &Connection, id: &str, now: i64) -> Result<(), String> {
    sql(tx.execute("DELETE FROM messages_fts WHERE rowid IN (SELECT fts_rowid FROM messages WHERE conversation_id=?1)", [id]))?;
    sql(tx.execute("DELETE FROM messages WHERE conversation_id=?1", [id]))?;
    sql(tx.execute("UPDATE conversations SET deleted_at=?2, updated_at=?2, message_count=0 WHERE id=?1", params![id, now]))?;
    enqueue(tx, &format!("conversation:{id}"))
}

/// Stores the full message list of a chat. Appending keeps the epoch; changing or removing an
/// existing message starts a new epoch from the first changed position, unless an unsent rewrite
/// already did, so other devices know which part to download again.
pub fn write_messages(tx: &Connection, id: &str, messages: &[ChatMessage]) -> Result<bool, String> {
    let existing: Vec<String> = {
        let mut statement = sql(tx.prepare("SELECT body FROM messages WHERE conversation_id=?1 ORDER BY seq"))?;
        let rows = sql(statement.query_map([id], |r| r.get::<_, String>(0)))?;
        sql(rows.collect::<rusqlite::Result<Vec<_>>>())?
    };
    let bodies = messages.iter().map(json).collect::<Result<Vec<_>, _>>()?;
    let changed: Vec<usize> = (0..bodies.len()).filter(|&i| existing.get(i) != Some(&bodies[i])).collect();
    let rewrite = match (changed.iter().copied().find(|&i| i < existing.len()), (bodies.len() < existing.len()).then_some(bodies.len())) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    if changed.is_empty() && rewrite.is_none() { return Ok(false); }
    if let Some(agent) = id.strip_suffix("-direct") {
        let incoming = |m: &ChatMessage| m.role == "assistant" || m.author.is_some();
        let mut cut = existing.len().min(messages.len());
        for &i in changed.iter().take_while(|&&i| i < existing.len()) {
            let old: ChatMessage = serde_json::from_str(&existing[i]).map_err(|e| e.to_string())?;
            let new = &messages[i];
            // Metadata edits (feedback, closing a session) are not new messages.
            if old.created_at != new.created_at || old.role != new.role || old.content != new.content {
                cut = i;
                break;
            }
        }
        let old = existing[cut..].iter().map(|b| serde_json::from_str::<ChatMessage>(b).map(|m| i64::from(incoming(&m))))
            .sum::<Result<i64, _>>().map_err(|e| e.to_string())?;
        let new = messages[cut..].iter().filter(|m| incoming(m)).count() as i64;
        if (old != 0 || new != 0) && sql(tx.execute("UPDATE agents SET unread=max(0,unread-?3)+?4
            WHERE id=?1 AND direct_chat_id=?2 AND deleted_at IS NULL", params![agent, id, old, new]))? > 0 {
            enqueue(tx, &format!("agent:{agent}"))?;
        }
    }
    let (mut epoch, remote_epoch, rewritten_from): (i64, i64, Option<i64>) = sql(tx.query_row(
        "SELECT epoch, remote_epoch, rewritten_from FROM conversations WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))))?;
    let mut from = rewritten_from;
    if let Some(first) = rewrite {
        let first = first as i64;
        if epoch > remote_epoch { from = Some(from.map_or(first, |f| f.min(first))); } else { epoch += 1; from = Some(first); }
    }
    sql(tx.execute("DELETE FROM messages_fts WHERE rowid IN (SELECT fts_rowid FROM messages WHERE conversation_id=?1 AND seq>=?2)", params![id, bodies.len() as i64]))?;
    sql(tx.execute("DELETE FROM messages WHERE conversation_id=?1 AND seq>=?2", params![id, bodies.len() as i64]))?;
    for i in changed {
        sql(tx.execute("DELETE FROM messages_fts WHERE rowid=(SELECT fts_rowid FROM messages WHERE conversation_id=?1 AND seq=?2)", params![id, i as i64]))?;
        sql(tx.execute("INSERT INTO messages_fts(content, conversation_id, seq) VALUES(?1,?2,?3)", params![messages[i].content, id, i as i64]))?;
        let fts = tx.last_insert_rowid();
        sql(tx.execute("INSERT INTO messages(conversation_id,seq,epoch,body,dirty,fts_rowid) VALUES(?1,?2,?3,?4,1,?5)
            ON CONFLICT(conversation_id,seq) DO UPDATE SET epoch=excluded.epoch, body=excluded.body, dirty=1, fts_rowid=excluded.fts_rowid",
            params![id, i as i64, epoch, bodies[i], fts]))?;
    }
    sql(tx.execute("UPDATE conversations SET message_count=?2, epoch=?3, rewritten_from=?4 WHERE id=?1", params![id, bodies.len() as i64, epoch, from]))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(role: &str, content: &str) -> ChatMessage {
        serde_json::from_value(serde_json::json!({"role":role,"content":content})).unwrap()
    }

    fn outbox(store: &Store) -> Vec<String> {
        store.db("u").unwrap().read(|c| { let mut s = c.prepare("SELECT key FROM outbox ORDER BY key")?; let rows = s.query_map([], |r| r.get(0))?; rows.collect() }).unwrap()
    }

    #[test]
    fn chats_open_locally_with_epochs_feedback_and_conflicts() {
        let store = Store::memory("u");
        let mut tree = ChatData::default();
        tree.projects.push(Project { id: "p".into(), name: "P".into(), source_folders: vec![], folders_by_device: BTreeMap::new(), repo_origins: vec!["o".into()], conversations: vec![Conversation::new("c", "Chat")] });
        tree.conversations.push(Conversation::new("solo", "Solo"));
        let mut with_message = tree.clone(); with_message.conversations[0].messages.push(message("user", "x"));
        assert_eq!(store.save_tree("u", &with_message).unwrap_err(), "use_save_conversation");
        let tree = store.save_tree("u", &tree).unwrap();
        assert_eq!(outbox(&store), ["conversation:c", "conversation:solo", "project:p"]);
        let mut chat = store.load_conversation("u", "c").unwrap();
        assert!(chat.messages_loaded && chat.messages.is_empty());
        chat.messages = vec![message("user", "ciao mondo"), message("assistant", "risposta")];
        let saved = store.save_conversation("u", &chat, &tree).unwrap();
        let stale = chat.clone();
        assert_eq!(store.save_conversation("u", &stale, &tree).unwrap_err(), "conversation_conflict");
        let epoch = |store: &Store| store.db("u").unwrap().read(|c| c.query_row("SELECT epoch, rewritten_from, message_count FROM conversations WHERE id='c'", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, i64>(2)?)))).unwrap();
        assert_eq!(epoch(&store), (0, None, 2));
        let mut loaded = store.load_conversation("u", "c").unwrap();
        assert_eq!(loaded.revision, saved.revision);
        assert_eq!(store.search("u", "mondo", 10).unwrap()[0].conversation_id, "c");
        // Feedback goes through the sidebar save and rewrites from that message.
        let mut sidebar = store.refreshed("u", &tree).unwrap();
        loaded.messages[1].feedback = Some(true);
        *sidebar.find_conversation_mut("c").unwrap() = loaded.clone();
        let sidebar = store.save_tree("u", &sidebar).unwrap();
        assert_eq!(epoch(&store), (1, Some(1), 2));
        assert_eq!(store.load_conversation("u", "c").unwrap().messages[1].feedback, Some(true));
        // A second unsent rewrite keeps the epoch and lowers the restart point.
        let mut edited = store.load_conversation("u", "c").unwrap();
        edited.messages.truncate(0); edited.messages.push(message("user", "nuovo"));
        store.save_conversation("u", &edited, &sidebar).unwrap();
        assert_eq!(epoch(&store), (1, Some(0), 1));
        assert!(store.search("u", "mondo", 10).unwrap().is_empty());
        assert!(store.update_auto_title("u", "c", "Chat", "", "x", "auto").is_ok_and(|changed| !changed));
        let mut removed = store.load_tree("u").unwrap(); removed.projects.clear();
        let removed = store.save_tree("u", &removed).unwrap();
        assert!(removed.find_conversation("c").is_none());
        assert_eq!(store.load_conversation("u", "c").unwrap_err(), "conversation_not_found");
        let tombstones: i64 = store.db("u").unwrap().read(|c| c.query_row("SELECT count(*) FROM conversations WHERE deleted_at IS NOT NULL", [], |r| r.get(0))).unwrap();
        assert_eq!(tombstones, 1);
    }
}
