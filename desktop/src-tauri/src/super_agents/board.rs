//! The parts of the Board of Activities that need the running app: starting a task the user added once
//! its agent is free, the short model request that shortens a title and estimates the time, work that a
//! restart interrupted ("Riprendi"), and the deletion of completed tasks (by hand and after a week).
//! The rules themselves live in `tasks`.
use super::agents::direct_id;
use super::{messages, runtime, tasks, Actor};
use crate::localdb::LocalDb;
use crate::AppState;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

/// Tries per task and process of the short model request (a failure keeps the provisional title).
const SUMMARY_TRIES: u8 = 2;
/// Characters of the request that the title/estimate request reads.
const SUMMARY_CHARS: usize = 1500;

/// A read of the services of `tasks` (they report `String` errors).
fn read<T>(db: &LocalDb, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String>) -> Result<T, String> { db.read(|c| Ok(f(c)))? }

/// Runs a job one at a time; a request that arrives while it runs makes it run once more.
struct Gate { busy: AtomicBool, again: AtomicBool }

struct Release<'a>(&'a AtomicBool);
impl Drop for Release<'_> { fn drop(&mut self) { self.0.store(false, Ordering::SeqCst); } }

impl Gate {
    const fn new() -> Self { Self { busy: AtomicBool::new(false), again: AtomicBool::new(false) } }

    async fn run<F, Fut>(&self, work: F) where F: Fn() -> Fut, Fut: Future<Output = ()> {
        self.again.store(true, Ordering::SeqCst);
        loop {
            if self.busy.swap(true, Ordering::SeqCst) { return; }
            let release = Release(&self.busy);
            while self.again.swap(false, Ordering::SeqCst) { work().await; }
            drop(release);
            if !self.again.load(Ordering::SeqCst) { return; }
        }
    }
}

static MAINTENANCE: Gate = Gate::new();
static SUMMARIES: Gate = Gate::new();
static RECOVERED: Mutex<BTreeMap<String, ()>> = Mutex::new(BTreeMap::new());
static TRIED: Mutex<BTreeMap<String, u8>> = Mutex::new(BTreeMap::new());

/// Something changed that may let the Board move on: an agent became free, a task was added or
/// assigned, a minute passed. Never blocks the caller.
pub(crate) fn kick(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        MAINTENANCE.run(|| { let app = app.clone(); async move { maintain(&app).await } }).await;
    });
}

/// A task has a provisional title or no estimate: ask the model once, in the background.
pub(crate) fn summarize_kick(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        SUMMARIES.run(|| { let app = app.clone(); async move { summarize(&app).await } }).await;
    });
}

/// After a restart nothing of the previous run is alive: what was running goes back to «Da fare»
/// (interrupted). Once per process and account; `agent_tasks_list` also calls it so the first screen is right.
pub(crate) fn recover_once(state: &AppState, owner: &str) -> Result<bool, String> {
    let mut recovered = RECOVERED.lock().unwrap();
    if recovered.contains_key(owner) { return Ok(false); }
    let db = crate::account_db(state, owner)?;
    let live = state.running_chats.lock().unwrap().clone();
    let count = db.write(|tx| tasks::recover(tx, &live))?;
    recovered.insert(owner.to_string(), ());
    Ok(count > 0)
}

async fn maintain(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(owner) = state.firestore.uid() else { return };
    let Ok(db) = crate::account_db(&state, &owner) else { return };
    let mut changed = match recover_once(&state, &owner) { Ok(changed) => changed, Err(error) => { eprintln!("Board: {error}"); false } };
    match db.write(|tx| tasks::settle_orphans(tx)) {
        Ok(count) => changed |= count > 0,
        Err(error) => eprintln!("Board: {error}"),
    }
    let expired = match read(&db, tasks::expired) { Ok(ids) => ids, Err(error) => { eprintln!("Board cleanup: {error}"); vec![] } };
    for id in expired {
        match delete(app, &owner, &id).await {
            Ok(()) => {}
            // A chat of the task is still running: the next pass deletes it.
            Err(error) if error == "chat_in_progress" => {}
            Err(error) => eprintln!("Board: {error}"),
        }
    }
    changed |= dispatch(app, &owner, &db).await;
    if changed { tasks::changed(app); }
    summarize_kick(app);
}

