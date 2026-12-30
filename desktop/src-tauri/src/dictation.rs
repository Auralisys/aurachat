//! Dictation anywhere: a global shortcut records the default microphone, the selected Whisper model
//! transcribes it and the text is pasted into the focused field of any application (and left on the
//! clipboard). It runs on one native thread with a tiny layered overlay, so it keeps working while
//! the main window and its webview are closed.
use serde::{Deserialize, Serialize};
use std::{path::{Path, PathBuf}, sync::Mutex};
use tauri::{Emitter, Manager};

#[cfg(windows)] mod audio;
#[cfg(windows)] mod insert;
#[cfg(windows)] mod overlay;
#[cfg(windows)] mod native;
#[cfg(windows)] mod sound;

const PREFS_FILE: &str = "dictation.json";
const HISTORY_FILE: &str = "dictation-history.json";
/// How many recent dictations may be kept; the oldest beyond the limit is dropped.
pub const HISTORY_LIMITS: &[usize] = &[10, 25, 50, 100];
pub const SHORTCUTS: &[&str] = &["ctrl+space", "ctrl+shift+space", "ctrl+alt+space", "f9"];
/// Languages the transcriber accepts (see `speech::validate_audio`).
pub const LANGUAGES: &[&str] = &["it", "en", "es", "fr", "de", "pt", "nl", "pl", "el", "ar", "ja", "ko", "vi", "zh"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub enabled: bool,
    pub shortcut: String,
    pub language: String,
    pub auto_paste: bool,
    /// The transcript stays on the clipboard after the paste; off restores the previous text.
    pub keep_clipboard: bool,
    pub save_history: bool,
    /// Entries kept, one of `HISTORY_LIMITS`.
    pub history_limit: usize,
    /// A short chime when recording starts and ends.
    pub sounds: bool,
    /// Cue volume, 1-100.
    pub sound_volume: u8,
    /// Music and videos playing elsewhere pause while recording and resume afterwards.
    pub pause_media: bool,
    /// Closing the window with work in progress asks first; off applies `minimize_action`.
    pub confirm_minimize: bool,
    /// "wait" (finish the work, then dictation only) or "interrupt".
    pub minimize_action: String,
    /// Closing the window keeps AuraChat in the tray as dictation only; off quits the app.
    pub close_to_tray: bool,
    /// Start at login: "off", "minimized" (tray, dictation only) or "open" (window shown).
    pub autostart: String,
}

pub const AUTOSTART: &[&str] = &["off", "minimized", "open"];
/// Argument the login item passes, so a start at login can stay in the tray.
pub const AUTOSTART_ARG: &str = "--autostart";

impl Default for Prefs {
    fn default() -> Self {
        Self { enabled: true, shortcut: SHORTCUTS[0].into(), language: "it".into(), auto_paste: true, keep_clipboard: true,
            save_history: true, history_limit: HISTORY_LIMITS[0], sounds: true, sound_volume: 35, pause_media: true, confirm_minimize: true, minimize_action: "wait".into(), close_to_tray: true, autostart: "off".into() }
    }
}

