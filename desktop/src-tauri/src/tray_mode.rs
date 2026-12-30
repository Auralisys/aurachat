//! Closing the window turns AuraChat into a dictation-only tray app: the main webview is destroyed,
//! the speech weights are released and the background services (sync, phone relay, agent timers,
//! external session scans) pause until the window is opened again.
//!
//! Work that would be cut short is listed first, so the user can interrupt it or let it finish.
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};

static LIGHT: AtomicBool = AtomicBool::new(false);
static WAITING: AtomicBool = AtomicBool::new(false);
static PROMPT: AtomicU64 = AtomicU64::new(0);
static PROMPT_SEEN: AtomicU64 = AtomicU64::new(0);
/// A notification clicked while the window did not exist: its chat opens once the page is ready.
static PENDING_CHAT: Mutex<Option<String>> = Mutex::new(None);

/// True while only dictation runs; background loops skip their work.
pub fn active() -> bool { LIGHT.load(Ordering::SeqCst) }

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Activity {
    pub kind: &'static str,
    pub label: String,
    /// Blocking work ends by itself and is cut short by an interruption; the rest is only paused.
    pub blocking: bool,
}

pub fn activities(app: &tauri::AppHandle) -> Vec<Activity> {
    let state = app.state::<crate::AppState>();
    let mut list = Vec::new();
    {
        let running = state.running_chats.lock().unwrap();
        let data = state.data.lock().unwrap();
        let mut titles: Vec<String> = running.iter().map(|id| data.conversations.iter()
            .chain(data.projects.iter().flat_map(|p| p.conversations.iter())).find(|c| &c.id == id)
            .map(|c| c.title.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Chat".into())).collect();
        titles.sort();
        list.extend(titles.into_iter().map(|label| Activity { kind: "chat", label, blocking: true }));
    }
    for shell in app.state::<Arc<crate::managed_shells::Shells>>().running() {
        list.push(Activity { kind: "shell", label: shell.title.chars().take(80).collect(), blocking: true });
    }
    let speech = state.speech.status();
    if speech.busy && !speech.ready { list.push(Activity { kind: "download", label: "speech".into(), blocking: true }); }
    let tts = state.tts.status();
    if tts.busy && !tts.ready { list.push(Activity { kind: "download", label: "tts".into(), blocking: true }); }
    if let Some(db) = state.firestore.uid().and_then(|uid| state.store.db(&uid).ok()) {
        let pending: i64 = db.read(|c| c.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0))).unwrap_or(0);
        if pending > 0 { list.push(Activity { kind: "sync", label: pending.to_string(), blocking: true }); }
        let timers: i64 = db.read(|c| c.query_row("SELECT count(*) FROM agent_timers t JOIN agents a ON a.id=t.agent_id
            WHERE a.state='active' AND a.deleted_at IS NULL", [], |r| r.get(0))).unwrap_or(0);
        if timers > 0 { list.push(Activity { kind: "agents", label: timers.to_string(), blocking: false }); }
    }
    list
}

fn set_tooltip(app: &tauri::AppHandle, text: &str) {
    if let Some(tray) = app.tray_by_id("main-tray") { let _ = tray.set_tooltip(Some(text)); }
}

fn shortcut_label(app: &tauri::AppHandle) -> String {
    let prefs = app.state::<crate::dictation::Dictation>().prefs();
    if !prefs.enabled || !cfg!(windows) { return "AuraChat".into(); }
    let keys = match prefs.shortcut.as_str() { "ctrl+shift+space" => "Ctrl+Maiusc+Spazio", "ctrl+alt+space" => "Ctrl+Alt+Spazio", "f9" => "F9", _ => "Ctrl+Spazio" };
    format!("AuraChat — dettatura pronta ({keys})")
}

/// The window's close button: dictation only, after asking when something is still running.
pub fn close_requested(window: &tauri::Window) {
    let app = window.app_handle().clone();
    let list = activities(&app);
    if list.is_empty() { return enter(&app); }
    let prefs = app.state::<crate::dictation::Dictation>().prefs();
    if !prefs.confirm_minimize { return apply(&app, &prefs.minimize_action); }
    let prompt = PROMPT.fetch_add(1, Ordering::SeqCst) + 1;
    if window.emit("minimize-request", serde_json::json!({"prompt":prompt,"activities":list})).is_err() { return wait(&app); }
    // A page that cannot answer (still loading, crashed) must not keep the window from closing.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
        if PROMPT_SEEN.load(Ordering::SeqCst) < prompt && PROMPT.load(Ordering::SeqCst) == prompt { wait(&app); }
    });
}

fn apply(app: &tauri::AppHandle, action: &str) {
    if action == "interrupt" { interrupt(app); enter(app); } else { wait(app); }
}

#[tauri::command]
pub fn minimize_prompt_seen(prompt: u64) { PROMPT_SEEN.fetch_max(prompt, Ordering::SeqCst); }