/// Tasks added by hand with an agent start as soon as the agent is free, oldest first, one per agent.
async fn dispatch(app: &AppHandle, owner: &str, db: &LocalDb) -> bool {
    let state = app.state::<AppState>();
    let parked = match read(db, tasks::parked) { Ok(parked) => parked, Err(error) => { eprintln!("Board: {error}"); return false } };
    let mut started = HashSet::new();
    let mut any = false;
    for task in parked {
        if started.contains(&task.agent_id) || !runtime::ready(db, owner, &task.agent_id) { continue; }
        let chat = direct_id(&task.agent_id);
        match db.write(|tx| tasks::claim(tx, &task.id, &chat)) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(error) => { eprintln!("Board: {error}"); continue }
        }
        started.insert(task.agent_id.clone());
        any = true;
        let project = task.project_id.as_deref().map(|id| {
            let name = state.data.lock().unwrap().projects.iter().find(|p| p.id == id).map(|p| p.name.clone());
            format!("\nProgetto: {} (id {id}). Per lavorarci apri una chat del progetto con open_project_chat.", name.unwrap_or_else(|| id.to_string()))
        }).unwrap_or_default();
        let description = task.note.as_deref().map(str::trim).filter(|note| !note.is_empty()).map(|note| format!("\n\n{note}")).unwrap_or_default();
        let message = crate::llm::ChatMessage {
            role: "user".into(), content: format!("Attività assegnata dal Board: «{}» ({}).{project}{description}", task.title, task.id),
            author: None, profile_version: None, mentions: vec![], attachments: vec![], feedback: None, activity: vec![],
            created_at: Some(super::now() as u64), pastes: vec![],
        };
        if let Err(error) = messages::hand_to(app, owner, &task.agent_id, message, messages::Provenance::default()).await {
            let failed = db.write(|tx| tasks::finish(tx, &tasks::get(tx, &task.id)?, "failed", &error));
            if let Err(error) = failed { eprintln!("Board: {error}"); }
        }
    }
    any
}

/// The model of the agent (or of the chat) shortens the title and estimates the duration of the objectives that
/// still have the provisional title or no estimate. Its usage is charged to the agent's budget and, through
/// `runtime::complete`, to the project of the task.
async fn summarize(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(owner) = state.firestore.uid() else { return };
    let Ok(db) = crate::account_db(&state, &owner) else { return };
    let todo = match read(&db, tasks::to_summarize) { Ok(todo) => todo, Err(error) => { eprintln!("Board: {error}"); return } };
    for task in todo {
        match db.read(|c| runtime::over_budget(c, &task.agent_id)) {
            Ok(false) => {}
            Ok(true) => continue,
            Err(error) => { eprintln!("Board estimate: {error}"); continue; }
        }
        {
            let mut tried = TRIED.lock().unwrap();
            let tries = tried.entry(format!("{}:{}", task.id, task.title_state)).or_insert(0);
            if *tries >= SUMMARY_TRIES { continue; }
            *tries += 1;
        }
        let chat = task.conversation_id.clone().unwrap_or_else(|| direct_id(&task.agent_id));
        let answer = match runtime::model_for_task(app, &owner, &task.agent_id, Some(&chat), task.project_id.as_deref()) {
            Ok(choice) => runtime::complete(&state.client, &choice, request(&task)).await,
            Err(error) => Err(error),
        };
        let (text, usage) = match answer { Ok(answer) => answer, Err(error) => { eprintln!("Board: {error}"); continue } };
        let (title, minutes) = parse(&text);
        let (tokens, cost) = (usage.total_tokens as i64, usage.cost_usd.unwrap_or(0.0));
        let applied = db.write(|tx| {
            runtime::record_usage(tx, &task.agent_id, tokens, cost)?;
            tasks::apply_summary(tx, &task.id, title.as_deref(), minutes)
        });
        match applied {
            Ok(true) => tasks::changed(app),
            Ok(false) => {}
            Err(error) => eprintln!("Board: {error}"),
        }
    }
}