impl Prefs {
    fn validate(&self) -> Result<(), String> {
        if !SHORTCUTS.contains(&self.shortcut.as_str()) { return Err("dictation_shortcut".into()); }
        if !LANGUAGES.contains(&self.language.as_str()) { return Err("speech_language".into()); }
        if !["wait", "interrupt"].contains(&self.minimize_action.as_str()) { return Err("dictation_minimize_action".into()); }
        if !AUTOSTART.contains(&self.autostart.as_str()) { return Err("autostart_mode".into()); }
        if !HISTORY_LIMITS.contains(&self.history_limit) { return Err("dictation_history_limit".into()); }
        if !(1..=100).contains(&self.sound_volume) { return Err("dictation_sound_volume".into()); }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub text: String,
    pub created_at: u64,
    /// Application that had the focus when recording started.
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub duration_ms: u64,
    /// "pasted", "copied" (on the clipboard only) or "elevated" (administrator window: paste blocked).
    #[serde(default)]
    pub outcome: String,
}

pub struct Dictation {
    dir: PathBuf,
    prefs: Mutex<Prefs>,
    history: Mutex<Vec<Entry>>,
    /// Why the shortcut could not be registered, e.g. another application owns it.
    hotkey_error: Mutex<Option<String>>,
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    let partial = path.with_extension("json.part");
    std::fs::write(&partial, serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&partial, path).map_err(|e| e.to_string())
}

impl Dictation {
    pub fn load(dir: &Path) -> Self {
        let mut prefs: Prefs = read_json(&dir.join(PREFS_FILE));
        if prefs.validate().is_err() {
            prefs = Prefs { confirm_minimize: prefs.confirm_minimize, close_to_tray: prefs.close_to_tray, ..Prefs::default() };
        }
        let mut history: Vec<Entry> = read_json(&dir.join(HISTORY_FILE));
        history.truncate(prefs.history_limit);
        Self { dir: dir.to_path_buf(), prefs: Mutex::new(prefs), history: Mutex::new(history), hotkey_error: Mutex::new(None) }
    }
    pub fn prefs(&self) -> Prefs { self.prefs.lock().unwrap().clone() }
    pub fn set_prefs(&self, prefs: Prefs) -> Result<(), String> {
        prefs.validate()?;
        write_json(&self.dir.join(PREFS_FILE), &prefs)?;
        if !prefs.save_history { self.clear()?; }
        *self.prefs.lock().unwrap() = prefs;
        Ok(())
    }
    pub fn history(&self) -> Vec<Entry> { self.history.lock().unwrap().clone() }
    pub fn record(&self, entry: Entry) -> Result<(), String> {
        if !self.prefs().save_history { return Ok(()); }
        let mut history = self.history.lock().unwrap();
        history.insert(0, entry);
        history.truncate(self.prefs().history_limit);
        write_json(&self.dir.join(HISTORY_FILE), &*history)
    }
    pub fn delete(&self, id: &str) -> Result<(), String> {
        let mut history = self.history.lock().unwrap();
        history.retain(|entry| entry.id != id);
        write_json(&self.dir.join(HISTORY_FILE), &*history)
    }
    pub fn clear(&self) -> Result<(), String> {
        self.history.lock().unwrap().clear();
        let path = self.dir.join(HISTORY_FILE);
        if path.exists() { std::fs::remove_file(path).map_err(|e| e.to_string())?; }
        Ok(())
    }
    pub fn set_hotkey_error(&self, error: Option<String>) { *self.hotkey_error.lock().unwrap() = error; }
}

/// Starts the native dictation thread (Windows only).
pub fn start(app: &tauri::AppHandle) {
    #[cfg(windows)] native::start(app.clone());
    #[cfg(not(windows))] let _ = app;
}

/// The shortcut or the pastes changed: the native thread registers them again.
fn reload() {
    #[cfg(windows)] native::reload();
}

/// Registers or removes the login item (Run key on Windows, Launch Agent on macOS).
pub fn apply_autostart(app: &tauri::AppHandle, mode: &str) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    if mode == "off" {
        if launcher.is_enabled().unwrap_or(false) { launcher.disable().map_err(|e| format!("autostart: {e}"))?; }
        Ok(())
    } else {
        // Enabling again also refreshes the executable path after an update moved it.
        launcher.enable().map_err(|e| format!("autostart: {e}"))
    }
}

/// True when the login item started this process.
pub fn started_at_login() -> bool { std::env::args().any(|arg| arg == AUTOSTART_ARG) }

#[derive(Serialize)]
pub struct View { prefs: Prefs, hotkey_error: Option<String>, shortcuts: &'static [&'static str], languages: &'static [&'static str], supported: bool, autostart_modes: &'static [&'static str], history_limits: &'static [usize] }

fn view(dictation: &Dictation) -> View {
    View { prefs: dictation.prefs(), hotkey_error: dictation.hotkey_error.lock().unwrap().clone(), shortcuts: SHORTCUTS, languages: LANGUAGES, supported: cfg!(windows), autostart_modes: AUTOSTART, history_limits: HISTORY_LIMITS }
}

