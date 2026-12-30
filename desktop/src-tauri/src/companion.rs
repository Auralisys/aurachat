//! Authenticated Firestore companion transport. Requests are claimed with a
//! document-version precondition; an interrupted request is never replayed.
use crate::{AppState, config::FirestoreAuth, data::{self, Conversation}};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::{Arc, Mutex}, time::Duration};
use tauri::{Emitter, Listener, Manager};
use tauri_plugin_notification::NotificationExt;

pub fn notification_preview(text: &str, limit: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut preview: String = compact.chars().take(limit).collect();
    if compact.chars().count() > limit { preview.push('…'); }
    preview
}

fn device_identity_id(platform:&str,computer:&str,user:&str)->String {
    // Preserve existing Windows IDs; Unix user names are case-sensitive.
    let identity=format!("{}/{}",computer.trim(),user.trim());
    let identity=if platform=="windows" {identity.to_lowercase()} else {identity};
    format!("{platform}-{:x}",Sha256::digest(identity.as_bytes()))
}

fn system_name(program:&str,args:&[&str])->Option<String> {
    let mut command=std::process::Command::new(program);
    command.args(args);
    #[cfg(windows)] {use std::os::windows::process::CommandExt;command.creation_flags(0x08000000);}
    command.output().ok().filter(|result|result.status.success())
        .and_then(|result|String::from_utf8(result.stdout).ok())
        .map(|name|name.trim().to_string()).filter(|name|!name.is_empty())
}

pub fn identity() -> (String, String) {
    static IDENTITY:std::sync::OnceLock<(String,String)>=std::sync::OnceLock::new();
    IDENTITY.get_or_init(|| {
    #[cfg(windows)]
    let computer = std::env::var("COMPUTERNAME").ok().filter(|name|!name.trim().is_empty()).or_else(|| {
        let root=std::env::var("SystemRoot").unwrap_or_else(|_|"C:\\Windows".into());
        system_name(&std::path::Path::new(&root).join("System32/hostname.exe").to_string_lossy(),&[])
    }).unwrap_or_else(||"PC".into());
    #[cfg(target_os="macos")]
    let computer=system_name("/usr/sbin/scutil",&["--get","ComputerName"])
        .or_else(||system_name("/bin/hostname",&[])).unwrap_or_else(||"Mac".into());
    #[cfg(not(any(windows,target_os="macos")))]
    let computer=system_name("/bin/hostname",&[]).unwrap_or_else(||"PC".into());
    let user = std::env::var(if cfg!(windows) {"USERNAME"} else {"USER"})
        .ok().filter(|name|!name.trim().is_empty())
        .unwrap_or_else(||if cfg!(windows) {"Windows".into()} else {"Account".into()});
    let id = device_identity_id(std::env::consts::OS,&computer,&user);
    (id, format!("{user} · {computer}"))
    }).clone()
}

// Live turn relay: transient documents the phone follows while the desktop is
// working. Volume is bounded by truncation and by the 1 MiB document limit.
// Writes are throttled: fast only while a phone or another computer is
// actively following (hot), otherwise one write per LIVE_COLD_MS. Mobile treats
// a running turn as stale after 20 s, so both cadences stay well below it.
const LIVE_HEARTBEAT_MS: u64 = 5_000;
const LIVE_HOT_MS: u64 = 1_000;
const LIVE_COLD_MS: u64 = 10_000;
const LIVE_RETENTION_MS: u64 = 60_000;
// Relay protocol advertised to phones/computers. 7 adds the `watch` action,
// 8 adds image attachments, 9 adds comments placed on images, 10 adds
// attachments uploaded as separate `attachment_parts` documents, 11 is v3: history read from
// `projects`/`conversations`, agent watches (`agent_id` in `watch`) and agent notices,
// 12 adds the `dashboard` action.
const RELAY_PROTOCOL: u64 = 12;
// One document per phone attachment keeps each Firestore write below 1 MiB.
const MAX_ATTACHMENT_PARTS: usize = crate::llm::MAX_IMAGES + 4;
// Phone pushes are opt-in per chat and per agent: opening or using the chat on the phone
// follows it (and its agents, `agent:{id}`) for this long; writing from a computer stops it.
const PUSH_WATCH_MS: u64 = 30 * 60_000;
// Past the window, a turn started inside it still notifies its end, sent within this delay.
const TURN_NOTICE_GRACE_MS: u64 = 2 * 60_000;
// Any remote request keeps the relay responsive for this long; otherwise it idles.
const HOT_MS: u64 = 10 * 60_000;
const POLL_HOT_SECS: u64 = 2;
const POLL_COLD_SECS: u64 = 8;
// A computer viewing a remote running chat re-signals interest at this cadence.
const VIEWER_WATCH_MS: u64 = 4 * 60_000;

static HOT_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn mark_hot(now: u64) { HOT_UNTIL.fetch_max(now + HOT_MS, std::sync::atomic::Ordering::Relaxed); }
fn is_hot(now: u64) -> bool { HOT_UNTIL.load(std::sync::atomic::Ordering::Relaxed) > now }
fn poll_interval(hot: bool) -> u64 { if hot { POLL_HOT_SECS } else { POLL_COLD_SECS } }

/// Watch key of a Super agent: its whole window, next to the chat keys.
pub fn agent_key(agent: &str) -> String { format!("agent:{agent}") }

#[derive(Clone, Copy, Debug)]
struct TurnSpan { started: u64, finished: Option<u64> }

/// Why a phone push is allowed. Published with agent notices so the Cloud Function checks the same
/// window: `until` is the end of the watch, `started`/`finished` the turn it still covers past that end
/// (`finished` absent while it runs). Mirrored by `watchAllows` in functions/payload.js.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WatchProof { pub until: u64, pub started: Option<u64>, pub finished: Option<u64> }

/// Notices that need the user while the followed turn runs (approvals, questions, blocks).
fn needs_user(kind: &str) -> bool { matches!(kind, "approval-requested" | "question-requested" | "question" | "blocked") }

/// Chats and agents whose phone pushes are enabled, with the current turn of each chat.
#[derive(Default)]
struct PushWatches {
    until: HashMap<String, u64>,
    turns: HashMap<String, TurnSpan>,
    /// Agent windows opened through each chat: writing there from a computer closes them too.
    opened_by: HashMap<String, Vec<String>>,
}

impl PushWatches {
    fn prune(&mut self, now: u64) {
        self.turns.retain(|_, turn| turn.finished.map_or(true, |finished| finished + TURN_NOTICE_GRACE_MS > now));
        let first_turn = self.turns.values().map(|turn| turn.started).min();
        self.until.retain(|_, until| *until + PUSH_WATCH_MS > now || first_turn.is_some_and(|started| started <= *until));
        let until = &self.until;
        self.opened_by.retain(|chat, agents| until.contains_key(chat) || agents.iter().any(|agent| until.contains_key(&agent_key(agent))));
    }
    fn follow(&mut self, conversation: Option<&str>, agents: &[String], now: u64) {
        self.prune(now);
        let until = now + PUSH_WATCH_MS;
        if let Some(conversation) = conversation { self.until.insert(conversation.into(), until); }
        for agent in agents { self.until.insert(agent_key(agent), until); }
        if let Some(conversation) = conversation.filter(|_| !agents.is_empty()) {
            let opened = self.opened_by.entry(conversation.into()).or_default();
            for agent in agents { if !opened.contains(agent) { opened.push(agent.clone()); } }
        }
    }
    /// Returns the agents whose window closed with the chat.
    fn unfollow(&mut self, conversation: &str) -> Vec<String> {
        self.until.remove(conversation);
        let agents = self.opened_by.remove(conversation).unwrap_or_default();
        for agent in &agents { self.until.remove(&agent_key(agent)); }
        agents
    }
    /// The open window of an agent, for its context tab: its end and the chats it was opened through.
    fn agent_window(&self, agent: &str, now: u64) -> Option<(u64, Vec<String>)> {
        let until = *self.until.get(&agent_key(agent))?;
        if until < now { return None; }
        let mut chats: Vec<String> = self.opened_by.iter().filter(|(_, agents)| agents.iter().any(|known| known == agent)).map(|(chat, _)| chat.clone()).collect();
        chats.sort();
        Some((until, chats))
    }
    fn turn_started(&mut self, conversation: &str, now: u64) { self.turns.insert(conversation.into(), TurnSpan { started: now, finished: None }); }
    fn turn_finished(&mut self, conversation: &str, now: u64) {
        if let Some(turn) = self.turns.get_mut(conversation) { turn.finished.get_or_insert(now); }
    }
    /// Allowed while the chat or one of its agents is followed. Past the window, a turn started
    /// inside it (a long task given from the phone) still notifies its end and what blocks it,
    /// but not its intermediate messages.
    fn proof(&self, kind: &str, conversation: &str, agents: &[String], now: u64) -> Option<WatchProof> {
        let until = std::iter::once(conversation.to_string()).filter(|chat| !chat.is_empty())
            .chain(agents.iter().map(|agent| agent_key(agent)))
            .filter_map(|key| self.until.get(&key).copied()).max()?;
        if until >= now { return Some(WatchProof { until, started: None, finished: None }); }
        let turn = self.turns.get(conversation)?;
        let covered = turn.started <= until && match turn.finished {
            Some(finished) => now.saturating_sub(finished) <= TURN_NOTICE_GRACE_MS,
            None => kind == "chat" || needs_user(kind),
        };
        covered.then_some(WatchProof { until, started: Some(turn.started), finished: turn.finished })
    }
}

fn watches() -> &'static Mutex<PushWatches> {
    static WATCHES: std::sync::OnceLock<Mutex<PushWatches>> = std::sync::OnceLock::new();
    WATCHES.get_or_init(Mutex::default)
}

/// The user is at a computer: stop pushing this chat, and the agents opened through it, to phones.
pub fn unfollow(app: &tauri::AppHandle, conversation: &str) {
    let agents = watches().lock().unwrap().unfollow(conversation);
    if !agents.is_empty() { let _ = app.emit("agents-changed", json!({"ids":agents})); }
}

/// The phone window of an agent while it is open (`null` otherwise), shown in its context tab:
/// `until` its end, `opened_at` the last phone opening, `chats` the chats it was opened through.
pub fn agent_watch(agent: &str) -> Value {
    let now = data::now_millis();
    match watches().lock().unwrap().agent_window(agent, now) {
        Some((until, chats)) => json!({"until":until,"opened_at":until.saturating_sub(PUSH_WATCH_MS),"chats":chats}),
        None => Value::Null,
    }
}

/// For work that reports to a chat without a `live-turn` there (e.g. a task of a Super agent):
/// a task given while the chat or its agent was followed still notifies its end.
pub fn task_started(conversation: &str) { watches().lock().unwrap().turn_started(conversation, data::now_millis()); }
pub fn task_finished(conversation: &str) { watches().lock().unwrap().turn_finished(conversation, data::now_millis()); }