fn request(task: &tasks::Task) -> Vec<Value> {
    let body: String = task.note.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&task.title).chars().take(SUMMARY_CHARS).collect();
    let known = if task.title_state == "estimate" { format!("\nExisting title: {}", task.title) } else { String::new() };
    vec![
        json!({"role": "system", "content": format!("You name and size tasks of an AI agent. Reply with ONLY one JSON object: \
            {{\"title\": string, \"minutes\": integer}}. title: at most {} characters, concise, in the language of the request, no quotes, no final period. \
            minutes: a realistic duration of the work for the agent, a whole number between 1 and {}.", tasks::TITLE_MAX, tasks::MAX_ESTIMATE)}),
        json!({"role": "user", "content": format!("Request:\n{body}{known}")}),
    ]
}

/// The JSON object of the answer (it may be wrapped in text or a code block).
fn parse(text: &str) -> (Option<String>, Option<i64>) {
    let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) else { return (None, None) };
    let Ok(value) = serde_json::from_str::<Value>(&text[start..=end.max(start)]) else { return (None, None) };
    let title = value["title"].as_str().map(str::to_string);
    let minutes = value["minutes"].as_i64().or_else(|| value["minutes"].as_f64().map(|m| m.round() as i64))
        .or_else(|| value["minutes"].as_str().and_then(|m| m.trim().parse().ok()));
    (title, minutes)
}

/// «Riprendi»: the work that a restart interrupted goes on in the chats where it ran.
pub(crate) async fn resume(app: &AppHandle, owner: &str, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let db = crate::account_db(&state, owner)?;
    let plan = read(&db, |c| tasks::resumable(c, &Actor::User, id))?;
    for target in &plan.targets {
        if state.running_chats.lock().unwrap().contains(&target.chat) { return Err("chat_in_progress".into()); }
        super::running_state(&db, &target.agent)?;
        runtime::check_budget(&db, &target.agent)?;
    }
    db.write(|tx| tasks::request_resume(tx, &plan))?;
    tasks::changed(app);
    let mut failure = None;
    for target in &plan.targets {
        let message = crate::llm::ChatMessage {
            role: "user".into(),
            content: format!("Il lavoro «{}» è stato interrotto dal riavvio dell'app. Riprendilo da dove eri arrivato.", target.title),
            author: None, profile_version: None, mentions: vec![], attachments: vec![], feedback: None, activity: vec![],
            created_at: Some(super::now() as u64), pastes: vec![],
        };
        if let Err(error) = messages::hand_to_chat(app, owner, &target.agent, &target.chat, message, messages::Provenance::default()).await {
            db.write(|tx| tasks::interrupted_again(tx, &target.id))?;
            failure = Some(error);
        }
    }
    if let Some(error) = failure {
        if plan.nested { db.write(|tx| tasks::interrupted_again(tx, id))?; }
        tasks::changed(app);
        return Err(error);
    }
    tasks::changed(app);
    let agents: Vec<&str> = plan.targets.iter().map(|target| target.agent.as_str()).collect();
    runtime::emit_agents(app, &agents);
    Ok(())
}

/// «Elimina» (and the cleanup after a week): the task with its delegations and history, and only the
/// project chats its agent opened for it. Returns `chat_in_progress` while one of them still runs.
pub(crate) async fn delete(app: &AppHandle, owner: &str, id: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let _account = state.account_lock.lock().await;
    if state.firestore.uid().as_deref() != Some(owner) { return Err("login_required".into()); }
    let save = state.history_save_lock.lock().await;
    let db = crate::account_db(&state, owner)?;
    let (agents, hidden) = {
        let live = state.running_chats.lock().unwrap();
        db.write(|tx| Ok((tasks::family_agents(tx, id)?, tasks::remove(tx, id, &live)?)))?
    };
    if !hidden.is_empty() {
        let local = state.data.lock().unwrap().clone();
        let tree = state.store.refreshed(owner, &local)?;
        state.reference_access.lock().unwrap().retain_chats(owner, &tree);
        *state.data.lock().unwrap() = tree;
        for chat in &hidden { runtime::emit_chat(app, owner, chat); }
        let _ = app.emit("companion-updated", json!({}));
    }
    drop(save);
    tasks::changed(app);
    runtime::emit_agents(app, &agents.iter().map(String::as_str).collect::<Vec<_>>());
    Ok(())
}
