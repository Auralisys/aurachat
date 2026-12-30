mod config;
mod folder_access;
mod data;
mod firestore;
#[cfg(test)]
mod firestore_fake;
mod llm;
mod window_state;
mod mcp;
mod mcp_oauth;
mod skills;
mod speech;
mod dictation;
mod tray_mode;
mod tts;
mod media;
mod videos;
mod project_files;
mod mentions;
mod git;
mod managed_shells;
mod terminal;
mod permissions;
mod approvals;
mod agent_runs;
mod chat_runs;
mod chat_links;
mod plan;
mod questions;
mod companion;
mod updates;
mod browser;
mod chrome;
mod computer;
mod balance;
mod localdb;
mod usage;
mod store;
mod sync;
mod migration_v3;
mod super_agents;
mod registry;
mod agent_notice;
mod grill;
// v3:registry
mod pm;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use config::{AppConfig, FirestoreAuth, PublicConfig, SaveConfigInput, UserConfig};
use data::ChatData;
use folder_access::FolderAccess;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use firestore::Firestore;
use llm::{Attachment, ChatMessage, Usage};
use tauri_plugin_opener::OpenerExt;
use tauri::{Emitter, Manager};
use window_state::WindowGeometry;

#[cfg(windows)]
const ICON_PNG: &[u8] = include_bytes!("../icons/windows/icon.png");
#[cfg(not(windows))]
const ICON_PNG: &[u8] = include_bytes!("../icons/icon.png");
const TRAY_PNG: &[u8] = include_bytes!("../icons/tray.png");

#[test]
fn platform_icons_keep_windows_transparent_and_macos_background() {
    for bytes in [
        include_bytes!("../icons/windows/icon.png").as_slice(),
        include_bytes!("../icons/windows/32x32.png").as_slice(),
        include_bytes!("../icons/windows/128x128.png").as_slice(),
        include_bytes!("../icons/windows/128x128@2x.png").as_slice(),
    ] {
        let image=tauri::image::Image::from_bytes(bytes).unwrap();
        assert_eq!(image.rgba()[3],0);
        assert!(image.rgba().chunks_exact(4).any(|pixel|pixel[3]==255));
    }
    let macos=tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png")).unwrap();
    assert_eq!(macos.rgba()[3],255);
    #[cfg(windows)]
    assert_eq!(ICON_PNG,include_bytes!("../icons/windows/icon.png"));
    #[cfg(not(windows))]
    assert_eq!(ICON_PNG,include_bytes!("../icons/icon.png"));
}

pub struct AppState {
    speech: std::sync::Arc<speech::Speech>,
    tts: std::sync::Arc<tts::Tts>,
    config: Mutex<AppConfig>,
    config_dir: PathBuf,
    user: Mutex<Option<UserConfig>>,
    data: Mutex<ChatData>,
    data_loaded: AtomicBool,
    /// Local `aurachat.db` of each signed-in account: the source of the history.
    store: store::Store,
    firestore: Firestore,
    client: reqwest::Client,
    quitting: AtomicBool,
    folder_access: Mutex<FolderAccess>,
    reference_access: Mutex<permissions::ReferenceAccess>,
    permissions: Mutex<permissions::Permissions>,
    window_geometry: Mutex<Option<WindowGeometry>>,
    window_owner: Mutex<Option<String>>,
    window_restoring: AtomicBool,
    window_save_lock: tauri::async_runtime::Mutex<()>,
    history_save_lock: tauri::async_runtime::Mutex<()>,
    account_lock: tauri::async_runtime::Mutex<()>,
    running_chats: Mutex<std::collections::HashSet<String>>,
    /// Chats whose turn was started by another chat (created or messaged by the model) and is still
    /// ahead or running, with the number of chat-to-chat hops that led to it.
    spawned_chats: Mutex<std::collections::HashMap<String, u8>>,
    chat_runs: chat_runs::ChatRuns,
    /// Chat currently shown in the focused main window; completion notices are
    /// redundant while the user is looking at it.
    viewing_chat: Mutex<Option<String>>,
}

struct ConversationRun<'a> { active: &'a Mutex<std::collections::HashSet<String>>, id: String, app: tauri::AppHandle }
impl Drop for ConversationRun<'_> {
    fn drop(&mut self) {
        self.active.lock().unwrap().remove(&self.id);
        update_taskbar_progress(&self.app);
    }
}

fn update_taskbar_progress(app: &tauri::AppHandle) {
    #[cfg(target_os = "windows")]
    {
        let handle = app.clone();
        // Read the current count on the UI thread so concurrent completions cannot leave stale progress.
        if let Err(error) = app.run_on_main_thread(move || {
            let state = handle.state::<AppState>();
            let active = state.running_chats.lock().unwrap();
            if let Some(window) = handle.get_window("main") {
                if let Err(error) = window.set_progress_bar(window_state::chat_progress(active.len())) {
                    eprintln!("Taskbar progress update failed: {error}");
                }
            }
        }) {
            eprintln!("Taskbar progress dispatch failed: {error}");
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
}

fn app_icon() -> tauri::image::Image<'static> {
    tauri::image::Image::from_bytes(ICON_PNG).expect("icon.png deve essere un PNG valido")
}

fn tray_icon() -> tauri::image::Image<'static> {
    tauri::image::Image::from_bytes(TRAY_PNG).expect("tray.png deve essere un PNG valido")
}