/// The agents whose window covers a chat: its owner and the agents following it (`agent_follows`).
fn conversation_agents(app: &tauri::AppHandle, uid: &str, conversation: &str) -> Vec<String> {
    if conversation.is_empty() { return Vec::new(); }
    let state = app.state::<AppState>();
    let mut agents: Vec<String> = state.data.lock().unwrap().find_conversation(conversation).and_then(|chat| chat.agent_id.clone()).into_iter().collect();
    let followers = state.store.db(uid).and_then(|db| db.read(|c| {
        let mut query = c.prepare("SELECT agent_id FROM agent_follows WHERE conversation_id=?1 AND state IN ('following','active')")?;
        let rows = query.query_map([conversation], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>();
        rows
    }));
    agents.extend(followers.unwrap_or_default());
    agents.retain(|agent| !agent.is_empty());
    agents.sort();
    agents.dedup();
    agents
}

fn phone_push_proof(kind: &str, conversation: &str, agents: &[String], now: u64) -> Option<WatchProof> {
    if kind == "notification-smoke" { return Some(WatchProof { until: now, started: None, finished: None }); }
    watches().lock().unwrap().proof(kind, conversation, agents, now)
}

fn request_from_desktop(path: &str, request: &Value) -> bool {
    request["origin"] == "desktop" || path.rsplit('/').next().is_some_and(|id| id.starts_with("desktop-"))
}

fn desktop_request_id() -> String {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!("desktop-{}-{}-{}", identity().0, data::now_millis(), SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// Some(heartbeat) when the live document must be written now.
fn live_due(turn: &LiveTurn, now: u64, hot: bool) -> Option<bool> {
    let changed = turn.revision != turn.published_revision;
    if turn.status != "running" { return changed.then_some(false); }
    let since = now.saturating_sub(turn.published_at);
    if changed && (turn.published_revision == 0 || since >= if hot { LIVE_HOT_MS } else { LIVE_COLD_MS }) { return Some(false); }
    (!changed && since >= if hot { LIVE_HEARTBEAT_MS } else { LIVE_COLD_MS }).then_some(true)
}
const LIVE_MAX_CONTENT: usize = 100_000;
const LIVE_MAX_REASONING: usize = 50_000;
const LIVE_MAX_ACTIVITY: usize = 40;
const LIVE_MAX_FIELD: usize = 4_000;

#[derive(Clone, Default)]
struct LiveTurn {
    uid: Option<String>,
    turn_id: String,
    status: String,
    user_content: String,
    user_message: Option<Value>,
    keep_count: Option<usize>,
    title: Option<String>,
    title_state: Option<String>,
    content: String,
    reasoning: String,
    activity: Vec<Value>,
    segments: Vec<Value>,
    guidance: Vec<Value>,
    started_at: u64,
    finished_at: Option<u64>,
    updated_at: u64,
    revision: u64,
    published_revision: u64,
    published_at: u64,
}

impl LiveTurn {
    fn running(now: u64, uid: Option<String>, turn_id: &str, user_content: &str) -> Self {
        Self { uid, turn_id: turn_id.into(), status: "running".into(), user_content: truncate_chars(user_content, LIVE_MAX_FIELD), started_at: now, updated_at: now, revision: 1, ..Default::default() }
    }
    fn touch(&mut self, now: u64) {
        self.updated_at = now;
        self.revision += 1;
    }
    fn finish(&mut self, status: &str, now: u64) {
        self.status = status.into();
        self.finished_at = Some(now);
        self.guidance.clear();
        self.touch(now);
    }
    fn apply_progress(&mut self, kind: &str, text: &str, now: u64) {
        match kind {
            "__guidance_queued" => {
                let Ok(message)=serde_json::from_str::<Value>(text) else {return};
                let Some(id)=message["id"].as_str() else {return};
                if self.guidance.iter().any(|item|item["id"]==id) {return;}
                self.guidance.push(json!({"id":id,"content":truncate_chars(message["content"].as_str().unwrap_or(""),LIVE_MAX_FIELD)}));
            },
            "__guidance_withdrawn" => {
                let Ok(message)=serde_json::from_str::<Value>(text) else {return};
                let before=self.guidance.len();
                self.guidance.retain(|item|item["id"]!=message["id"]);
                if self.guidance.len()==before {return;}
            },
            "__steering" | "__question_summary" => {
                let Ok(message)=serde_json::from_str::<Value>(text) else {return};
                if message["role"]!="user" || !message["content"].is_string(){return;}
                if let Some(id)=message["guidance_id"].as_str() {self.guidance.retain(|item|item["id"]!=id);}
                if !self.content.is_empty() || !self.activity.is_empty() {
                    self.segments.push(json!({"role":"assistant","content":std::mem::take(&mut self.content),"reasoning":std::mem::take(&mut self.reasoning),"activity":std::mem::take(&mut self.activity)}));
                }
                self.segments.push(message);
            },
            "__delta" => self.content.push_str(text),
            "__reasoning" => {
                self.reasoning.push_str(text);
                let offset=self.content.encode_utf16().count();
                if self.activity.last().is_none_or(|event| event["kind"]!="reasoning" || event["offset"].as_u64()!=Some(offset as u64)) {
                    self.activity.push(json!({"kind":"reasoning","text":"","offset":offset,"at":now}));
                }
                let event=self.activity.last_mut().unwrap();
                let mut value=event["text"].as_str().unwrap_or("").to_string();value.push_str(text);event["text"]=value.into();
            },
            "__activity" => {
                let Ok(mut event) = serde_json::from_str::<Value>(text) else { return };
                if event["kind"].as_str() != Some("tool") || event["id"].as_str().is_none() { return; }
                event["offset"] = serde_json::json!(self.content.encode_utf16().count());
                upsert_activity(&mut self.activity, event);
            }
            _ => return,
        }
        self.touch(now);
    }
    fn apply_agent(&mut self, mut agent: Value, now: u64) {
        if agent["id"].as_str().is_none() { return; }
        agent["kind"] = serde_json::json!("agent");
        agent["offset"] = serde_json::json!(self.content.encode_utf16().count());
        upsert_activity(&mut self.activity, agent);
        self.touch(now);
    }
    fn document(&self, conversation: &str) -> Value {
        let mut document=serde_json::json!({
            "conversation_id": conversation,
            "turn_id": self.turn_id,
            "status": self.status,
            "user_content": self.user_content,
            "user_message": self.user_message.as_ref().map(|message|{
                let content=message["content"].as_str().unwrap_or("");
                let mut user=json!({"role":"user","content":truncate_chars(content,LIVE_MAX_FIELD),"attachments":live_previews(message)});
                // Ranges only mean something over the whole text, so a truncated message shows as plain text.
                if message["pastes"].is_array() && content.chars().count()<=LIVE_MAX_FIELD {user["pastes"]=message["pastes"].clone();}
                user
            }),
            "keep_count": self.keep_count,
            "title": self.title,
            "title_state": self.title_state,
            "content": truncate_chars(&self.content, LIVE_MAX_CONTENT),
            "reasoning": truncate_chars(&self.reasoning, LIVE_MAX_REASONING),
            "activity": self.activity.iter().rev().take(LIVE_MAX_ACTIVITY).rev().map(sanitize_activity).collect::<Vec<_>>(),
            "segments": self.segments.iter().rev().take(32).rev().map(|segment| {
                let events=segment["activity"].as_array();
                let mut value=json!({"role":segment["role"],"content":truncate_chars(segment["content"].as_str().unwrap_or(""),LIVE_MAX_CONTENT),
                    "reasoning":truncate_chars(segment["reasoning"].as_str().unwrap_or(""),LIVE_MAX_REASONING),
                    "activity":events.map(|events| events.iter().rev().take(LIVE_MAX_ACTIVITY).rev().map(sanitize_activity).collect::<Vec<_>>()).unwrap_or_default(),
                    "truncated":segment["content"].as_str().unwrap_or("").chars().count()>LIVE_MAX_CONTENT || events.is_some_and(|events|events.len()>LIVE_MAX_ACTIVITY)});
                if let Some(id)=segment["guidance_id"].as_str() {value["guidance_id"]=json!(id);}
                value
            }).collect::<Vec<_>>(),
            "guidance": self.guidance,
            "started_at": self.started_at,
            "finished_at": self.finished_at,
            "updated_at": self.updated_at,
            "truncated": self.segments.len()>32 || self.activity.len()>LIVE_MAX_ACTIVITY || self.content.chars().count()>LIVE_MAX_CONTENT || self.reasoning.chars().count()>LIVE_MAX_REASONING,
        });
        // Firestore limits bytes, including escaped JSON and nested agent details.
        while serde_json::to_vec(&document).map_or(usize::MAX,|bytes|bytes.len())>750_000 {
            document["truncated"]=json!(true);
            // The user's own images are what the phone needs least.
            if let Some(files)=document.get_mut("user_message").and_then(|message|message.get_mut("attachments")).and_then(Value::as_array_mut).filter(|files|!files.is_empty()){files.clear();continue;}
            let segments=document["segments"].as_array_mut().unwrap();
            if !segments.is_empty(){segments.remove(0);continue;}
            let activity=document["activity"].as_array_mut().unwrap();
            if !activity.is_empty(){activity.remove(0);continue;}
            for key in ["content","reasoning"] {
                let text=document[key].as_str().unwrap_or("");
                document[key]=json!(truncate_chars(text,text.chars().count()/2));
            }
        }
        document
    }
}

/// The desktop's own small JPEGs of the user's images, re-checked because the document is published as is.
fn live_previews(message: &Value) -> Vec<Value> {
    let Some(files) = message["attachments"].as_array() else { return Vec::new() };
    files.iter().filter(|file| file["mime_type"] == "image/jpeg" && file["data"].as_str().is_some_and(|data| data.len() <= crate::llm::LIVE_PREVIEW_MAX))
        .take(crate::llm::LIVE_PREVIEWS)
        .map(|file| json!({"name":truncate_chars(file["name"].as_str().unwrap_or("image.jpg"),LIVE_MAX_FIELD),"mime_type":"image/jpeg","data":file["data"]})).collect()
}

fn upsert_activity(list: &mut Vec<Value>, event: Value) {
    if let Some(previous) = list.iter_mut().rev().find(|entry| entry["kind"] == event["kind"] && entry["id"] == event["id"]) {
        *previous = event;
    } else {
        list.push(event);
    }
}

fn update_shell_activity(list:&mut [Value],snapshot:&Value)->bool {
    if snapshot["id"].as_str().is_none(){return false;}
    let mut changed=false;
    for event in list {
        if !event.is_object(){continue;}
        let result=event["output"].as_str().and_then(|text|serde_json::from_str::<Value>(text).ok());
        if event["kind"]=="tool" && matches!(event["action"].as_str(),        Some("execute_project_command"|"inspect_project_command"|"stop_project_command"))
            && (event["shell_id"]==snapshot["id"] || result.as_ref().is_some_and(|value|value["id"]==snapshot["id"])) {
            event["status"]=snapshot["status"].clone();event["output"]=json!(snapshot.to_string());changed=true;
        }
        if let Some(nested)=event["activity"].as_array_mut() {changed|=update_shell_activity(nested,snapshot);}
    }
    changed
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max { return text.to_string(); }
    let mut value: String = text.chars().take(max).collect();
    value.push('…');
    value
}

/// Keeps the live document small: only fields the phone displays.
fn sanitize_activity(event: &Value) -> Value {
    const KEYS: &[&str] = &["kind", "id", "action", "path", "title", "status", "summary", "task", "model", "text", "content", "reasoning_content", "offset", "at", "reason", "reviewer", "output", "exit_code", "shell_id", "command", "cwd"];
    let mut value = serde_json::Map::new();
    for key in KEYS {
        match event.get(*key) {
            Some(Value::String(text)) => { value.insert((*key).into(), serde_json::json!(truncate_chars(text, LIVE_MAX_FIELD))); }
            Some(item @ (Value::Bool(_) | Value::Number(_))) => { value.insert((*key).into(), item.clone()); }
            _ => {}
        }
    }
    if let Some(arguments)=event.get("arguments") {
        let text=arguments.to_string();
        value.insert("arguments".into(),if text.chars().count()<=LIVE_MAX_FIELD {arguments.clone()} else {json!(truncate_chars(&text,LIVE_MAX_FIELD))});
    }
    if let Some(activity)=event["activity"].as_array() {
        // Child tools do not contain further subagents.
        value.insert("activity".into(),Value::Array(activity.iter().rev().take(8).rev().map(|item| {
            let mut item=item.clone();item.as_object_mut().map(|map|map.remove("activity"));sanitize_activity(&item)
        }).collect()));
    }
    // Shell commands carry the executed program only inside `arguments`.
    if let Some(arguments) = event["arguments"].as_object() {
        if let Some(program) = arguments.get("program").and_then(Value::as_str) {
            let args = arguments.get("arguments").and_then(Value::as_array)
                .map(|values| values.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            value.insert("command".into(), serde_json::json!(truncate_chars(format!("{program} {args}").trim(), LIVE_MAX_FIELD)));
        }
    }
    Value::Object(value)
}

fn viewing_match(viewing: Option<&str>, focused: bool, conversation: &str) -> bool {
    focused && viewing == Some(conversation)
}

/// A local completion toast is redundant only while the user is looking at that chat
/// in the focused window. A background window, minimize or tray still notifies.
pub fn chat_visible(app: &tauri::AppHandle, state: &AppState, conversation: &str) -> bool {
    let focused = app.get_window("main").and_then(|window| window.is_focused().ok()).unwrap_or(false);
    viewing_match(state.viewing_chat.lock().unwrap().as_deref(), focused, conversation)
}

pub fn notify(app: &tauri::AppHandle, kind: &str, id: &str, conversation: &str, title: &str, body: &str) {
    let state=app.state::<AppState>();
    let Some(uid)=state.firestore.uid() else { return; };
    let auth=match crate::firebase_auth(&state) {Ok(a)=>a,Err(_)=>return};
    // Desktop attention only controls the local toast; phones have their own visibility.
    if kind != "chat" || !chat_visible(app,&state,conversation) {
        if let Err(e)=app.notification().builder().title(title).body(body).extra("conversation_id",conversation).show() { eprintln!("Desktop notification: {e}"); }
    }
    // Phones are notified only for chats (or their agents) recently opened or used there.
    let now=data::now_millis();
    if phone_push_proof(kind,conversation,&conversation_agents(app,&uid,conversation),now).is_none() {return;}
    let (device_id, device_name)=identity();
    let event_id=format!("{:x}", Sha256::digest(format!("{uid}/{device_id}/{kind}/{id}").as_bytes()));
    let value=json!({"kind":kind,"title":title,"body":body,"conversation_id":conversation,
        "device_id":device_id,"device_name":device_name,"created_at":now});
    publish_notification(app,uid,auth,event_id,value);
}

/// A message of a Super agent, notified like a message from a person (contracts §4.6).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct AgentNotice {
    pub agent_id: String,
    pub name: String,
    pub avatar_text: String,
    pub avatar_color: String,
    /// The agent's picture, shown in the desktop toast instead of the monogram (not sent to phones).
    #[serde(default)]
    pub avatar_url: String,
    pub conversation_id: String,
    pub body: String,
    pub via: Option<String>,
    /// `message`, `question`, `report` or `blocked`.
    pub kind: String,
}

const AGENT_NOTICE_KINDS: [&str; 4] = ["message", "question", "report", "blocked"];

fn agent_notice_kind(kind: &str) -> &str { AGENT_NOTICE_KINDS.into_iter().find(|known| *known == kind).unwrap_or("message") }

/// The `users/{uid}/notifications/{id}` document of an agent notice: the fields older Functions read
/// (`kind`, `title`, `body`, ...) plus the agent identity and the watch that allowed it.
fn agent_notice_document(notice: &AgentNotice, device: &(String, String), proof: WatchProof, now: u64) -> Value {
    let name = if notice.name.trim().is_empty() { "AuraChat" } else { notice.name.trim() };
    json!({"kind":agent_notice_kind(&notice.kind),"title":name,"body":notification_preview(&notice.body,400),
        "conversation_id":notice.conversation_id,"device_id":device.0,"device_name":device.1,"created_at":now,
        "agent_id":notice.agent_id,"name":name,"avatar_text":crate::agent_notice::monogram(&notice.avatar_text,name),
        "avatar_color":notice.avatar_color,"via":notice.via.as_deref().filter(|via|!via.trim().is_empty()),
        "watch":{"until":proof.until,"started":proof.started,"finished":proof.finished}})
}

/// Notifies a message of a Super agent: always on this computer (unless that chat is on screen), on
/// phones only within the watch window of the chat or of the agent.
pub fn notify_agent(app: &tauri::AppHandle, notice: AgentNotice) {
    let state=app.state::<AppState>();
    if notice.conversation_id.is_empty() || !chat_visible(app,&state,&notice.conversation_id) { show_agent_toast(app,&notice); }
    let Some(uid)=state.firestore.uid() else { return; };
    let auth=match crate::firebase_auth(&state) {Ok(a)=>a,Err(_)=>return};
    let now=data::now_millis();
    let mut agents=conversation_agents(app,&uid,&notice.conversation_id);
    if !notice.agent_id.is_empty() && !agents.contains(&notice.agent_id) {agents.push(notice.agent_id.clone());}
    let Some(proof)=phone_push_proof(agent_notice_kind(&notice.kind),&notice.conversation_id,&agents,now) else { return; };
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let device=identity();
    let sequence=SEQUENCE.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
    let event_id=format!("{:x}", Sha256::digest(format!("{uid}/{}/agent/{}/{}/{now}/{sequence}",device.0,notice.agent_id,notice.conversation_id).as_bytes()));
    publish_notification(app,uid,auth,event_id,agent_notice_document(&notice,&device,proof,now));
}

/// Queues the notification document on disk, then publishes it (the heartbeat retries the outbox).
fn publish_notification(app: &tauri::AppHandle, uid: String, auth: FirestoreAuth, event_id: String, value: Value) {
    let state=app.state::<AppState>();
    let outbox=state.config_dir.join("notification-outbox").join(&uid);
    let pending=outbox.join(format!("{event_id}.json"));
    let queued=(||->Result<(),String>{
        std::fs::create_dir_all(&outbox).map_err(|e|e.to_string())?;
        let temporary=outbox.join(format!("{event_id}.tmp"));
        std::fs::write(&temporary,serde_json::to_vec(&value).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        std::fs::rename(temporary,&pending).map_err(|e|e.to_string())
    })();
    if let Err(e)=queued {eprintln!("Notification outbox: {e}");}
    let app=app.clone();
    tauri::async_runtime::spawn(async move {
        for attempt in 0..3 {
            let state=app.state::<AppState>();
            if state.firestore.uid().as_deref()!=Some(&uid) { return; }
            match state.firestore.relay_put(&auth,&format!("users/{uid}/notifications/{event_id}"),&value,None).await {
                Ok(())=>{let _=std::fs::remove_file(&pending);return;},
                Err(e) if e.contains("ALREADY_EXISTS")=>{let _=std::fs::remove_file(&pending);return;},
                Err(e)=>{eprintln!("Completion notification publication failed (attempt {}): {}",attempt+1,e);}
            }
            tauri::async_runtime::spawn_blocking(move ||std::thread::sleep(Duration::from_secs(2u64.pow(attempt)))).await.ok();
        }
        let _=app.emit("companion-warning","Impossibile inviare la notifica push. Controlla la connessione.");
    });
}

/// The Windows toast of an agent (avatar, name, reply box, "Apri"); elsewhere, or if Windows
/// refuses it, the plain notification of the plugin.
fn show_agent_toast(app: &tauri::AppHandle, notice: &AgentNotice) {
    #[cfg(windows)]
    match windows_agent_toast(app, notice) {
        Ok(()) => return,
        Err(e) => eprintln!("Agent toast: {e}"),
    }
    plain_agent_notification(app, notice);
}

fn plain_agent_notification(app: &tauri::AppHandle, notice: &AgentNotice) {
    let name = if notice.name.trim().is_empty() { "AuraChat" } else { notice.name.trim() };
    if let Err(e)=app.notification().builder().title(name).body(notification_preview(&notice.body,280)).extra("conversation_id",&notice.conversation_id).show() { eprintln!("Desktop notification: {e}"); }
}

/// With an `avatar_url`, the toast shows the picture: cached once per URL, downloaded before the first
/// toast; if it cannot be read, the monogram (and the URL is not tried again until the app restarts).
#[cfg(windows)]
fn windows_agent_toast(app: &tauri::AppHandle, notice: &AgentNotice) -> Result<(), String> {
    use crate::agent_notice::{self as toast, AVATAR_PX};
    static FAILED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let url = notice.avatar_url.trim();
    if url.is_empty() || FAILED.lock().unwrap().iter().any(|failed| failed == url) { return windows_agent_toast_with(app, notice, None); }
    let canvas = toast::avatar_canvas(toast::windows_build());
    // shortcut: a new picture at the same URL is not seen until the cache file is deleted; add an expiry if agents reuse URLs.
    let photo = app.state::<AppState>().config_dir.join("toast-images").join(format!("photo-{:x}.png", Sha256::digest(format!("p1/{AVATAR_PX}/{canvas}/{url}").as_bytes())));
    if photo.exists() { return windows_agent_toast_with(app, notice, Some(&photo)); }
    let (app, notice, url) = (app.clone(), notice.clone(), url.to_string());
    tauri::async_runtime::spawn(async move {
        let saved = match fetch_avatar_image(&url).await {
            Ok(bytes) => {
                let path = photo.clone();
                tauri::async_runtime::spawn_blocking(move || toast::cached_file(&path, || toast::photo_avatar_png(&bytes, AVATAR_PX, canvas))).await
                    .unwrap_or_else(|e| Err(e.to_string()))
            }
            Err(e) => Err(e),
        };
        if let Err(e) = &saved { eprintln!("Agent avatar picture: {e}"); FAILED.lock().unwrap().push(url); }
        if let Err(e) = windows_agent_toast_with(&app, &notice, saved.ok().map(|_| photo.as_path())) {
            eprintln!("Agent toast: {e}");
            plain_agent_notification(&app, &notice);
        }
    });
    Ok(())
}

/// The bytes at `url`: at most 5 MB, within 8 seconds.
#[cfg(windows)]
async fn fetch_avatar_image(url: &str) -> Result<Vec<u8>, String> {
    const LIMIT: usize = 5 << 20;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(8)).build().map_err(|e| e.to_string())?;
    let mut response = client.get(url).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
    if response.content_length().is_some_and(|length| length > LIMIT as u64) { return Err("avatar_image_too_large".into()); }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > LIMIT { return Err("avatar_image_too_large".into()); }
    }
    Ok(bytes)
}

#[cfg(windows)]
fn windows_agent_toast_with(app: &tauri::AppHandle, notice: &AgentNotice, photo: Option<&std::path::Path>) -> Result<(), String> {
    use crate::agent_notice::{self as toast, AVATAR_PX};
    let directory = app.state::<AppState>().config_dir.join("toast-images");
    let name = if notice.name.trim().is_empty() { "AuraChat" } else { notice.name.trim() };
    let monogram;
    let avatar = match photo {
        Some(photo) => photo,
        None => {
            let mark = toast::monogram(&notice.avatar_text, name);
            let color = toast::parse_color(&notice.avatar_color);
            let canvas = toast::avatar_canvas(toast::windows_build());
            monogram = directory.join(format!("avatar-{:x}.png", Sha256::digest(format!("v2/{AVATAR_PX}/{canvas}/{mark}/{color:?}").as_bytes())));
            toast::cached_file(&monogram, || toast::avatar_png(&mark, name, &notice.avatar_color, AVATAR_PX, canvas))?;
            monogram.as_path()
        }
    };
    let light = toast::light_shell();
    let send = directory.join(if light { "send-light-v2.png" } else { "send-dark-v2.png" });
    toast::cached_file(&send, || toast::send_icon_png(if light { [0x1F, 0x1F, 0x1F] } else { [0xDD, 0xDD, 0xDD] }, 64))?;
    let body = notification_preview(&notice.body, 280);
    let xml = toast::toast_xml(&toast::Toast { name, body: &body, via: notice.via.as_deref(), conversation_id: &notice.conversation_id,
        avatar: Some(avatar), send_icon: Some(&send) });
    let group: String = agent_key(&notice.agent_id).chars().take(64).collect();
    let handle = app.clone();
    toast::show(app, &xml, &group, move |activation| toast_activated(&handle, activation))
}

#[cfg(windows)]
fn toast_activated(app: &tauri::AppHandle, activation: crate::agent_notice::Activation) {
    match activation {
        crate::agent_notice::Activation::Open(conversation) => open_chat_window(app, &conversation),
        crate::agent_notice::Activation::Reply(conversation, text) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = reply_from_desktop(&app, &conversation, &text).await {
                    eprintln!("Toast reply: {e}");
                    let _ = app.notification().builder().title("Risposta non inviata")
                        .body("Apri AuraChat per riprovare dalla chat.").extra("conversation_id", &conversation).show();
                }
            });
        }
    }
}

