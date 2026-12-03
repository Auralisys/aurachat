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
const TOOLS: [&str; 5] = ["find_sessions", "session_dossier", "set_timer", "search_chats", "chat_dossier"];
const MAX_TIMER_MS: i64 = 30 * registry::util::DAY_MS;

/// A PM timer, stored as an `agent_timers` row and fired by the Super agents scheduler.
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

/// Share of a weekly limit at which the PM warns before the tool blocks (plan §6, «Prevenzione»).
pub const QUOTA_WARN_PERCENT: f64 = 90.0;

/// Warns the PM agents following the registry, once per weekly window, when a tool that writes its
/// usage (Codex) reaches `QUOTA_WARN_PERCENT`; returns how many were told. Unknown or expired windows
/// never warn, and a notice that was not delivered is retried at the next scan.
pub fn on_quota_in(db: &LocalDb, now: i64, post: &dyn Fn(&str, String, Vec<Value>) -> Result<(), String>) -> Result<usize, String> {
    if !registry::enabled() { return Ok(0); }
    let agents = pm_agents(db)?;
    if agents.is_empty() { return Ok(0); }
    let mut told = 0;
    for quota in registry::quotas(db, now)? {
        let (Some(used), Some(resets)) = (quota.used_percent, quota.resets_at) else { continue };
        if !quota.verified || quota.window != "7d" || used < QUOTA_WARN_PERCENT || resets <= now { continue; }
        let key = format!("quota:{}:{}", quota.source, quota.window);
        let known: bool = db.read(|c| c.query_row("SELECT EXISTS(SELECT 1 FROM ext_events WHERE session_id=?1 AND kind='quota_high'
            AND json_extract(detail, '$.resets_at') > ?2)", params![key, now], |r| r.get(0)))?;
        if known { continue; }
        let text = format!("{} è al {}% del limite settimanale, che si azzera il {}. Prima di avviare lavori lunghi conviene decidere dove continuare.",
            tool_name(&quota.source), used.round() as i64, when(resets));
        for agent in &agents {
            post(agent, text.clone(), vec![])?;
            told += 1;
        }
        let detail = json!({"used_percent": used, "resets_at": resets});
        db.write(|tx| sql(tx.execute("INSERT INTO ext_events(session_id, kind, detail, observed_at, handled_at) VALUES(?1, 'quota_high', ?2, ?3, ?3)",
            params![key, detail.to_string(), now])))?;
    }
    Ok(told)
}

/// PM hook called after every registry scan, once the new usage windows are stored.
pub fn on_quota(app: &tauri::AppHandle, owner: &str, post: impl Fn(&str, String, Vec<Value>) -> Result<(), String>) -> Result<(), String> {
    let db = app.state::<crate::AppState>().store.db(owner)?;
    on_quota_in(&db, now_ms(), &post).map(|_| ())
}

/// Use case 10: the other tools working right now on a project (same project, or a folder inside
/// one of its roots), as a note telling the model to warn the user before changing anything there.
pub fn concurrent_note_in(db: &LocalDb, project_id: &str, roots: &[std::path::PathBuf]) -> Result<Option<String>, String> {
    if !registry::enabled() { return Ok(None); }
    let roots: Vec<String> = roots.iter().map(|r| registry::util::normalize_path(&r.to_string_lossy())).collect();
    let inside = |cwd: &str| {
        let cwd = registry::util::normalize_path(cwd);
        !cwd.is_empty() && roots.iter().any(|r| cwd == *r || cwd.starts_with(&format!("{}/", r.trim_end_matches('/'))))
    };
    let filter = Filter { status: Some(RUNNING.into()), limit: Some(100), ..Default::default() };
    let active: Vec<String> = registry::list(db, &filter)?.into_iter()
        .filter(|s| s.project_id.as_deref() == Some(project_id) || inside(&s.cwd)).take(5)
        .map(|s| format!("{} «{}» in {}", tool_name(&s.source), oneline(&s.title, 80), if s.cwd.is_empty() { "?" } else { &s.cwd }))
        .collect();
    if active.is_empty() { return Ok(None); }
    Ok(Some(format!("Concurrent work: other tools are working on this project right now ({}). Before writing or editing files, \
        running commands that change the repository or any git operation, tell the user which tool is active and ask whether to \
        proceed; reading is fine. Never touch the other tool's sessions or files.", active.join("; "))))
}

/// `concurrent_note_in` for the signed-in account; a failure only drops the note.
pub fn concurrent_note(app: &tauri::AppHandle, owner: &str, project_id: &str, roots: &[std::path::PathBuf]) -> Option<String> {
    let db = app.state::<crate::AppState>().store.db(owner).ok()?;
    concurrent_note_in(&db, project_id, roots).map_err(|error| eprintln!("Concurrent work check: {error}")).ok().flatten()
}

fn assistant_message(content: String, attachments: Vec<Attachment>, activity: Vec<Value>, now: i64) -> ChatMessage {
    ChatMessage { mentions:vec![], role: "assistant".into(), content, attachments, feedback: None, activity, created_at: Some(now.max(0) as u64), pastes: vec![],
        author: None, profile_version: None }
}


fn refresh(app: &tauri::AppHandle, owner: &str, conversation_id: &str) -> Result<(), String> {
    let state = app.state::<crate::AppState>();
    let local = state.data.lock().unwrap().clone();
    let tree = state.store.refreshed(owner, &local)?;
    *state.data.lock().unwrap() = tree;
    let _ = app.emit("data-changed", json!({"owner": owner, "conversation_id": conversation_id}));
    Ok(())
}

/// Posts the notice to the agent's direct chat (as soon as no turn is writing it) and notifies the
/// user with the agent's name and avatar. Safe from sync and async code.
pub fn post_direct(app: &tauri::AppHandle, owner: &str, agent: &str, text: String, cards: Vec<Value>) -> Result<(), String> {
    if app.state::<crate::AppState>().firestore.uid().as_deref() != Some(owner) { return Err("login_required".into()); }
    crate::super_agents::post_to_direct_chat(app, owner, agent, text, cards).map(|_| ())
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

/// The external session a chat was seeded from (`seed_conversation`): the dossier card of its first
/// message, else the `imported_from:` line of the dossier text.
fn imported_from(messages: &[ChatMessage]) -> Option<String> {
    let first = messages.first().filter(|m| m.role == "assistant")?;
    let card = first.activity.iter().find(|a| a["card"]["type"] == "dossier").and_then(|a| a["card"]["session_id"].as_str());
    let id = card.map(str::to_string).or_else(|| {
        let rest = &first.content[first.content.find("imported_from: ")? + "imported_from: ".len()..];
        Some(rest[..rest.find(['`', '\n']).unwrap_or(rest.len())].trim().to_string())
    })?;
    (!id.is_empty()).then_some(id)
}

/// Reverse dossier (plan §6, step 5): what was done in an AuraChat chat, written next to the other
/// handoffs so the work can continue in Codex or Claude Code. The command is returned, never run.
pub fn chat_dossier_in(db: &LocalDb, config_dir: &Path, owner: &str, id: &str, target: Option<&str>, now: i64) -> Result<Value, String> {
    use registry::sources::{CLAUDE, CODEX};
    crate::data::valid_id(owner)?;
    crate::data::valid_id(id)?;
    let (tree, messages) = db.read(|c| {
        let tree = crate::store::read_tree(c)?;
        if tree.find_conversation(id).is_none() { return Ok(None); }
        let messages = crate::store::read_messages(c, id).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        Ok(Some((tree, messages)))
    })?.ok_or("conversation_not_found")?;
    let chat = tree.find_conversation(id).ok_or("conversation_not_found")?;
    let project = tree.project_of(id);
    let origin_id = imported_from(&messages);
    let origin = match origin_id.as_deref() { Some(s) => registry::get(db, s)?, None => None };
    let origin_source = origin.as_ref().map(|s| s.source.clone()).or_else(|| origin_id.as_deref().and_then(|s| s.split(':').next()).map(str::to_string));
    let target = match target.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_string(),
        None => origin_source.clone().filter(|s| s == CODEX || s == CLAUDE).ok_or("target_required")?,
    };
    if target != CODEX && target != CLAUDE { return Err("invalid_target".into()); }
    let folder = project.and_then(|p| p.source_folders.iter().find(|f| Path::new(f).is_dir()).cloned())
        .or_else(|| origin.as_ref().map(|s| s.cwd.clone()).filter(|c| !c.is_empty()));

    // The seeded dossier is the origin's history, already in the original tool: only what came after counts.
    let skip = usize::from(origin_id.is_some());
    let shown: Vec<&ChatMessage> = messages.iter().skip(skip)
        .filter(|m| matches!(m.role.as_str(), "user" | "assistant") && !m.content.trim().is_empty()).collect();
    let turns: Vec<(&'static str, String, i64)> = shown.iter()
        .map(|m| (if m.role == "user" { "user" } else { "assistant" }, m.content.clone(), m.created_at.unwrap_or(0) as i64)).collect();
    let requests = turns.iter().filter(|t| t.0 == "user").count();
    let mut attachments: Vec<String> = Vec::new();
    for path in messages.iter().skip(skip).flat_map(|m| m.attachments.iter().filter_map(|a| a.path.clone())) {
        if crate::llm::valid_link_path(&path) && !attachments.contains(&path) && attachments.len() < crate::llm::MAX_LINKED_FILES { attachments.push(path); }
    }
    let mut sources = vec![json!({"kind": "aurachat", "conversation_id": id, "messages": messages.len()})];
    let (state, git) = dossier::real_state(folder.as_deref().unwrap_or(""), &[]);
    if git { sources.push(json!({"kind": "git", "path": folder})); }
    for path in &attachments { sources.push(json!({"kind": "attachment", "path": path})); }

    let mut md = format!("# Ripresa da AuraChat: {}\n\n", chat.title);
    md.push_str(&format!("- **Chat AuraChat:** «{}» · `aurachat: {id}`\n", chat.title));
    if let Some(project) = project { md.push_str(&format!("- **Progetto:** {}\n", project.name)); }
    if let Some(folder) = &folder { md.push_str(&format!("- **Cartella:** `{folder}`\n")); }
    match (&origin, &origin_id) {
        (Some(s), _) => md.push_str(&format!("- **Origine:** {} «{}» · `imported_from: {}`\n", tool_name(&s.source), s.title, s.id)),
        (None, Some(s)) => md.push_str(&format!("- **Origine:** `imported_from: {s}` (non più nel registro)\n")),
        _ => {}
    }
    md.push_str(&format!("- **Messaggi:** {} · **Ultima attività:** {}\n", messages.len(), when(chat.updated_at as i64)));
    md.push_str(&format!("- **Dossier creato:** {}\n", when(now)));
    md.push_str("\n## Obiettivo\n\n");
    match turns.iter().find(|t| t.0 == "user") {
        Some((_, text, _)) => md.push_str(&dossier::quote(&registry::util::clip(text, 1500))),
        None => md.push_str("Nessuna richiesta scritta in AuraChat."),
    }
    md.push('\n');
    md.push_str(&format!("\n## Riepilogo\n\n- {requests} richieste dell'utente e {} risposte in AuraChat{}.\n",
        turns.len() - requests, if origin_id.is_some() { ", dopo il dossier di partenza" } else { "" }));
    if !turns.is_empty() {
        md.push_str("\n## Ultimi scambi\n\n");
        for (role, text, at) in turns.iter().skip(turns.len().saturating_sub(8)) {
            let who = if *role == "user" { "Utente" } else { "AuraChat" };
            let at = if *at > 0 { format!(" ({})", when(*at)) } else { String::new() };
            md.push_str(&format!("**{who}**{at}:\n\n{}\n\n", dossier::quote(&dossier::tail_clip(text, 1200))));
        }
    }
    let decided = dossier::decisions(&turns);
    let last_answer = turns.iter().rev().find(|t| t.0 == "assistant");
    if !decided.is_empty() || last_answer.is_some() {
        md.push_str("\n## Decisioni e ultimo stato\n\n");
        for line in &decided { md.push_str(&format!("- {line}\n")); }
        if let Some((_, answer, _)) = last_answer { md.push_str(&format!("\n**Ultimo stato riferito in AuraChat:**\n\n{}\n", dossier::quote(&dossier::tail_clip(answer, 1500)))); }
    }
    md.push_str(&format!("\n## Verifica dello stato reale\n\n{state}\n"));
    let pending = turns.last().filter(|t| t.0 == "user");
    if let Some((_, text, _)) = pending { md.push_str(&format!("\n## Richiesta in sospeso\n\n{}\n", dossier::quote(&registry::util::clip(text, 2000)))); }
    md.push_str("\n## Prossimi passi\n\n- Controllare lo stato reale dei file (sopra): può essere cambiato dopo l'ultimo messaggio.\n");
    md.push_str(if pending.is_some() { "- Rispondere alla richiesta in sospeso.\n" } else { "- Proseguire dall'ultimo stato riferito in AuraChat.\n" });
    if let Some(s) = &origin_id { md.push_str(&format!("- La chat originale è `{s}`: questo dossier riassume solo il lavoro fatto dopo in AuraChat.\n")); }
    if !attachments.is_empty() {
        md.push_str("\n## Allegati\n\n");
        for path in &attachments { md.push_str(&format!("- `{path}`\n")); }
    }
    md.push_str(&format!("\n## Fonti\n\n- `aurachat.db`: chat `{id}`, {} messaggi letti\n", messages.len()));
    if git { md.push_str(&format!("- `{}`: stato git della cartella\n", folder.as_deref().unwrap_or(""))); }

    let handoffs = config_dir.join("accounts").join(owner).join("handoffs");
    std::fs::create_dir_all(&handoffs).map_err(|e| e.to_string())?;
    let path = handoffs.join(format!("aurachat-{}-{now}.md", file_key(id)));
    std::fs::write(&path, &md).map_err(|e| e.to_string())?;
    let path_text = path.to_string_lossy().into_owned();
    let prompt = format!("Leggi il dossier di passaggio in \"{path_text}\": riassume il lavoro fatto in AuraChat. Riprendi da lì. Prima verifica lo stato reale dei file.");
    let limited = limited_until(&registry::quotas(db, now)?, &target, now);
    Ok(json!({
        "markdown": md, "handoff_path": path_text, "prompt": prompt, "command": [target, prompt], "cwd": folder, "target": target,
        "origin": origin_id, "available": limited.is_none(), "limited_until": limited, "sources": sources,
    }))
}

/// Hands a timer to the scheduler: at `at`, else when the limit resets (unknown reset: error).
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

/// Stores a timer in `agent_timers`, where the Super agents scheduler fires it (and keeps it across
/// restarts). `agent_id` is empty for the timers the user set from a card.
pub fn store_timer(db: &LocalDb, timer: &PmTimer, now: i64) -> Result<(), String> {
    let payload = json!({"session_id": timer.session_id, "payload": timer.payload}).to_string();
    db.write(|tx| sql(tx.execute("INSERT INTO agent_timers(id, agent_id, kind, spec, next_run_at, payload, created_at) VALUES(?1, ?2, ?3, '', ?4, ?5, ?6)
        ON CONFLICT(id) DO UPDATE SET agent_id=excluded.agent_id, kind=excluded.kind, next_run_at=excluded.next_run_at, payload=excluded.payload",
        params![timer.id, timer.agent_id.as_deref().unwrap_or(""), timer.kind, timer.due_at, payload, now])).map(|_| ()))
}

/// The timer of an `agent_timers` row written by `store_timer`.
pub fn timer_from_row(id: &str, agent_id: &str, kind: &str, next_run_at: i64, payload: &Value) -> PmTimer {
    PmTimer { id: id.into(), agent_id: (!agent_id.is_empty()).then(|| agent_id.to_string()), kind: kind.into(),
        session_id: payload["session_id"].as_str().unwrap_or_default().into(), due_at: next_run_at, payload: payload["payload"].clone() }
}

fn persisted(db: &LocalDb) -> impl Fn(PmTimer) -> Result<(), String> + '_ {
    move |timer| store_timer(db, &timer, now_ms())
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
        let db = state.store.db(&uid)?;
        let schedule = persisted(&db);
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
    let db = state.store.db(owner)?;
    let schedule = persisted(&db);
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

/// PM model tools (contracts §4.4), offered to the agents following `ext:registry`.
pub fn tool_defs() -> Vec<Value> {
    let statuses = [BLOCKED, INTERRUPTED, RUNNING, DONE];
    vec![
        tool("find_sessions", "Search the coding sessions of Codex, Claude Code and Copilot CLI found on this computer (read-only registry). \
            Returns sessions (status bloccata_limite|interrotta|in_corso|conclusa, error with resets_at, project) and the usage quotas of each tool; \
            quotas with verified=false are unknown, never assume them. Check quotas before proposing where to continue.",
            json!({
                "query": {"type": "string", "description": "Words in title, folder, requests or answers."},
                "source": {"type": "string", "enum": registry::SOURCES},
                "status": {"type": "string", "enum": statuses},
                "project_id": {"type": "string"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50},
            }), &[]),
        tool("session_dossier", "Handoff dossier of one external session: goal, last exchanges, decisions, failed attempts, files touched, \
            real state of the folder, pending request, attachments and sources, plus the dossier card to show the user.",
            json!({"session_id": {"type": "string"}}), &["session_id"]),
        tool("set_timer", "Schedule a reminder (pm_wait) or an automatic resume (pm_retry, in AuraChat or by preparing Claude Code) for a session. \
            Without `at` the known reset time of the limit is used; fails with reset_unknown when nobody knows it. It fires once and does not wake \
            you: to check again later or periodically for the user, use schedule_check.",
            json!({
                "session_id": {"type": "string"},
                "kind": {"type": "string", "enum": [WAIT, RETRY]},
                "at": {"type": "integer", "description": "Unix time in milliseconds."},
                "target": {"type": "string", "enum": ["aurachat", "claude"], "description": "pm_retry only; default aurachat."},
            }), &["session_id", "kind"]),
        tool("search_chats", "Full-text search in every AuraChat chat of this account, plus the external sessions of Codex, Claude Code and Copilot CLI \
            (matched on title, folder and the requests and answers of their transcripts, the most recent 256 KB of text per session; sessions known \
            only from a tool's database match on title, folder and last request; read one with session_dossier). Use it for questions like \
            \"in which chat did we decide X\". AuraChat hits carry ref {conversation_id, message_index} and a snippet with the match in [brackets]; \
            session hits matched in their text carry such a snippet too: cite them as sources.",
            json!({
                "query": {"type": "string", "description": "Words that must all appear."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50},
            }), &["query"]),
        tool("chat_dossier", "Reverse handoff: dossier of what was done in an AuraChat chat, written to a file so the work can continue in Codex or \
            Claude Code (for example when the tool the chat came from is available again). Returns the markdown, the file path and the command to start \
            the tool on it, which is NOT run: give it to the user. available=false means that tool's verified quota is used up until limited_until.",
            json!({
                "conversation_id": {"type": "string"},
                "target": {"type": "string", "enum": ["codex", "claude"], "description": "Default: the tool the chat was imported from."},
            }), &["conversation_id"]),
    ]
}

fn text_arg(args: &Value, key: &str) -> Option<String> {
    args[key].as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}

/// Runs one PM tool without the app.
#[allow(clippy::too_many_arguments)]
pub fn tool_in(db: &LocalDb, roots: &Roots, config_dir: &Path, owner: &str, name: &str, args: &Value, agent: Option<&str>, now: i64,
    schedule: Scheduler) -> Result<String, String> {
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
        "search_chats" => {
            let query = text_arg(args, "query").ok_or("query_required")?;
            let limit = args["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
            let chats: Vec<Value> = crate::store::search_in(db, &query, limit)?.into_iter().map(|hit| json!({
                "conversation_id": hit.conversation_id, "title": hit.title, "snippet": hit.snippet,
                "ref": {"conversation_id": hit.conversation_id, "message_index": hit.seq},
            })).collect();
            let sessions = registry::list(db, &Filter { query: Some(query.clone()), limit: Some(limit), ..Filter::default() })?;
            let sessions = sessions.into_iter().map(|session| {
                let passage = registry::passage(db, &session.id, &query)?;
                let mut value = json!(session);
                if let Some(passage) = passage { value["snippet"] = json!(passage); }
                Ok(value)
            }).collect::<Result<Vec<Value>, String>>()?;
            Ok(json!({"chats": chats, "sessions": sessions}).to_string())
        }
        "chat_dossier" => {
            let id = text_arg(args, "conversation_id").ok_or("conversation_id_required")?;
            Ok(chat_dossier_in(db, config_dir, owner, &id, args["target"].as_str(), now)?.to_string())
        }
        _ => Err("unknown_tool".into()),
    }
}

pub fn handles(name: &str) -> bool { TOOLS.contains(&name) }

/// PM tool dispatch (contracts §4.6): `None` when `name` is not a PM tool.
pub async fn dispatch(app: &tauri::AppHandle, owner: &str, agent_id: &str, name: &str, args: &Value) -> Option<Result<String, String>> {
    if !TOOLS.contains(&name) { return None; }
    Some(run_tool(app, owner, agent_id, name, args).await)
}

async fn run_tool(app: &tauri::AppHandle, owner: &str, agent_id: &str, name: &str, args: &Value) -> Result<String, String> {
    if !registry::enabled() { return Err("registry_disabled".into()); }
    crate::super_agents::ensure_running(app, owner, agent_id)?;
    let state = app.state::<crate::AppState>();
    let (db, config_dir) = (state.store.db(owner)?, state.config_dir.clone());
    let (owner, agent, name, args) = (owner.to_string(), agent_id.to_string(), name.to_string(), args.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let schedule = persisted(&db);
        tool_in(&db, &Roots::detect(), &config_dir, &owner, &name, &args, Some(&agent), now_ms(), &schedule)
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests;
