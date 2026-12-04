use crate::llm::ChatMessage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub const CONVERSATION_TYPES: [&str; 3] = ["chat", "training", "team_management"];

/// Indice della cronologia mostrato dall'interfaccia: progetti e chat senza progetto.
/// La fonte è il database locale `aurachat.db`; Firestore v3 ne è la copia sincronizzata.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChatData {
    pub projects: Vec<Project>,
    #[serde(default)]
    pub conversations: Vec<Conversation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Effective folders for this computer; never use another device's mapping.
    #[serde(default)]
    pub source_folders: Vec<String>,
    #[serde(default, alias = "source_folders_by_device", skip_serializing_if = "BTreeMap::is_empty")]
    pub folders_by_device: BTreeMap<String, Vec<String>>,
    /// Git origin URLs, identical on every computer; also the key of the external-session registry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repo_origins: Vec<String>,
    #[serde(default)]
    pub conversations: Vec<Conversation>,
}

impl Project {
    pub fn resolve_device_folders(&mut self) {
        let (device, _) = crate::companion::identity();
        self.source_folders = self.folders_by_device.get(&device).cloned().unwrap_or_default();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Chat from which the model created this one; the link is informational and never shares history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_from: Option<String>,
    /// Super agent owning this chat; agent chats are ordinary chats and sync like the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// `agent` for a project chat opened by a Super agent, not a user chat assigned via @.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// `chat`, `training` or `team_management`.
    #[serde(rename = "type", default = "chat_type")]
    pub kind: String,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
    pub created_at: u64,
    pub updated_at: u64,
    pub context_tokens: u64,
    #[serde(default = "loaded")]
    pub messages_loaded: bool,
    #[serde(default)]
    pub revision: Option<String>,
    /// Token e costo stimato accumulati; vive nel documento della chat, non nell'indice.
    #[serde(default, skip_serializing_if = "crate::llm::Usage::is_empty")]
    pub usage: crate::llm::Usage,
}

fn loaded() -> bool { true }
pub fn chat_type() -> String { "chat".into() }

impl Conversation {
    pub fn new(id: &str, title: &str) -> Self {
        let now = now_millis();
        Self { id: id.into(), title: title.into(), title_state: None, model: None, linked_from: None, agent_id: None,
            origin: None, task_id: None, kind: chat_type(), messages: vec![], created_at: now, updated_at: now, context_tokens: 0,
            messages_loaded: true, revision: None, usage: Default::default() }
    }

    /// Copies the parts stored with the messages, which the index does not carry.
    pub fn adopt_history(&mut self, source: &Conversation) {
        self.messages = source.messages.clone();
        self.messages_loaded = source.messages_loaded;
        self.revision = source.revision.clone();
        self.usage = source.usage.clone();
    }
}

impl ChatData {
    pub fn bind_device_folders(&mut self) {
        let (device, _) = crate::companion::identity();
        for project in &mut self.projects {
            project.folders_by_device.insert(device.clone(), project.source_folders.clone());
        }
    }

    pub fn resolve_device_folders(&mut self) {
        for project in &mut self.projects { project.resolve_device_folders(); }
    }

    /// Rebase sidebar edits over answers that finished while the UI was saving.
    pub fn rebase(base: &Self, desired: &Self, current: &Self) -> Result<Self, String> {
        let metadata = merge_changes(&base.index()?, &desired.index()?, &current.index()?)?;
        let mut merged = Self::from_index(metadata)?;
        for conversation in merged.conversations_all().map(|c| c.id.clone()).collect::<Vec<_>>() {
            let current = current.find_conversation(&conversation);
            let desired = desired.find_conversation(&conversation);
            let before = base.find_conversation(&conversation);
            let changed_messages = match (before, desired) {
                (Some(b), Some(d)) if b.messages_loaded && d.messages_loaded => serde_json::to_value(&b.messages).ok() != serde_json::to_value(&d.messages).ok(),
                _ => false,
            };
            let source = if changed_messages {
                if before.and_then(|c| c.revision.as_ref()) != current.and_then(|c| c.revision.as_ref()) { return Err("conversation_conflict".into()); }
                desired
            } else { current.or(desired) };
            if let Some(source) = source {
                merged.find_conversation_mut(&conversation).unwrap().adopt_history(source);
            }
        }
        merged.resolve_device_folders();
        Ok(merged)
    }

