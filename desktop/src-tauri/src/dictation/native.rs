//! The dictation thread: owns the global shortcut, the microphone stream and the overlay window,
//! all of which must live on one thread with a message loop.
//!
//! A short press of the shortcut starts recording and the next press stops it; holding it records
//! until it is released (push to talk). Esc cancels. The transcript is pasted off this thread.
use super::{audio::Capture, insert, overlay::{Overlay, Phase}, sound::Cue, Entry};
use std::sync::{atomic::{AtomicBool, AtomicU32, Ordering}, Arc, Mutex};
use std::time::Instant;
use tauri::{Emitter, Manager};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VIRTUAL_KEY, VK_ESCAPE, VK_F9, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, KillTimer, PeekMessageW, PostThreadMessageW, SetTimer, TranslateMessage, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY, WM_TIMER, WM_USER};

static THREAD: AtomicU32 = AtomicU32::new(0);
const WM_RELOAD: u32 = WM_APP + 1;
const WM_FINISHED: u32 = WM_APP + 2;
const HOTKEY_MAIN: i32 = 1;
const HOTKEY_ESC: i32 = 2;
const FRAME_MS: u32 = 33;
/// Released sooner than this, the shortcut toggles; held longer, it is push to talk.
const HOLD_MS: u128 = 350;
/// The transcriber accepts at most 120 s.
const MAX_SECONDS: f32 = 118.0;
const UNLOAD_MS: u32 = 5 * 60_000;

pub fn start(app: tauri::AppHandle) {
    if let Err(error) = std::thread::Builder::new().name("dictation".into()).spawn(move || run(app)) {
        eprintln!("Dictation thread: {error}");
    }
}

fn post(message: u32) {
    let thread = THREAD.load(Ordering::SeqCst);
    if thread != 0 { let _ = unsafe { PostThreadMessageW(thread, message, WPARAM(0), LPARAM(0)) }; }
}
pub fn reload() { post(WM_RELOAD); }

fn shortcut(code: &str) -> (HOT_KEY_MODIFIERS, VIRTUAL_KEY) {
    match code {
        "ctrl+shift+space" => (MOD_CONTROL | MOD_SHIFT, VK_SPACE),
        "ctrl+alt+space" => (MOD_CONTROL | MOD_ALT, VK_SPACE),
        "f9" => (HOT_KEY_MODIFIERS(0), VK_F9),
        _ => (MOD_CONTROL, VK_SPACE),
    }
}

fn pressed(key: VIRTUAL_KEY) -> bool { (unsafe { GetAsyncKeyState(i32::from(key.0)) } as u16 & 0x8000) != 0 }

type Finished = Result<Option<insert::Outcome>, String>;

struct Recording { capture: Capture, started: Instant, hold: Option<bool>, app: String, prepare: Option<std::thread::JoinHandle<()>>, media: Option<std::thread::JoinHandle<()>> }

const MEDIA_ID: &str = "dictation-anywhere";

/// Pauses whatever is playing off this thread (the WinRT calls block for a moment).
fn pause_media(app: &tauri::AppHandle) -> Option<std::thread::JoinHandle<()>> {
    let media = app.state::<Arc<crate::media::Media>>().inner().clone();
    std::thread::Builder::new().name("dictation-media".into()).spawn(move || {
        if let Err(error) = media.pause(MEDIA_ID.into()) { eprintln!("Dictation media pause: {error}"); }
    }).ok()
}

/// Resumes only after the pause finished, so a quick tap never leaves the music stopped.
fn resume_media(app: &tauri::AppHandle, paused: Option<std::thread::JoinHandle<()>>) {
    let Some(paused) = paused else { return };
    let media = app.state::<Arc<crate::media::Media>>().inner().clone();
    let _ = std::thread::Builder::new().name("dictation-media".into()).spawn(move || {
        let _ = paused.join();
        if let Err(error) = media.resume(MEDIA_ID) { eprintln!("Dictation media resume: {error}"); }
    });
}

enum State { Idle, Recording(Recording), Transcribing }