/// Answer to the close prompt: "interrupt", "wait" or "cancel". `remember` stops asking and keeps the choice.
#[tauri::command]
pub fn minimize_choice(app: tauri::AppHandle, dictation: tauri::State<'_, crate::dictation::Dictation>, choice: String, remember: bool) -> Result<(), String> {
    if !["interrupt", "wait", "cancel"].contains(&choice.as_str()) { return Err("minimize_choice".into()); }
    PROMPT_SEEN.store(PROMPT.load(Ordering::SeqCst), Ordering::SeqCst);
    if choice == "cancel" { return Ok(()); }
    if remember {
        dictation.set_prefs(crate::dictation::Prefs { confirm_minimize: false, minimize_action: choice.clone(), ..dictation.prefs() })?;
    }
    apply(&app, &choice);
    Ok(())
}

fn interrupt(app: &tauri::AppHandle) {
    let state = app.state::<crate::AppState>();
    if let Some(owner) = state.firestore.uid() {
        let running: Vec<String> = state.running_chats.lock().unwrap().iter().cloned().collect();
        for id in running {
            let _ = state.chat_runs.stop(&owner, &id);
            app.state::<crate::agent_runs::AgentRuns>().cancel_conversation(&owner, &id);
        }
    }
    if state.speech.status().busy { state.speech.cancel(); }
    if state.tts.status().busy { state.tts.cancel(); }
    let shells = app.state::<Arc<crate::managed_shells::Shells>>().inner().clone();
    // taskkill waits for each process tree; it must not block the UI thread.
    std::thread::spawn(move || shells.stop_all());
}

/// Hides the window now and switches to dictation only once the running work has ended.
fn wait(app: &tauri::AppHandle) {
    if let Some(window) = app.get_window("main") { let _ = window.hide(); }
    if WAITING.swap(true, Ordering::SeqCst) { return; }
    set_tooltip(app, "AuraChat — passa alla sola dettatura quando le attività in corso finiscono");
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            if !WAITING.load(Ordering::SeqCst) { return; }
            if activities(&app).iter().all(|a| !a.blocking) {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || if WAITING.load(Ordering::SeqCst) { enter(&handle); });
                return;
            }
        }
    });
}

/// Dictation only: the webview and the speech weights leave memory.
pub fn enter(app: &tauri::AppHandle) {
    WAITING.store(false, Ordering::SeqCst);
    LIGHT.store(true, Ordering::SeqCst);
    let state = app.state::<crate::AppState>();
    *state.viewing_chat.lock().unwrap() = None;
    app.state::<crate::terminal::Terminals>().close_all();
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.emit("dictation-cancel", ()) { eprintln!("Cannot cancel dictation on close: {error}"); }
        if let Err(error) = window.destroy() { eprintln!("Main window destroy failed: {error}"); let _ = window.hide(); }
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = crate::save_window_state(handle.state::<crate::AppState>()).await { eprintln!("Window layout save failed: {error}"); }
        let state = handle.state::<crate::AppState>();
        let (speech, tts) = (state.speech.clone(), state.tts.clone());
        let _ = tauri::async_runtime::spawn_blocking(move || { let _ = speech.unload(); let _ = tts.unload(); }).await;
    });
    set_tooltip(app, &shortcut_label(app));
}

/// Opens the full app again (tray click, notification, second launch).
pub fn open(app: &tauri::AppHandle, conversation: Option<&str>) {
    WAITING.store(false, Ordering::SeqCst);
    let was_light = LIGHT.swap(false, Ordering::SeqCst);
    set_tooltip(app, "AuraChat");
    if was_light { crate::sync::wake(); }
    if let Some(window) = app.get_window("main") {
        let _ = window.unminimize(); let _ = window.show(); let _ = window.set_focus();
        if let Some(id) = conversation.filter(|id| !id.is_empty()) { let _ = window.emit("open-conversation", id); }
        return;
    }
    let state = app.state::<crate::AppState>();
    // The new page restores the saved layout like a cold start.
    *state.window_owner.lock().unwrap() = None;
    *PENDING_CHAT.lock().unwrap() = conversation.filter(|id| !id.is_empty()).map(str::to_string);
    let Some(config) = app.config().app.windows.iter().find(|w| w.label == "main").cloned() else { return };
    match tauri::WebviewWindowBuilder::from_config(app, &config).and_then(|builder| builder.build()) {
        Ok(window) => { let _ = window.set_icon(crate::app_icon()); let _ = window.set_focus(); }
        Err(error) => eprintln!("Main window could not be created: {error}"),
    }
}

#[tauri::command]
pub fn take_pending_conversation() -> Option<String> { PENDING_CHAT.lock().unwrap().take() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn activity_serializes_for_the_prompt() {
        let value = serde_json::to_value(Activity { kind: "agents", label: "2".into(), blocking: false }).unwrap();
        assert_eq!(value, serde_json::json!({"kind":"agents","label":"2","blocking":false}));
    }
}