    pub fn conversations_all(&self) -> impl Iterator<Item = &Conversation> {
        self.conversations.iter().chain(self.projects.iter().flat_map(|p| p.conversations.iter()))
    }

    /// Metadata projection used for three-way merges; messages never belong to it.
    pub fn index(&self) -> Result<serde_json::Value, String> {
        use serde_json::json;
        let mut projects = serde_json::Map::new();
        let mut conversations = serde_json::Map::new();
        for p in &self.projects {
            valid_id(&p.id)?;
            let metadata = json!({"name":p.name,"folders_by_device":p.folders_by_device,"repo_origins":p.repo_origins,
                "conversation_ids":p.conversations.iter().map(|c| &c.id).collect::<Vec<_>>()});
            if projects.insert(p.id.clone(), metadata).is_some() { return Err("duplicate_project_id".into()); }
        }
        for c in self.conversations_all() {
            valid_id(&c.id)?;
            if !CONVERSATION_TYPES.contains(&c.kind.as_str()) { return Err("invalid_conversation_type".into()); }
            let mut summary = json!({"title":c.title,"created_at":c.created_at,
                "updated_at":c.updated_at,"context_tokens":c.context_tokens,"type":c.kind});
            if let Some(model) = &c.model { summary["model"] = json!(model); }
            if let Some(state) = &c.title_state { summary["title_state"] = json!(state); }
            if let Some(parent) = &c.linked_from { summary["linked_from"] = json!(parent); }
            if let Some(agent) = &c.agent_id { summary["agent_id"] = json!(agent); }
            if let Some(origin) = &c.origin { summary["origin"] = json!(origin); }
            if let Some(task) = &c.task_id { summary["task_id"] = json!(task); }
            if conversations.insert(c.id.clone(), summary).is_some() { return Err("duplicate_conversation_id".into()); }
        }
        Ok(json!({"schema_version":3,"projects":projects,"project_order":self.projects.iter().map(|p| &p.id).collect::<Vec<_>>(),
            "conversations":conversations,"standalone_conversation_ids":self.conversations.iter().map(|c| &c.id).collect::<Vec<_>>()}))
    }

    pub fn from_index(value: serde_json::Value) -> Result<Self, String> {
        if value.get("schema_version").and_then(serde_json::Value::as_u64) != Some(3) { return Err("invalid_index_version".into()); }
        let mut tree = Self::parse_index(&value, |id, p| Ok(Project { id: id.into(), name: p["name"].as_str().ok_or("invalid_project_name")?.into(),
            source_folders: vec![], folders_by_device: serde_json::from_value(p["folders_by_device"].clone()).map_err(|e| e.to_string())?,
            repo_origins: serde_json::from_value(p["repo_origins"].clone()).map_err(|e| e.to_string())?, conversations: vec![] }))?;
        if tree.index()? != value { return Err("invalid_tree_references".into()); }
        tree.resolve_device_folders();
        Ok(tree)
    }