struct Controller {
    app: tauri::AppHandle,
    overlay: Overlay,
    state: State,
    key: VIRTUAL_KEY,
    registered: bool,
    frame: usize,
    unload: usize,
    finished: Arc<Mutex<Option<Finished>>>,
    /// Esc during transcription: the text is thrown away instead of pasted.
    discard: Arc<AtomicBool>,
}

fn run(app: tauri::AppHandle) {
    let overlay = match Overlay::new() { Ok(overlay) => overlay, Err(error) => { eprintln!("Dictation overlay: {error}"); return; } };
    let mut message = MSG::default();
    // Creates this thread's message queue before anyone can post to it.
    unsafe { let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE); }
    THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
    let mut controller = Controller { app, overlay, state: State::Idle, key: VK_SPACE, registered: false, frame: 0, unload: 0,
        finished: Arc::new(Mutex::new(None)), discard: Arc::new(AtomicBool::new(false)) };
    controller.register();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        if !message.hwnd.is_invalid() {
            unsafe { let _ = TranslateMessage(&message); DispatchMessageW(&message); }
            continue;
        }
        match message.message {
            WM_HOTKEY if message.wParam.0 as i32 == HOTKEY_MAIN => controller.press(),
            WM_HOTKEY if message.wParam.0 as i32 == HOTKEY_ESC => controller.cancel(),
            WM_TIMER if message.wParam.0 == controller.frame && controller.frame != 0 => controller.tick(),
            WM_TIMER if message.wParam.0 == controller.unload && controller.unload != 0 => controller.release_model(),
            WM_RELOAD => controller.register(),
            WM_FINISHED => controller.finish(),
            _ => {}
        }
    }
}

impl Controller {
    fn prefs(&self) -> super::Prefs { super::dictation(&self.app).prefs() }

    fn chime(&self, cue: Cue) { let prefs = self.prefs(); if prefs.sounds { super::sound::play(cue, prefs.sound_volume); } }

    fn register(&mut self) {
        if self.registered { unsafe { let _ = UnregisterHotKey(None, HOTKEY_MAIN); } self.registered = false; }
        let prefs = self.prefs();
        let dictation = super::dictation(&self.app);
        if !prefs.enabled {
            dictation.set_hotkey_error(None);
            if matches!(self.state, State::Recording(_)) { self.cancel(); }
            return;
        }
        let (modifiers, key) = shortcut(&prefs.shortcut);
        self.key = key;
        match unsafe { RegisterHotKey(None, HOTKEY_MAIN, modifiers | MOD_NOREPEAT, u32::from(key.0)) } {
            Ok(()) => { self.registered = true; dictation.set_hotkey_error(None); }
            Err(error) => {
                eprintln!("Dictation shortcut {}: {error}", prefs.shortcut);
                dictation.set_hotkey_error(Some("dictation_shortcut_taken".into()));
            }
        }
    }

    fn start_frames(&mut self) {
        if self.frame == 0 { self.frame = unsafe { SetTimer(None, 0, FRAME_MS, None) }; }
    }
    fn stop_frames(&mut self) {
        if self.frame != 0 { unsafe { let _ = KillTimer(None, self.frame); } self.frame = 0; }
    }

    fn escape(&self, on: bool) {
        unsafe {
            if on { let _ = RegisterHotKey(None, HOTKEY_ESC, MOD_NOREPEAT, u32::from(VK_ESCAPE.0)); }
            else { let _ = UnregisterHotKey(None, HOTKEY_ESC); }
        }
    }

    fn fail(&mut self, error: &str) {
        self.overlay.set(Phase::Error);
        self.start_frames();
        super::notify(&self.app, "Dettatura", &message(error));
    }

    fn press(&mut self) {
        match self.state {
            State::Idle => self.begin(),
            State::Recording(_) => self.stop(),
            State::Transcribing => {}
        }
    }

