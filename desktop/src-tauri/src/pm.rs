//! Project Manager hooks over the external session registry: notices to the PM agents following
//! `ext:registry` when a session gets blocked by a usage limit, the PM model tools and the three
//! ways to continue a session (`pm_continue`): a new AuraChat chat seeded with the dossier, a
//! handoff file for Claude Code, or a timer until the limit resets.
use crate::data::Conversation;
use crate::llm::{Attachment, ChatMessage};
use crate::localdb::{sql, LocalDb};
use crate::registry::dossier::{self, status_label, tool_name, when, Dossier};
use crate::registry::util::{fnv, now_ms, oneline};
use crate::registry::{self, ExtSession, Filter, Quota, Roots, BLOCKED, DONE, INTERRUPTED, RUNNING};
use crate::store::Store;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use tauri::{Emitter, Manager};

/// What PM agents follow (`agent_follows.conversation_id`) to hear about external sessions.
pub const FOLLOW: &str = "ext:registry";
pub const RETRY: &str = "pm_retry";
pub const WAIT: &str = "pm_wait";
const TOOLS: [&str; 3] = ["find_sessions", "session_dossier", "set_timer"];
const MAX_TIMER_MS: i64 = 30 * registry::util::DAY_MS;

/// Local stand-in for agents-core's `AgentTimer` until the merge.
// v3:merge pm timers
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PmTimer {
    pub id: String,
    /// PM agent to report to; `None` when the user asked from the UI.
    pub agent_id: Option<String>,
    /// `pm_retry` or `pm_wait`.
    pub kind: String,
    pub session_id: String,
    pub due_at: i64,
    pub payload: Value,
}

/// Where timers are handed over to be fired at `due_at`.
// v3:merge pm timers
pub type Scheduler<'a> = &'a dyn Fn(PmTimer) -> Result<(), String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target { AuraChat, Claude, Wait }

impl Target {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text { "aurachat" => Ok(Self::AuraChat), "claude" => Ok(Self::Claude), "wait" => Ok(Self::Wait), _ => Err("invalid_target".into()) }
    }
}