    /// Reads the v2 index stored in `users/{uid}.tree`; used only by the v3 migration and its rollback checks.
    pub fn from_v2(value: &serde_json::Value) -> Result<Self, String> {
        if value.get("schema_version").and_then(serde_json::Value::as_u64) != Some(2) { return Err("history_migration_required".into()); }
        let (device, _) = crate::companion::identity();
        let mut tree = Self::parse_index(value, |id, p| {
            let legacy: Vec<String> = serde_json::from_value(p["source_folders"].clone()).map_err(|e| e.to_string())?;
            let mut folders_by_device: BTreeMap<String, Vec<String>> = p.get("source_folders_by_device").cloned()
                .map(serde_json::from_value).transpose().map_err(|e| e.to_string())?.unwrap_or_default();
            // Before per-device links, folders belonged to whichever computer saved them: keep the ones usable here.
            if folders_by_device.is_empty() {
                let usable: Vec<String> = legacy.into_iter().filter(|path| {
                    let windows = path.as_bytes().get(1) == Some(&b':') || path.starts_with(r"\\");
                    windows == cfg!(windows)
                }).collect();
                if !usable.is_empty() { folders_by_device.insert(device.clone(), usable); }
            }
            Ok(Project { id: id.into(), name: p["name"].as_str().ok_or("invalid_project_name")?.into(), source_folders: vec![],
                folders_by_device, repo_origins: vec![], conversations: vec![] })
        })?;
        tree.resolve_device_folders();
        Ok(tree)
    }

    fn parse_index(value: &serde_json::Value, project: impl Fn(&str, &serde_json::Value) -> Result<Project, String>) -> Result<Self, String> {
        use serde_json::Value;
        let refs = value["conversations"].as_object().ok_or("invalid_conversation_index")?;
        let mut seen = std::collections::BTreeSet::new();
        let mut chats = |ids: &Value| -> Result<Vec<Conversation>, String> {
            ids.as_array().ok_or("invalid_conversation_ids")?.iter().map(|id| {
                let id = id.as_str().ok_or("invalid_conversation_id")?; valid_id(id)?;
                if !seen.insert(id.to_string()) { return Err("duplicate_conversation_id".to_string()); }
                let mut c = refs.get(id).ok_or("missing_conversation_reference")?.clone();
                let object = c.as_object_mut().ok_or("invalid_conversation_summary")?;
                object.insert("id".into(), serde_json::json!(id)); object.insert("messages".into(), serde_json::json!([]));
                object.insert("messages_loaded".into(), serde_json::json!(false));
                serde_json::from_value(c).map_err(|e| e.to_string())
            }).collect()
        };
        let mut projects = Vec::new();
        for id in value["project_order"].as_array().ok_or("invalid_project_order")? {
            let id = id.as_str().ok_or("invalid_project_id")?; valid_id(id)?;
            let p = value["projects"].get(id).ok_or("missing_project_reference")?;
            let mut parsed = project(id, p)?;
            parsed.conversations = chats(&p["conversation_ids"])?;
            projects.push(parsed);
        }
        let conversations = chats(&value["standalone_conversation_ids"])?;
        if seen.len() != refs.len() { return Err("invalid_tree_references".into()); }
        Ok(Self { projects, conversations })
    }

    pub fn find_conversation(&self, id: &str) -> Option<&Conversation> {
        if let Some(conversation) = self.conversations.iter().find(|c| c.id == id) {
            return Some(conversation);
        }
        self.projects.iter().find_map(|p| p.conversations.iter().find(|c| c.id == id))
    }

    pub fn find_conversation_mut(&mut self, id: &str) -> Option<&mut Conversation> {
        if let Some(conversation) = self.conversations.iter_mut().find(|c| c.id == id) {
            return Some(conversation);
        }
        self.projects.iter_mut().find_map(|p| p.conversations.iter_mut().find(|c| c.id == id))
    }

    /// Project containing the chat, `None` for chats without a project.
    pub fn project_of(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.conversations.iter().any(|c| c.id == id))
    }
}