#[tauri::command]
pub fn dictation_prefs(dictation: tauri::State<'_, Dictation>) -> View { view(&dictation) }

#[tauri::command]
pub fn set_dictation_prefs(app: tauri::AppHandle, dictation: tauri::State<'_, Dictation>, prefs: Prefs) -> Result<View, String> {
    let before = dictation.prefs();
    if prefs.autostart != before.autostart { apply_autostart(&app, &prefs.autostart)?; }
    dictation.set_prefs(prefs)?;
    reload();
    let _ = app.emit("dictation-history", ());
    // The native thread answers within a message loop turn; give it a moment so the view shows the outcome.
    std::thread::sleep(std::time::Duration::from_millis(120));
    Ok(view(&dictation))
}

#[tauri::command]
pub fn preview_dictation_sound(volume: u8) {
    #[cfg(windows)] sound::play(sound::Cue::Start, volume);
    #[cfg(not(windows))] let _ = volume;
}

#[tauri::command]
pub fn dictation_history(dictation: tauri::State<'_, Dictation>) -> Vec<Entry> { dictation.history() }

#[tauri::command]
pub fn delete_dictation_entry(app: tauri::AppHandle, dictation: tauri::State<'_, Dictation>, id: String) -> Result<Vec<Entry>, String> {
    dictation.delete(&id)?;
    let _ = app.emit("dictation-history", ());
    Ok(dictation.history())
}

#[tauri::command]
pub fn clear_dictation_history(app: tauri::AppHandle, dictation: tauri::State<'_, Dictation>) -> Result<(), String> {
    dictation.clear()?;
    let _ = app.emit("dictation-history", ());
    Ok(())
}

#[tauri::command]
pub fn copy_dictation_text(text: String) -> Result<(), String> {
    #[cfg(windows)] { insert::write_clipboard(&text) }
    #[cfg(not(windows))] { let _ = text; Err("dictation_unsupported".into()) }
}

#[tauri::command]
pub fn speech_models(state: tauri::State<'_, crate::AppState>) -> Vec<crate::speech::ModelChoice> { state.speech.models() }

#[tauri::command]
pub async fn select_speech_model(app: tauri::AppHandle, state: tauri::State<'_, crate::AppState>, id: String) -> Result<crate::speech::ModelStatus, String> {
    let speech = state.speech.clone();
    let status = tauri::async_runtime::spawn_blocking(move || speech.select(&id)).await.map_err(|e| e.to_string())??;
    let _ = app.emit("speech-model-progress", status.clone());
    Ok(status)
}

/// Shows a Windows notification; used when nothing on screen can explain a dictation outcome.
#[cfg_attr(not(windows), allow(dead_code))]
fn notify(app: &tauri::AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    if let Err(error) = app.notification().builder().title(title).body(body).show() { eprintln!("Dictation notification: {error}"); }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn dictation(app: &tauri::AppHandle) -> tauri::State<'_, Dictation> { app.state::<Dictation>() }

#[cfg(test)]
mod tests {
    use super::*;
    fn dir(name: &str) -> PathBuf { std::env::temp_dir().join(format!("aurachat-dictation-{name}-{}", std::process::id())) }
    fn entry(id: &str) -> Entry { Entry { id: id.into(), text: format!("text {id}"), created_at: 1, app: "notepad.exe".into(), duration_ms: 900, outcome: "pasted".into() } }

    #[test] fn prefs_persist_and_reject_unknown_values() {
        let root = dir("prefs");
        let dictation = Dictation::load(&root);
        assert_eq!(dictation.prefs(), Prefs::default());
        let prefs = Prefs { shortcut: "f9".into(), language: "en".into(), confirm_minimize: false, minimize_action: "interrupt".into(),
            close_to_tray: false, autostart: "minimized".into(), ..Prefs::default() };
        dictation.set_prefs(prefs.clone()).unwrap();
        assert_eq!(Dictation::load(&root).prefs(), prefs);
        assert_eq!(dictation.set_prefs(Prefs { shortcut: "alt+f4".into(), ..Prefs::default() }).unwrap_err(), "dictation_shortcut");
        assert_eq!(dictation.set_prefs(Prefs { language: "xx".into(), ..Prefs::default() }).unwrap_err(), "speech_language");
        assert_eq!(dictation.set_prefs(Prefs { autostart: "always".into(), ..Prefs::default() }).unwrap_err(), "autostart_mode");
        assert_eq!(dictation.prefs(), prefs);
        std::fs::write(root.join(PREFS_FILE), r#"{"shortcut":"bogus","confirm_minimize":false,"close_to_tray":false}"#).unwrap();
        let repaired = Dictation::load(&root).prefs();
        assert_eq!((repaired.shortcut.as_str(), repaired.confirm_minimize, repaired.close_to_tray, repaired.autostart.as_str()), ("ctrl+space", false, false, "off"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test] fn history_is_newest_first_bounded_and_can_be_turned_off() {
        let root = dir("history");
        let dictation = Dictation::load(&root);
        let limit = Prefs::default().history_limit;
        for i in 0..limit + 5 { dictation.record(entry(&i.to_string())).unwrap(); }
        let history = Dictation::load(&root).history();
        assert_eq!(history.len(), limit);
        assert_eq!(history[0].id, (limit + 4).to_string());
        dictation.delete(&history[0].id).unwrap();
        assert_eq!(Dictation::load(&root).history()[0].id, (limit + 3).to_string());
        dictation.set_prefs(Prefs { history_limit: 100, ..Prefs::default() }).unwrap();
        for i in 0..30 { dictation.record(entry(&format!("more{i}"))).unwrap(); }
        assert_eq!(dictation.history().len(), 30 + limit - 1);
        // Lowering the limit drops the oldest entries straight away, on disk too.
        dictation.set_prefs(Prefs { history_limit: 25, ..Prefs::default() }).unwrap();
        assert_eq!(Dictation::load(&root).history().len(), 25);
        assert_eq!(dictation.history()[0].id, "more29");
        dictation.set_prefs(Prefs { save_history: false, ..Prefs::default() }).unwrap();
        assert!(dictation.history().is_empty() && !root.join(HISTORY_FILE).exists());
        dictation.record(entry("ignored")).unwrap();
        assert!(Dictation::load(&root).history().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