    fn begin(&mut self) {
        self.disarm_unload();
        let speech = self.app.state::<crate::AppState>().speech.clone();
        if !speech.status().ready { return self.fail("speech_model_missing"); }
        let target = insert::foreground();
        let capture = match Capture::start() { Ok(capture) => capture, Err(error) => return self.fail(&error) };
        // Loading the weights overlaps with speaking.
        let prepare = std::thread::Builder::new().name("dictation-model".into()).spawn(move || { let _ = speech.prepare(); }).ok();
        self.discard.store(false, Ordering::SeqCst);
        let media = if self.prefs().pause_media { pause_media(&self.app) } else { None };
        self.state = State::Recording(Recording { capture, started: Instant::now(), hold: None, app: insert::window_app(target), prepare, media });
        self.escape(true);
        self.chime(Cue::Start);
        self.overlay.set(Phase::Recording);
        self.start_frames();
    }

    fn cancel(&mut self) {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Recording(recording) => { drop(recording.capture.finish()); self.chime(Cue::Stop); resume_media(&self.app, recording.media); }
            State::Transcribing => { self.discard.store(true, Ordering::SeqCst); self.state = State::Transcribing; }
            State::Idle => {}
        }
        self.escape(false);
        self.overlay.set(Phase::Hidden);
        if matches!(self.state, State::Idle) { self.stop_frames(); self.arm_unload(); }
    }

    fn stop(&mut self) {
        let State::Recording(recording) = std::mem::replace(&mut self.state, State::Transcribing) else { return };
        let duration_ms = recording.started.elapsed().as_millis() as u64;
        let samples = recording.capture.finish();
        self.chime(Cue::Stop);
        resume_media(&self.app, recording.media);
        self.overlay.set(Phase::Transcribing);
        let (app, finished, discard, key, prepare, source) = (self.app.clone(), self.finished.clone(), self.discard.clone(), self.key, recording.prepare, recording.app);
        let spawned = std::thread::Builder::new().name("dictation-transcribe".into()).spawn(move || {
            let result = transcribe(&app, samples, prepare, &discard, key, source, duration_ms);
            *finished.lock().unwrap() = Some(result);
            post(WM_FINISHED);
        });
        if spawned.is_err() { self.state = State::Idle; self.escape(false); self.fail("dictation_failed"); }
    }

    fn tick(&mut self) {
        if let State::Recording(recording) = &mut self.state {
            let level = recording.capture.level();
            if recording.hold.is_none() && !pressed(self.key) {
                recording.hold = Some(recording.started.elapsed().as_millis() >= HOLD_MS);
            }
            let stop = recording.hold == Some(true) || recording.capture.seconds() >= MAX_SECONDS;
            self.overlay.push_level(level);
            self.overlay.render();
            if stop { self.stop(); }
            return;
        }
        if matches!(self.state, State::Transcribing) { return self.overlay.render(); }
        let linger = match self.overlay.phase() { Phase::Done => 650, Phase::Error => 1600, _ => 0 };
        if self.overlay.elapsed_ms() >= linger { self.overlay.set(Phase::Hidden); self.stop_frames(); }
        else { self.overlay.render(); }
    }

    fn finish(&mut self) {
        let Some(result) = self.finished.lock().unwrap().take() else { return };
        self.state = State::Idle;
        self.escape(false);
        match result {
            Ok(Some(insert::Outcome::Elevated)) => {
                self.overlay.set(Phase::Error);
                super::notify(&self.app, "Testo copiato negli appunti", "La finestra attiva è in esecuzione come amministratore e non accetta l'incolla automatico: premi Ctrl+V.");
            }
            Ok(Some(_)) => self.overlay.set(Phase::Done),
            Ok(None) => self.overlay.set(Phase::Hidden),
            Err(error) => { self.overlay.set(Phase::Error); super::notify(&self.app, "Dettatura", &message(&error)); }
        }
        if self.overlay.phase() == Phase::Hidden { self.stop_frames(); } else { self.start_frames(); }
        self.arm_unload();
    }

    /// Only while AuraChat runs as dictation only: then the weights are idle memory.
    fn arm_unload(&mut self) {
        self.disarm_unload();
        if crate::tray_mode::active() && matches!(self.state, State::Idle) { self.unload = unsafe { SetTimer(None, 0, UNLOAD_MS, None) }; }
    }
    fn disarm_unload(&mut self) {
        if self.unload != 0 { unsafe { let _ = KillTimer(None, self.unload); } self.unload = 0; }
    }
    fn release_model(&mut self) {
        self.disarm_unload();
        if !crate::tray_mode::active() || !matches!(self.state, State::Idle) { return; }
        let speech = self.app.state::<crate::AppState>().speech.clone();
        // A busy model (in-app dictation, download) keeps its weights; the next idle period retries.
        if speech.unload().is_err() { self.arm_unload(); }
    }
}