/// Three-way merge applies only this client's edits, rejecting conflicting edits.
pub(crate) fn merge_changes(base: &serde_json::Value, desired: &serde_json::Value, remote: &serde_json::Value) -> Result<serde_json::Value, String> {
    if base == desired { return Ok(remote.clone()); }
    if base == remote || desired == remote { return Ok(desired.clone()); }
    if let (Some(base), Some(desired), Some(remote)) = (base.as_object(), desired.as_object(), remote.as_object()) {
        let keys: std::collections::BTreeSet<_> = base.keys().chain(desired.keys()).chain(remote.keys()).collect();
        let mut merged = serde_json::Map::new();
        for key in keys {
            let (before, after, current) = (base.get(key), desired.get(key), remote.get(key));
            let value = if before == after { current.cloned() } else if before == current || after == current { after.cloned() }
                else { match (before, after, current) { (Some(b), Some(d), Some(r)) => Some(merge_changes(b, d, r)?), _ => return Err("conversation_conflict".into()) } };
            if let Some(value) = value { merged.insert(key.clone(), value); }
        }
        Ok(serde_json::Value::Object(merged))
    } else { Err("conversation_conflict".into()) }
}

pub fn valid_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 1500 || id.contains('/') || id == "." || id == ".." || (id.starts_with("__") && id.ends_with("__")) {
        return Err("invalid_document_id".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_chats_round_trip_with_agent_fields() {
        let mut data: ChatData = serde_json::from_str(r#"{"projects":[]}"#).unwrap();
        assert!(data.conversations.is_empty());
        let mut chat = Conversation::new("personal", "Chat");
        chat.agent_id = Some("agent".into()); chat.kind = "training".into();
        data.conversations.push(chat);
        let saved = serde_json::to_value(&data).unwrap();
        assert_eq!(saved["conversations"][0]["type"], "training");
        let loaded: ChatData = serde_json::from_value(saved).unwrap();
        assert_eq!(loaded.find_conversation("personal").unwrap().agent_id.as_deref(), Some("agent"));
        let index = loaded.index().unwrap();
        assert_eq!(ChatData::from_index(index.clone()).unwrap().index().unwrap(), index);
        let mut invalid = loaded; invalid.conversations[0].kind = "other".into();
        assert!(invalid.index().is_err());
    }

    #[test]
    fn sidebar_save_preserves_initialized_title_and_manual_rename_wins() {
        let base:ChatData=serde_json::from_value(serde_json::json!({"projects":[],"conversations":[{
            "id":"chat","title":"Chat","created_at":1,"updated_at":1,"context_tokens":0
        }]})).unwrap();
        let mut desired=base.clone();
        desired.conversations[0].title="First message".into();
        let mut current=desired.clone();
        current.conversations[0].title_state=Some("pending".into());
        current.conversations[0].model=Some("selected-model".into());
        let saved=ChatData::rebase(&base,&desired,&current).unwrap();
        assert_eq!(saved.conversations[0].title_state.as_deref(),Some("pending"));
        assert_eq!(saved.conversations[0].model.as_deref(),Some("selected-model"));
        assert!(saved.conversations[0].messages.is_empty());

        let mut desired=saved.clone();
        desired.conversations[0].title="My title".into();
        desired.conversations[0].title_state=Some("manual".into());
        let renamed=ChatData::rebase(&saved,&desired,&saved).unwrap();
        assert_eq!(renamed.conversations[0].title,"My title");
        assert_eq!(renamed.conversations[0].title_state.as_deref(),Some("manual"));
    }

    #[test]
    fn index_contains_only_metadata_and_preserves_order_and_ids() {
        let full:ChatData=serde_json::from_value(serde_json::json!({"projects":[{"id":"p","name":"P","folders_by_device":{"pc":["C:/work"]},"repo_origins":["https://example.test/r.git"],"conversations":[{
            "id":"c","title":"Chat","messages":[{"role":"user","content":"private message","attachments":[{"name":"a.txt","content":"private attachment"}],"feedback":true}],
            "created_at":1,"updated_at":2,"context_tokens":3,"usage":{"total_tokens":3,"cost_usd":0.25}}]}],"conversations":[]})).unwrap();
        assert_eq!(full.find_conversation("c").unwrap().usage.cost_usd,Some(0.25));
        let stored=full.index().unwrap();
        assert_eq!(stored["projects"]["p"]["conversation_ids"],serde_json::json!(["c"]));
        assert!(!stored.to_string().contains("private"));
        assert!(!stored.to_string().contains("cost_usd"));
        let restored=ChatData::from_index(stored.clone()).unwrap();
        assert_eq!(restored.index().unwrap(),stored);
        assert_eq!(restored.projects[0].repo_origins,vec!["https://example.test/r.git"]);
        assert!(restored.find_conversation("c").unwrap().messages.is_empty());
        assert!(!restored.find_conversation("c").unwrap().messages_loaded);
        let mut invalid=stored;invalid["standalone_conversation_ids"]=serde_json::json!(["c"]);
        assert!(ChatData::from_index(invalid).is_err());
    }

    #[test]
    fn v2_index_is_read_for_migration_with_device_folders() {
        let (device, _) = crate::companion::identity();
        let local = if cfg!(windows) { "C:/work" } else { "/work" };
        let v2 = serde_json::json!({"schema_version":2,"projects":{
            "old":{"name":"Old","source_folders":[local],"conversation_ids":["a"]},
            "mapped":{"name":"Mapped","source_folders":[],"source_folders_by_device":{"other":["D:/x"]},"conversation_ids":[]}},
            "project_order":["old","mapped"],
            "conversations":{"a":{"title":"A","created_at":1,"updated_at":2,"context_tokens":0,"linked_from":"b"},
                "b":{"title":"B","created_at":1,"updated_at":1,"context_tokens":0,"title_state":"manual"}},
            "standalone_conversation_ids":["b"]});
        let tree = ChatData::from_v2(&v2).unwrap();
        assert_eq!(tree.projects[0].folders_by_device.get(&device).unwrap(), &vec![local.to_string()]);
        assert_eq!(tree.projects[0].source_folders, vec![local.to_string()]);
        assert!(tree.projects[1].source_folders.is_empty());
        assert_eq!(tree.find_conversation("a").unwrap().linked_from.as_deref(), Some("b"));
        assert_eq!(tree.find_conversation("b").unwrap().kind, "chat");
        let mut missing = v2.clone(); missing["standalone_conversation_ids"] = serde_json::json!([]);
        assert!(ChatData::from_v2(&missing).is_err());
        assert!(ChatData::from_v2(&serde_json::json!({"projects":[]})).is_err());
    }

    #[test]
    fn chat_link_survives_the_metadata_index() {
        let mut full:ChatData=serde_json::from_value(serde_json::json!({"projects":[{"id":"p","name":"P","source_folders":[],"conversations":[
            {"id":"parent","title":"Parent","created_at":1,"updated_at":1,"context_tokens":0},
            {"id":"child","title":"Child","created_at":2,"updated_at":2,"context_tokens":0,"linked_from":"parent","origin":"agent","task_id":"task"}]}],"conversations":[]})).unwrap();
        let stored=full.index().unwrap();
        assert_eq!(stored["conversations"]["child"]["linked_from"],"parent");
        assert!(stored["conversations"]["parent"].get("linked_from").is_none());
        let restored=ChatData::from_index(stored.clone()).unwrap();
        assert_eq!(restored.find_conversation("child").unwrap().linked_from.as_deref(),Some("parent"));
        assert_eq!(restored.index().unwrap(),stored);
        full.find_conversation_mut("child").unwrap().title="Renamed".into();
        let rebased=ChatData::rebase(&restored,&full,&restored).unwrap();
        assert_eq!(rebased.find_conversation("child").unwrap().linked_from.as_deref(),Some("parent"));
        let child = rebased.find_conversation("child").unwrap();
        assert_eq!((child.origin.as_deref(), child.task_id.as_deref()), (Some("agent"), Some("task")));
    }
}