/// Brings the window forward on a chat, like a click on a completion notification.
#[cfg_attr(not(windows), allow(dead_code))]
fn open_chat_window(app: &tauri::AppHandle, conversation: &str) {
    crate::tray_mode::open(app, Some(conversation));
}

/// Text written in a toast: sent to the chat like a message typed on this computer (it steers the
/// running turn, if any), so phone pushes of that chat stop.
pub async fn reply_from_desktop(app: &tauri::AppHandle, conversation: &str, text: &str) -> Result<(), String> {
    data::valid_id(conversation)?;
    let Some((auth, uid)) = session(app).await? else { return Err("login_required".into()) };
    unfollow(app, conversation);
    let running = app.state::<AppState>().running_chats.lock().unwrap().contains(conversation);
    let request = json!({"conversation_id":conversation,"action":if running {"steer"} else {"chat"},"content":text,
        "created_at":data::now_millis(),"origin":"desktop","new_conversation":false});
    let result = execute(app, &uid, &auth, &request).await;
    let _ = app.emit("companion-updated", json!({"conversation_id":conversation,"status":if result.is_ok() {"completed"} else {"failed"}}));
    result.map(|_| ())
}

pub fn start(app: &tauri::AppHandle) {
    let process_started=data::now_millis();
    #[cfg(debug_assertions)]
    if std::env::var("AURACHAT_NOTIFICATION_SMOKE").as_deref()==Ok("1") {
        let app=app.clone();
        tauri::async_runtime::spawn(async move {
            pause(5).await;
            if session(&app).await.ok().flatten().is_some() {
                notify(&app,"notification-smoke",&process_started.to_string(),"","AuraChat — test completato","Notifica Windows reale: attività terminata in background.");
                eprintln!("NOTIFICATION_SMOKE_SUBMITTED");
            }
        });
    }
    let approvals_app=app.clone();
    app.listen("approval-activity",move |event| {
        let Ok(value)=serde_json::from_str::<Value>(event.payload()) else{return};
        let handle=approvals_app.clone();
        tauri::async_runtime::spawn(async move {
            let state=handle.state::<AppState>();let Some(uid)=state.firestore.uid() else{return};
            let Ok(auth)=crate::firebase_auth(&state) else{return};let (device,_)=identity();
            let Some(id)=value["id"].as_str() else{return};
            if let Err(e)=state.firestore.relay_revisioned(&auth,&format!("users/{uid}/devices/{device}/approvals/{id}"),&value).await {eprintln!("Approval publication failed: {e}");}
            if value["status"]=="pending" {
                notify(&handle,"approval-requested",&format!("{process_started}/{id}"),value["conversation_id"].as_str().unwrap_or(""),"È richiesta la tua approvazione","Apri AuraChat per consentire o rifiutare l’operazione del desktop.");
            }
        });
    });
    // Interactive questions are published as transient documents so the phone can
    // answer while the turn is paused; resolution/cancel retracts the document.
    let questions_app=app.clone();
    app.listen("question-activity",move |event| {
        let Ok(value)=serde_json::from_str::<Value>(event.payload()) else{return};
        let handle=questions_app.clone();
        tauri::async_runtime::spawn(async move {
            let state=handle.state::<AppState>();let Some(uid)=state.firestore.uid() else{return};
            let Ok(auth)=crate::firebase_auth(&state) else{return};let (device,_)=identity();
            let Some(id)=value["id"].as_str().map(str::to_owned) else{return};
            let conversation=value["conversation_id"].as_str().unwrap_or("");
            let path=format!("users/{uid}/devices/{device}/questions/{id}");
            match value["status"].as_str() {
                Some("pending") => {
                    if let Err(e)=state.firestore.relay_upsert(&auth,&path,&value).await {eprintln!("Question publication failed: {e}");}
                    notify(&handle,"question-requested",&format!("{process_started}/{id}"),conversation,"Una domanda attende la tua risposta","Apri AuraChat per rispondere dal telefono o dal PC.");
                },
                Some("answered") | Some("cancelled") => {
                    let _=state.firestore.relay_delete(&auth,&path).await;
                },
                _ => {}
            }
        });
    });
    // Intermediate work (tools, subagents, shell commands) stays in the app.
    // Only events that need the user are pushed: approval requests here, plus
    // one notification per chat turn and blocking errors from run_chat.
    let live:Arc<Mutex<HashMap<String,LiveTurn>>>=Arc::new(Mutex::new(HashMap::new()));
    {
        let live=live.clone();let handle=app.clone();
        app.listen("live-turn",move |event| {
            let Ok(value)=serde_json::from_str::<Value>(event.payload()) else{return};
            let Some(id)=value["conversation_id"].as_str() else{return};
            let status=value["status"].as_str().unwrap_or("running");
            let turn_id=value["turn_id"].as_str().unwrap_or("");
            let now=data::now_millis();
            let uid=handle.state::<AppState>().firestore.uid();
            let mut turns=live.lock().unwrap();
            // A rejected second start must not erase the progress of the turn that
            // is actually running, and only that turn may end its live state.
            if status=="running" {
                let conflict=turns.get(id).is_some_and(|turn|turn.status=="running" && turn.turn_id!=turn_id);
                if !conflict {
                    turns.insert(id.into(),LiveTurn::running(now,uid,turn_id,value["user_content"].as_str().unwrap_or("")));
                    watches().lock().unwrap().turn_started(id,now);
                }
            }
            else if status=="context" {
                if let Some(turn)=turns.get_mut(id) {
                    turn.keep_count=value["keep_count"].as_u64().map(|count|count as usize);
                    turn.user_message=value.get("user_message").cloned();
                    turn.touch(now);
                }
            }
            else if let Some(turn)=turns.get_mut(id) {
                if turn.turn_id==turn_id {
                    turn.finish(status,now);
                    watches().lock().unwrap().turn_finished(id,now);
                }
            }
        });
    }
    {
        let live=live.clone();
        app.listen("chat-progress",move |event| {
            let Ok(value)=serde_json::from_str::<Value>(event.payload()) else{return};
            let Some(id)=value["conversation_id"].as_str() else{return};
            let Some(kind)=value["kind"].as_str() else{return};
            let text=value["text"].as_str().unwrap_or("");
            if let Some(turn)=live.lock().unwrap().get_mut(id) {turn.apply_progress(kind,text,data::now_millis());}
        });
    }
    {
        let live=live.clone();
        app.listen("agent-activity",move |event| {
            let Ok(value)=serde_json::from_str::<Value>(event.payload()) else{return};
            let Some(id)=value["conversation_id"].as_str() else{return};
            if let Some(turn)=live.lock().unwrap().get_mut(id) {turn.apply_agent(value,data::now_millis());}
        });
    }
    {
        let live=live.clone();
        app.listen("approval-activity",move |event| {
            let Ok(mut value)=serde_json::from_str::<Value>(event.payload()) else{return};
            let Some(id)=value["conversation_id"].as_str().map(str::to_owned) else{return};
            if let Some(turn)=live.lock().unwrap().get_mut(&id) {
                value["kind"]=json!("approval");value["offset"]=json!(turn.content.encode_utf16().count());
                upsert_activity(&mut turn.activity,value);turn.touch(data::now_millis());
            }
        });
    }
    {
        let live=live.clone();
        app.listen("shell-activity",move |event| {
            let Ok(snapshot)=serde_json::from_str::<Value>(event.payload()) else{return};
            let Some(id)=snapshot["conversation_id"].as_str() else{return};
            if let Some(turn)=live.lock().unwrap().get_mut(id) {
                if update_shell_activity(&mut turn.activity,&snapshot){turn.touch(data::now_millis());}
            }
        });
    }
    {
        let live=live.clone();
        app.listen("conversation-title-updated",move |event| {
            let Ok(value)=serde_json::from_str::<Value>(event.payload()) else{return};
            let Some(id)=value["conversation_id"].as_str() else{return};
            if let Some(turn)=live.lock().unwrap().get_mut(id) {
                if turn.uid.as_deref()!=value["owner"].as_str() {return;}
                turn.title=value["title"].as_str().map(String::from);
                turn.title_state=value["title_state"].as_str().map(String::from);
                turn.touch(data::now_millis());
            }
        });
    }
    let live_publisher=app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            pause(1).await;
            if crate::tray_mode::active() {continue;}
            publish_live(&live_publisher,&live).await;
        }
    });
    let heartbeat=app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            // Dictation-only mode: the phone sees this computer offline until the window opens.
            if !crate::tray_mode::active() {
                if let Err(e)=heartbeat_once(&heartbeat).await {eprintln!("Companion heartbeat: {e}");}
            }
            pause(15).await;
        }
    });
    let app=app.clone();
    let boot_time=data::now_millis();
    tauri::async_runtime::spawn(async move {
        let mut recovered:Option<String>=None;
        loop {
            if crate::tray_mode::active() {pause(5).await;continue;}
            if let Err(e)=poll(&app,boot_time,&mut recovered).await {eprintln!("Companion relay: {e}");}
            pause(poll_interval(is_hot(data::now_millis()))).await;
        }
    });
}