/// Active PM agents following the registry.
pub fn pm_agents(db: &LocalDb) -> Result<Vec<String>, String> {
    db.read(|c| {
        let mut statement = c.prepare("SELECT f.agent_id FROM agent_follows f JOIN agents a ON a.id = f.agent_id
            WHERE f.conversation_id = ?1 AND f.state IN ('active', 'following') AND a.state = 'active' AND a.deleted_at IS NULL
            ORDER BY a.position, a.id")?;
        let rows = statement.query_map([FOLLOW], |r| r.get::<_, String>(0))?;
        rows.collect()
    })
}

/// Latest moment a usage limit of `source` is known to last until (verified windows only).
pub fn limited_until(quotas: &[Quota], source: &str, now: i64) -> Option<i64> {
    quotas.iter()
        .filter(|q| q.source == source && q.verified && q.used_percent.is_none_or(|u| u >= 99.5))
        .filter_map(|q| q.resets_at).filter(|r| *r > now).max()
}

/// When a blocked session can be resumed in its own tool, if anyone knows.
pub fn reset_of(session: &ExtSession, quotas: &[Quota], now: i64) -> Option<i64> {
    session.error.as_ref().and_then(|e| e.resets_at).or_else(|| limited_until(quotas, &session.source, now))
}

fn claude_until(session: &ExtSession, quotas: &[Quota], now: i64) -> Option<i64> {
    let own = (session.source == registry::sources::CLAUDE && session.status == BLOCKED)
        .then(|| session.error.as_ref().and_then(|e| e.resets_at).unwrap_or(i64::MAX));
    own.into_iter().chain(limited_until(quotas, registry::sources::CLAUDE, now)).max()
}

fn join_or(items: &[String]) -> String {
    match items { [] => String::new(), [one] => one.clone(), [rest @ .., last] => format!("{} oppure {last}", rest.join(", ")) }
}

/// One readable sentence about the session, with the ways to continue when it is stuck.
pub fn session_text(session: &ExtSession, quotas: &[Quota], now: i64) -> String {
    let tool = tool_name(&session.source);
    let title = &session.title;
    match session.status.as_str() {
        BLOCKED => {
            let reset = reset_of(session, quotas, now);
            let until = reset.map_or(" (ripristino non indicato)".to_string(), |r| format!(" fino al {}", when(r)));
            let mut ways = vec!["in AuraChat".to_string()];
            if session.source != registry::sources::CLAUDE && claude_until(session, quotas, now).is_none() { ways.push("in Claude Code".into()); }
            if reset.is_some() { ways.push("aspettando il ripristino".into()); }
            format!("La chat {tool} «{title}» è ferma per il limite d'uso{until}. Vuoi che la riprendiamo? Si può continuare {}.", join_or(&ways))
        }
        INTERRUPTED => {
            let why = session.error.as_ref().map(|e| format!(": {}", oneline(&e.message, 160))).unwrap_or_default();
            format!("La chat {tool} «{title}» si è interrotta{why}. Vuoi che la riprendiamo?")
        }
        RUNNING => format!("La chat {tool} «{title}» è in corso."),
        _ => format!("La chat {tool} «{title}» risulta conclusa."),
    }
}

/// The quota shown on a card: the most used verified window of the session's tool, else unknown.
fn quota_of(session: &ExtSession, quotas: &[Quota]) -> Quota {
    quotas.iter().filter(|q| q.source == session.source && q.verified && q.used_percent.is_some())
        .max_by(|a, b| a.used_percent.partial_cmp(&b.used_percent).unwrap_or(std::cmp::Ordering::Equal)).cloned()
        .or_else(|| quotas.iter().find(|q| q.source == session.source).cloned())
        .unwrap_or_else(|| Quota::unknown(&session.source))
}

/// `dossier` card (contracts §4.6) with a readable title and text for any renderer.
pub fn card(session: &ExtSession, quotas: &[Quota], project: Option<&str>, now: i64) -> Value {
    let claude = claude_until(session, quotas, now);
    let reset = reset_of(session, quotas, now);
    json!({"kind": "card", "id": format!("dossier-{}", session.id), "at": now, "card": {
        "type": "dossier", "session_id": session.id, "source": session.source, "title": session.title,
        "status": session.status, "status_label": status_label(session), "error": session.error,
        "quota": quota_of(session, quotas), "project": project, "project_id": session.project_id,
        "text": session_text(session, quotas, now),
        "options": [
            {"target": "aurachat", "available": true},
            {"target": "claude", "available": claude.is_none(), "limited_until": claude.filter(|c| *c != i64::MAX)},
            {"target": "wait", "available": reset.is_some(), "until": reset},
        ],
    }})
}

fn project_name(db: &LocalDb, session: &ExtSession) -> Result<Option<String>, String> {
    let Some(id) = session.project_id.as_deref() else { return Ok(None) };
    Ok(db.read(crate::store::read_tree)?.projects.into_iter().find(|p| p.id == id).map(|p| p.name))
}

/// Posts the notice of a blocked session to every PM agent following the registry; returns how
/// many were told. Nothing happens when the registry is off or the session is not blocked.
pub fn on_blocked_in(db: &LocalDb, session: &ExtSession, now: i64, post: &dyn Fn(&str, String, Vec<Value>) -> Result<(), String>) -> Result<usize, String> {
    if !registry::enabled() || session.status != BLOCKED { return Ok(0); }
    let agents = pm_agents(db)?;
    if agents.is_empty() { return Ok(0); }
    let quotas = registry::quotas(db, now)?;
    let project = project_name(db, session)?;
    let card = card(session, &quotas, project.as_deref(), now);
    let text = session_text(session, &quotas, now);
    let mut told = 0;
    for agent in &agents {
        post(agent, text.clone(), vec![card.clone()])?;
        told += 1;
    }
    db.write(|tx| sql(tx.execute("UPDATE ext_events SET handled_at=?2 WHERE session_id=?1 AND kind='blocked' AND handled_at IS NULL",
        params![session.id, now])))?;
    Ok(told)
}

/// PM hook (contracts §4.6), called by the registry scan for each newly blocked session.
pub fn on_blocked(app: &tauri::AppHandle, owner: &str, session: &ExtSession, post: impl Fn(&str, String, Vec<Value>) -> Result<(), String>) -> Result<(), String> {
    let db = app.state::<crate::AppState>().store.db(owner)?;
    on_blocked_in(&db, session, now_ms(), &post).map(|_| ())
}

fn assistant_message(content: String, attachments: Vec<Attachment>, activity: Vec<Value>, now: i64) -> ChatMessage {
    ChatMessage { role: "assistant".into(), content, attachments, feedback: None, activity, created_at: Some(now.max(0) as u64), pastes: vec![] }
}

/// Appends an assistant message to an existing chat; `false` when the chat does not exist.
pub fn append_message(store: &Store, owner: &str, conversation_id: &str, text: String, cards: Vec<Value>, now: i64) -> Result<bool, String> {
    let mut conversation = match store.load_conversation(owner, conversation_id) {
        Ok(conversation) => conversation,
        Err(error) if error == "conversation_not_found" => return Ok(false),
        Err(error) => return Err(error),
    };
    conversation.messages.push(assistant_message(text, vec![], cards, now));
    conversation.updated_at = now.max(0) as u64;
    let tree = store.load_tree(owner)?;
    store.save_conversation(owner, &conversation, &tree)?;
    Ok(true)
}

fn refresh(app: &tauri::AppHandle, owner: &str, conversation_id: &str) -> Result<(), String> {
    let state = app.state::<crate::AppState>();
    let local = state.data.lock().unwrap().clone();
    let tree = state.store.refreshed(owner, &local)?;
    *state.data.lock().unwrap() = tree;
    let _ = app.emit("data-changed", json!({"owner": owner, "conversation_id": conversation_id}));
    Ok(())
}

/// Until agents-core's `post_to_direct_chat` is merged: appends the notice to the agent's direct
/// chat when it exists and always notifies. Blocking: never call it from async code.
// v3:merge post_to_direct_chat
pub fn post_direct(app: &tauri::AppHandle, owner: &str, agent: &str, text: String, cards: Vec<Value>) -> Result<(), String> {
    let state = app.state::<crate::AppState>();
    let conversation = format!("{agent}-direct");
    let posted = {
        let _save = state.history_save_lock.blocking_lock();
        if state.firestore.uid().as_deref() != Some(owner) { return Err("login_required".into()); }
        append_message(&state.store, owner, &conversation, text.clone(), cards, now_ms())?
    };
    if posted { refresh(app, owner, &conversation)?; }
    let db = state.store.db(owner)?;
    let name: Option<String> = db.read(|c| c.query_row("SELECT name FROM agents WHERE id=?1", [agent], |r| r.get(0)).optional())?;
    // v3:merge notify_agent
    crate::companion::notify(app, "blocked", &format!("pm-{agent}-{:x}", fnv(text.as_bytes())), if posted { &conversation } else { "" },
        name.as_deref().unwrap_or("Project Manager"), &oneline(&text, 240));
    Ok(())
}

fn new_chat_id(now: i64) -> String {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!("chat-{now}-ext{}", SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// New AuraChat chat holding the dossier (its first message, with the card and the attachments as
/// linked files), in the session's project when it has one; saved through the store, so it syncs.
pub fn seed_conversation(store: &Store, owner: &str, dossier: &Dossier, quotas: &[Quota], now: i64) -> Result<String, String> {
    let db = store.db(owner)?;
    let session = &dossier.session;
    let project = project_name(&db, session)?;
    let id = new_chat_id(now);
    let mut conversation = Conversation::new(&id, &format!("Ripresa: {}", oneline(&session.title, 80)));
    conversation.title_state = Some("manual".into());
    let attachments = dossier.attachments.iter().filter(|p| crate::llm::valid_link_path(p)).take(crate::llm::MAX_LINKED_FILES)
        .map(|p| Attachment::linked(Path::new(p).file_name().map_or(p.clone(), |n| n.to_string_lossy().into_owned()), p.clone())).collect();
    conversation.messages.push(assistant_message(dossier.markdown.clone(), attachments, vec![card(session, quotas, project.as_deref(), now)], now));
    let mut tree = store.load_tree(owner)?;
    match session.project_id.as_deref().and_then(|p| tree.projects.iter_mut().find(|x| x.id == p)) {
        Some(project) => project.conversations.insert(0, conversation.clone()),
        None => tree.conversations.insert(0, conversation.clone()),
    }
    store.save_conversation(owner, &conversation, &tree)?;
    Ok(id)
}

fn file_key(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).take(80).collect()
}

/// Prepares the move to Claude Code without touching Claude's files: the dossier is written in
/// AuraChat's own folder and the command to start Claude on it is returned (not run).
pub fn prepare_claude(config_dir: &Path, owner: &str, dossier: &Dossier, quotas: &[Quota], now: i64) -> Result<Value, String> {
    crate::data::valid_id(owner)?;
    let folder = config_dir.join("accounts").join(owner).join("handoffs");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join(format!("{}-{now}.md", file_key(&dossier.session.id)));
    std::fs::write(&path, &dossier.markdown).map_err(|e| e.to_string())?;
    let path_text = path.to_string_lossy().into_owned();
    let prompt = format!("Leggi il dossier di passaggio in \"{path_text}\" e riprendi il lavoro da dove si era fermato. Prima verifica lo stato reale dei file.");
    let limited = claude_until(&dossier.session, quotas, now);
    Ok(json!({
        "handoff_path": path_text, "prompt": prompt, "command": ["claude", prompt],
        "cwd": (!dossier.session.cwd.is_empty()).then_some(&dossier.session.cwd),
        "available": limited.is_none(), "limited_until": limited.filter(|l| *l != i64::MAX),
    }))
}

/// Hands a timer to the scheduler: at `at`, else when the limit resets (unknown reset: error).
// v3:merge pm timers
pub fn schedule_timer(db: &LocalDb, session: &ExtSession, kind: &str, agent: Option<&str>, at: Option<i64>, payload: Value, now: i64,
    schedule: Scheduler) -> Result<Value, String> {
    let quotas = registry::quotas(db, now)?;
    let due = at.or_else(|| reset_of(session, &quotas, now)).ok_or("reset_unknown")?;
    if due > now + MAX_TIMER_MS { return Err("timer_too_far".into()); }
    let due = if due <= now { now + 60_000 } else { due };
    let timer = PmTimer { id: format!("{kind}-{}-{now}", file_key(&session.id)), agent_id: agent.map(str::to_string), kind: kind.into(),
        session_id: session.id.clone(), due_at: due, payload };
    schedule(timer.clone())?;
    Ok(json!({"timer_id": timer.id, "due_at": due}))
}

/// Core of `pm_continue`, without the app.
#[allow(clippy::too_many_arguments)]
pub fn continue_in(store: &Store, config_dir: &Path, owner: &str, roots: &Roots, id: &str, target: Target, agent: Option<&str>, now: i64,
    schedule: Scheduler) -> Result<Value, String> {
    let db = store.db(owner)?;
    let quotas = registry::quotas(&db, now)?;
    match target {
        Target::Wait => {
            let session = registry::get(&db, id)?.ok_or("session_not_found")?;
            schedule_timer(&db, &session, WAIT, agent, None, json!({"target": "wait"}), now, schedule)
        }
        Target::AuraChat => {
            let dossier = dossier::build(&db, roots, id, now)?;
            Ok(json!({"conversation_id": seed_conversation(store, owner, &dossier, &quotas, now)?}))
        }
        Target::Claude => prepare_claude(config_dir, owner, &dossier::build(&db, roots, id, now)?, &quotas, now),
    }
}

/// Pre-merge scheduler: an in-memory sleep per timer (timers do not survive a restart).
// v3:merge pm timers
fn in_memory(app: &tauri::AppHandle, owner: &str) -> impl Fn(PmTimer) -> Result<(), String> {
    let app = app.clone();
    let owner = owner.to_string();
    move |timer: PmTimer| {
        let app = app.clone();
        let owner = owner.clone();
        tauri::async_runtime::spawn(async move {
            let wait = (timer.due_at - now_ms()).max(0) as u64;
            tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
            let fired = tauri::async_runtime::spawn_blocking(move || fire_timer(&app, &owner, &timer)).await;
            if let Ok(Err(error)) = fired { eprintln!("PM timer: {error}"); }
        });
        Ok(())
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pm_continue(app: tauri::AppHandle, id: String, target: String) -> Result<Value, String> {
    if !registry::enabled() { return Err("registry_disabled".into()); }
    let target = Target::parse(&target)?;
    let state = app.state::<crate::AppState>();
    let owner = state.firestore.uid().ok_or("login_required")?;
    let _save = if target == Target::AuraChat { Some(state.history_save_lock.lock().await) } else { None };
    if state.firestore.uid().as_deref() != Some(owner.as_str()) { return Err("login_required".into()); }
    let (handle, uid) = (app.clone(), owner.clone());
    let result = tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<crate::AppState>();
        let schedule = in_memory(&handle, &uid);
        continue_in(&state.store, &state.config_dir, &uid, &Roots::detect(), &id, target, None, now_ms(), &schedule)
    }).await.map_err(|e| e.to_string())??;
    if let Some(conversation) = result["conversation_id"].as_str() { refresh(&app, &owner, conversation)?; }
    Ok(result)
}

/// Runs a due PM timer; returns the message for the agent (or the user), its cards and the chat created.
pub fn fire_in(store: &Store, config_dir: &Path, roots: &Roots, owner: &str, timer: &PmTimer, now: i64, schedule: Scheduler)
    -> Result<(String, Vec<Value>, Option<String>), String> {
    let db = store.db(owner)?;
    let session = registry::get(&db, &timer.session_id)?.ok_or("session_not_found")?;
    let quotas = registry::quotas(&db, now)?;
    let project = project_name(&db, &session)?;
    let cards = vec![card(&session, &quotas, project.as_deref(), now)];
    let tool = tool_name(&session.source);
    match timer.kind.as_str() {
        WAIT if session.status == BLOCKED =>
            Ok((format!("È arrivato il momento previsto per il ripristino del limite di {tool}: la chat «{}» si può riprendere.", session.title), cards, None)),
        WAIT => Ok((format!("La chat {tool} «{}» ora risulta {}: nessuna attesa necessaria.", session.title, status_label(&session)), cards, None)),
        RETRY => {
            let target = Target::parse(timer.payload["target"].as_str().unwrap_or("aurachat"))?;
            if target == Target::Wait { return Err("invalid_target".into()); }
            if matches!(session.status.as_str(), RUNNING | DONE) {
                return Ok((format!("La chat {tool} «{}» ora risulta {}: non la riprendo altrove.", session.title, status_label(&session)), cards, None));
            }
            let result = continue_in(store, config_dir, owner, roots, &timer.session_id, target, timer.agent_id.as_deref(), now, schedule)?;
            match result["conversation_id"].as_str() {
                Some(chat) => Ok((format!("Ho ripreso la chat {tool} «{}» in una nuova chat AuraChat.", session.title), cards, Some(chat.to_string()))),
                None => Ok((format!("Ho preparato il passaggio a Claude Code della chat «{}»: {}", session.title,
                    result["handoff_path"].as_str().unwrap_or("")), cards, None)),
            }
        }
        _ => Err("invalid_timer_kind".into()),
    }
}

/// PM hook (contracts §4.6) for `pm_retry` / `pm_wait` timers. Blocking.
pub fn fire_timer(app: &tauri::AppHandle, owner: &str, timer: &PmTimer) -> Result<(), String> {
    if !registry::enabled() { return Ok(()); }
    let state = app.state::<crate::AppState>();
    if state.firestore.uid().as_deref() != Some(owner) { return Err("login_required".into()); }
    let schedule = in_memory(app, owner);
    let (text, cards, chat) = {
        let _save = (timer.kind == RETRY).then(|| state.history_save_lock.blocking_lock());
        fire_in(&state.store, &state.config_dir, &Roots::detect(), owner, timer, now_ms(), &schedule)?
    };
    if let Some(chat) = &chat { refresh(app, owner, chat)?; }
    match timer.agent_id.as_deref() {
        Some(agent) => post_direct(app, owner, agent, text, cards),
        None => {
            crate::companion::notify(app, "blocked", &timer.id, chat.as_deref().unwrap_or(""), "AuraChat", &oneline(&text, 240));
            Ok(())
        }
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"type": "function", "function": {"name": name, "description": description, "parameters": {
        "type": "object", "properties": properties, "required": required, "additionalProperties": false}}})
}

/// PM model tools (contracts §4.4).
// v3:merge llm tools (wired into llm.rs by the coordinator)
#[allow(dead_code)]
pub fn tool_defs() -> Vec<Value> {
    let statuses = [BLOCKED, INTERRUPTED, RUNNING, DONE];
    vec![
        tool("find_sessions", "Search the coding sessions of Codex, Claude Code and Copilot CLI found on this computer (read-only registry). \
            Returns sessions (status bloccata_limite|interrotta|in_corso|conclusa, error with resets_at, project) and the usage quotas of each tool; \
            quotas with verified=false are unknown, never assume them. Check quotas before proposing where to continue.",
            json!({
                "query": {"type": "string", "description": "Words in title, last request or folder."},
                "source": {"type": "string", "enum": registry::SOURCES},
                "status": {"type": "string", "enum": statuses},
                "project_id": {"type": "string"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50},
            }), &[]),
        tool("session_dossier", "Handoff dossier of one external session: goal, last exchanges, decisions, failed attempts, files touched, \
            real state of the folder, pending request, attachments and sources, plus the dossier card to show the user.",
            json!({"session_id": {"type": "string"}}), &["session_id"]),
        tool("set_timer", "Schedule a reminder (pm_wait) or an automatic resume (pm_retry, in AuraChat or by preparing Claude Code) for a session. \
            Without `at` the known reset time of the limit is used; fails with reset_unknown when nobody knows it.",
            json!({
                "session_id": {"type": "string"},
                "kind": {"type": "string", "enum": [WAIT, RETRY]},
                "at": {"type": "integer", "description": "Unix time in milliseconds."},
                "target": {"type": "string", "enum": ["aurachat", "claude"], "description": "pm_retry only; default aurachat."},
            }), &["session_id", "kind"]),
    ]
}

fn text_arg(args: &Value, key: &str) -> Option<String> {
    args[key].as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}

/// Runs one PM tool without the app.
pub fn tool_in(db: &LocalDb, roots: &Roots, name: &str, args: &Value, agent: Option<&str>, now: i64, schedule: Scheduler) -> Result<String, String> {
    match name {
        "find_sessions" => {
            let filter = Filter { query: text_arg(args, "query"), source: text_arg(args, "source"), status: text_arg(args, "status"),
                project_id: text_arg(args, "project_id"), limit: Some(args["limit"].as_u64().unwrap_or(20).clamp(1, 50) as usize) };
            Ok(json!({"sessions": registry::list(db, &filter)?, "quotas": registry::quotas(db, now)?}).to_string())
        }
        "session_dossier" => {
            let id = text_arg(args, "session_id").ok_or("session_id_required")?;
            let dossier = dossier::build(db, roots, &id, now)?;
            let quotas = registry::quotas(db, now)?;
            let project = project_name(db, &dossier.session)?;
            Ok(json!({"markdown": dossier.markdown, "attachments": dossier.attachments, "sources": dossier.sources,
                "card": card(&dossier.session, &quotas, project.as_deref(), now)}).to_string())
        }
        "set_timer" => {
            let id = text_arg(args, "session_id").ok_or("session_id_required")?;
            let session = registry::get(db, &id)?.ok_or("session_not_found")?;
            let payload = match args["kind"].as_str().unwrap_or("") {
                WAIT => json!({"target": "wait"}),
                RETRY => {
                    let target = args["target"].as_str().unwrap_or("aurachat");
                    if !matches!(target, "aurachat" | "claude") { return Err("invalid_target".into()); }
                    json!({"target": target})
                }
                _ => return Err("invalid_timer_kind".into()),
            };
            let kind = args["kind"].as_str().unwrap_or(WAIT);
            Ok(schedule_timer(db, &session, kind, agent, args["at"].as_i64(), payload, now, schedule)?.to_string())
        }
        _ => Err("unknown_tool".into()),
    }
}

/// PM tool dispatch (contracts §4.6): `None` when `name` is not a PM tool.
// v3:merge llm tools
#[allow(dead_code)]
pub async fn dispatch(app: &tauri::AppHandle, owner: &str, agent_id: &str, name: &str, args: &Value) -> Option<Result<String, String>> {
    if !TOOLS.contains(&name) { return None; }
    Some(run_tool(app, owner, agent_id, name, args).await)
}

async fn run_tool(app: &tauri::AppHandle, owner: &str, agent_id: &str, name: &str, args: &Value) -> Result<String, String> {
    if !registry::enabled() { return Err("registry_disabled".into()); }
    crate::super_agents::ensure_running(app, owner, agent_id)?;
    let db = app.state::<crate::AppState>().store.db(owner)?;
    let (handle, owner, agent, name, args) = (app.clone(), owner.to_string(), agent_id.to_string(), name.to_string(), args.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let schedule = in_memory(&handle, &owner);
        tool_in(&db, &Roots::detect(), &name, &args, Some(&agent), now_ms(), &schedule)
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests;