/// Whisper writes these for audio without words.
fn meaningful(text: &str) -> Option<String> {
    let text = text.trim();
    let bracketed = |open, close| text.starts_with(open) && text.ends_with(close);
    if text.is_empty() || bracketed('[', ']') || bracketed('(', ')') || bracketed('*', '*') { return None; }
    Some(text.to_string())
}

fn transcribe(app: &tauri::AppHandle, samples: Vec<f32>, prepare: Option<std::thread::JoinHandle<()>>, discard: &AtomicBool, key: VIRTUAL_KEY, source: String, duration_ms: u64) -> Finished {
    if let Some(prepare) = prepare { let _ = prepare.join(); }
    if samples.len() < (super::audio::RATE as usize * 3) / 10 { return Ok(None); }
    let prefs = super::dictation(app).prefs();
    let speech = app.state::<crate::AppState>().speech.clone();
    let started = Instant::now();
    let text = loop {
        match speech.transcribe(samples.clone(), prefs.language.clone()) {
            // In-app dictation or a model load may hold the transcriber for a moment.
            Err(error) if error == "speech_busy" && started.elapsed().as_secs() < 20 => std::thread::sleep(std::time::Duration::from_millis(200)),
            Err(error) if error == "speech_silence" => return Ok(None),
            other => break other?,
        }
    };
    let Some(text) = meaningful(&text) else { return Ok(None) };
    if discard.load(Ordering::SeqCst) { return Ok(None); }
    let outcome = insert::deliver(&text, prefs.auto_paste, prefs.keep_clipboard, key)?;
    let entry = Entry { id: format!("d{}", crate::data::now_millis()), text, created_at: crate::data::now_millis(), app: source, duration_ms, outcome: outcome.code().into() };
    if let Err(error) = super::dictation(app).record(entry) { eprintln!("Dictation history: {error}"); }
    let _ = app.emit("dictation-history", ());
    Ok(Some(outcome))
}

fn message(error: &str) -> String {
    let text = if error.contains("speech_model_missing") { "Scarica un modello di trascrizione in Impostazioni › Voce." }
        else if error.contains("dictation_no_microphone") { "Nessun microfono disponibile." }
        else if error.contains("dictation_microphone") { "Il microfono non è utilizzabile: controlla che sia collegato e consentito nelle impostazioni di Windows." }
        else if error.contains("speech_busy") { "Il modello vocale è occupato: riprova tra poco." }
        else if error.contains("dictation_clipboard") { "Gli appunti di Windows sono occupati da un'altra app: riprova." }
        else { "La dettatura non è riuscita." };
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn whisper_placeholders_are_not_pasted() {
        assert_eq!(meaningful("  Ciao a tutti. "), Some("Ciao a tutti.".into()));
        for empty in ["", "  ", "[BLANK_AUDIO]", "(musica)", "*silenzio*"] { assert_eq!(meaningful(empty), None, "{empty}"); }
        assert_eq!(meaningful("[nota] testo vero"), Some("[nota] testo vero".into()));
    }
    #[test] fn shortcuts_map_to_hotkeys() {
        assert_eq!(shortcut("ctrl+space"), (MOD_CONTROL, VK_SPACE));
        assert_eq!(shortcut("f9"), (HOT_KEY_MODIFIERS(0), VK_F9));
        assert_eq!(shortcut("unknown"), (MOD_CONTROL, VK_SPACE));
        assert!(super::super::SHORTCUTS.iter().all(|code| *code == "ctrl+space" || shortcut(code) != shortcut("ctrl+space")));
    }
}