async fn pause(seconds:u64) {let _=tauri::async_runtime::spawn_blocking(move||std::thread::sleep(Duration::from_secs(seconds))).await;}

#[tauri::command(rename_all = "snake_case")]
pub async fn remote_chat_snapshot(state:tauri::State<'_,AppState>,conversation_id:String,device_id:Option<String>)->Result<Option<Value>,String> {
    data::valid_id(&conversation_id)?;
    if let Some(device)=&device_id {data::valid_id(device)?;}
    let _account=state.account_lock.lock().await;
    let auth=crate::firebase_auth(&state)?;
    let uid=crate::ensure_uid(&state,&auth).await?;
    if state.running_chats.lock().unwrap().contains(&conversation_id) {return Ok(None);}
    let (local,_)=identity();
    let now=data::now_millis();
    let mut latest:Option<Value>=None;
    for (device,info) in state.firestore.relay_devices(&auth,&uid).await? {
        if device_id.as_ref().is_some_and(|preferred|preferred!=&device) {continue;}
        if device==local || now.saturating_sub(info["last_seen"].as_u64().unwrap_or(0))>60_000 {continue;}
        let Some(mut turn)=state.firestore.relay_get(&auth,&format!("users/{uid}/devices/{device}/live_turns/{conversation_id}")).await? else {continue};
        if turn["conversation_id"].as_str()!=Some(&conversation_id) {continue;}
        if latest.as_ref().is_some_and(|previous|previous["started_at"].as_u64()>=turn["started_at"].as_u64()) {continue;}
        turn["device_name"]=info["name"].clone();
        turn["device_id"]=json!(device);
        turn["remote_enabled"]=info["remote_enabled"].clone();
        turn["protocol"]=info["protocol"].clone();
        latest=Some(turn);
    }
    if let Some(turn)=&latest {
        // Ask the running computer to stream at full rate while it is being watched here,
        // without enabling phone pushes.
        let device=turn["device_id"].as_str().unwrap_or_default().to_string();
        if turn["status"]=="running" && turn["protocol"].as_u64().unwrap_or(0)>=7 && viewer_watch_due(&device,now) {
            let request=json!({"conversation_id":conversation_id,"action":"watch","notify":false,"origin":"desktop",
                "content":"","new_conversation":false,"created_at":now,"status":"pending"});
            if let Err(e)=state.firestore.relay_put(&auth,&format!("users/{uid}/devices/{device}/requests/{}",desktop_request_id()),&request,None).await {
                eprintln!("Remote watch failed: {e}");
                viewer_watches().lock().unwrap().remove(&device);
            }
        }
    }
    Ok(latest)
}

fn viewer_watches() -> &'static Mutex<HashMap<String,u64>> {
    static SENT: std::sync::OnceLock<Mutex<HashMap<String,u64>>> = std::sync::OnceLock::new();
    SENT.get_or_init(Mutex::default)
}