#[tauri::command]
fn speech_model_status(state: tauri::State<'_, AppState>) -> speech::ModelStatus { state.speech.status() }
#[tauri::command]
async fn download_speech_model(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<speech::ModelStatus, String> {
    let result = state.speech.download(|status| { let _ = app.emit("speech-model-progress", status); }).await;
    let _ = app.emit("speech-model-progress", state.speech.status());
    companion::notify(&app,"speech-download",&data::now_millis().to_string(),"","Modello vocale",if result.is_ok(){"Il download è terminato."}else{"Il download non è stato completato."});
    result
}
#[tauri::command]
fn cancel_speech_download(state: tauri::State<'_, AppState>) { state.speech.cancel(); }
#[tauri::command]
async fn pause_dictation_media(media:tauri::State<'_,std::sync::Arc<media::Media>>, id:String)->Result<(),String> {
    let media=media.inner().clone();
    tauri::async_runtime::spawn_blocking(move||media.pause(id)).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn resume_dictation_media(media:tauri::State<'_,std::sync::Arc<media::Media>>, id:String)->Result<(),String> {
    let media=media.inner().clone();
    tauri::async_runtime::spawn_blocking(move||media.resume(&id)).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn remove_speech_model(state: tauri::State<'_, AppState>) -> Result<speech::ModelStatus, String> {
    let speech = state.speech.clone();
    tauri::async_runtime::spawn_blocking(move || speech.remove()).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn prepare_speech_model(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let speech = state.speech.clone();
    let worker = speech.clone();
    let result = tauri::async_runtime::spawn_blocking(move || worker.prepare()).await.map_err(|e| e.to_string())?;
    let _ = app.emit("speech-model-progress", speech.status());
    result
}
#[tauri::command]
async fn transcribe_audio(state: tauri::State<'_, AppState>, samples: Vec<f32>, language: String) -> Result<String, String> {
    let speech = state.speech.clone();
    tauri::async_runtime::spawn_blocking(move || speech.transcribe(samples, language)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn preview_audio(state: tauri::State<'_, AppState>, samples: Vec<f32>, language: String) -> Result<speech::Preview, String> {
    let speech = state.speech.clone();
    tauri::async_runtime::spawn_blocking(move || speech.preview(samples, language)).await.map_err(|e| e.to_string())?
}
#[tauri::command]
fn tts_model_status(state: tauri::State<'_, AppState>) -> tts::ModelStatus { state.tts.status() }
#[tauri::command]
async fn download_tts_model(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<tts::ModelStatus, String> {
    let result = state.tts.download(|status| { let _ = app.emit("tts-model-progress", status); }).await;
    let _ = app.emit("tts-model-progress", state.tts.status());
    companion::notify(&app,"tts-download",&data::now_millis().to_string(),"","Modello vocale",if result.is_ok(){"Il download è terminato."}else{"Il download non è stato completato."});
    result
}
#[tauri::command]
fn cancel_tts_download(state: tauri::State<'_, AppState>) { state.tts.cancel(); }
#[tauri::command]
async fn remove_tts_model(state: tauri::State<'_, AppState>) -> Result<tts::ModelStatus, String> {
    let tts = state.tts.clone();
    tauri::async_runtime::spawn_blocking(move || tts.remove()).await.map_err(|e| e.to_string())?
}
#[tauri::command]
async fn prepare_tts_model(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let tts = state.tts.clone();
    let worker = tts.clone();
    let progress_app = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || worker.prepare_with_progress(|status| {
        let _ = progress_app.emit("tts-model-progress", status);
    })).await.map_err(|e| e.to_string())?;
    let _ = app.emit("tts-model-progress", tts.status());
    result
}
#[tauri::command]
async fn synthesize_tts(app: tauri::AppHandle, state: tauri::State<'_, AppState>, text: String, voice: String) -> Result<tts::Audio, String> {
    let tts = state.tts.clone();
    let worker = tts.clone();
    let progress_app = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || worker.synthesize_with_progress(text, voice, |status| {
        let _ = progress_app.emit("tts-model-progress", status);
    })).await.map_err(|e| e.to_string())?;
    let _ = app.emit("tts-model-progress", tts.status());
    result
}

fn clean(s: &str) -> String {
    s.trim().to_string()
}

fn first_title(content: &str, attachments: &[Attachment]) -> String {
    truncate_title(&llm::title_text(content, attachments))
}

fn truncate_title(s: &str) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = t.chars().take(40).collect();
    if t.is_empty() {
        "Chat".to_string()
    } else {
        t
    }
}

fn firebase_auth(state: &AppState) -> Result<FirestoreAuth, String> {
    let cfg = state.config.lock().unwrap();
    let auth = cfg.firestore_auth();
    if !auth.configured() {
        return Err("firebase_not_configured".to_string());
    }
    Ok(auth)
}

#[tauri::command(rename_all = "snake_case")]
fn list_shells(state: tauri::State<'_, AppState>, shells: tauri::State<'_, std::sync::Arc<managed_shells::Shells>>, conversation_id: String) -> Result<Vec<managed_shells::Snapshot>, String> {
    let owner = state.firestore.uid().ok_or("login_required")?;
    Ok(shells.list(&owner, &conversation_id))
}

#[tauri::command(rename_all = "snake_case")]
async fn stop_shell(state: tauri::State<'_, AppState>, shells: tauri::State<'_, std::sync::Arc<managed_shells::Shells>>, conversation_id: String, id: String) -> Result<managed_shells::Snapshot, String> {
    let owner = state.firestore.uid().ok_or("login_required")?;
    let shells = shells.inner().clone();
    tauri::async_runtime::spawn_blocking(move || shells.stop(&owner, &conversation_id, &id)).await.map_err(|e| e.to_string())?
}

async fn ensure_uid(state: &AppState, auth: &FirestoreAuth) -> Result<String, String> {
    state.firestore.id_token(auth).await?;
    if let Some((uid, refresh)) = state.firestore.session() {
        let mut cfg = state.config.lock().unwrap();
        if cfg.uid != uid || cfg.refresh_token != refresh || !cfg.firebase_password.is_empty() {
            cfg.uid = uid;
            cfg.refresh_token = refresh;
            cfg.firebase_password.clear();
            cfg.save(&state.config_dir)?;
        }
    }
    state
        .firestore
        .uid()
        .ok_or_else(|| "auth: uid mancante".to_string())
}

async fn load_user_cached(
    state: &AppState,
    auth: &FirestoreAuth,
    uid: &str,
) -> Result<UserConfig, String> {
    if let Some(u) = state.user.lock().unwrap().clone() {
        return Ok(u);
    }
    let mut u = state.firestore.load_user(uid, auth).await?;
    u.migrate_providers();
    *state.user.lock().unwrap() = Some(u.clone());
    Ok(u)
}

// ===== Configurazione =====

#[tauri::command]
fn get_local_config(state: tauri::State<'_, AppState>) -> PublicConfig {
    PublicConfig::from_parts(&state.config.lock().unwrap(), &UserConfig::default())
}

#[tauri::command]
async fn login(app: tauri::AppHandle, state: tauri::State<'_, AppState>, email: String, password: String) -> Result<PublicConfig, String> {
    let _account=state.account_lock.lock().await;
    if !state.running_chats.lock().unwrap().is_empty() { return Err("account_busy".into()); }
    let mut candidate = state.config.lock().unwrap().clone();
    candidate.firebase_email = clean(&email);
    candidate.firebase_password = password;
    candidate.refresh_token.clear();
    candidate.uid.clear();
    if !candidate.firestore_auth().configured() { return Err("login_required".into()); }
    app.state::<terminal::Terminals>().close_all();
    if let Some(owner) = state.firestore.uid() { browser::close_owner(&app, &owner)?; }
    state.firestore.login(&candidate.firestore_auth()).await?;
    let (uid, refresh) = state.firestore.session().ok_or("session_expired")?;
    candidate.uid = uid;
    candidate.refresh_token = refresh;
    candidate.firebase_password.clear();
    candidate.save(&state.config_dir)?;
    *state.config.lock().unwrap() = candidate;
    *state.user.lock().unwrap() = None;
    *state.data.lock().unwrap() = ChatData::default();
    state.reference_access.lock().unwrap().clear();
    state.data_loaded.store(false, Ordering::SeqCst);
    get_config(state.clone()).await
}

#[tauri::command]
async fn get_config(state: tauri::State<'_, AppState>) -> Result<PublicConfig, String> {
    let cfg = state.config.lock().unwrap().clone();
    let auth = cfg.firestore_auth();
    if !auth.configured() {
        return Ok(PublicConfig::from_parts(&cfg, &UserConfig::default()));
    }
    let uid = ensure_uid(&state, &auth).await?;
    let user = load_user_cached(&state, &auth, &uid).await?;
    let cfg = state.config.lock().unwrap().clone();
    Ok(PublicConfig::from_parts(&cfg, &user))
}

#[tauri::command]
async fn save_config(
    state: tauri::State<'_, AppState>,
    input: SaveConfigInput,
) -> Result<PublicConfig, String> {
    {
        let mut cfg = state.config.lock().unwrap();
        if cfg.firebase_email != clean(&input.firebase_email) || cfg.firebase_project_id != clean(&input.firebase_project_id) || cfg.firebase_api_key != clean(&input.firebase_api_key) || input.firebase_password.as_ref().is_some_and(|p| !p.is_empty()) {
            return Err("login_required".into());
        }
        cfg.firebase_project_id = clean(&input.firebase_project_id);
        cfg.firebase_api_key = clean(&input.firebase_api_key);
        cfg.firebase_email = clean(&input.firebase_email);
        if let Some(pw) = input.firebase_password {
            let pw = clean(&pw);
            if !pw.is_empty() {
                cfg.firebase_password = pw;
            }
        }
        cfg.save(&state.config_dir)?;
    }

    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let mut user = load_user_cached(&state, &auth, &uid).await?;
    user.firebase_project_id = auth.project_id.clone();
    user.firebase_api_key = auth.api_key.clone();
    if let Some(k) = input.api_key {
        let k = clean(&k);
        if !k.is_empty() {
            if let Some(provider) = user.models.get(&user.active_model).and_then(|m| user.providers.get_mut(&m.provider_id)) {
                provider.api_key = k;
            } else { return Err("model_not_found".into()); }
        }
    }
    state.firestore.save_user(&uid, &auth, &user).await?;
    *state.user.lock().unwrap() = Some(user.clone());

    let cfg = state.config.lock().unwrap().clone();
    Ok(PublicConfig::from_parts(&cfg, &user))
}

#[tauri::command]
async fn set_model(state: tauri::State<'_, AppState>, model: String) -> Result<PublicConfig, String> {
    let model = clean(&model);
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let mut user = load_user_cached(&state, &auth, &uid).await?;
    if !user.models.contains_key(&model) {
        return Err("model_not_found".to_string());
    }
    user.active_model = model.clone();
    state.firestore.save_user(&uid, &auth, &user).await?;
    *state.user.lock().unwrap() = Some(user.clone());

    let cfg = state.config.lock().unwrap().clone();
    Ok(PublicConfig::from_parts(&cfg, &user))
}

#[tauri::command]
async fn save_provider(state: tauri::State<'_, AppState>, input: config::SaveProviderInput) -> Result<PublicConfig, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let mut user = load_user_cached(&state, &auth, &uid).await?;
    user.save_provider(input)?;
    state.firestore.save_user(&uid, &auth, &user).await?;
    *state.user.lock().unwrap() = Some(user.clone());
    Ok(PublicConfig::from_parts(&state.config.lock().unwrap(), &user))
}

#[tauri::command]
async fn remove_provider(state: tauri::State<'_, AppState>, id: String) -> Result<PublicConfig, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let mut user = load_user_cached(&state, &auth, &uid).await?;
    if user.providers.remove(&id).is_none() { return Err("invalid_provider".into()); }
    user.models.retain(|_, m| m.provider_id != id);
    user.ensure_active_model();
    state.firestore.save_user(&uid, &auth, &user).await?;
    *state.user.lock().unwrap() = Some(user.clone());
    Ok(PublicConfig::from_parts(&state.config.lock().unwrap(), &user))
}

/// Saldo dell'account di un provider: dipende dalla key, non dalla chat aperta.
#[tauri::command(rename_all = "snake_case")]
async fn provider_balance(state: tauri::State<'_, AppState>, provider_id: String) -> Result<balance::Balance, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let user = load_user_cached(&state, &auth, &uid).await?;
    let provider = user.providers.get(&provider_id).ok_or("invalid_provider")?;
    let url = user.balance_url(&provider_id).ok_or("balance_unsupported")?;
    if provider.api_key.trim().is_empty() { return Err("no_api_key".into()); }
    balance::fetch(&state.client, url, &provider.api_key).await
}

#[tauri::command]
async fn logout(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<(), String> {
    let _account=state.account_lock.lock().await;
    if !state.running_chats.lock().unwrap().is_empty() { return Err("account_busy".into()); }
    app.state::<terminal::Terminals>().close_all();
    if let Some(owner) = state.firestore.uid() { browser::close_owner(&app, &owner)?; }
    let mut cfg = state.config.lock().unwrap().clone();
    cfg.firebase_email.clear();
    cfg.firebase_password.clear();
    cfg.uid.clear();
    cfg.refresh_token.clear();
    cfg.save(&state.config_dir)?;
    *state.config.lock().unwrap() = cfg;
    if let Some(owner) = state.firestore.uid() {
        sync::stop(&owner);
        state.permissions.lock().unwrap().forget(&owner);
        state.store.forget(&owner);
    }
    state.firestore.logout();
    *state.user.lock().unwrap() = None;
    *state.data.lock().unwrap() = ChatData::default();
    *state.viewing_chat.lock().unwrap() = None;
    state.reference_access.lock().unwrap().clear();
    state.data_loaded.store(false, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
fn get_locale(lang: String) -> String {
    match lang.as_str() {
        "it" => include_str!("../../ui/locales/it.json").to_string(),
        _ => include_str!("../../ui/locales/en.json").to_string(),
    }
}

// ===== Cronologia (`aurachat.db` locale, sincronizzato con Firestore v3) =====

/// Opens the account's `aurachat.db`, loading its saved permission modes the first time.
pub(crate) fn account_db(state: &AppState, uid: &str) -> Result<std::sync::Arc<localdb::LocalDb>, String> {
    let db = state.store.db(uid)?;
    let mut permissions = state.permissions.lock().unwrap();
    if !permissions.loaded(uid) { permissions.load_account(uid, &db, &state.config_dir)?; }
    Ok(db)
}

#[tauri::command]
async fn get_data(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<ChatData, String> {
    if !state.data_loaded.load(Ordering::SeqCst) {
        let auth = firebase_auth(&state)?;
        let uid = ensure_uid(&state, &auth).await?;
        account_db(&state, &uid)?;
        // Downloads the history only the first time on this computer; later opens read it locally.
        sync::open(&app, &uid, &auth).await?;
        let tree = state.store.load_tree(&uid)?;
        state.reference_access.lock().unwrap().retain_chats(&uid, &tree);
        *state.data.lock().unwrap() = tree;
        state.data_loaded.store(true, Ordering::SeqCst);
    }
    Ok(state.data.lock().unwrap().clone())
}

#[tauri::command]
async fn refresh_data(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<ChatData, String> {
    if !state.data_loaded.load(Ordering::SeqCst) { return get_data(app, state).await; }
    let _save = state.history_save_lock.lock().await;
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let local = state.data.lock().unwrap().clone();
    let tree = state.store.refreshed(&uid, &local)?;
    *state.data.lock().unwrap() = tree.clone();
    state.reference_access.lock().unwrap().retain_chats(&uid, &tree);
    Ok(tree)
}

/// The window came back to the foreground: pull now instead of at the next 20-second tick.
#[tauri::command]
fn sync_now() { sync::wake(); }

#[tauri::command]
async fn history_migration_status(state: tauri::State<'_, AppState>) -> Result<migration_v3::Status, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    migration_v3::status(&state.firestore, &auth, &uid).await
}

/// What `migrate_history_v3` would do and what blocks it. Reads the account, writes nothing.
#[tauri::command]
async fn history_migration_preflight(state: tauri::State<'_, AppState>) -> Result<migration_v3::Preflight, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let device = companion::identity().0;
    migration_v3::preflight(&state.firestore, &auth, &uid, &state.config_dir.join("migration-backups"), Some(&device)).await
}

/// Explicit v2 -> v3 move of the account (plan, "Migrazione"); AuraChat must be closed everywhere else.
#[tauri::command]
async fn migrate_history_v3(state: tauri::State<'_, AppState>) -> Result<migration_v3::Outcome, String> {
    let _account = state.account_lock.lock().await;
    if !state.running_chats.lock().unwrap().is_empty() { return Err("account_busy".into()); }
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    sync::stop(&uid);
    let outcome = migration_v3::migrate(&state.firestore, &auth, &uid, &state.config_dir.join("migration-backups")).await?;
    // The next `get_data` fills `aurachat.db` with a full pull.
    state.data_loaded.store(false, Ordering::SeqCst);
    Ok(outcome)
}

/// What `rollback_history_v3` would restore and lose. Reads the account, writes nothing.
#[tauri::command]
async fn rollback_history_preview(state: tauri::State<'_, AppState>, backup: Option<String>) -> Result<migration_v3::Rollback, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let path = migration_v3::backup_for(&state.config_dir.join("migration-backups"), &uid, backup)?;
    migration_v3::rollback_preview(&state.firestore, &auth, &uid, &path).await
}

/// Puts the account back to the v2 index from a backup. Refused with `rollback_has_v3_writes` when
/// the account changed since the migration, unless `accept_loss` is true (see `migration_v3::rollback`).
#[tauri::command]
async fn rollback_history_v3(state: tauri::State<'_, AppState>, backup: Option<String>, accept_loss: Option<bool>) -> Result<migration_v3::Rollback, String> {
    let _account = state.account_lock.lock().await;
    if !state.running_chats.lock().unwrap().is_empty() { return Err("account_busy".into()); }
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let path = migration_v3::backup_for(&state.config_dir.join("migration-backups"), &uid, backup)?;
    sync::stop(&uid);
    let restored = migration_v3::rollback(&state.firestore, &auth, &uid, &path, accept_loss.unwrap_or(false)).await?;
    let db = account_db(&state, &uid)?;
    migration_v3::forget_sync(&db)?;
    *state.data.lock().unwrap() = ChatData::default();
    state.data_loaded.store(false, Ordering::SeqCst);
    Ok(restored)
}

#[tauri::command]
async fn save_data(state: tauri::State<'_, AppState>, data: ChatData, base: Option<ChatData>) -> Result<ChatData, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let _save = state.history_save_lock.lock().await;
    let mut data = data;
    data.bind_device_folders();
    // Without an explicit base the UI edited the last tree it received; chats pulled meanwhile stay.
    let mut base = base.unwrap_or_else(|| state.data.lock().unwrap().clone());
    base.bind_device_folders();
    {
        let old = state.data.lock().unwrap();
        state.folder_access.lock().unwrap().validate_links(&uid, &old, &data)?;
    }
    let data = state.store.save_edit(&uid, Some(&base), &data)?;
    *state.data.lock().unwrap() = data.clone();
    state.reference_access.lock().unwrap().retain_chats(&uid, &data);
    state.data_loaded.store(true, Ordering::SeqCst);
    {
        let mut grants = state.folder_access.lock().unwrap();
        grants.retain_linked(&uid, &data);
        grants.save(&state.config_dir)?;
    }
    Ok(data)
}

#[tauri::command(rename_all = "snake_case")]
async fn get_conversation(state:tauri::State<'_, AppState>, conversation_id:String) -> Result<data::Conversation,String> {
    let auth=firebase_auth(&state)?;
    let uid=ensure_uid(&state,&auth).await?;
    let _save = state.history_save_lock.lock().await;
    let conversation=state.store.load_conversation(&uid,&conversation_id)?;
    let mut tree=state.data.lock().unwrap();
    match tree.find_conversation_mut(&conversation_id) {
        Some(cached) => *cached=conversation.clone(),
        // Pulled from another device after the sidebar was loaded.
        None => *tree=state.store.refreshed(&uid,&tree)?,
    }
    Ok(conversation)
}

#[tauri::command(rename_all = "snake_case")]
async fn set_conversation_model(state: tauri::State<'_, AppState>, conversation_id: String, model: String) -> Result<ChatData, String> {
    let model = clean(&model);
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let user = load_user_cached(&state, &auth, &uid).await?;
    if !user.models.contains_key(&model) { return Err("model_not_found".into()); }
    if state.running_chats.lock().unwrap().contains(&conversation_id) { return Err("chat_in_progress".into()); }
    let _save = state.history_save_lock.lock().await;
    let local = state.data.lock().unwrap().clone();
    if local.find_conversation(&conversation_id).is_some_and(|c| c.model.as_deref() == Some(model.as_str())) { return Ok(local); }
    let tree = state.store.edit_conversation(&uid, &conversation_id, |c| c.model = Some(model.clone()))?;
    let tree = state.store.refreshed(&uid, &local).map(|refreshed| if refreshed.find_conversation(&conversation_id).is_some() { refreshed } else { tree })?;
    *state.data.lock().unwrap() = tree.clone();
    Ok(tree)
}

// ===== Chat =====

#[derive(serde::Serialize)]
struct ChatResponse {
    content: String,
    #[serde(skip)]
    final_content: String,
    usage: Usage,
    messages: Vec<ChatMessage>,
    data: ChatData,
    cancelled: bool,
}

#[tauri::command(rename_all = "snake_case")]
async fn chat(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    content: String,
    attachments: Option<Vec<Attachment>>,
    pastes: Option<serde_json::Value>,
    retry: Option<bool>,
    edit_index: Option<usize>,
    mentions: Option<serde_json::Value>,
) -> Result<ChatResponse, String> {
    let mentions=llm::parse_mentions(mentions)?;
    // Writing from this computer means the user is here: stop phone pushes for the chat.
    companion::unfollow(&app,&conversation_id);
    run_chat(app,state,conversation_id,content,attachments,llm::parse_pastes(pastes),retry,edit_index,None,mentions).await
}

#[allow(clippy::too_many_arguments)]
async fn run_chat(
    app:tauri::AppHandle, state:tauri::State<'_,AppState>,conversation_id:String,content:String,
    attachments:Option<Vec<Attachment>>,pastes:Vec<llm::PasteRange>,retry:Option<bool>,edit_index:Option<usize>,expected_owner:Option<String>,
    mentions:Vec<llm::Mention>,
) -> Result<ChatResponse,String> {
    let notification_owner=state.config.lock().unwrap().uid.clone();
    let event_id=format!("{}-{}",conversation_id,data::now_millis());
    let _=app.emit("live-turn",serde_json::json!({"conversation_id":conversation_id.clone(),"turn_id":event_id.clone(),"status":"running","user_content":content.clone()}));
    let result=chat_inner(app.clone(),state.clone(),conversation_id.clone(),content,attachments,pastes,retry,edit_index,expected_owner,mentions).await;
    let turn_status=match &result {Ok(reply) if reply.cancelled=>"cancelled",Ok(_)=>"completed",Err(_)=>"failed"};
    let _=app.emit("live-turn",serde_json::json!({"conversation_id":conversation_id.clone(),"turn_id":event_id.clone(),"status":turn_status}));
    let (title,body)=match &result {
        Ok(reply) if reply.cancelled => ("Risposta interrotta", "La risposta parziale è stata salvata."),
        Ok(_) => ("Risposta pronta", "AuraChat ha terminato la risposta."),
        Err(_) => ("Chat terminata con errore", "Apri AuraChat per controllare il problema."),
    };
    let preview=match &result {
        Ok(reply) if !reply.cancelled && !reply.final_content.trim().is_empty()=>companion::notification_preview(&reply.final_content,200),
        _=>body.into(),
    };
    let failed=result.is_err();
    tauri::async_runtime::spawn(async move {
        let state=app.state::<AppState>();
        if state.firestore.uid().as_deref()!=Some(notification_owner.as_str()) {return;}
        if super_agents::runtime::notify_turn_end(&app,&notification_owner,&conversation_id,failed,preview.clone()) {return;} // v3:agents
        let chat_title=state.data.lock().unwrap().find_conversation(&conversation_id)
            .map(|chat|chat.title.clone()).filter(|name|!name.trim().is_empty()).unwrap_or_else(||title.into());
        companion::notify(&app,"chat",&event_id,&conversation_id,&companion::notification_preview(&chat_title,100),&preview);
    });
    result
}

async fn chat_inner(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    content: String,
    attachments: Option<Vec<Attachment>>,
    pastes: Vec<llm::PasteRange>,
    retry: Option<bool>,
    edit_index: Option<usize>,
    expected_owner: Option<String>,
    mentions: Vec<llm::Mention>,
) -> Result<ChatResponse, String> {
    if !app.state::<updates::Updates>().ready.load(Ordering::SeqCst) {return Err("update_required".into());}
    let account=state.account_lock.lock().await;
    if !state.running_chats.lock().unwrap().insert(conversation_id.clone()) { return Err("chat_in_progress".into()); }
    let _run = ConversationRun {active:&state.running_chats, id:conversation_id.clone(), app:app.clone()};
    update_taskbar_progress(&app);
    let content = clean(&content);
    let attachments = attachments.unwrap_or_default();
    llm::validate_attachments(&attachments)?;
    let retry = retry.unwrap_or(false);
    if !retry && content.is_empty() && attachments.is_empty() {
        return Err("empty_message".to_string());
    }

    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    if expected_owner.as_ref().is_some_and(|expected|expected!=&uid) {return Err("login_required".into());}
    drop(account);
    let user = load_user_cached(&state, &auth, &uid).await?;
    // Registra il turno prima della richiesta, per poterlo fermare dallo stop.
    let (turn, stop) = chat_runs::Turn::start(&state.chat_runs, &uid, &conversation_id, if retry {0} else {llm::image_data_len(&attachments)});
    let guidance = turn.guidance();
    // v3:agents — `@agent` alone in a plain project chat hands the chat to that agent, which acts from this turn.
    if !retry {
        let models: Vec<String> = user.models.keys().cloned().collect();
        match super_agents::assign::on_mention(&state, &uid, &conversation_id, &mentions, &models).await {
            Ok(Some(_)) => super_agents::runtime::emit_chat(&app, &uid, &conversation_id),
            Ok(None) => {}
            Err(error) => eprintln!("Super agent chat assignment: {error}"),
        }
    }
    let effective_model = state.data.lock().unwrap().find_conversation(&conversation_id).and_then(|c| c.model.clone()).unwrap_or_else(|| user.active_model.clone());
    let super_agent = state.data.lock().unwrap().find_conversation(&conversation_id).filter(|c| c.kind != "training").and_then(|c| c.agent_id.clone()); // v3:agents: AuraChat, not the agent, acts in a training chat
    let mc = user.models.get(&effective_model).ok_or("model_not_found")?;
    if user.model_key(mc).is_empty() { return Err("no_api_key".into()); }
    let base_url = mc.base_url.clone();
    let model = mc.model.clone();
    let api_key = user.model_key(mc).to_string();

    let (mut history, mut user_message, keep_count, title_job) = {
        let _save=state.history_save_lock.lock().await;
        let needs_load=state.data.lock().unwrap().find_conversation(&conversation_id).is_none_or(|c| !c.messages_loaded);
        if needs_load {
            let conversation=state.store.load_conversation(&uid,&conversation_id)?;
            let mut tree=state.data.lock().unwrap();
            if tree.find_conversation(&conversation_id).is_none() { *tree=state.store.refreshed(&uid,&tree)?; }
            if let Some(cached)=tree.find_conversation_mut(&conversation_id) { *cached=conversation; }
        }
        let mut tree=state.data.lock().unwrap().clone();
        let conversation=tree.find_conversation_mut(&conversation_id).ok_or("conversation_not_found")?;
        let (history,user_message,keep_count)=llm::prepare_turn(&conversation.messages,content,attachments,pastes,retry,edit_index)?;
        let (changed,title_job)=prepare_title_job(conversation,&user_message,&effective_model);
        if changed {
            // Persist the pending title before claiming it, without saving the unfinished turn.
            let (title,title_state,model)=(conversation.title.clone(),conversation.title_state.clone(),conversation.model.clone());
            state.store.edit_conversation(&uid,&conversation_id,|c|{c.title=title;c.title_state=title_state;c.model=model;})?;
            *state.data.lock().unwrap()=state.store.refreshed(&uid,&tree)?;
        }
        (history,user_message,keep_count,title_job)
    };
    // v3:agents §12 — `@` mentions are stored with the message; a retry answers its stored mentions.
    if !retry {
        let mut mentions=mentions;
        // `#` tags only projects that still exist.
        { let tree=state.data.lock().unwrap(); mentions.retain(|m|m.kind!=llm::MentionKind::Project || tree.projects.iter().any(|p|p.id==m.project_id)); }
        user_message.mentions=mentions;
        if let Some(last)=history.last_mut() { last.mentions=user_message.mentions.clone(); }
    }
    let mentioned:Vec<String>=llm::agent_mentions(&user_message.mentions).map(str::to_string).filter(|id|super_agent.as_ref()!=Some(id)).collect();
    // v3:agents — a Super agent's chat: active and within budget, shown working until the turn ends.
    // Mentioned agents answer instead of the chat's own agent, which then does not act.
    let spawn_chats = !state.spawned_chats.lock().unwrap().contains_key(&conversation_id);
    let human_request = spawn_chats && user_message.author.as_ref().is_none_or(|a| a.on_behalf_of_user);
    let agent_turn = if mentioned.is_empty() { super_agents::runtime::begin_turn(&app, &uid, &conversation_id, human_request)? } else { None };
    // The phone follows this message while the turn runs; a retry already has it saved.
    let previews = if retry {Vec::new()} else {
        let files = user_message.attachments.clone();
        tauri::async_runtime::spawn_blocking(move || llm::attachment_previews(&files)).await.unwrap_or_default()
    };
    let mut live_message=serde_json::json!({"role":"user","content":user_message.content,"attachments":previews});
    if !user_message.pastes.is_empty() {live_message["pastes"]=serde_json::json!(user_message.pastes);}
    if !user_message.mentions.is_empty() {live_message["mentions"]=serde_json::json!(user_message.mentions);}
    let _=app.emit("live-turn",serde_json::json!({"conversation_id":conversation_id,
        "status":"context","keep_count":keep_count,"user_message":live_message}));

    if let Some(conversation)=title_job {
        let app=app.clone();let owner=uid.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error)=generate_chat_title(&app,&owner,&conversation).await {
                eprintln!("Conversation title generation failed: {error}");
                let state=app.state::<AppState>();
                if state.firestore.uid().as_deref()==Some(owner.as_str()) {
                    let email=state.config.lock().unwrap().firebase_email.clone();
                    let _=app.emit("conversation-title-error",serde_json::json!({"conversation_id":conversation.id,"email":email}));
                }
            }
        });
    }

    let turn_id=format!("turn-{}",data::now_millis());
    let intent:String=history.last().map(|m|m.content.chars().take(16000).collect()).unwrap_or_default();
    let execution_in=|project:String| permissions::Execution {app:app.clone(),owner:uid.clone(),project,conversation:conversation_id.clone(),turn_id:turn_id.clone(),
        intent:intent.clone(),agent_id:None,cancellation:Some(stop.clone()),super_agent:super_agent.clone()};
    let mut project = {
        let tree = state.data.lock().unwrap();
        tree.projects.iter().find(|p| p.conversations.iter().any(|c| c.id == conversation_id)).map(|project| {
            let grants = state.folder_access.lock().unwrap().paths(&uid, &project.id);
            let (allowed, unavailable): (Vec<_>,Vec<_>) = project.source_folders.iter().cloned().partition(|p| grants.contains(p));
            project_files::ProjectFiles { name: project.name.clone(), roots: allowed.into_iter().map(PathBuf::from).collect(), unavailable,
                execution: Some(execution_in(project.id.clone())) }
        })
    };
    // A Super agent with full access works anywhere on the computer: without authorized folders it starts from the user's home.
    let agent_full = super_agent.as_ref().is_some_and(|agent| state.permissions.lock().unwrap().get_scope(&uid, &permissions::Permissions::agent_scope(agent)) == permissions::Mode::Full);
    if let Some(home) = std::env::var_os(if cfg!(windows) {"USERPROFILE"} else {"HOME"}).filter(|_| agent_full).map(PathBuf::from) {
        match project.as_mut() {
            Some(files) => if files.roots.is_empty() { files.roots.push(home); },
            None => project = Some(project_files::ProjectFiles { name: "the user's computer (Super agent chat without a project)".into(), roots: vec![home],
                unavailable: vec![], execution: Some(execution_in(permissions::CHAT_KEY.into())) }),
        }
    }
    let turn_activity = std::sync::Mutex::new(Vec::<serde_json::Value>::new());
    let streamed = std::sync::Mutex::new(String::new());
    let final_content = std::sync::Mutex::new(String::new());
    let content_offset = std::sync::atomic::AtomicUsize::new(0);
    let segments = std::sync::Mutex::new(Vec::<ChatMessage>::new());
    let meter = std::sync::Mutex::new(Usage::default());
    let progress = |action:&str,text:&str| {
        if action=="__final_response" {
            *final_content.lock().unwrap()=text.into();
            return;
        }
        if action=="__usage" {
            let mut usage=meter.lock().unwrap().clone();
            user.price_usage(&base_url,&mut usage);
            if let Ok(text)=serde_json::to_string(&usage) {
                let _=app.emit("chat-progress",serde_json::json!({"conversation_id":conversation_id,"kind":"__usage","text":text}));
            }
            return;
        }
        let mut events = turn_activity.lock().unwrap();
        if matches!(action,"__steering"|"__question_summary") {
            if let Ok(message) = serde_json::from_str::<ChatMessage>(text) {
                let content=std::mem::take(&mut *streamed.lock().unwrap());
                let activity=std::mem::take(&mut *events);
                let mut segments=segments.lock().unwrap();
                if !content.is_empty() || !activity.is_empty() {
                    segments.push(ChatMessage{mentions:vec![], author:None,profile_version:None,role:"assistant".into(),content,activity,attachments:vec![],feedback:None,created_at:Some(data::now_millis()),pastes:vec![]});
                }
                segments.push(message);
                content_offset.store(0,std::sync::atomic::Ordering::Relaxed);
            }
        }
        if action == "__delta" { streamed.lock().unwrap().push_str(text); content_offset.fetch_add(text.encode_utf16().count(), std::sync::atomic::Ordering::Relaxed); }
        if action == "__reasoning" {
            if events.last().is_none_or(|e| e["kind"] != "reasoning" || e["offset"].as_u64() != Some(content_offset.load(std::sync::atomic::Ordering::Relaxed) as u64)) {
                events.push(serde_json::json!({"kind":"reasoning","text":"","offset":content_offset.load(std::sync::atomic::Ordering::Relaxed),"at":data::now_millis()}));
            }
            let entry = events.last_mut().unwrap();
            let mut content = entry["text"].as_str().unwrap_or("").to_string();content.push_str(text);entry["text"] = content.into();
        } else if action == "__activity" {
            if let Ok(mut event) = serde_json::from_str::<serde_json::Value>(text) {
                super_agents::runtime::task_tool_progress(&app, &uid, &conversation_id, &event);
                event["offset"] = content_offset.load(std::sync::atomic::Ordering::Relaxed).into();
                if let Some(previous) = events.iter_mut().find(|e| (e["kind"] == "tool" || e["kind"] == "card") && e["kind"] == event["kind"] && e["id"] == event["id"]) { *previous = event; }
                else { events.push(event); }
            }
        }
        let _ = app.emit("chat-progress", serde_json::json!({"conversation_id":conversation_id,"kind":action,"text":text}));
    };
    let execution=project.as_ref().and_then(|files|files.execution.clone()).unwrap_or_else(||execution_in(permissions::CHAT_KEY.into()));
    let previous_delivery = agent_turn.as_ref().and_then(|turn| turn.previous_delivery.clone());
    let chat_title = state.data.lock().unwrap().find_conversation(&conversation_id).map(|c| c.title.clone()).unwrap_or_default();
    let completion = async {
        if !mentioned.is_empty() {
            let at = super_agents::mentions::Mention { app: &app, owner: &uid, title: &chat_title, conversation: &conversation_id };
            return super_agents::mentions::answer(at, &history, &mentioned, &progress, &meter).await;
        }
        llm::chat_completion_steered(&state.client, &base_url, &model, &api_key, &history, project, Some(agent_runs::Runtime{app:app.clone(),owner:uid.clone(),conversation:conversation_id.clone(),execution,spawn_chats,previous_delivery}), Some(guidance.clone()), Some(&meter), &progress, |mut agent| {
        agent["conversation_id"] = serde_json::json!(conversation_id);
        let mut events = turn_activity.lock().unwrap();
        let mut segments = segments.lock().unwrap();
        let previous = events.iter_mut().chain(segments.iter_mut().flat_map(|message|message.activity.iter_mut()))
            .find(|e|e["kind"]=="agent" && e["id"]==agent["id"]);
        agent["offset"] = previous.as_ref().map(|e|e["offset"].clone())
            .unwrap_or_else(||content_offset.load(std::sync::atomic::Ordering::Relaxed).into());
        let mut stored = agent.clone();stored["kind"] = serde_json::json!("agent");
        if let Some(previous) = previous { for (key,value) in stored.as_object().unwrap() {previous[key]=value.clone();} }
        else { events.push(stored); }
        let _ = app.emit("agent-activity", agent);
        }).await
    };
    let outcome = stop.run(completion).await;
    guidance.close();
    // Stop/error can win before the runner consumes accepted guidance.
    for item in guidance.take() {progress("__steering",&item.event()?);}
    if outcome.is_err() {
        app.state::<agent_runs::AgentRuns>().cancel_conversation(&uid,&conversation_id);
        let shells=app.state::<std::sync::Arc<managed_shells::Shells>>().inner().clone();
        let owner=uid.clone();let conversation=conversation_id.clone();
        tauri::async_runtime::spawn_blocking(move||{
            for shell in shells.list(&owner,&conversation).into_iter().filter(|shell|shell.status=="running") {
                let _=shells.stop(&owner,&conversation,&shell.id);
            }
        }).await.map_err(|error|error.to_string())?;
    }
    let reviews=app.state::<approvals::Approvals>().take_turn(&uid,&conversation_id,&turn_id);
    // Uno stop conserva la parte di risposta mostrata finora invece di scartarla con la richiesta.
    let deferred_error = match &outcome {Ok(Err(error)) if !segments.lock().unwrap().is_empty()=>Some(error.clone()),_=>None};
    let (reply, cancelled) = match outcome {
        Ok(Ok((reply,_))) => (reply, false),
        Ok(Err(_)) if deferred_error.is_some() => (std::mem::take(&mut *streamed.lock().unwrap()), false),
        Ok(Err(error)) => return Err(error),
        Err(_) => (std::mem::take(&mut *streamed.lock().unwrap()), true),
    };
    // Il meter conta anche le richieste di un turno fermato, che il provider fattura comunque.
    let mut usage = meter.into_inner().unwrap();
    user.price_usage(&base_url, &mut usage);
    let mut turn_activity = turn_activity.into_inner().unwrap();
    if cancelled {
        fn cancel(events:&mut [serde_json::Value]) {
            for event in events {
                if matches!(event["status"].as_str(),Some("running"|"reviewing"|"pending"|"waiting")){event["status"]="cancelled".into();}
                if let Some(nested)=event["activity"].as_array_mut(){cancel(nested);}
            }
        }
        cancel(&mut turn_activity);
        for event in &turn_activity {
            if event["kind"]=="agent" && event["status"]=="cancelled" {
                let mut snapshot=event.clone();snapshot["conversation_id"]=serde_json::json!(conversation_id);
                let _=app.emit("agent-activity",snapshot);
            }
        }
    }
    let reviewer=user.models.get(&user.active_model);
    for review in reviews {
        if let Some(reviewer)=reviewer {
            let mut review_usage=Usage::default();
            review_usage.record(&reviewer.model,config::deepseek_off_peak(&reviewer.base_url,review.created_at/1000),&review.usage);
            user.price_usage(&reviewer.base_url,&mut review_usage);
            usage.add(&review_usage);
        }
        let mut event=serde_json::to_value(review).map_err(|e|e.to_string())?;event["kind"]="approval".into();event["offset"]=0.into();turn_activity.push(event);
    }

    let _save = state.history_save_lock.lock().await;
    if state.firestore.uid().as_deref() != Some(&uid) { return Err("login_required".into()); }
    let (messages, tree) = {
        let mut data = state.data.lock().unwrap().clone();
        let conv = data
            .find_conversation_mut(&conversation_id)
            .ok_or("conversation_not_found")?;
        conv.messages.truncate(keep_count);
        conv.messages.push(user_message);
        let mut segments = segments.into_inner().unwrap();
        if let Some(turn) = &agent_turn { for segment in &mut segments { turn.stamp(segment); } } // v3:agents
        conv.messages.extend(segments);
        if !reply.trim().is_empty() || !turn_activity.is_empty() {
            let mut message = ChatMessage { mentions:vec![], author: None, profile_version: None, role:"assistant".into(),content:reply.clone(),attachments:vec![],feedback:None,activity:turn_activity,created_at:Some(data::now_millis()),pastes:vec![] };
            if let Some(turn) = &agent_turn { turn.stamp(&mut message); } // v3:agents
            conv.messages.push(message);
        }
        if let (Some(event),Some(last))=(super_agents::sessions::usage_event(&usage),conv.messages.last_mut()) { last.activity.push(event); }
        if super_agents::sessions::is_direct(conv) { super_agents::sessions::close_if_full(&mut conv.messages); }
        conv.updated_at = data::now_millis();
        if usage.total_tokens > 0 && mentioned.is_empty() { conv.context_tokens = usage.total_tokens; }
        conv.usage.add(&usage);
        (conv.messages.clone(), data.clone())
    };

    let mut tree=tree;
    let conversation=tree.find_conversation(&conversation_id).ok_or("conversation_not_found")?.clone();
    let saved=state.store.save_conversation(&uid,&conversation,&tree)?;
    if let Some(agent) = conversation_id.strip_suffix("-direct") { super_agents::runtime::emit_agents(&app, &[agent]); }
    if let Some(cached)=tree.find_conversation_mut(&conversation_id) { *cached=saved; }
    let tree=state.store.refreshed(&uid,&tree)?;
    *state.data.lock().unwrap() = tree.clone();
    if let Some(turn) = agent_turn { if cancelled { turn.cancel(&usage); } else { turn.finish(&usage, &reply); } } // v3:agents

    if let Some(error)=deferred_error {return Err(error);}
    Ok(ChatResponse {
        content: reply,
        final_content: final_content.into_inner().unwrap(),
        usage,
        messages,
        data: tree,
        cancelled,
    })
}

fn prepare_title_job(conversation:&mut data::Conversation,message:&ChatMessage,model:&str)->(bool,Option<data::Conversation>) {
    let mut changed=false;
    if conversation.messages.is_empty() {
        if conversation.model.is_none() {
            conversation.model=Some(model.into());changed=true;
        }
        // A failed first turn still has no saved messages; never reset an already claimed title.
        if conversation.title_state.is_none() {
            conversation.title=first_title(&message.content,&message.attachments);
            conversation.title_state=Some("pending".into());changed=true;
        }
    }
    let job=if conversation.title_state.as_deref()==Some("pending") {
        let first=conversation.messages.iter().chain(std::iter::once(message))
            .find(|item|item.role=="user" && !llm::title_text(&item.content,&item.attachments).is_empty())
            .cloned();
        first.map(|first| {
            let title=first_title(&first.content,&first.attachments);
            if conversation.title!=title {conversation.title=title;changed=true;}
            let mut job=conversation.clone();
            job.messages=vec![first];
            job
        })
    } else {None};
    (changed,job)
}

#[cfg(test)]
mod title_tests {
    use super::*;

    #[test]
    fn title_job_uses_image_comments_without_message_text() {
        let message:ChatMessage=serde_json::from_value(serde_json::json!({
            "role":"user","content":" ","attachments":[
                {"name":"overview.png","mime_type":"image/png","data":"image-not-sent-to-title"},
                {"name":"detail.png","mime_type":"image/png","data":"image-not-sent-to-title","annotation":{
                    "version":1,"source":"image","width":200,"height":100,
                    "comments":[{"id":"c1","x":0.5,"y":0.5,"text":" Rimuovi l'icona filtri "}]
                }}
            ]
        })).unwrap();
        let mut conversation:data::Conversation=serde_json::from_value(serde_json::json!({
            "id":"chat","title":"Chat","created_at":1,"updated_at":1,"context_tokens":0
        })).unwrap();
        let (changed,job)=prepare_title_job(&mut conversation,&message,"selected-model");
        assert!(changed);assert!(conversation.messages.is_empty());
        assert_eq!(conversation.title,"Rimuovi l'icona filtri");
        assert_eq!(job.unwrap().messages[0].attachments.len(),2);
    }

    #[test]
    fn title_job_uses_the_first_message_without_saving_an_unfinished_turn() {
        for input in [
            serde_json::json!({"role":"user","content":"  Analizza il progetto\n e proponi miglioramenti  "}),
            serde_json::json!({"role":"user","content":"Semplifica il diagramma","attachments":[{"name":"diagramma.png","mime_type":"image/png"}]}),
        ] {
            let message:ChatMessage=serde_json::from_value(input).unwrap();
            let mut conversation:data::Conversation=serde_json::from_value(serde_json::json!({
                "id":"chat","title":"Chat","created_at":1,"updated_at":1,"context_tokens":0
            })).unwrap();
            let (changed,job)=prepare_title_job(&mut conversation,&message,"selected-model");
            assert!(changed);
            assert_eq!(conversation.title,first_title(&message.content,&message.attachments));
            assert_eq!(conversation.title_state.as_deref(),Some("pending"));
            assert_eq!(conversation.model.as_deref(),Some("selected-model"));
            assert!(conversation.messages.is_empty());
            let job=job.unwrap();
            assert_eq!(job.messages.len(),1);
            assert_eq!(serde_json::to_value(&job.messages[0]).unwrap(),serde_json::to_value(&message).unwrap());
        }
    }

    #[test]
    fn title_job_waits_for_a_task_instead_of_using_filenames() {
        let image:ChatMessage=serde_json::from_value(serde_json::json!({
            "role":"user","content":"","attachments":[{"name":"private-project-screenshot.png","data":"image-data","mime_type":"image/png"}]
        })).unwrap();
        let mut conversation:data::Conversation=serde_json::from_value(serde_json::json!({
            "id":"chat","title":"Chat","created_at":1,"updated_at":1,"context_tokens":0
        })).unwrap();
        let (changed,job)=prepare_title_job(&mut conversation,&image,"selected-model");
        assert!(changed);assert!(job.is_none());assert_eq!(conversation.title,"Chat");
        assert_eq!(conversation.title_state.as_deref(),Some("pending"));
        conversation.messages.push(image);
        conversation.messages.push(serde_json::from_value(serde_json::json!({
            "role":"assistant","content":"Image description unavailable"
        })).unwrap());
        let task:ChatMessage=serde_json::from_value(serde_json::json!({
            "role":"user","content":"Rimuovi l'icona filtri"
        })).unwrap();
        let (changed,job)=prepare_title_job(&mut conversation,&task,"selected-model");
        assert!(changed);assert_eq!(conversation.title,"Rimuovi l'icona filtri");
        let job=job.unwrap();
        assert_eq!(job.messages.len(),1);assert_eq!(job.messages[0].content,task.content);
        assert_eq!(conversation.messages.len(),2);
    }

    #[test]
    fn title_job_does_not_restart_after_a_failed_turn_or_rename_old_chats() {
        let message:ChatMessage=serde_json::from_value(serde_json::json!({"role":"user","content":"Retry"})).unwrap();
        for status in ["generating","generated","failed","manual"] {
            let mut conversation:data::Conversation=serde_json::from_value(serde_json::json!({
                "id":"chat","title":"Preserved","title_state":status,"model":"selected-model",
                "messages":[],"created_at":1,"updated_at":1,"context_tokens":0
            })).unwrap();
            let (changed,job)=prepare_title_job(&mut conversation,&message,"selected-model");
            assert!(!changed);assert!(job.is_none());
            assert_eq!(conversation.title,"Preserved");
            assert_eq!(conversation.title_state.as_deref(),Some(status));
        }
        let mut old:data::Conversation=serde_json::from_value(serde_json::json!({
            "id":"old","title":"Existing chat","messages":[{"role":"user","content":"Original"}],
            "created_at":1,"updated_at":1,"context_tokens":0
        })).unwrap();
        let (changed,job)=prepare_title_job(&mut old,&message,"selected-model");
        assert!(!changed);assert!(job.is_none());assert_eq!(old.title,"Existing chat");
    }
}

async fn change_auto_title(app:&tauri::AppHandle,owner:&str,conversation:&data::Conversation,
    expected_state:&str,title:&str,status:&str)->Result<bool,String> {
    let state=app.state::<AppState>();
    let _account=state.account_lock.lock().await;
    if state.firestore.uid().as_deref()!=Some(owner) {return Ok(false);}
    let _save=state.history_save_lock.lock().await;
    if !state.store.update_auto_title(owner,&conversation.id,&conversation.title,expected_state,title,status)? {return Ok(false);}
    if let Some(cached)=state.data.lock().unwrap().find_conversation_mut(&conversation.id) {
        cached.title=title.into();cached.title_state=Some(status.into());
    }
    let _=app.emit("conversation-title-updated",serde_json::json!({"conversation_id":conversation.id,
        "title":title,"title_state":status,"owner":owner,"email":state.config.lock().unwrap().firebase_email}));
    Ok(true)
}

async fn generate_chat_title(app:&tauri::AppHandle,owner:&str,conversation:&data::Conversation)->Result<(),String> {
    let state=app.state::<AppState>();
    let auth=firebase_auth(&state)?;
    if state.firestore.uid().as_deref()!=Some(owner) {return Ok(());}
    let user=load_user_cached(&state,&auth,owner).await?;
    let model=conversation.model.as_ref().unwrap_or(&user.active_model);
    let config=user.models.get(model).ok_or("model_not_found")?;
    let key=user.model_key(config);
    let billing = usage::Recorder::new(app,owner,Some(&conversation.id),None)?;
    if !change_auto_title(app,owner,conversation,"pending",&conversation.title,"generating").await? {return Ok(());}
    let prompt=conversation.messages.iter().find(|message|message.role=="user")
        .map(|message|llm::title_text(&message.content,&message.attachments)).unwrap_or_default();
    match llm::conversation_title(&state.client,&config.base_url,&config.model,key,&prompt,Some(&billing)).await {
        Ok(title)=>{change_auto_title(app,owner,conversation,"generating",&title,"generated").await?;Ok(())},
        Err(error)=>{
            change_auto_title(app,owner,conversation,"generating",&conversation.title,"failed").await?;
            Err(error)
        }
    }
}

/// Reports which chat the UI is showing. The window focus is checked when a
/// notification is about to be sent, so minimize/tray/blur still notify.
#[tauri::command(rename_all = "snake_case")]
fn set_viewing_chat(state: tauri::State<'_, AppState>, conversation_id: Option<String>) {
    *state.viewing_chat.lock().unwrap() = conversation_id.filter(|id| data::valid_id(id).is_ok());
}

pub(crate) async fn project_skill_catalog(app:&tauri::AppHandle, uid:&str, project_id:&str)->Result<serde_json::Value,String> {
    let context=skill_context(app,uid,Some(project_id))?;
    tauri::async_runtime::spawn_blocking(move||context.catalog(false)).await.map_err(|error|error.to_string())?
}

fn skill_context(app:&tauri::AppHandle,uid:&str,project_id:Option<&str>)->Result<skills::Context,String> {
    let state=app.state::<AppState>();
    if state.firestore.uid().as_deref()!=Some(uid){return Err("login_required".into());}
    let execution=permissions::Execution{app:app.clone(),owner:uid.into(),project:project_id.unwrap_or("").into(),conversation:String::new(),turn_id:String::new(),intent:String::new(),agent_id:None,cancellation:None,super_agent:None};
    let files=if let Some(project_id)=project_id {
        let tree=state.data.lock().unwrap();
        let project=tree.projects.iter().find(|project|project.id==project_id).ok_or("project_not_found")?;
        let grants=state.folder_access.lock().unwrap().paths(uid,project_id);
        Some(project_files::ProjectFiles{name:project.name.clone(),roots:project.source_folders.iter().filter(|path|grants.contains(path)).map(PathBuf::from).collect(),unavailable:vec![],execution:Some(execution.clone())})
    } else {None};
    Ok(skills::Context::new(files.as_ref(),Some(&execution)))
}

#[tauri::command(rename_all = "snake_case")]
async fn project_skills(app:tauri::AppHandle,state:tauri::State<'_,AppState>,project_id:Option<String>,include_disabled:Option<bool>)->Result<serde_json::Value,String>{
    let uid=state.firestore.uid().ok_or("login_required")?;
    let context=skill_context(&app,&uid,project_id.as_deref())?;
    tauri::async_runtime::spawn_blocking(move||context.catalog(include_disabled.unwrap_or(false))).await.map_err(|e|e.to_string())?
}

/// The folders of a project this device may read: linked by the project and consented to here.
fn readable_roots(state:&AppState,uid:&str,project_id:&str)->Result<Vec<PathBuf>,String> {
    let tree=state.data.lock().unwrap();
    let project=tree.projects.iter().find(|project|project.id==project_id).ok_or("project_not_found")?;
    let grants=state.folder_access.lock().unwrap().paths(uid,project_id);
    Ok(project.source_folders.iter().filter(|path|grants.contains(path)).map(PathBuf::from).collect())
}

/// Autosuggest for `@` in the composer: files of the authorized folders matching `query`.
#[tauri::command(rename_all = "snake_case")]
async fn search_project_paths(state:tauri::State<'_,AppState>,project_id:String,query:String)->Result<serde_json::Value,String>{
    let uid=state.firestore.uid().ok_or("login_required")?;
    let roots=readable_roots(&state,&uid,&project_id)?;
    if roots.is_empty() {return Ok(serde_json::json!({"files":[],"truncated":false,"no_folders":true}));}
    let query=query.chars().take(200).collect::<String>();
    tauri::async_runtime::spawn_blocking(move||mentions::search(&roots,&query)).await.map_err(|e|e.to_string())
}

/// Read-only preview for the side panel; refuses anything outside the project's authorized folders.
#[tauri::command(rename_all = "snake_case")]
async fn preview_project_path(state:tauri::State<'_,AppState>,project_id:String,path:String)->Result<serde_json::Value,String>{
    let uid=state.firestore.uid().ok_or("login_required")?;
    let roots=readable_roots(&state,&uid,&project_id)?;
    tauri::async_runtime::spawn_blocking(move||mentions::preview(&roots,&path)).await.map_err(|e|e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn save_project_markdown(webview:tauri::Webview,state:tauri::State<'_,AppState>,project_id:String,path:String,previous:String,content:String)->Result<(),String>{
    if webview.label() != "main" {return Err("browser_forbidden".into());}
    let _account=state.account_lock.lock().await;
    let uid=state.firestore.uid().ok_or("login_required")?;
    let roots=readable_roots(&state,&uid,&project_id)?;
    tauri::async_runtime::spawn_blocking(move||mentions::save_markdown(&roots,&path,&previous,&content)).await.map_err(|e|e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn set_skill_enabled(app:tauri::AppHandle,state:tauri::State<'_,AppState>,project_id:Option<String>,id:String,enabled:bool)->Result<(),String>{
    let _account=state.account_lock.lock().await;
    let uid=state.firestore.uid().ok_or("login_required")?;
    skill_context(&app,&uid,project_id.as_deref())?.set_enabled(&id,enabled)
}

#[tauri::command(rename_all = "snake_case")]
async fn search_skills(state:tauri::State<'_,AppState>,query:String)->Result<serde_json::Value,String>{
    let uid=state.firestore.uid().ok_or("login_required")?;
    let result=skills::search(&query).await?;
    if state.firestore.uid().as_deref()!=Some(&uid) {return Err("login_required".into());}
    Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
async fn install_skill(app:tauri::AppHandle,state:tauri::State<'_,AppState>,source:String,name:String)->Result<(),String>{
    static INSTALL:tokio::sync::Mutex<()>=tokio::sync::Mutex::const_new(());
    let _install=INSTALL.try_lock().map_err(|_|"A skill installation is already running")?;
    let uid=state.firestore.uid().ok_or("login_required")?;
    let context=skill_context(&app,&uid,None)?;
    if context.catalog(true)?["skills"].as_array().unwrap().iter().any(|s|s["name"]==name) {return Err("Skill already installed; refresh the list".into());}
    skills::install(&source,&name).await?;
    let context=skill_context(&app,&uid,None)?;
    let catalog=context.catalog(true)?;
    let installed=catalog["skills"].as_array().unwrap().iter().find(|s|s["name"]==name)
        .ok_or("Installer finished but the skill was not discovered. Refresh and check its SKILL.md.")?;
    context.set_enabled(installed["id"].as_str().ok_or("Invalid installed skill id")?,true)?;
    Ok(())
}

/// Hands a message to the running turn of a chat; it reads it before its next request.
fn queue_guidance(app:&tauri::AppHandle, state:&AppState, owner:&str, conversation_id:&str, message:ChatMessage) -> Result<String,String> {
    // Every client (this window, remote desktops, mobile) shows unread guidance until it is read or withdrawn.
    state.chat_runs.steer(owner,conversation_id,message,|item|{
        let Ok(mut event)=serde_json::to_value(&item.message) else {return};
        event["id"]=serde_json::json!(item.id);
        let _=app.emit("chat-progress",serde_json::json!({"conversation_id":conversation_id,"kind":"__guidance_queued","text":event.to_string()}));
    })
}

#[tauri::command(rename_all = "snake_case")]
fn steer_chat(app:tauri::AppHandle, state: tauri::State<'_, AppState>, conversation_id:String, content:String, attachments:Option<Vec<Attachment>>, pastes:Option<serde_json::Value>) -> Result<serde_json::Value,String> {
    let owner=state.firestore.uid().ok_or("login_required")?;
    let content=clean(&content);
    let pastes=llm::valid_pastes(&content,llm::parse_pastes(pastes));
    let message=ChatMessage{mentions:vec![], author:None,profile_version:None,role:"user".into(),content,attachments:attachments.unwrap_or_default(),feedback:None,activity:vec![],created_at:Some(data::now_millis()),pastes};
    let id=queue_guidance(&app,&state,&owner,&conversation_id,message)?;
    Ok(serde_json::json!({"id":id}))
}

#[tauri::command(rename_all = "snake_case")]
fn withdraw_guidance(app:tauri::AppHandle, state: tauri::State<'_, AppState>, conversation_id:String, guidance_id:String) -> Result<ChatMessage,String> {
    let owner=state.firestore.uid().ok_or("login_required")?;
    let message=state.chat_runs.withdraw(&owner,&conversation_id,&guidance_id)?;
    let _=app.emit("chat-progress",serde_json::json!({"conversation_id":conversation_id,"kind":"__guidance_withdrawn","text":serde_json::json!({"id":guidance_id}).to_string()}));
    Ok(message)
}

#[tauri::command(rename_all = "snake_case")]
fn stop_chat(state: tauri::State<'_, AppState>, conversation_id: String) -> Result<(), String> {
    let owner = state.firestore.uid().ok_or("login_required")?;
    state.chat_runs.stop(&owner, &conversation_id)
}

#[tauri::command]
fn open_external_url(app:tauri::AppHandle, url:String) -> Result<(),String> {
    let parsed = reqwest::Url::parse(&url).map_err(|e| e.to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") { return Err("unsupported URL".into()); }
    app.opener().open_url(parsed.as_str(), None::<&str>).map_err(|e| e.to_string())
}

/// Paths come from model output: network (UNC) paths are refused so Explorer never contacts another host.
fn revealable_path(path:&str) -> Result<std::path::PathBuf,String> {
    let candidate = std::path::PathBuf::from(path);
    if path.starts_with(r"\\") || path.starts_with("//") || path.contains('\0') || !candidate.is_absolute() { return Err("invalid_path".into()); }
    if !candidate.exists() { return Err("file_unavailable".into()); }
    Ok(candidate)
}

#[tauri::command]
fn reveal_local_path(app:tauri::AppHandle, path:String) -> Result<(),String> {
    app.opener().reveal_item_in_dir(revealable_path(&path)?).map_err(|e| e.to_string())
}

#[cfg(test)]
mod reveal_path_tests {
    #[test]
    fn only_existing_absolute_local_paths_are_revealed() {
        let file = std::env::temp_dir().join("aurachat-reveal-fixture.txt");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(super::revealable_path(file.to_str().unwrap()).unwrap(), file);
        assert_eq!(super::revealable_path(file.with_extension("missing").to_str().unwrap()).unwrap_err(), "file_unavailable");
        for path in [r"\\server\share\f.txt", "//server/share/f.txt", "relative.txt", r"\\?\UNC\server\share\f.txt"] {
            assert_eq!(super::revealable_path(path).unwrap_err(), "invalid_path", "{path}");
        }
        let _ = std::fs::remove_file(file);
    }
}

/// Images and small UTF-8 files are stored in the chat; anything else (binary, too large, or past
/// the text limits) becomes a link to its absolute path that the model reads itself.
fn picked_attachment(path: &std::path::Path, bytes: Vec<u8>, texts: &mut (usize, usize)) -> Result<Attachment, String> {
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    const MAX_PICKED_IMAGE: usize = 20 << 20;
    const IMAGES: [&str; 5] = ["png","jpg","jpeg","gif","webp"];
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("invalid_attachments")?.to_string();
    if let Some(mime) = llm::image_mime(&bytes) {
        if bytes.len() > MAX_PICKED_IMAGE { return Err("image_too_large".into()); }
        return Ok(Attachment::image(name, mime, BASE64.encode(&bytes)));
    }
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| IMAGES.contains(&e.to_ascii_lowercase().as_str())) { return Err("image_unreadable".into()); }
    if bytes.len() <= 131072 && texts.0 < 4 && texts.1 + bytes.len() <= 262144 && !bytes.contains(&0) {
        if let Ok(text) = String::from_utf8(bytes) {
            *texts = (texts.0 + 1, texts.1 + text.len());
            return Ok(Attachment::text(name, text));
        }
    }
    let link = path.to_str().ok_or("invalid_attachments")?;
    if !llm::valid_link_path(link) { return Err("invalid_attachments".into()); }
    Ok(Attachment::linked(name, link))
}

fn picked_video(path: &std::path::Path, bytes: &[u8]) -> Result<serde_json::Value, String> {
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    if bytes.is_empty() {return Err("video_unreadable".into());}
    if bytes.len() > videos::MAX_SOURCE {return Err("video_too_large".into());}
    let mime = videos::mime(path).ok_or("video_unreadable")?;
    let name = path.file_name().and_then(|name|name.to_str()).ok_or("invalid_attachments")?;
    let link = Attachment::linked(name,path.to_str().ok_or("invalid_attachments")?);
    llm::validate_attachments(std::slice::from_ref(&link))?;
    // Only the picker response carries video bytes; the UI sends decoded sheets, never this payload.
    Ok(serde_json::json!({"name":name,"path":link.path,"video_mime":mime,"video_data":BASE64.encode(bytes)}))
}

/// Picked media is returned as-is; the UI decodes it locally before sending.
#[tauri::command]
async fn choose_chat_files(window:tauri::Window, state:tauri::State<'_,AppState>) -> Result<Vec<serde_json::Value>,String> {
    const MAX_PICKED_IMAGE: usize = 20 << 20;
    const IMAGES: [&str; 5] = ["png","jpg","jpeg","gif","webp"];
    const TEXTS: [&str; 14] = ["txt","md","json","csv","log","js","ts","rs","py","html","css","toml","yaml","yml"];
    let directory=state.config_dir.join("videos");
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Read;
        let both = TEXTS.iter().chain(IMAGES.iter()).copied().collect::<Vec<_>>();
        let paths = window.dialog().file().set_parent(&window)
            .add_filter("All files", &["*"])
            .add_filter("Text and images", &both)
            .add_filter("Images", &IMAGES)
            .add_filter("Videos", &["mp4","m4v","mov","webm","mkv","avi","ogv"])
            .add_filter("Text files", &TEXTS)
            .blocking_pick_files().unwrap_or_default();
        let mut files = Vec::new();
        let mut videos = Vec::new();
        let mut video_bytes = 0;
        let mut texts = (0, 0);
        for path in paths {
            let path = path.into_path().map_err(|e| e.to_string())?;
            let mut file = std::fs::File::open(&path).map_err(|e|e.to_string())?;
            let mut bytes = Vec::new();
            if videos::mime(&path).is_some() {
                let size = file.metadata().map_err(|e|e.to_string())?.len();
                if size > videos::MAX_SOURCE.saturating_sub(video_bytes) as u64 {return Err("video_too_large".into());}
                file.by_ref().take(videos::MAX_SOURCE.saturating_sub(video_bytes) as u64 + 1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
                video_bytes += bytes.len();
                if video_bytes > videos::MAX_SOURCE {return Err("video_too_large".into());}
                let mut video=picked_video(&path,&bytes)?;
                video["video_id"]=videos::store(&directory,&bytes)?.into();
                videos.push(video);continue;
            }
            file.take(MAX_PICKED_IMAGE as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            files.push(picked_attachment(&path, bytes, &mut texts)?);
        }
        let images = files.iter().filter(|file| file.is_image()).count();
        let linked = files.iter().filter(|file| file.is_linked()).count();
        if images > llm::MAX_IMAGES || linked + videos.len() > llm::MAX_LINKED_FILES { return Err("invalid_attachments".into()); }
        llm::validate_attachments(&files.iter().filter(|file| !file.is_image()).cloned().collect::<Vec<_>>())?;
        let mut result=files.into_iter().map(serde_json::to_value).collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
        result.extend(videos);Ok(result)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn read_chat_video(state:tauri::State<'_,AppState>, id:String) -> Result<String,String> {
    let directory=state.config_dir.join("videos");
    tauri::async_runtime::spawn_blocking(move || {
        use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
        videos::read(&directory,&id).map(|bytes|BASE64.encode(bytes))
    }).await.map_err(|e|e.to_string())?
}

#[cfg(test)]
mod video_attachment_tests {
    use super::*;
    #[test]
    fn picked_video_is_transient_and_never_a_provider_attachment() {
        let path=std::env::temp_dir().join("clip.mp4");
        let picked=picked_video(&path,b"fixture bytes decoded by the browser").unwrap();
        assert_eq!(picked["video_mime"],"video/mp4");
        assert!(picked.get("data").is_none());
        let file:Attachment=serde_json::from_value(picked).unwrap();
        llm::validate_attachments(&[file.clone()]).unwrap();
        assert!(file.is_linked());assert!(!file.is_image());
        assert_eq!(picked_video(&path,b"").unwrap_err(),"video_unreadable");
        assert_eq!(videos::mime(&path.with_extension("WEBM")),Some("video/webm"));
        assert_eq!(videos::mime(&path.with_extension("wav")),None);
    }
}

#[tauri::command(rename_all = "snake_case")]
async fn choose_project_folder(window: tauri::Window, state: tauri::State<'_, AppState>, project_id: String, lang: String) -> Result<Option<String>, String> {
    if project_id.trim().is_empty() { return Err("project id required".into()); }
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let selected = tauri::async_runtime::spawn_blocking(move || -> Result<Option<String>, String> {
        let selected = window.dialog().file().set_parent(&window)
            .set_title(if lang == "it" { "Scegli la cartella di lavoro" } else { "Choose the working folder" })
            .blocking_pick_folder();
        let Some(selected) = selected else { return Ok(None); };
        let path = selected.into_path().map_err(|e| e.to_string())?;
        let path = folder_access::canonical_folder(&path)?;
        let (message, allow, deny) = if lang == "it" {
            (format!("Consenti ad AuraChat di leggere i file in questa cartella e nelle sottocartelle?\n\n{path}\n\nIl consenso vale solo per questo progetto e questo dispositivo. I file pertinenti alle tue richieste potranno essere inviati al modello configurato. Scrittura ed esecuzione richiederanno permessi separati."), "Consenti lettura", "Non consentire")
        } else {
            (format!("Allow AuraChat to read files in this folder and its subfolders?\n\n{path}\n\nPermission applies only to this project on this device. Files relevant to your requests may be sent to the configured model. Writing and execution require separate permissions."), "Allow reading", "Don't allow")
        };
        let allowed = window.dialog().message(message).title("AuraChat")
            .buttons(MessageDialogButtons::OkCancelCustom(allow.into(), deny.into())).blocking_show();
        if !allowed { return Ok(None); }
        std::fs::read_dir(&path).map_err(|e| format!("folder access: {e}"))?;
        Ok(Some(path))
    }).await.map_err(|e| e.to_string())??;
    if let Some(path) = &selected {
        let mut grants = state.folder_access.lock().unwrap();
        grants.grant(&uid, &project_id, path.clone());
        grants.save(&state.config_dir)?;
    }
    Ok(selected)
}

#[tauri::command(rename_all = "snake_case")]
async fn project_folder_access(state: tauri::State<'_, AppState>, project_id: String) -> Result<Vec<String>, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    Ok(state.folder_access.lock().unwrap().paths(&uid, &project_id))
}

#[tauri::command(rename_all = "snake_case")]
async fn project_git(app:tauri::AppHandle, state: tauri::State<'_,AppState>, project_id:String, root:String, action:String,
    paths:Option<Vec<String>>, revision:Option<String>, message:Option<String>, conversation_id:Option<String>) -> Result<serde_json::Value,String> {
    project_git_for_owner(&app,state,project_id,root,action,paths,revision,message,conversation_id,None).await
}

async fn project_git_for_owner(app:&tauri::AppHandle, state: tauri::State<'_,AppState>, project_id:String, root:String, action:String,
    paths:Option<Vec<String>>, revision:Option<String>, message:Option<String>, conversation_id:Option<String>,
    expected_owner:Option<String>) -> Result<serde_json::Value,String> {
    let _account=state.account_lock.lock().await;
    let auth=firebase_auth(&state)?;
    let uid=ensure_uid(&state,&auth).await?;
    if expected_owner.as_ref().is_some_and(|owner|owner!=&uid) {return Err("account_changed".into());}
    let folders={
        let tree=state.data.lock().unwrap();
        let project=tree.projects.iter().find(|p|p.id==project_id).ok_or("project_not_found")?;
        let grants=state.folder_access.lock().unwrap().paths(&uid,&project_id);
        let folders=project.source_folders.iter().filter(|folder|grants.contains(folder)).cloned().collect::<Vec<_>>();
        if folders.is_empty() {return Err("folder_permission_required".into());}
        if matches!(action.as_str(),"stage"|"unstage"|"discard_preview"|"discard"|"commit"|"push") && !state.running_chats.lock().unwrap().is_empty() {
            return Err("Wait for running conversations to finish before staging, discarding, committing or pushing.".into());
        }
        if let Some(id)=&conversation_id {
            if !project.conversations.iter().any(|c|&c.id==id) {return Err("conversation_not_found".into());}
        }
        folders
    };
    let paths=paths.unwrap_or_default();
    let revision=revision.unwrap_or_default();
    let message=message.unwrap_or_default();
    let generate=action=="generate";
    let read_only=matches!(action.as_str(),"status"|"discover");
    // Polling a local repository must not hold up unrelated account/chat operations.
    if read_only {drop(_account);}
    let root=PathBuf::from(root);
    let result=tauri::async_runtime::spawn_blocking(move||{
        if action=="discover" {return git::discover(&folders);}
        let root=git::authorized_root(&root,&folders)?;
        match action.as_str() {
        "status"=>git::status(&root),
        "stage"=>git::stage(&root,&paths,&revision,false),
        "unstage"=>git::stage(&root,&paths,&revision,true),
        "discard_preview"=>git::discard_preview(&root,&paths,&revision),
        "discard"=>git::discard(&root,&paths,&revision),
        "preview"|"generate"=>git::preview(&root),
        "commit"=>git::commit(&root,&revision,&message),
        "push_preview"=>git::push_preview(&root),
        "push"=>git::push(&root,&revision),
        _=>Err("Unsupported Git action.".into()),
        }
    }).await.map_err(|e|e.to_string())??;
    if state.firestore.uid().as_deref()!=Some(uid.as_str()) {return Err("account_changed".into());}
    if !generate {return Ok(result);}
    let user=load_user_cached(&state,&auth,&uid).await?;
    let context=match conversation_id.as_ref() {
        Some(id)=>state.data.lock().unwrap().find_conversation(id).map(|c|llm::conversation_context(&c.messages,4000)),
        None=>None,
    };
    let billing=usage::Recorder::new(app,&uid,conversation_id.as_deref(),None)?.in_project(project_id);
    let model_id=conversation_id.and_then(|id|state.data.lock().unwrap().find_conversation(&id).and_then(|c|c.model.clone())).unwrap_or_else(||user.active_model.clone());
    let model=user.models.get(&model_id).ok_or("model_not_found")?;
    if user.model_key(model).is_empty() {return Err("no_api_key".into());}
    let message=llm::commit_message(&state.client,&model.base_url,&model.model,user.model_key(model),result["diff"].as_str().ok_or("Invalid Git preview.")?,context.as_deref(),Some(&billing)).await?;
    let mut result=result;result["message"]=serde_json::json!(message);Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
async fn project_permission_mode(state: tauri::State<'_, AppState>, project_id: String, mode: Option<permissions::Mode>) -> Result<permissions::Mode, String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let chats = project_id == permissions::CHAT_KEY;
    if !chats && !state.data.lock().unwrap().projects.iter().any(|p|p.id == project_id) { return Err("project_not_found".into()); }
    let db = account_db(&state, &uid)?;
    let mut permissions = state.permissions.lock().unwrap();
    if let Some(mode) = mode {
        let tree = state.data.lock().unwrap();
        let running = state.running_chats.lock().unwrap();
        let busy = if chats { tree.conversations.iter().any(|c|running.contains(&c.id)) } else { tree.projects.iter().find(|p|p.id == project_id).is_some_and(|p|p.conversations.iter().any(|c|running.contains(&c.id))) };
        if busy { return Err("permissions_in_use".into()); }
        permissions.set(&db, &uid, &project_id, mode)?;
    }
    Ok(permissions.get(&uid, &project_id))
}

#[tauri::command(rename_all = "snake_case")]
fn list_approvals(state:tauri::State<'_,AppState>, approvals:tauri::State<'_,approvals::Approvals>, conversation_id:String)->Result<Vec<approvals::Snapshot>,String>{
    let owner=state.firestore.uid().ok_or("login_required")?;Ok(approvals.list(&owner,&conversation_id))
}
#[tauri::command(rename_all = "snake_case")]
fn resolve_approval(state:tauri::State<'_,AppState>, approvals:tauri::State<'_,approvals::Approvals>, conversation_id:String,id:String,allow:bool,scope:Option<approvals::Scope>)->Result<(),String>{
    let owner=state.firestore.uid().ok_or("login_required")?;approvals.resolve(&owner,&conversation_id,&id,allow,scope.unwrap_or_default())
}
#[tauri::command(rename_all = "snake_case")]
fn list_questions(state:tauri::State<'_,AppState>, questions:tauri::State<'_,questions::Questions>,conversation_id:String)->Result<Vec<questions::Snapshot>,String>{
    let owner=state.firestore.uid().ok_or("login_required")?;Ok(questions.list(&owner,&conversation_id))
}
#[tauri::command(rename_all = "snake_case")]
fn answer_question(app:tauri::AppHandle,state:tauri::State<'_,AppState>,questions:tauri::State<'_,questions::Questions>,conversation_id:String,id:String,answer:questions::Answer)->Result<(),String>{
    let owner=state.firestore.uid().ok_or("login_required")?;
    let snapshot=questions.resolve(&owner,&conversation_id,&id,answer)?;
    app.emit("question-activity",snapshot).map_err(|error|error.to_string())
}
#[tauri::command(rename_all = "snake_case")]
async fn stop_subagent(state:tauri::State<'_,AppState>, agents:tauri::State<'_,agent_runs::AgentRuns>, shells:tauri::State<'_,std::sync::Arc<managed_shells::Shells>>,conversation_id:String,id:String)->Result<(),String>{
    let owner=state.firestore.uid().ok_or("login_required")?;agents.stop(&owner,&conversation_id,&id)?;
    let shells=shells.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {for shell in shells.list(&owner,&conversation_id).into_iter().filter(|s|s.agent_id.as_deref()==Some(&id)&&s.status=="running"){let _=shells.stop(&owner,&conversation_id,&shell.id);}}).await.map_err(|e|e.to_string())?;Ok(())
}

#[tauri::command]
async fn prune_folder_access(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let auth = firebase_auth(&state)?;
    let uid = ensure_uid(&state, &auth).await?;
    let tree = state.data.lock().unwrap().clone();
    let mut grants = state.folder_access.lock().unwrap();
    grants.retain_linked(&uid, &tree);
    grants.save(&state.config_dir)
}

#[tauri::command(rename_all = "snake_case")]
async fn restore_window(window: tauri::Window, state: tauri::State<'_, AppState>, restore_saved: bool) -> Result<(), String> {
    let _save = state.window_save_lock.lock().await;
    let auth = firebase_auth(&state).ok();
    let uid = if restore_saved {
        ensure_uid(&state, auth.as_ref().ok_or("login_required")?).await?
    } else { String::new() };
    if state.window_owner.lock().unwrap().as_ref() == Some(&uid) { return Ok(()); }
    let saved = if restore_saved {
        state.firestore.load_window(&uid, auth.as_ref().unwrap()).await?
    } else { None };
    let monitors = window.available_monitors().map_err(|e| e.to_string())?;
    let target = saved.as_ref().and_then(|g| monitors.iter().find(|m| {
        let a = m.work_area();
        (g.x as i64) >= a.position.x as i64 && (g.x as i64) < a.position.x as i64 + a.size.width as i64
            && (g.y as i64) >= a.position.y as i64 && (g.y as i64) < a.position.y as i64 + a.size.height as i64
    })).cloned().or(window.primary_monitor().map_err(|e| e.to_string())?)
        .ok_or("window: no monitor available")?;
    let area = target.work_area();
    let scale = target.scale_factor();
    let default_width = ((1080.0 * scale) as u32).min(area.size.width);
    let default_height = ((880.0 * scale) as u32).min(area.size.height);
    let geometry = saved.unwrap_or(WindowGeometry {
        x: area.position.x + ((area.size.width - default_width) / 2) as i32,
        y: area.position.y + ((area.size.height - default_height) / 2) as i32,
        width: default_width, height: default_height, maximized: false,
    }).fit(area.position.x, area.position.y, area.size.width, area.size.height, scale);
    state.window_restoring.store(true, Ordering::SeqCst);
    let result = (|| -> tauri::Result<()> {
        window.set_resizable(true)?;
        window.unmaximize()?;
        window.set_min_size(Some(tauri::PhysicalSize::new(((720.0 * scale) as u32).min(area.size.width), ((680.0 * scale) as u32).min(area.size.height))))?;
        window.set_size(tauri::PhysicalSize::new(geometry.width, geometry.height))?;
        window.set_position(tauri::PhysicalPosition::new(geometry.x, geometry.y))?;
        if geometry.maximized { window.maximize()?; }
        Ok(())
    })();
    if result.is_ok() {
        *state.window_geometry.lock().unwrap() = Some(geometry);
        *state.window_owner.lock().unwrap() = Some(uid);
    }
    state.window_restoring.store(false, Ordering::SeqCst);
    result.map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_window_state(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let _save = state.window_save_lock.lock().await;
    if state.window_restoring.load(Ordering::SeqCst) { return Ok(()); }
    let owner = state.window_owner.lock().unwrap().clone();
    let geometry = state.window_geometry.lock().unwrap().clone();
    if let (Some(owner), Some(geometry)) = (owner.filter(|uid| !uid.is_empty()), geometry) {
        let auth = firebase_auth(&state)?;
        let uid = ensure_uid(&state, &auth).await?;
        if uid != owner { return Err("window: account changed".into()); }
        state.firestore.save_window(&uid, &auth, &geometry).await?;
    }
    Ok(())
}

fn capture_window(window: &tauri::Window) {
    let state = window.state::<AppState>();
    if state.window_restoring.load(Ordering::SeqCst) { return; }
    if state.window_owner.lock().unwrap().as_ref().is_none_or(|uid| uid.is_empty()) { return; }
    if window.is_minimized().unwrap_or(true) { return; }
    if let (Ok(position), Ok(size), Ok(maximized)) = (window.outer_position(), window.inner_size(), window.is_maximized()) {
        let mut cached = state.window_geometry.lock().unwrap();
        if let Some(geometry) = cached.as_mut() {
            let before = geometry.clone();
            geometry.capture(position, size, maximized);
            if *geometry != before { let _ = window.emit("window-geometry-changed", ()); }
        }
    }
}

fn show_main_window(app: &tauri::AppHandle) {
    tray_mode::open(app, None);
}

/// "Esci" in the tray menu, or closing the window when it should not stay in the tray.
fn quit_app(app: &tauri::AppHandle) {
    app.state::<AppState>().quitting.store(true, Ordering::SeqCst);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = save_window_state(handle.state::<AppState>()).await {
            eprintln!("Window layout save failed: {error}");
        }
        handle.exit(0);
    });
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let show = MenuItem::with_id(app, "show", "Apri AuraChat", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Esci", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&show, &PredefinedMenuItem::separator(app)?, &quit],
    )?;

    TrayIconBuilder::with_id("main-tray")
        .icon(tray_icon())
        .tooltip("AuraChat")
        .menu(&menu)
        // Il click sinistro apre la finestra, non il menu.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quit" => quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app,_,_| tray_mode::open(app, None)))
        .manage(std::sync::Arc::new(managed_shells::Shells::default()))
        .manage(std::sync::Arc::new(media::Media::default()))
        .manage(approvals::Approvals::default())
        .manage(browser::Browser::default())
        .manage(terminal::Terminals::default())
        .on_page_load(|view, load| {
            if view.label() == "main" && matches!(load.event(), tauri::webview::PageLoadEvent::Started) {
                view.state::<terminal::Terminals>().close_all();
            }
        })
        .manage(mcp_oauth::OAuth::default())
        .manage(questions::Questions::default())
        .manage(agent_runs::AgentRuns::default())
        .manage(updates::Updates::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // macOS defaults to a Launch Agent in ~/Library/LaunchAgents; Windows uses the Run registry key.
        .plugin(tauri_plugin_autostart::Builder::new().arg(dictation::AUTOSTART_ARG).build())
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let config = AppConfig::load(&config_dir);
            let folder_access = FolderAccess::load(&config_dir)?;
            app.manage(AppState {
                speech: std::sync::Arc::new(speech::Speech::new(&config_dir)),
                tts: std::sync::Arc::new(tts::Tts::new(&config_dir)),
                config: Mutex::new(config),
                folder_access: Mutex::new(folder_access),
                reference_access: Mutex::new(permissions::ReferenceAccess::default()),
                permissions: Mutex::new(permissions::Permissions::default()),
                store: store::Store::new(&config_dir),
                config_dir,
                user: Mutex::new(None),
                data: Mutex::new(ChatData::default()),
                data_loaded: AtomicBool::new(false),
                firestore: Firestore::new(),
                client: reqwest::Client::new(),
                quitting: AtomicBool::new(false),
                window_geometry: Mutex::new(None),
                window_owner: Mutex::new(None),
                window_restoring: AtomicBool::new(false),
                window_save_lock: tauri::async_runtime::Mutex::new(()),
                history_save_lock: tauri::async_runtime::Mutex::new(()),
                account_lock: tauri::async_runtime::Mutex::new(()),
                running_chats: Mutex::new(std::collections::HashSet::new()),
                spawned_chats: Mutex::new(std::collections::HashMap::new()),
                chat_runs: chat_runs::ChatRuns::default(),
                viewing_chat: Mutex::new(None),
            });

            if let Some(window) = app.get_window("main") {
                let _ = window.set_icon(app_icon());
            }

            setup_tray(app)?;
            // Without a handler the plugin ignores toast clicks; bring the window back and open the chat.
            let handle=app.handle().clone();
            tauri_plugin_notification::NotificationExt::notification(app.handle()).on_action(move |action| {
                if action.action_id()!="tap" {return;}
                let id=action.notification().and_then(|n|n.extra().get("conversation_id")).and_then(|v|v.as_str()).map(str::to_string);
                let handle=handle.clone();
                // Toast callbacks arrive off the main thread; recreating the window must not.
                let _=handle.clone().run_on_main_thread(move || tray_mode::open(&handle, id.as_deref()));
            })?;
            app.manage(dictation::Dictation::load(&app.state::<AppState>().config_dir));
            dictation::start(app.handle());
            let autostart = app.state::<dictation::Dictation>().prefs().autostart;
            if let Err(error) = dictation::apply_autostart(app.handle(), &autostart) { eprintln!("Login item: {error}"); }
            // Started at login in the tray: the window is released right away and only dictation runs.
            if autostart == "minimized" && dictation::started_at_login() { tray_mode::enter(app.handle()); }
            companion::start(app.handle());
            // v3:agents — Super agent timers (report cadences) and waits of their turns.
            super_agents::start(app.handle().clone());
            chrome::start(app.handle());
            // v3:registry
            registry::start_watcher(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "computer-use" { return; }
            if matches!(event, tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_)) {
                capture_window(window);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" { window.state::<terminal::Terminals>().close_all(); }
                let quitting = window
                    .state::<AppState>()
                    .quitting
                    .load(Ordering::SeqCst);
                if !quitting {
                    // Closing leaves only dictation in the tray unless the user chose to quit on close.
                    api.prevent_close();
                    if window.label() != "main" { let _ = window.hide(); }
                    else if window.state::<dictation::Dictation>().prefs().close_to_tray { tray_mode::close_requested(window); }
                    else { quit_app(window.app_handle()); }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            usage::dashboard_usage,
            mcp::mcp_integrations, mcp::mcp_connect, mcp::mcp_disconnect,
            browser::browser_preferences,
            terminal::terminal_open, terminal::terminal_read, terminal::terminal_write,
            terminal::terminal_resize, terminal::terminal_close,
            updates::check_app_update, updates::finish_update_check, updates::install_app_update,
            get_config,
            get_local_config,
            login,
            save_config,
            save_provider,
            remove_provider,
            provider_balance,
            logout,
            set_model,
            set_conversation_model,
            get_data,
            refresh_data,
            sync_now,
            history_migration_status,
            history_migration_preflight,
            migrate_history_v3,
            rollback_history_preview,
            rollback_history_v3,
            companion::remote_chat_snapshot,
            companion::remote_chat_request,
            companion::remote_chat_receipt,
            companion::remote_chat_inbox,
            get_conversation,
            save_data,
            chat,
            set_viewing_chat,
            project_skills,
            search_project_paths,
            preview_project_path,
            save_project_markdown,
            set_skill_enabled,
            search_skills,
            install_skill,
            stop_chat,
            steer_chat,
            withdraw_guidance,
            get_locale,
            restore_window,
            save_window_state,
            choose_project_folder,
            project_folder_access,
            project_git,
            project_permission_mode,
            list_approvals, resolve_approval, stop_subagent,
            list_questions, answer_question,
            prune_folder_access,
            choose_chat_files,
            read_chat_video,
            open_external_url, reveal_local_path, chrome::chrome_status, chrome::chrome_install
            ,browser::browser_open, browser::browser_bounds, browser::browser_action, browser::browser_share, browser::browser_close, browser::browser_capture, browser::browser_suggest, browser::picker::browser_picker
            ,browser::browser_zoom, browser::browser_find, browser::browser_print, browser::browser_downloads, browser::browser_clear_data, browser::browser_cursor
            ,list_shells, stop_shell
            ,speech_model_status, download_speech_model, cancel_speech_download, remove_speech_model, prepare_speech_model, transcribe_audio, preview_audio
            ,tts_model_status, download_tts_model, cancel_tts_download, remove_tts_model, prepare_tts_model, synthesize_tts
            ,pause_dictation_media, resume_dictation_media
            ,dictation::dictation_prefs, dictation::set_dictation_prefs, dictation::dictation_history, dictation::delete_dictation_entry
            ,dictation::clear_dictation_history, dictation::copy_dictation_text, dictation::preview_dictation_sound, dictation::speech_models, dictation::select_speech_model
            ,tray_mode::minimize_prompt_seen, tray_mode::minimize_choice, tray_mode::take_pending_conversation
            // v3:agents
            ,super_agents::commands::agent_mark_read
            ,super_agents::commands::agents_list, super_agents::commands::agent_get, super_agents::commands::agent_create, super_agents::commands::agent_update, super_agents::commands::agent_set_state, super_agents::commands::agent_delete_preview, super_agents::commands::agent_delete, super_agents::commands::agent_open_chat, super_agents::commands::team_chat_open, super_agents::commands::agent_release_chat, super_agents::commands::agent_close_session, super_agents::commands::agents_org, super_agents::commands::agent_boss_options, super_agents::commands::agent_route, super_agents::commands::agent_profile_versions, super_agents::commands::agent_profile_propose, super_agents::commands::agent_profile_apply, super_agents::commands::agent_profile_reject, super_agents::commands::agent_profile_restore, super_agents::commands::agent_memory_search, super_agents::commands::agent_memory_add, super_agents::commands::agent_memory_forget, super_agents::commands::agent_examples, super_agents::commands::agent_example_add, super_agents::commands::agent_examples_run, super_agents::commands::agent_journal, super_agents::commands::agent_messages, super_agents::commands::agent_mandate_grant, super_agents::commands::agent_mandate_revoke, super_agents::commands::agent_permission_mode, super_agents::commands::set_agent_permission_mode, super_agents::commands::agent_package_get, super_agents::commands::agent_package_apply, super_agents::commands::agent_package_reject, super_agents::commands::clients_list, super_agents::commands::client_create, super_agents::commands::client_update, super_agents::commands::client_delete, super_agents::commands::client_trait_delete, super_agents::commands::client_unlink
            ,super_agents::commands::agent_checks, super_agents::commands::agent_tasks_list, super_agents::commands::agent_task_get, super_agents::commands::agent_task_add, super_agents::commands::agent_task_assign, super_agents::commands::agent_task_complete, super_agents::commands::agent_task_delete, super_agents::commands::agent_task_resume, super_agents::commands::agent_task_anchor
            // v3:grill
            ,grill::grill_nodes, grill::grill_node_update
            // v3:registry
            ,registry::ext_sessions, registry::ext_session_dossier, registry::ext_quotas, registry::ext_registry_rebuild, pm::pm_continue
        ])
        .build(tauri::generate_context!())
        .expect("errore durante l'avvio di AuraChat")
        .run(|app, event| {
            // Destroying the last window keeps the process alive for dictation; only "Esci" quits.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = &event {
                if !app.state::<AppState>().quitting.load(Ordering::SeqCst) { api.prevent_exit(); }
            }
            // macOS: clicking the Dock icon while only dictation runs opens the window again.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { has_visible_windows: false, .. } = &event { tray_mode::open(app, None); }
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<terminal::Terminals>().close_all();
                app.state::<std::sync::Arc<managed_shells::Shells>>().stop_all();
                let media=app.state::<std::sync::Arc<media::Media>>().inner().clone();
                // The window thread is STA; media restoration runs in its own MTA.
                if std::thread::spawn(move||media.restore()).join().is_err() {eprintln!("Dictation media restore thread failed");}
            }
        });
}