fn viewer_watch_due(device:&str,now:u64)->bool {
    let mut sent=viewer_watches().lock().unwrap();
    if sent.get(device).is_some_and(|at|now.saturating_sub(*at)<VIEWER_WATCH_MS) {return false;}
    sent.insert(device.into(),now);
    true
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remote_chat_request(state:tauri::State<'_,AppState>,device_id:String,conversation_id:String,
    action:String,arguments:Value)->Result<String,String> {
    data::valid_id(&device_id)?;data::valid_id(&conversation_id)?;
    let _account=state.account_lock.lock().await;
    let auth=crate::firebase_auth(&state)?;
    let uid=crate::ensure_uid(&state,&auth).await?;
    if device_id==identity().0 {return Err("invalid_remote_device".into());}
    let device=state.firestore.relay_fields(&auth,&format!("users/{uid}/devices/{device_id}"),&["last_seen","remote_enabled","protocol"]).await?
        .ok_or("remote_device_offline")?;
    if data::now_millis().saturating_sub(device["last_seen"].as_u64().unwrap_or(0))>60_000 {return Err("remote_device_offline".into());}
    if device["remote_enabled"]!=true {return Err("remote_disabled".into());}
    let needs_update=arguments["retry"]==true || arguments.get("edit_index").is_some_and(|index|!index.is_null())
        || arguments["attachments"].as_array().is_some_and(|files|!files.is_empty());
    if needs_update && device["protocol"].as_u64().unwrap_or(0)<6 {return Err("remote_update_required".into());}
    let images=arguments["attachments"].as_array().is_some_and(|files|files.iter().any(|file|!file["data"].is_null()));
    if images && device["protocol"].as_u64().unwrap_or(0)<8 {return Err("remote_update_required".into());}
    // Older gateways would silently drop the comments placed on images.
    let annotated=arguments["attachments"].as_array().is_some_and(|files|files.iter().any(|file|!file["annotation"].is_null()));
    if annotated && device["protocol"].as_u64().unwrap_or(0)<9 {return Err("remote_update_required".into());}
    if !matches!(action.as_str(),"chat"|"steer"|"withdraw_guidance"|"stop"|"approve"|"answer_question"|"stop_agent"|"stop_shell"|"chat_recap") {
        return Err("unsupported_remote_action".into());
    }
    let mut request=arguments.as_object().cloned().ok_or("invalid_remote_arguments")?;
    request.insert("conversation_id".into(),json!(conversation_id));
    request.insert("action".into(),json!(action));
    request.insert("created_at".into(),json!(data::now_millis()));
    request.insert("status".into(),json!("pending"));
    request.insert("new_conversation".into(),json!(false));
    request.insert("origin".into(),json!("desktop"));
    let request=Value::Object(request);
    if serde_json::to_vec(&request).map_err(|e|e.to_string())?.len()>750_000 {return Err("invalid_message_size".into());}
    let id=desktop_request_id();
    state.firestore.relay_put(&auth,&format!("users/{uid}/devices/{device_id}/requests/{id}"),&request,None).await?;
    Ok(id)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remote_chat_receipt(state:tauri::State<'_,AppState>,device_id:String,request_id:String)->Result<Value,String> {
    data::valid_id(&device_id)?;data::valid_id(&request_id)?;
    let auth=crate::firebase_auth(&state)?;
    let uid=crate::ensure_uid(&state,&auth).await?;
    let receipt=state.firestore.relay_fields(&auth,&format!("users/{uid}/devices/{device_id}/requests/{request_id}"),
        &["status","error","created_at","result"]).await?
        .ok_or("remote_request_missing")?;
    if matches!(receipt["status"].as_str(),Some("pending"|"running")) {
        let device=state.firestore.relay_fields(&auth,&format!("users/{uid}/devices/{device_id}"),&["last_seen"]).await?
            .ok_or("remote_device_offline")?;
        if data::now_millis().saturating_sub(device["last_seen"].as_u64().unwrap_or(0))>60_000 {
            return Err("remote_request_unconfirmed".into());
        }
    }
    Ok(receipt)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remote_chat_inbox(state:tauri::State<'_,AppState>,device_id:String,conversation_id:String)->Result<Value,String> {
    data::valid_id(&device_id)?;data::valid_id(&conversation_id)?;
    let auth=crate::firebase_auth(&state)?;
    let uid=crate::ensure_uid(&state,&auth).await?;
    let mut inbox=json!({});
    for collection in ["approvals","questions"] {
        let items=state.firestore.relay_items(&auth,&format!("users/{uid}/devices/{device_id}/{collection}")).await?;
        inbox[collection]=json!(items.into_iter().filter(|item|item["conversation_id"].as_str()==Some(conversation_id.as_str())).collect::<Vec<_>>());
    }
    Ok(inbox)
}

async fn publish_live(app:&tauri::AppHandle,turns:&Arc<Mutex<HashMap<String,LiveTurn>>>) {
    let now=data::now_millis();
    let hot=is_hot(now);
    let (jobs,expired)={
        let mut turns=turns.lock().unwrap();
        let jobs:Vec<(String,LiveTurn,Value)>=turns.iter_mut().filter_map(|(id,turn)| {
            // A heartbeat must refresh updated_at, otherwise readers see a stale turn.
            if live_due(turn,now,hot)? {turn.touch(now);}
            Some((id.clone(),turn.clone(),turn.document(id)))
        }).collect();
        let expired:Vec<String>=turns.iter()
            .filter(|(_,turn)|turn.finished_at.is_some_and(|finished|now.saturating_sub(finished)>LIVE_RETENTION_MS))
            .map(|(id,_)|id.clone()).collect();
        (jobs,expired)
    };
    if jobs.is_empty() && expired.is_empty() {return;}
    let state=app.state::<AppState>();
    let Some(uid)=state.firestore.uid() else{return};
    let jobs:Vec<_>=jobs.into_iter().filter(|(_,turn,_)|turn.uid.as_deref().is_none_or(|turn_uid|turn_uid==uid)).collect();
    let Ok(auth)=crate::firebase_auth(&state) else{return};
    let (device,_)=identity();
    for (id,snapshot,value) in jobs {
        let path=format!("users/{uid}/devices/{device}/live_turns/{id}");
        if state.firestore.relay_upsert(&auth,&path,&value).await.is_ok() {
            if let Some(turn)=turns.lock().unwrap().get_mut(&id) {
                turn.published_at=now;
                if turn.revision==snapshot.revision {turn.published_revision=turn.revision;}
            }
        }
    }
    for id in expired {
        let path=format!("users/{uid}/devices/{device}/live_turns/{id}");
        if state.firestore.relay_delete(&auth,&path).await.is_ok() {turns.lock().unwrap().remove(&id);}
    }
}

async fn session(app:&tauri::AppHandle)->Result<Option<(FirestoreAuth,String)>,String>{
    if !app.state::<crate::updates::Updates>().ready.load(std::sync::atomic::Ordering::SeqCst) {return Ok(None);}
    let state=app.state::<AppState>();
    if state.config.lock().unwrap().refresh_token.is_empty(){return Ok(None);}
    let auth=crate::firebase_auth(&state)?;
    let uid=crate::ensure_uid(&state,&auth).await?;
    Ok(Some((auth,uid)))
}

async fn heartbeat_once(app:&tauri::AppHandle)->Result<(),String>{
    let state=app.state::<AppState>();let _account=state.account_lock.lock().await;
    let Some((auth,uid))=session(app).await? else{return Ok(())};
    let (id,name)=identity();
    let state=app.state::<AppState>();
    let user=crate::load_user_cached(&state,&auth,&uid).await?;
    let models:Vec<Value>=user.models.iter().map(|(id,m)|json!({"id":id,"name":m.model})).collect();
    if !state.data_loaded.load(std::sync::atomic::Ordering::SeqCst){crate::get_data(app.clone(),app.state::<AppState>()).await?;}
    let project_ids:Vec<String>=state.data.lock().unwrap().projects.iter().map(|p|p.id.clone()).collect();
    let project_permissions:serde_json::Map<String,Value>={
        let permissions=state.permissions.lock().unwrap();
        project_ids.iter().map(|id|{let mode=permissions.get(&uid,id);(id.clone(),json!(mode))}).collect()
    };
    let isolated=state.firestore.companion_isolated(&auth).await?;
    let mut skills=serde_json::Map::new();
    let mut global_skills=json!({"skills":[],"truncated":false});
    if isolated {
        global_skills=crate::skill_context(app,&uid,None)?.catalog(false)?;
        if let Some(items)=global_skills["skills"].as_array_mut() {
            if items.len()>50 {items.truncate(50);global_skills["truncated"]=json!(true);}
        }
        for project in &project_ids {
            let mut catalog=crate::project_skill_catalog(app,&uid,project).await?;
            if let Some(items)=catalog["skills"].as_array_mut() {
                if items.len()>50 {items.truncate(50);catalog["truncated"]=json!(true);}
            }
            skills.insert(project.clone(),catalog);
        }
    }
    let speech=state.speech.status();
    state.firestore.relay_upsert(&auth,&format!("users/{uid}/devices/{id}"),
        &json!({"name":name,"platform":std::env::consts::OS,"identity_version":2,"last_seen":data::now_millis(),"protocol":RELAY_PROTOCOL,"remote_enabled":isolated,"models":models,"active_model":user.active_model,"speech":{"ready":speech.ready,"busy":speech.busy,"loading":speech.loading},"project_permissions":project_permissions,"project_skills":skills,"global_skills":global_skills})).await?;
    let outbox=state.config_dir.join("notification-outbox").join(&uid);
    if let Ok(entries)=std::fs::read_dir(outbox) {
        for entry in entries.flatten().filter(|e|e.path().extension().is_some_and(|ext|ext=="json")).take(10) {
            let path=entry.path();let Some(id)=path.file_stem().and_then(|s|s.to_str()) else{continue};
            if id.len()!=64 || !id.bytes().all(|b|b.is_ascii_hexdigit()){continue;}
            let value:Value=match std::fs::read(&path).ok().and_then(|bytes|serde_json::from_slice(&bytes).ok()){Some(v)=>v,None=>continue};
            match state.firestore.relay_put(&auth,&format!("users/{uid}/notifications/{id}"),&value,None).await {
                Ok(())=>{let _=std::fs::remove_file(path);},
                Err(e) if e.contains("ALREADY_EXISTS")=>{let _=std::fs::remove_file(path);},
                Err(e)=>return Err(e),
            }
        }
    }
    Ok(())
}

async fn poll(app:&tauri::AppHandle,boot_time:u64,recovered:&mut Option<String>)->Result<(),String>{
    let account_state=app.state::<AppState>();let _account=account_state.account_lock.lock().await;
    let Some((auth,uid))=session(app).await? else{return Ok(())};
    let state=app.state::<AppState>();let (device,_)=identity();
    if !state.firestore.companion_isolated(&auth).await? {return Ok(());}
    let path=format!("users/{uid}/devices/{device}");
    // Requests interrupted by a restart can only predate this boot: recover once per account.
    if recovered.as_deref()!=Some(uid.as_str()) {
        for (path,revision,mut request) in state.firestore.relay_requests(&auth,&path,"running").await? {
            if request["started_at"].as_u64().unwrap_or(0)<boot_time {
                request["status"]=json!("failed");request["error"]=json!("desktop_restarted");request["finished_at"]=json!(data::now_millis());
                let _=state.firestore.relay_put(&auth,&path,&request,Some(&revision)).await;
            }
        }
        *recovered=Some(uid.clone());
    }
    for (path,revision,mut request) in state.firestore.relay_requests(&auth,&path,"pending").await? {
        if state.firestore.uid().as_deref()!=Some(&uid){return Ok(());}
        let now=data::now_millis();
        let conversation=request["conversation_id"].as_str().filter(|id|data::valid_id(id).is_ok()).map(str::to_owned);
        let from_desktop=request_from_desktop(&path,&request);
        // Opening a chat on the phone opens the window of its agents too; the phone may also name
        // the agent (`agent_id`, protocol 11) when it opens its direct or training chat.
        let mut agents=conversation.as_deref().map(|id|conversation_agents(app,&uid,id)).unwrap_or_default();
        if let Some(agent)=request["agent_id"].as_str().filter(|id|data::valid_id(id).is_ok()) {
            if !agents.iter().any(|known|known==agent) {agents.push(agent.into());}
        }
        if request["action"]=="watch" {
            // Interest signal only: never claimed, no receipt.
            let fresh=request["created_at"].as_u64().is_some_and(|created|now.saturating_sub(created)<=300_000);
            if fresh {mark_hot(now);}
            if fresh && request["notify"]!=false && !from_desktop && (conversation.is_some() || !agents.is_empty()) {
                watches().lock().unwrap().follow(conversation.as_deref(),&agents,now);
                if !agents.is_empty() {let _=app.emit("agents-changed",json!({"ids":agents}));}
            }
            if let Err(e)=state.firestore.relay_delete(&auth,&path).await {
                eprintln!("Watch cleanup failed: {e}");
                // Leave the pending queue anyway so the signal is not replayed on every poll.
                request["status"]=json!("completed");request["finished_at"]=json!(now);
                let _=state.firestore.relay_put(&auth,&path,&request,Some(&revision)).await;
            }
            continue;
        }
        mark_hot(now);
        request["status"]=json!("running");request["started_at"]=json!(now);
        if state.firestore.relay_put(&auth,&path,&request,Some(&revision)).await.is_err(){continue;}
        if let Some(id)=&conversation {
            if !from_desktop {
                watches().lock().unwrap().follow(Some(id),&agents,now);
                if !agents.is_empty() {let _=app.emit("agents-changed",json!({"ids":agents}));}
            }
            else if matches!(request["action"].as_str().unwrap_or("chat"),"chat"|"steer") {unfollow(app,id);}
        }
        // A claimed request is processed once. Ambiguous outcomes require a new user action.
        let app=app.clone();let uid=uid.clone();let auth=auth.clone();
        tauri::async_runtime::spawn(async move {
            let result=execute(&app,&uid,&auth,&request).await;
            // Requests rejected before reading their parts (expired, signed out...) would leave them behind.
            if result.is_err() {discard_attachment_parts(&app.state::<AppState>(),&auth,&uid,&request).await;}
            request["finished_at"]=json!(data::now_millis());
            match result {
                Ok(value)=>{request["status"]=json!("completed");if !value.is_null(){request["result"]=value;}},
                Err(e)=>{request["status"]=json!("failed");request["error"]=json!(e);}
            }
            let state=app.state::<AppState>();
            if state.firestore.uid().as_deref()!=Some(&uid){return;}
            if let Err(e)=state.firestore.relay_upsert(&auth,&path,&request).await {eprintln!("Relay result publication failed: {e}");}
            let _=heartbeat_once(&app).await;
            if request["action"].as_str().unwrap_or("chat")=="chat" {
                let _=app.emit("companion-updated",json!({"conversation_id":request["conversation_id"],"status":request["status"],"cancelled":request["result"]["cancelled"]}));
            }
        });
    }
    Ok(())
}

async fn execute(app:&tauri::AppHandle,uid:&str,auth:&FirestoreAuth,request:&Value)->Result<Value,String>{
    let account_state=app.state::<AppState>();let account=account_state.account_lock.lock().await;
    if account_state.firestore.uid().as_deref()!=Some(uid){return Err("login_required".into());}
    let id=request["conversation_id"].as_str().ok_or("invalid_conversation_id")?;data::valid_id(id)?;
    let state=app.state::<AppState>();
    let created=request["created_at"].as_u64().ok_or("invalid_request_time")?;
    if data::now_millis().saturating_sub(created)>300_000{return Err("request_expired".into());}
    match request["action"].as_str().unwrap_or("chat") {
        "agent_mark_read"=>{
            let count=request["message_count"].as_i64().filter(|n|*n>0).ok_or("invalid_message_count")?;
            let updated=state.store.db(uid)?.write(|tx|crate::super_agents::mark_read(tx,id,count,request["last_at"].as_i64()))?;
            if let Some(agent)=id.strip_suffix("-direct").filter(|_|updated) {crate::super_agents::runtime::emit_agents(app,&[agent]);}
            return Ok(json!({"read":updated}));
        },
        "project_git"=>{
            let operation=remote_git_operation(request)?;
            let project={
                let tree=state.data.lock().unwrap();
                tree.projects.iter().find(|p|p.conversations.iter().any(|c|c.id==id)).map(|p|p.id.clone()).ok_or("project_not_found")?
            };
            let paths=request["paths"].as_array().map(|paths|paths.iter().map(|p|p.as_str().map(String::from).ok_or("invalid_git_path")).collect::<Result<Vec<_>,_>>()).transpose()?;
            drop(account);
            return crate::project_git_for_owner(app,app.state::<AppState>(),project,
                request["root"].as_str().unwrap_or("").into(),operation.into(),paths,
                request["revision"].as_str().map(String::from),request["message"].as_str().map(String::from),
                Some(id.into()),Some(uid.into())).await;
        },
        // `@` on the phone: the same read-only search as the PC, inside the project's authorized folders.
        // A new chat has no saved conversation yet, so it names its project.
        "project_paths"=>{
            let project={
                let tree=state.data.lock().unwrap();
                match request["project_id"].as_str().filter(|p|!p.is_empty()) {
                    Some(project)=>tree.projects.iter().find(|p|p.id==project),
                    None=>tree.projects.iter().find(|p|p.conversations.iter().any(|c|c.id==id)),
                }.map(|p|p.id.clone()).ok_or("project_not_found")?
            };
            let query=request["query"].as_str().unwrap_or("").to_string();
            drop(account);
            return crate::search_project_paths(app.state::<AppState>(),project,query).await;
        },
        "chat_recap"=>{
            if state.data.lock().unwrap().find_conversation(id).is_none() {return Err("conversation_not_found".into());}
            return Ok(shell_recap(app.state::<Arc<crate::managed_shells::Shells>>().list(uid,id)));
        },
        // Projects, chats and agents reach the phone through Firestore already.
        // shortcut: rows per day/model/project/agent stay far below Firestore's 1 MiB for 90 days; drop `model` if the ledger grows.
        "dashboard"=>{
            let tasks=crate::super_agents::commands::tasks_list(&state,uid)?;
            return Ok(json!({"usage":crate::usage::dashboard(&state,uid)?,"tasks":dashboard_tasks(&tasks)}));
        },
        "stop"=>return state.chat_runs.stop(uid,id).map(|_|Value::Null),
        "steer"=>{
            let content=request["content"].as_str().ok_or("empty_message")?;
            let attachments=request_attachments(&state,auth,uid,request).await?;
            return crate::steer_chat(app.clone(),app.state::<AppState>(),id.into(),content.into(),Some(attachments),request.get("pastes").cloned());
        },
        "withdraw_guidance"=>return crate::withdraw_guidance(app.clone(),app.state::<AppState>(),id.into(),request["guidance_id"].as_str().ok_or("invalid_guidance")?.into())
            .and_then(|message|serde_json::to_value(message).map_err(|e|e.to_string()))
            // Photos could exceed the 1 MiB result document; the phone keeps its own copy.
            .map(|mut message|{if let Some(fields)=message.as_object_mut(){fields.remove("attachments");} message}),
        "stop_agent"=>return crate::stop_subagent(app.state::<AppState>(),app.state::<crate::agent_runs::AgentRuns>(),app.state::<Arc<crate::managed_shells::Shells>>(),id.into(),request["agent_id"].as_str().ok_or("invalid_agent")?.into()).await.map(|_|Value::Null),
        "stop_shell"=>return crate::stop_shell(app.state::<AppState>(),app.state::<Arc<crate::managed_shells::Shells>>(),id.into(),request["shell_id"].as_str().ok_or("invalid_shell")?.into()).await
            .and_then(|snapshot|serde_json::to_value(snapshot).map_err(|e|e.to_string())),
        "approve"=>{
            let scope=request.get("scope").cloned().map(serde_json::from_value).transpose().map_err(|_|"invalid_approval_scope")?.unwrap_or_default();
            return app.state::<crate::approvals::Approvals>().resolve(uid,id,request["approval_id"].as_str().ok_or("invalid_approval")?,request["allow"].as_bool().ok_or("invalid_decision")?,scope).map(|_|Value::Null);
        },
        "answer_question"=>{
            let question_id=request["question_id"].as_str().ok_or("invalid_question")?;
            let answer:crate::questions::Answer=serde_json::from_value(request["answer"].clone()).map_err(|_|"invalid_question_answer".to_string())?;
            let snapshot=app.state::<crate::questions::Questions>().resolve(uid,id,question_id,answer)?;
            let _=app.emit("question-activity",snapshot);
            return Ok(Value::Null);
        },
        "model"=>return crate::set_conversation_model(app.state::<AppState>(),id.into(),request["model"].as_str().ok_or("invalid_model")?.into()).await.map(|_|Value::Null),
        "skills_catalog"=>{
            let context=crate::skill_context(app,uid,request["project_id"].as_str())?;
            drop(account);
            return tauri::async_runtime::spawn_blocking(move||context.catalog(true)).await.map_err(|e|e.to_string())?;
        },
        "skill_enabled"=>{
            let context=crate::skill_context(app,uid,request["project_id"].as_str())?;
            context.set_enabled(request["id"].as_str().ok_or("invalid_skill")?,request["enabled"].as_bool().ok_or("invalid_decision")?)?;
            let _=app.emit("companion-permissions",json!({"project_id":request["project_id"]}));
            return Ok(Value::Null);
        },
        "skills_search"=>{
            let query=request["query"].as_str().ok_or("invalid_skill_query")?;
            drop(account);
            return crate::skills::search(query).await;
        },
        "skill_install"=>{
            if request["confirm_install"]!=true {return Err("skill_install_confirmation_required".into());}
            let source=request["source"].as_str().ok_or("invalid_skill_source")?.to_string();
            let name=request["name"].as_str().ok_or("invalid_skill_name")?.to_string();
            drop(account);
            crate::install_skill(app.clone(),app.state::<AppState>(),source,name).await?;
            let _=app.emit("companion-permissions",json!({}));
            return Ok(Value::Null);
        },
        "rename_chat"|"delete_chat"=>{
            let _save=state.history_save_lock.lock().await;
            if state.running_chats.lock().unwrap().contains(id) {return Err("chat_in_progress".into());}
            let local=state.data.lock().unwrap().clone();
            let tree=state.store.edit_tree(uid,|tree|change_chat(tree,id,request))?;
            *state.data.lock().unwrap()=state.store.refreshed(uid,&local).unwrap_or(tree);
            let _=app.emit("companion-updated",json!({"conversation_id":id}));
            return Ok(Value::Null);
        },
        "close_session"=>{
            let _save=state.history_save_lock.lock().await;
            if state.running_chats.lock().unwrap().contains(id) {return Err("chat_in_progress".into());}
            let saved=crate::super_agents::sessions::close(&state.store,uid,id)?;
            crate::super_agents::runtime::refresh_cache(&state,uid,Some(saved));
            crate::super_agents::runtime::emit_chat(app,uid,id);
            let _=app.emit("companion-updated",json!({"conversation_id":id}));
            return Ok(Value::Null);
        },
        "permission"=>{
            let mode=remote_permission_mode(request)?;
            let project=request["project_id"].as_str().ok_or("project_not_found")?;
            crate::project_permission_mode(app.state::<AppState>(),project.into(),Some(mode)).await?;
            let _=app.emit("companion-permissions",json!({"project_id":project}));
            return Ok(Value::Null);
        },
        "transcribe"=>{
            let language=request["language"].as_str().unwrap_or("en").to_string();
            let parts:Vec<&str>=request["audio_parts"].as_array().ok_or("invalid_audio")?.iter().filter_map(Value::as_str).collect();
            if parts.is_empty()||parts.len()>8{return Err("invalid_audio".into());}
            let (device,_)=identity();
            let mut bytes=Vec::new();
            for part in parts {
                data::valid_id(part)?;
                let path=format!("users/{uid}/devices/{device}/requests/{part}");
                let Some(doc)=state.firestore.relay_get(auth,&path).await? else{return Err("audio_missing".into());};
                let audio=doc["audio"].as_str().ok_or("invalid_audio")?;
                let decoded=BASE64.decode(audio).map_err(|_|"invalid_audio".to_string())?;
                if bytes.len()+decoded.len()>4_000_000{return Err("speech_invalid_audio".into());}
                bytes.extend_from_slice(&decoded);
            }
            drop(account);
            let speech=state.speech.clone();
            let text=tauri::async_runtime::spawn_blocking(move||speech.transcribe_wav(bytes,&language)).await.map_err(|e|e.to_string())??;
            return Ok(json!({"text":text}));
        },
        "chat"=>(),
        _=>return Err("unsupported_remote_action".into())
    }
    let content=request["content"].as_str().ok_or("empty_message")?;
    let attachments=request_attachments(&state,auth,uid,request).await?;
    crate::llm::validate_attachments(&attachments)?;
    let pastes=crate::llm::parse_pastes(request.get("pastes").cloned());
    let mentions=crate::llm::parse_mentions(request.get("mentions").cloned())?;
    let retry=request["retry"].as_bool().unwrap_or(false);
    let edit_index=request.get("edit_index").filter(|v|!v.is_null()).map(|index|
        index.as_u64().and_then(|index|usize::try_from(index).ok()).ok_or("invalid_message_index")).transpose()?;
    if (!retry && content.trim().is_empty() && attachments.is_empty()) || content.len()>100_000 {return Err("invalid_message_size".into());}
    {
        let _save=state.history_save_lock.lock().await;
        if state.running_chats.lock().unwrap().contains(id){return Err("chat_in_progress".into());}
        let local=state.data.lock().unwrap().clone();
        if state.store.load_tree(uid)?.find_conversation(id).is_none(){
            if request["new_conversation"]!=true{return Err("conversation_not_found".into());}
            let model=request["model"].as_str().map(str::to_string);
            if let Some(model)=&model {if !crate::load_user_cached(&state,auth,uid).await?.models.contains_key(model){return Err("model_not_found".into());}}
            let mut conversation=Conversation::new(id,&crate::truncate_title(content));
            conversation.model=model;
            let project=request["project_id"].as_str().filter(|p|!p.is_empty()).map(str::to_string);
            state.store.edit_tree(uid,|tree|{
                match &project {
                    Some(project)=>tree.projects.iter_mut().find(|p|&p.id==project).ok_or("project_not_found")?.conversations.push(conversation),
                    None=>tree.conversations.push(conversation),
                }
                Ok(())
            })?;
        }
        // The phone's message may follow messages synced from another PC: always use the stored history.
        let conversation=state.store.load_conversation(uid,id)?;
        let mut tree=state.store.refreshed(uid,&local)?;
        if let Some(cached)=tree.find_conversation_mut(id) {*cached=conversation;}
        *state.data.lock().unwrap()=tree;
        state.data_loaded.store(true,std::sync::atomic::Ordering::SeqCst);
    }
    let (mut user_message,keep_count)={
        let tree=state.data.lock().unwrap();
        let conversation=tree.find_conversation(id).ok_or("conversation_not_found")?;
        let (_,message,keep)=crate::llm::prepare_turn(&conversation.messages,content.into(),attachments.clone(),pastes.clone(),retry,edit_index)?;
        (message,keep)
    };
    if !retry {user_message.mentions=mentions.clone();}
    let _=app.emit("companion-started",json!({"conversation_id":id,"content":user_message.content,
        "message":user_message,"keep_count":keep_count}));
    drop(account);
    crate::run_chat(app.clone(),app.state::<AppState>(),id.into(),content.into(),Some(attachments),pastes,Some(retry),edit_index,Some(uid.into()),mentions).await
        .map(|reply|json!({"cancelled":reply.cancelled}))
}

/// Inline attachments (computers) plus the `status:"attachment"` documents a
/// phone writes before its request. Parts are deleted once read; the phone
/// discards them itself when its request is never written or is cancelled.
async fn request_attachments(state:&AppState,auth:&FirestoreAuth,uid:&str,request:&Value)->Result<Vec<crate::llm::Attachment>,String>{
    let mut attachments:Vec<crate::llm::Attachment>=request.get("attachments").filter(|v|!v.is_null()).cloned()
        .map(serde_json::from_value).transpose().map_err(|e|e.to_string())?.unwrap_or_default();
    // A path link is a desktop-only feature: a relayed request never names files of this computer.
    if attachments.iter().any(|file|file.is_linked()) {return Err("invalid_attachments".into());}
    let parts=attachment_part_ids(request)?;
    if parts.is_empty() {return Ok(attachments);}
    let (device,_)=identity();
    let paths:Vec<String>=parts.iter().map(|part|format!("users/{uid}/devices/{device}/requests/{part}")).collect();
    let mut read=Ok(());
    for path in &paths {
        match state.firestore.relay_get(auth,path).await {
            Ok(Some(doc))=>match part_attachment(&doc) {Ok(file)=>attachments.push(file),Err(e)=>{read=Err(e);break;}},
            Ok(None)=>{read=Err("attachments_missing".into());break;},
            Err(e)=>{read=Err(e);break;},
        }
    }
    for path in &paths {
        if let Err(e)=state.firestore.relay_delete(auth,path).await {eprintln!("Attachment part cleanup failed: {e}");}
    }
    read.map(|_|attachments)
}

/// Idempotent: parts already read are gone and deleting them again is a no-op.
async fn discard_attachment_parts(state:&AppState,auth:&FirestoreAuth,uid:&str,request:&Value){
    let Ok(parts)=attachment_part_ids(request) else {return};
    let (device,_)=identity();
    for part in parts {
        if let Err(e)=state.firestore.relay_delete(auth,&format!("users/{uid}/devices/{device}/requests/{part}")).await {eprintln!("Attachment part cleanup failed: {e}");}
    }
}

fn attachment_part_ids(request:&Value)->Result<Vec<&str>,String>{
    let Some(parts)=request.get("attachment_parts").filter(|v|!v.is_null()) else {return Ok(vec![])};
    let parts=parts.as_array().filter(|parts|parts.len()<=MAX_ATTACHMENT_PARTS).ok_or("invalid_attachments")?;
    let mut seen=std::collections::HashSet::new();
    parts.iter().map(|part|match part.as_str() {
        Some(id) if data::valid_id(id).is_ok() && seen.insert(id)=>Ok(id),
        _=>Err("invalid_attachments".to_string()),
    }).collect()
}

fn part_attachment(doc:&Value)->Result<crate::llm::Attachment,String>{
    if doc["status"]!="attachment" {return Err("invalid_attachments".into());}
    serde_json::from_value::<crate::llm::Attachment>(doc["attachment"].clone()).ok().filter(|file|!file.is_linked()).ok_or_else(||"invalid_attachments".to_string())
}

fn shell_recap(mut shells:Vec<crate::managed_shells::Snapshot>)->Value {
    shells.retain(|s|s.status=="running" || s.finished_at.unwrap_or(s.started_at).saturating_sub(s.started_at)>=15_000);
    shells.sort_by_key(|s|std::cmp::Reverse((s.status=="running",s.started_at)));
    let truncated=shells.len()>20;
    shells.truncate(20);
    // Bound every large field so the relay stays below Firestore's document limit.
    for shell in &mut shells {
        shell.output=truncate_chars(&shell.output,3000);
        shell.command=truncate_chars(&shell.command,2000);
        shell.cwd=truncate_chars(&shell.cwd,1000);
        shell.title=truncate_chars(&shell.title,100);
    }
    json!({"shells":shells,"truncated":truncated})
}

/// Objectives with an active member, without notes or chat links: what the Dashboard filters on.
fn dashboard_tasks(tasks:&[Value])->Vec<Value>{
    let brief=|t:&Value|json!({"id":t["id"],"title":truncate_chars(t["title"].as_str().unwrap_or(""),200),"stage":t["stage"],
        "project_id":t["project_id"],"agent_id":t["agent_id"],"conversation_id":t["conversation_id"]});
    let children=|t:&Value|t["children"].as_array().cloned().unwrap_or_default();
    tasks.iter().filter(|t|t["stage"]=="active"||children(t).iter().any(|c|c["stage"]=="active"))
        .map(|t|{let mut out=brief(t);out["children"]=json!(children(t).iter().map(brief).collect::<Vec<_>>());out}).collect()
}

fn remote_git_operation(request:&Value)->Result<&str,String>{
    let operation=request["operation"].as_str().ok_or("invalid_git_operation")?;
    if !matches!(operation,"discover"|"status"|"stage"|"unstage"|"preview"|"generate"|"commit"|"push_preview"|"push") {
        return Err("unsupported_remote_git_operation".into());
    }
    if matches!(operation,"commit"|"push") && request["confirmed"]!=true {
        return Err("git_confirmation_required".into());
    }
    Ok(operation)
}

fn change_chat(tree:&mut data::ChatData,id:&str,request:&Value)->Result<(),String>{
    let conversation=tree.find_conversation(id).ok_or("conversation_not_found")?;
    if request["expected_updated_at"].as_u64()!=Some(conversation.updated_at) || request["expected_title"].as_str()!=Some(&conversation.title) {
        return Err("conversation_changed".into());
    }
    match request["action"].as_str() {
        Some("rename_chat")=>{
            let title=request["title"].as_str().map(str::trim).filter(|s|!s.is_empty() && s.chars().count()<=160 && !s.chars().any(char::is_control)).ok_or("invalid_chat_title")?;
            let conversation=tree.find_conversation_mut(id).ok_or("conversation_not_found")?;
            conversation.title=title.into();conversation.title_state=Some("manual".into());
        },
        Some("delete_chat")=>{
            if request["confirm_delete"]!=true {return Err("chat_delete_confirmation_required".into());}
            tree.conversations.retain(|c|c.id!=id);
            for project in &mut tree.projects {project.conversations.retain(|c|c.id!=id);}
        },
        _=>return Err("unsupported_remote_action".into()),
    }
    Ok(())
}

fn remote_permission_mode(request:&Value)->Result<crate::permissions::Mode,String>{
    let mode:crate::permissions::Mode=serde_json::from_value(request["mode"].clone()).map_err(|_|"invalid_permission_mode")?;
    if mode==crate::permissions::Mode::Full && request["confirm_full_access"]!=true {return Err("full_access_confirmation_required".into());}
    Ok(mode)
}

#[cfg(test)]mod tests{
    use super::*;
    #[test]
    fn recap_filters_short_shells_prioritizes_running_and_bounds_relay_bytes() {
        let mut shell=crate::managed_shells::Snapshot {
            id:"shell".into(),conversation_id:"chat".into(),agent_id:None,
            title:"title".into(),command:"command".into(),cwd:"cwd".into(),
            status:"completed".into(),output:"output".into(),exit_code:Some(0),
            revision:1,started_at:100,finished_at:Some(15_099),
        };
        assert_eq!(shell_recap(vec![shell.clone()])["shells"],json!([]));
        shell.finished_at=Some(15_100);
        assert_eq!(shell_recap(vec![shell.clone()])["shells"].as_array().unwrap().len(),1);
        shell.status="running".into();shell.finished_at=None;
        shell.output="\0".repeat(20_000);shell.command=shell.output.clone();
        shell.title=shell.output.clone();shell.cwd=shell.output.clone();
        let mut entries=vec![shell;30];
        entries[0].status="completed".into();entries[0].finished_at=Some(30_000);
        let recap=shell_recap(entries);
        assert_eq!(recap["shells"].as_array().unwrap().len(),20);
        assert_eq!(recap["truncated"],true);
        assert_eq!(recap["shells"][0]["status"],"running");
        assert!(serde_json::to_vec(&recap).unwrap().len()<750_000);
    }
    #[test]
    fn dashboard_keeps_objectives_with_an_active_member_without_details() {
        let child=|stage:&str|json!({"id":"c","title":"Figlia","stage":stage,"project_id":"p2","agent_id":"lia","conversation_id":"x","note":"n"});
        let tasks=[
            json!({"id":"a","title":"Attiva","stage":"active","project_id":null,"agent_id":"","conversation_id":null,"chat_links":[1],"children":[]}),
            json!({"id":"b","title":"Revisione","stage":"review","project_id":"p","agent_id":"rodrigo","conversation_id":"rodrigo-direct","children":[child("active")]}),
            json!({"id":"d","title":"Fatta","stage":"done","project_id":"p","agent_id":"rodrigo","children":[child("done")]}),
        ];
        let shown=dashboard_tasks(&tasks);
        assert_eq!(shown.iter().map(|t|t["id"].as_str().unwrap()).collect::<Vec<_>>(),["a","b"]);
        assert_eq!(shown[0],json!({"id":"a","title":"Attiva","stage":"active","project_id":null,"agent_id":"","conversation_id":null,"children":[]}));
        assert_eq!(shown[1]["children"][0],json!({"id":"c","title":"Figlia","stage":"active","project_id":"p2","agent_id":"lia","conversation_id":"x"}));
    }
    #[test]
    fn remote_git_requires_confirmation_and_rejects_unsupported_operations() {
        for operation in ["discover","status","stage","unstage","preview","generate","push_preview"] {
            assert_eq!(remote_git_operation(&json!({"operation":operation})).unwrap(),operation);
        }
        for operation in ["commit","push"] {
            assert_eq!(remote_git_operation(&json!({"operation":operation})).unwrap_err(),"git_confirmation_required");
            assert!(remote_git_operation(&json!({"operation":operation,"confirmed":"true"})).is_err());
            assert_eq!(remote_git_operation(&json!({"operation":operation,"confirmed":true})).unwrap(),operation);
        }
        for operation in ["discard","reset","execute_project_command",""] {
            assert_eq!(remote_git_operation(&json!({"operation":operation,"confirmed":true})).unwrap_err(),"unsupported_remote_git_operation");
        }
        assert!(remote_git_operation(&json!({})).is_err());
    }
    #[test]
    fn remote_chat_changes_are_scoped_confirmed_and_revision_checked() {
        let chat=json!({"id":"chat","title":"Original","created_at":1,"updated_at":2,"context_tokens":0,"messages":[]});
        let mut tree:data::ChatData=serde_json::from_value(json!({"projects":[{"id":"project","name":"Project","conversations":[chat]}],"conversations":[{"id":"other","title":"Other","created_at":1,"updated_at":2,"context_tokens":0}]})).unwrap();
        let mut request=json!({"action":"rename_chat","expected_title":"Original","expected_updated_at":2,"title":" Renamed "});
        change_chat(&mut tree,"chat",&request).unwrap();
        assert_eq!(tree.find_conversation("chat").unwrap().title,"Renamed");
        assert!(change_chat(&mut tree,"chat",&request).unwrap_err().contains("conversation_changed"));
        request["expected_title"]="Renamed".into();request["title"]="   ".into();
        assert!(change_chat(&mut tree,"chat",&request).is_err());
        request["action"]="delete_chat".into();
        assert!(change_chat(&mut tree,"chat",&request).unwrap_err().contains("confirmation"));
        assert!(tree.find_conversation("chat").is_some());
        request["confirm_delete"]=true.into();request["expected_updated_at"]=1.into();
        assert!(change_chat(&mut tree,"chat",&request).is_err());
        request["expected_updated_at"]=2.into();
        change_chat(&mut tree,"chat",&request).unwrap();
        assert!(tree.find_conversation("chat").is_none());assert!(tree.find_conversation("other").is_some());
        assert_eq!(tree.projects.len(),1);
    }
    #[test]fn remote_permissions_require_explicit_full_access_confirmation(){
        use crate::permissions::Mode;
        assert_eq!(remote_permission_mode(&json!({"mode":"ask"})).unwrap(),Mode::Ask);
        assert_eq!(remote_permission_mode(&json!({"mode":"auto"})).unwrap(),Mode::Auto);
        assert!(remote_permission_mode(&json!({"mode":"full"})).is_err());
        assert!(remote_permission_mode(&json!({"mode":"invalid"})).is_err());
        assert_eq!(remote_permission_mode(&json!({"mode":"full","confirm_full_access":true})).unwrap(),Mode::Full);
    }
    #[test]fn phone_attachment_parts_are_bounded_unique_and_typed(){
        assert!(attachment_part_ids(&json!({})).unwrap().is_empty());
        assert!(attachment_part_ids(&json!({"attachment_parts":null})).unwrap().is_empty());
        assert_eq!(attachment_part_ids(&json!({"attachment_parts":["a","b"]})).unwrap(),vec!["a","b"]);
        for parts in [json!("a"),json!(["a","a"]),json!(["a/b"]),json!([""]),json!([1]),json!((0..=MAX_ATTACHMENT_PARTS).map(|i|format!("p{i}")).collect::<Vec<_>>())] {
            assert_eq!(attachment_part_ids(&json!({"attachment_parts":parts})).unwrap_err(),"invalid_attachments");
        }
        let distinct:Vec<String>=(0..MAX_ATTACHMENT_PARTS).map(|i|format!("p{i}")).collect();
        assert_eq!(attachment_part_ids(&json!({"attachment_parts":distinct})).unwrap().len(),MAX_ATTACHMENT_PARTS);
        let text=part_attachment(&json!({"status":"attachment","attachment":{"name":"note.md","content":"# Ciao"}})).unwrap();
        assert_eq!((text.name.as_str(),text.content.as_str(),text.is_image()),("note.md","# Ciao",false));
        let image=part_attachment(&json!({"status":"attachment","attachment":{"name":"foto.jpg","mime_type":"image/jpeg","data":"/9j/"}})).unwrap();
        assert_eq!((image.mime_type.as_deref(),image.data.as_deref()),(Some("image/jpeg"),Some("/9j/")));
        // A pending request or an audio part is never read as an attachment.
        for doc in [json!({"status":"pending","attachment":{"name":"x","content":"y"}}),json!({"status":"audio","audio":"AAAA"}),json!({"status":"attachment"})] {
            assert_eq!(part_attachment(&doc).unwrap_err(),"invalid_attachments");
        }
    }
    #[test]fn notification_preview_keeps_the_beginning_and_unicode(){
        assert_eq!(notification_preview("  Prima\nriga  seconda ", 10), "Prima riga…");
        assert_eq!(notification_preview("Ciao 🌍!", 6), "Ciao 🌍…");
        assert_eq!(notification_preview("Breve", 200), "Breve");
    }
    #[test]fn identity_stays_stable(){let (id,name)=identity();assert!(data::valid_id(&id).is_ok());assert!(!name.is_empty());assert_eq!(identity().0,id);}
    #[test]fn windows_identity_is_independent_of_launch_environment_case(){
        assert_eq!(device_identity_id("windows","Ridney","lofio"),device_identity_id("windows","RIDNEY","LOFIO"));
        assert_eq!(device_identity_id("windows","Ridney","lofio"),format!("windows-{:x}",Sha256::digest(b"ridney/lofio")));
        assert_ne!(device_identity_id("windows","Ridney","lofio"),device_identity_id("windows","other","lofio"));
    }
    #[test]fn device_identity_separates_platforms_and_unix_users(){
        assert_ne!(device_identity_id("macos","Mac","lorenzo"),device_identity_id("windows","Mac","lorenzo"));
        assert_ne!(device_identity_id("macos","Mac","lorenzo"),device_identity_id("macos","Mac","Lorenzo"));
        assert!(identity().0.starts_with(&format!("{}-",std::env::consts::OS)));
    }
    #[cfg(target_os="macos")]
    #[test]fn mac_identity_uses_the_system_computer_name(){
        let name=system_name("/usr/sbin/scutil",&["--get","ComputerName"]).unwrap();
        assert!(identity().1.ends_with(&format!(" · {name}")));
    }
    #[test]fn completion_notice_skips_only_the_focused_open_chat(){
        assert!(viewing_match(Some("c"),true,"c"));
        assert!(!viewing_match(Some("c"),false,"c"));
        assert!(!viewing_match(Some("other"),true,"c"));
        assert!(!viewing_match(None,true,"c"));
    }
    #[test]fn live_turn_tracks_streams_and_upserts_activity(){
        let mut turn=LiveTurn::running(1,Some("u".into()),"t1","Domanda");
        turn.apply_progress("__delta","Ciao",2);
        turn.apply_progress("__reasoning","Penso",3);
        turn.apply_progress("__activity",r#"{"kind":"tool","id":"t1","action":"read_project_file","path":"a.txt","status":"running"}"#,4);
        turn.apply_progress("__activity",r#"{"kind":"tool","id":"t1","action":"read_project_file","path":"a.txt","status":"completed"}"#,5);
        turn.apply_agent(serde_json::json!({"id":"a1","title":"Sub","status":"running","content":"x"}),6);
        turn.apply_agent(serde_json::json!({"id":"a1","title":"Sub","status":"completed","content":"y"}),7);
        assert_eq!(turn.content,"Ciao");assert_eq!(turn.reasoning,"Penso");
        assert_eq!(turn.activity.len(),3);assert_eq!(turn.activity[0]["kind"],"reasoning");assert_eq!(turn.activity[1]["status"],"completed");assert_eq!(turn.activity[2]["kind"],"agent");
        let live=turn.document("c");
        assert_eq!(live["user_content"],"Domanda");assert_eq!(live["status"],"running");assert_eq!(live["activity"].as_array().unwrap().len(),3);
        turn.finish("completed",8);assert_eq!(turn.document("c")["status"],"completed");assert_eq!(turn.finished_at,Some(8));
    }
    #[test]fn live_user_message_keeps_pasted_ranges_only_while_the_text_is_whole(){
        let mut turn=LiveTurn::running(1,Some("u".into()),"t","Q");
        turn.user_message=Some(json!({"role":"user","content":"a\nb","attachments":[],"pastes":[{"start":0,"end":3}]}));
        assert_eq!(turn.document("c")["user_message"]["pastes"],json!([{"start":0,"end":3}]));
        turn.user_message=Some(json!({"role":"user","content":"x".repeat(LIVE_MAX_FIELD+1),"pastes":[{"start":0,"end":3}]}));
        assert!(turn.document("c")["user_message"].get("pastes").is_none());
        turn.user_message=Some(json!({"role":"user","content":"plain","attachments":[]}));
        assert!(turn.document("c")["user_message"].get("pastes").is_none());
    }
    #[test]fn live_document_keeps_only_small_user_previews_and_never_tool_images(){
        let jpeg=|name:&str,size:usize|json!({"name":name,"mime_type":"image/jpeg","data":"A".repeat(size),"annotation":{"comments":[]}});
        let mut turn=LiveTurn::running(1,Some("u".into()),"t","Q");
        let mut files=vec![jpeg("big.jpg",crate::llm::LIVE_PREVIEW_MAX+1),json!({"name":"x.png","mime_type":"image/png","data":"AAAA"})];
        files.extend((0..5).map(|index|jpeg(&format!("{index}.jpg"),4)));
        turn.user_message=Some(json!({"role":"user","content":"look","attachments":files}));
        let shown=turn.document("c")["user_message"]["attachments"].clone();
        let names:Vec<_>=shown.as_array().unwrap().iter().map(|file|file["name"].as_str().unwrap()).collect();
        assert_eq!(names,["0.jpg","1.jpg","2.jpg","3.jpg"]);
        assert!(shown[0].get("annotation").is_none());
        // Tool previews are saved with the finished message, never in the live document.
        turn.apply_progress("__activity",&json!({"kind":"tool","id":"t1","images":[{"mime_type":"image/jpeg","data":"AAAA"}]}).to_string(),2);
        turn.apply_agent(json!({"id":"a","activity":[{"id":"x","kind":"tool","images":[{"mime_type":"image/jpeg","data":"AAAA"}]}]}),3);
        turn.segments.push(json!({"role":"assistant","content":"","activity":[{"id":"y","kind":"tool","images":[{"mime_type":"image/jpeg","data":"AAAA"}]}]}));
        assert!(!turn.document("c").to_string().contains("\"images\""));
        // Over the Firestore limit the previews go before any history.
        turn.user_message=Some(json!({"role":"user","content":"look","attachments":(0..4).map(|index|jpeg(&format!("{index}.jpg"),crate::llm::LIVE_PREVIEW_MAX)).collect::<Vec<_>>()}));
        turn.segments=(0..7).map(|_|json!({"role":"assistant","content":"x".repeat(LIVE_MAX_CONTENT),"activity":[]})).collect();
        let live=turn.document("c");
        assert!(live["user_message"]["attachments"].as_array().unwrap().is_empty());
        assert_eq!((live["segments"].as_array().unwrap().len(),live["truncated"].as_bool()),(7,Some(true)));
    }
    #[test]fn live_details_preserve_utf16_offsets_and_nested_tools(){
        let mut turn=LiveTurn::running(1,Some("u".into()),"t","Q");
        turn.apply_progress("__delta","🌍",2);
        turn.apply_progress("__reasoning","Check",3);
        turn.apply_agent(json!({"id":"a","activity":[{"id":"cmd","kind":"tool","arguments":{"program":"git","arguments":["status"]},"output":"clean"}]}),4);
        let value=turn.document("c");
        assert_eq!(value["activity"][0]["offset"],2);
        assert_eq!(value["activity"][1]["activity"][0]["output"],"clean");
        assert_eq!(value["activity"][1]["activity"][0]["arguments"]["program"],"git");
        assert!(serde_json::to_vec(&value).unwrap().len()<750_000);
    }
    #[test]fn live_guidance_splits_chronology_and_resets_offsets(){
        let mut turn=LiveTurn::running(1,Some("u".into()),"t","Original");
        turn.apply_progress("__delta","Before",2);
        turn.apply_progress("__reasoning","Check",3);
        turn.apply_progress("__steering",r#"{"role":"user","content":"Change direction","attachments":[]}"#,4);
        turn.apply_progress("__reasoning","New plan",5);
        turn.apply_progress("__delta","After",6);
        let document=turn.document("c");
        assert_eq!(document["user_content"],"Original");
        assert_eq!(document["segments"][0]["content"],"Before");
        assert_eq!(document["segments"][1]["role"],"user");
        assert_eq!(document["segments"][1]["content"],"Change direction");
        assert_eq!(document["content"],"After");
        assert_eq!(document["activity"][0]["offset"],0);
        turn.apply_progress("__steering","malformed",7);
        assert_eq!(turn.document("c")["segments"].as_array().unwrap().len(),2);
        turn.apply_progress("__question_summary",r#"{"role":"user","content":"T1\nA","attachments":[]}"#,8);
        let document=turn.document("c");
        assert_eq!(document["segments"][2]["content"],"After");
        assert_eq!(document["segments"][3]["content"],"T1\nA");
        assert_eq!(document["content"],"");
    }
    #[test]fn live_guidance_lists_unread_guides_until_read_withdrawn_or_finished(){
        let mut turn=LiveTurn::running(1,Some("u".into()),"t","Original");
        turn.apply_progress("__guidance_queued",r#"{"id":"g1","role":"user","content":"First","attachments":[]}"#,2);
        turn.apply_progress("__guidance_queued",r#"{"id":"g2","role":"user","content":"Second","attachments":[]}"#,3);
        turn.apply_progress("__guidance_queued",r#"{"id":"g2","role":"user","content":"Second","attachments":[]}"#,4);
        assert_eq!(turn.document("c")["guidance"],json!([{"id":"g1","content":"First"},{"id":"g2","content":"Second"}]));
        let revision=turn.revision;
        turn.apply_progress("__guidance_withdrawn",r#"{"id":"missing"}"#,5);
        assert_eq!(turn.revision,revision);
        turn.apply_progress("__guidance_withdrawn",r#"{"id":"g1"}"#,6);
        turn.apply_progress("__steering",r#"{"role":"user","content":"Second","attachments":[],"guidance_id":"g2"}"#,7);
        let document=turn.document("c");
        assert_eq!(document["guidance"],json!([]));
        assert_eq!(document["segments"][0]["content"],"Second");
        assert_eq!(document["segments"][0]["guidance_id"],"g2");
        turn.apply_progress("__guidance_queued",r#"{"id":"g3","role":"user","content":"Late","attachments":[]}"#,8);
        turn.finish("completed",9);
        assert_eq!(turn.document("c")["guidance"],json!([]));
    }
    #[test]fn phone_pushes_follow_only_chats_opened_on_the_phone(){
        let mut watches=PushWatches::default();
        let allows=|watches:&PushWatches,kind:&str,now:u64|watches.proof(kind,"c",&[],now).is_some();
        assert!(!allows(&watches,"chat",1_000));
        watches.follow(Some("c"),&[],1_000);
        assert_eq!(watches.proof("chat","c",&[],1_000+PUSH_WATCH_MS),Some(WatchProof{until:1_000+PUSH_WATCH_MS,started:None,finished:None}));
        assert!(!allows(&watches,"chat",1_001+PUSH_WATCH_MS));
        assert!(watches.proof("chat","other",&[],1_000).is_none());
        // A turn started while followed still notifies its end after expiry, and what it needs from the user.
        watches.turn_started("c",2_000);
        assert!(allows(&watches,"approval-requested",2_000+3*PUSH_WATCH_MS));
        assert!(!allows(&watches,"message",2_000+3*PUSH_WATCH_MS));
        assert_eq!(watches.proof("chat","c",&[],2_000+3*PUSH_WATCH_MS),Some(WatchProof{until:1_000+PUSH_WATCH_MS,started:Some(2_000),finished:None}));
        watches.turn_finished("c",2_000+3*PUSH_WATCH_MS);
        assert!(allows(&watches,"report",2_000+3*PUSH_WATCH_MS+TURN_NOTICE_GRACE_MS));
        assert!(!allows(&watches,"report",2_001+3*PUSH_WATCH_MS+TURN_NOTICE_GRACE_MS));
        // A turn started after expiry does not.
        watches.turn_started("c",2_000+PUSH_WATCH_MS);
        assert!(!allows(&watches,"chat",3_000+PUSH_WATCH_MS));
        // Opening the chat during that turn re-enables its completion push.
        watches.follow(Some("c"),&[],4_000+PUSH_WATCH_MS);
        assert!(allows(&watches,"message",5_000+PUSH_WATCH_MS));
        // Writing from a computer stops it.
        watches.unfollow("c");
        assert!(!allows(&watches,"chat",5_000+PUSH_WATCH_MS));
    }
    #[test]fn agent_windows_cover_their_chats_and_the_chats_they_follow(){
        let w=PUSH_WATCH_MS;
        let rodrigo=vec!["rodrigo".to_string()];
        let mut watches=PushWatches::default();
        // 11:50: the direct chat of Rodrigo is opened on the phone.
        watches.follow(Some("direct"),&rodrigo,0);
        assert!(watches.until.contains_key("agent:rodrigo"));
        // 12:05: a message of Rodrigo in a project chat he follows notifies; other agents do not.
        assert!(watches.proof("message","project",&rodrigo,15*60_000).is_some());
        assert!(watches.proof("message","project",&["lia".to_string()],15*60_000).is_none());
        // 12:15: a long task given in the window; 12:40 a message during it: no push.
        watches.turn_started("direct",25*60_000);
        assert!(watches.proof("message","direct",&rodrigo,50*60_000).is_none());
        assert!(watches.proof("blocked","direct",&rodrigo,50*60_000).is_some());
        // 13:10: the task ends and its report is pushed, with the proof the Function checks again.
        watches.turn_finished("direct",80*60_000);
        assert_eq!(watches.proof("report","direct",&rodrigo,80*60_000+5_000),Some(WatchProof{until:w,started:Some(25*60_000),finished:Some(80*60_000)}));
        // A task started after the window never pushes.
        watches.turn_started("direct",w+1);
        watches.turn_finished("direct",w+2);
        assert!(watches.proof("report","direct",&rodrigo,w+3).is_none());
        // Writing to Rodrigo from the computer closes the agent window opened through his chat.
        watches.follow(Some("direct"),&rodrigo,2*w);
        watches.follow(Some("other"),&[],2*w);
        // His context tab shows the open window, the time it was opened and the chat it came from.
        assert_eq!(watches.agent_window("rodrigo",2*w+1),Some((3*w,vec!["direct".to_string()])));
        assert_eq!(watches.agent_window("lia",2*w+1),None);
        assert_eq!(watches.unfollow("direct"),rodrigo);
        assert_eq!(watches.agent_window("rodrigo",2*w+1),None);
        assert!(watches.proof("message","project",&rodrigo,2*w+1).is_none());
        assert!(watches.proof("message","other",&[],2*w+1).is_some());
        // An agent-only signal opens the agent window without a chat.
        watches.follow(None,&["lia".to_string()],3*w);
        assert!(watches.proof("question","anywhere",&["lia".to_string()],3*w+1).is_some());
        assert_eq!(watches.agent_window("lia",3*w+1),Some((4*w,vec![])));
        assert_eq!(watches.agent_window("lia",4*w+1),None);
    }
    #[test]fn expired_watches_are_pruned(){
        let mut watches=PushWatches::default();
        watches.follow(Some("old"),&["a".to_string()],0);
        watches.follow(Some("new"),&[],3*PUSH_WATCH_MS);
        assert!(!watches.until.contains_key("old"));
        assert!(!watches.until.contains_key("agent:a"));
        assert!(!watches.opened_by.contains_key("old"));
        assert!(watches.until.contains_key("new"));
        // A running turn started inside a window keeps that window as its proof.
        watches.follow(Some("long"),&[],4*PUSH_WATCH_MS);
        watches.turn_started("long",4*PUSH_WATCH_MS+1);
        watches.follow(Some("new"),&[],8*PUSH_WATCH_MS);
        assert!(watches.until.contains_key("long"));
        watches.turn_finished("long",8*PUSH_WATCH_MS);
        watches.follow(Some("new"),&[],8*PUSH_WATCH_MS+TURN_NOTICE_GRACE_MS);
        assert!(!watches.until.contains_key("long"));
        assert!(watches.turns.is_empty());
    }
    #[test]fn agent_notices_carry_identity_and_watch_proof(){
        let notice=AgentNotice{agent_id:"rodrigo".into(),name:" Rodrigo ".into(),avatar_text:"".into(),avatar_color:"#8B3FE0".into(),
            avatar_url:"https://example.com/r.png".into(),conversation_id:"direct".into(),body:"Ho finito «Spalletta e ganci».\n\nIl modello è pronto.".into(),via:Some(" ".into()),kind:"weird".into()};
        let device=("windows-1".to_string(),"Lo · PC".to_string());
        let document=agent_notice_document(&notice,&device,WatchProof{until:10,started:Some(5),finished:Some(15)},20);
        assert_eq!(document,json!({"kind":"message","title":"Rodrigo","body":"Ho finito «Spalletta e ganci». Il modello è pronto.",
            "conversation_id":"direct","device_id":"windows-1","device_name":"Lo · PC","created_at":20,"agent_id":"rodrigo","name":"Rodrigo",
            "avatar_text":"R","avatar_color":"#8B3FE0","via":null,"watch":{"until":10,"started":5,"finished":15}}));
        let blocked=AgentNotice{kind:"blocked".into(),via:Some("Lia".into()),..notice};
        let document=agent_notice_document(&blocked,&device,WatchProof{until:30,started:None,finished:None},20);
        assert_eq!((document["kind"].as_str(),document["via"].as_str(),document["watch"]["started"].is_null()),(Some("blocked"),Some("Lia"),true));
        assert_eq!(agent_key("rodrigo"),"agent:rodrigo");
        assert_eq!(RELAY_PROTOCOL,12);
    }
    /// The same timeline drives functions/payload.test.js: every proof published here passes `watchAllows`.
    #[test]fn watch_window_cases_match_the_function(){
        let cases:Value=serde_json::from_str(include_str!("../../../functions/watch-window.cases.json")).unwrap();
        let names=|value:&Value|value.as_array().unwrap().iter().map(|name|name.as_str().unwrap().to_string()).collect::<Vec<_>>();
        let mut watches=PushWatches::default();
        let mut checked=0;
        for step in cases["timeline"].as_array().unwrap(){
            let at=step["at"].as_u64().unwrap();
            if let Some(follow)=step.get("follow"){watches.follow(follow["conversation"].as_str(),&names(&follow["agents"]),at);}
            else if let Some(chat)=step["unfollow"].as_str(){watches.unfollow(chat);}
            else if let Some(chat)=step["turn_started"].as_str(){watches.turn_started(chat,at);}
            else if let Some(chat)=step["turn_finished"].as_str(){watches.turn_finished(chat,at);}
            else{
                let check=&step["check"];
                let proof=watches.proof(check["kind"].as_str().unwrap(),check["conversation"].as_str().unwrap(),&names(&check["agents"]),at)
                    .map(|proof|json!({"until":proof.until,"started":proof.started,"finished":proof.finished}));
                assert_eq!(proof.unwrap_or(Value::Null),step["proof"],"{step}");
                checked+=1;
            }
        }
        assert!(checked>=15);
    }
    #[test]fn desktop_requests_are_recognized_by_origin_or_id(){
        assert!(request_from_desktop("users/u/devices/d/requests/desktop-x-1-0",&json!({})));
        assert!(request_from_desktop("users/u/devices/d/requests/abc",&json!({"origin":"desktop"})));
        assert!(!request_from_desktop("users/u/devices/d/requests/abc",&json!({"origin":"phone"})));
        assert!(!request_from_desktop("users/u/devices/d/requests/AbC123",&json!({})));
        assert!(desktop_request_id().starts_with("desktop-"));
        assert_ne!(desktop_request_id(),desktop_request_id());
    }
    #[test]fn relay_idles_unless_someone_is_following(){
        assert_eq!(poll_interval(true),POLL_HOT_SECS);
        assert_eq!(poll_interval(false),POLL_COLD_SECS);
        assert!(POLL_COLD_SECS*1000*5<45_000,"mobile online threshold");
    }
    #[test]fn live_writes_are_throttled_and_heartbeats_stay_fresh(){
        let mut turn=LiveTurn::running(0,Some("u".into()),"t","Q");
        // The start is published immediately even when nobody follows.
        assert_eq!(live_due(&turn,0,false),Some(false));
        turn.published_revision=turn.revision;turn.published_at=0;
        turn.apply_progress("__delta","a",100);
        assert_eq!(live_due(&turn,500,true),None);
        assert_eq!(live_due(&turn,LIVE_HOT_MS,true),Some(false));
        assert_eq!(live_due(&turn,LIVE_HOT_MS,false),None);
        assert_eq!(live_due(&turn,LIVE_COLD_MS,false),Some(false));
        turn.published_revision=turn.revision;turn.published_at=LIVE_COLD_MS;
        // Unchanged running turns get a heartbeat that the reader can see.
        assert_eq!(live_due(&turn,LIVE_COLD_MS+LIVE_HEARTBEAT_MS-1,true),None);
        assert_eq!(live_due(&turn,LIVE_COLD_MS+LIVE_HEARTBEAT_MS,true),Some(true));
        assert_eq!(live_due(&turn,LIVE_COLD_MS+LIVE_HEARTBEAT_MS,false),None);
        assert_eq!(live_due(&turn,2*LIVE_COLD_MS,false),Some(true));
        assert!(LIVE_COLD_MS+2_000<20_000,"mobile staleness threshold");
        // Completion is never delayed, and a published final state is not rewritten.
        turn.finish("completed",LIVE_COLD_MS+1);
        assert_eq!(live_due(&turn,LIVE_COLD_MS+1,false),Some(false));
        turn.published_revision=turn.revision;
        assert_eq!(live_due(&turn,10*LIVE_COLD_MS,false),None);
    }
}
