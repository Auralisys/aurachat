//! Tauri commands of Super agents (contracts §4.2). Each one is the user's own action and calls the
//! same services as the model tools (`tools`), with `Actor::User` and `Grant::User`.
use super::agents::{self, direct_id, training_id};
use super::org::Org;
use super::{clients, mandates, memory, messages, packages, profile, runtime, Actor, Ctx, Grant};
use crate::permissions::{Mode, Permissions};
use crate::AppState;
use serde_json::{json, Value};
use tauri::{AppHandle, State};

type Res<T> = Result<T, String>;

fn owner(state: &AppState) -> Res<String> { state.firestore.uid().ok_or_else(|| "login_required".to_string()) }

/// The configured models are checked when the user's settings are loaded.
fn ctx<'a>(state: &'a AppState, owner: &'a str) -> Ctx<'a> {
    let models = state.user.lock().unwrap().as_ref().map(|u| u.models.keys().cloned().collect::<Vec<_>>());
    let cx = Ctx::new(&state.store, owner);
    match models { Some(models) => cx.with_models(models), None => cx }
}

fn changed(app: &AppHandle, ids: &[&str]) { runtime::emit_agents(app, ids); }

/// After chats of agents were created, renamed or removed: cached index and UI.
fn chats_changed(app: &AppHandle, state: &AppState, owner: &str, ids: &[String]) {
    runtime::refresh_cache(state, owner, None);
    for id in ids { runtime::emit_chat(app, owner, id); }
}

fn running(state: &AppState, ids: &[String]) -> bool {
    let running = state.running_chats.lock().unwrap();
    ids.iter().any(|id| running.contains(id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agents_list(state: State<'_, AppState>) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(agents::list)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_get(state: State<'_, AppState>, id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let db = crate::account_db(&state, &owner)?;
    let mut detail = db.read(|c| Ok(agents::detail(c, &id)))??;
    // What applies in every chat of the agent, its own and project ones.
    detail["permission_mode"] = json!(state.permissions.lock().unwrap().get_scope(&owner, &Permissions::agent_scope(&id)));
    detail["phone_watch"] = crate::companion::agent_watch(&id);
    Ok(detail)
}

/// The checks scheduled in one chat, for the card that tells the user what will happen there later.
#[tauri::command(rename_all = "snake_case")]
pub fn agent_checks(state: State<'_, AppState>, conversation_id: String) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    let db = crate::account_db(&state, &owner)?;
    super::checks::pending(&db, &conversation_id)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_tasks_list(state: State<'_, AppState>) -> Res<Vec<Value>> {
    tasks_list(&state, &owner(&state)?)
}

/// The Board's objectives, also read by the phone's Dashboard.
pub(crate) fn tasks_list(state: &AppState, owner: &str) -> Res<Vec<Value>> {
    // What a restart interrupted is «Da fare» already in the first list the screen reads.
    super::board::recover_once(state, owner)?;
    let live = state.running_chats.lock().unwrap().clone();
    crate::account_db(state, owner)?.read(|c| Ok(super::tasks::list(c, &live)))?
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_task_get(state: State<'_, AppState>, id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let live = state.running_chats.lock().unwrap().clone();
    crate::account_db(&state, &owner)?.read(|c| Ok(super::tasks::detail(c, &id, &live)))?
}

fn task_detail(state: &AppState, owner: &str, id: &str) -> Res<Value> {
    let live = state.running_chats.lock().unwrap().clone();
    crate::account_db(state, owner)?.read(|c| Ok(super::tasks::detail(c, id, &live)))?
}

/// «Aggiungi attività»: title required; description, project and agent optional. With an agent it starts as soon as the agent is free.
#[tauri::command(rename_all = "snake_case")]
pub fn agent_task_add(app: AppHandle, state: State<'_, AppState>, title: String, description: Option<String>, project_id: Option<String>, agent_id: Option<String>) -> Res<Value> {
    let owner = owner(&state)?;
    let db = crate::account_db(&state, &owner)?;
    let task = db.write(|tx| super::tasks::add(tx, &Actor::User, &title, description.as_deref().unwrap_or(""), project_id.as_deref(), agent_id.as_deref()))?;
    super::tasks::changed(&app);
    super::board::kick(&app);
    task_detail(&state, &owner, &task.id)
}

/// A task without an agent takes one from its detail; it starts as soon as the agent is free.
#[tauri::command(rename_all = "snake_case")]
pub fn agent_task_assign(app: AppHandle, state: State<'_, AppState>, id: String, agent_id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let db = crate::account_db(&state, &owner)?;
    db.write(|tx| super::tasks::assign(tx, &Actor::User, &id, &agent_id))?;
    super::tasks::changed(&app);
    super::board::kick(&app);
    task_detail(&state, &owner, &id)
}

/// The only way to Completate: the user's click on «Completato» for a delivered objective that needs nothing else.
#[tauri::command(rename_all = "snake_case")]
pub async fn agent_task_complete(app: AppHandle, state: State<'_, AppState>, id: String, revision: i64) -> Res<Value> {
    let owner = owner(&state)?;
    let save = state.history_save_lock.lock().await;
    let db = crate::account_db(&state, &owner)?;
    let task = db.write(|tx| super::tasks::complete(tx, &Actor::User, &id, revision))?;
    drop(save);
    super::tasks::changed(&app);
    changed(&app, &[&task.agent_id]);
    task_detail(&state, &owner, &id)
}

/// «Elimina» of a completed objective, with its delegations, history and the project chats its agent opened for it.
#[tauri::command(rename_all = "snake_case")]
pub async fn agent_task_delete(app: AppHandle, state: State<'_, AppState>, id: String) -> Res<Value> {
    let owner = owner(&state)?;
    super::board::delete(&app, &owner, &id).await?;
    Ok(json!({"deleted": true}))
}

/// «Riprendi» of work that a restart interrupted.
#[tauri::command(rename_all = "snake_case")]
pub async fn agent_task_resume(app: AppHandle, state: State<'_, AppState>, id: String) -> Res<Value> {
    let owner = owner(&state)?;
    super::board::resume(&app, &owner, &id).await?;
    task_detail(&state, &owner, &id)
}

/// «Apri chat» of a delivered objective: the next turn of that chat continues exactly this objective.
#[tauri::command(rename_all = "snake_case")]
pub fn agent_task_anchor(state: State<'_, AppState>, id: String) -> Res<Value> {
    let owner = owner(&state)?;
    crate::account_db(&state, &owner)?.read(|c| Ok(super::tasks::anchor(c, &Actor::User, &id)))?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_create(app: AppHandle, state: State<'_, AppState>, draft: Value, idempotency_key: Option<String>) -> Res<Value> {
    let owner = owner(&state)?;
    let _save = state.history_save_lock.lock().await;
    let agent = agents::create(&ctx(&state, &owner), &Actor::User, &Grant::User, &draft, None, idempotency_key.as_deref())?;
    let id = agent["id"].as_str().unwrap_or_default().to_string();
    chats_changed(&app, &state, &owner, &[direct_id(&id), training_id(&id)]);
    changed(&app, &[&id]);
    Ok(agent)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_update(app: AppHandle, state: State<'_, AppState>, id: String, patch: Value) -> Res<Value> {
    let owner = owner(&state)?;
    let _save = state.history_save_lock.lock().await;
    let agent = agents::update(&ctx(&state, &owner), &Actor::User, &Grant::User, &id, &patch, None)?;
    if patch.get("name").is_some() || patch.get("model").is_some() { chats_changed(&app, &state, &owner, &[direct_id(&id), training_id(&id)]); }
    changed(&app, &[&id]);
    Ok(agent)
}

/// `state` is the agent's new state; the app state is injected by type.
#[tauri::command(rename_all = "snake_case")]
pub fn agent_set_state(app: AppHandle, app_state: State<'_, AppState>, id: String, state: String) -> Res<Value> {
    let owner = owner(&app_state)?;
    let agent = agents::set_state(&ctx(&app_state, &owner), &Actor::User, &Grant::User, &id, &state, None)?;
    runtime::emit_activity(&app, &id, &agent["activity"]);
    changed(&app, &[&id]);
    Ok(agent)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_delete_preview(state: State<'_, AppState>, id: String) -> Res<Value> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(|c| Ok(agents::delete_preview(c, &id)))?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_delete(app: AppHandle, state: State<'_, AppState>, id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let chats = [direct_id(&id), training_id(&id)];
    if running(&state, &chats) { return Err("chat_in_progress".into()); }
    let _save = state.history_save_lock.lock().await;
    if running(&state, &chats) { return Err("chat_in_progress".into()); }
    let db = crate::account_db(&state, &owner)?;
    let result = agents::delete(&ctx(&state, &owner), &Actor::User, &Grant::User, &id, None)?;
    state.permissions.lock().unwrap().remove_scope(&db, &owner, &Permissions::agent_scope(&id))?;
    chats_changed(&app, &state, &owner, &chats);
    let mut ids = vec![id.as_str()];
    ids.extend(result["reassigned"].as_array().into_iter().flatten().filter_map(Value::as_str));
    changed(&app, &ids);
    Ok(result)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_mark_read(app: AppHandle, state: State<'_, AppState>, conversation_id: String, message_count: i64, last_at: Option<i64>) -> Res<bool> {
    let uid = owner(&state)?;
    let updated = crate::account_db(&state, &uid)?.write(|tx| agents::mark_read(tx, &conversation_id, message_count, last_at))?;
    if updated { changed(&app, &[conversation_id.trim_end_matches("-direct")]); }
    Ok(updated)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn agent_open_chat(app: AppHandle, state: State<'_, AppState>, id: String, kind: String) -> Res<String> {
    let owner = owner(&state)?;
    let _save = state.history_save_lock.lock().await;
    let chat = agents::open_chat(&ctx(&state, &owner), &id, &kind)?;
    chats_changed(&app, &state, &owner, &[chat.clone()]);
    changed(&app, &[&id]);
    Ok(chat)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn team_chat_open(app: AppHandle, state: State<'_, AppState>) -> Res<String> {
    let owner = owner(&state)?;
    let _save = state.history_save_lock.lock().await;
    let chat = agents::team_chat(&ctx(&state, &owner))?;
    chats_changed(&app, &state, &owner, &[chat.clone()]);
    Ok(chat)
}

/// The user takes back a project chat an agent follows: it is a plain chat again and the agent's
/// running tasks there end as cancelled (reported to the bosses that delegated them).
#[tauri::command(rename_all = "snake_case")]
pub async fn agent_release_chat(app: AppHandle, state: State<'_, AppState>, conversation_id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let ids = [conversation_id.clone()];
    if running(&state, &ids) { return Err("chat_in_progress".into()); }
    let _save = state.history_save_lock.lock().await;
    if running(&state, &ids) { return Err("chat_in_progress".into()); }
    let agent = super::assign::followed(&state.data.lock().unwrap(), &conversation_id).ok_or("chat_not_followed")?;
    state.store.edit_conversation(&owner, &conversation_id, |c| c.agent_id = None)?;
    let reports = state.store.db(&owner)?.write(|tx| messages::close_tasks(tx, &agent, &conversation_id, "cancelled", "L'utente ha ripreso la chat."))?;
    for sent in reports { messages::deliver_later(&app, &owner, sent); }
    super::review::forget(&owner, &conversation_id);
    chats_changed(&app, &state, &owner, &ids);
    changed(&app, &[&agent]);
    Ok(json!({"conversation_id": conversation_id, "released": agent}))
}

/// The user ends the current session of an agent's direct chat: the next message starts a new one, and the
/// agent gets the earlier sessions as a summary.
#[tauri::command(rename_all = "snake_case")]
pub async fn agent_close_session(app: AppHandle, state: State<'_, AppState>, conversation_id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let ids = [conversation_id.clone()];
    if running(&state, &ids) { return Err("chat_in_progress".into()); }
    let _save = state.history_save_lock.lock().await;
    if running(&state, &ids) { return Err("chat_in_progress".into()); }
    let saved = super::sessions::close(&state.store, &owner, &conversation_id)?;
    let starts = super::sessions::starts(&saved.messages);
    runtime::refresh_cache(&state, &owner, Some(saved));
    runtime::emit_chat(&app, &owner, &conversation_id);
    Ok(json!({"conversation_id": conversation_id, "sessions": starts}))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agents_org(state: State<'_, AppState>) -> Res<Value> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(Org::tree)
}

/// `id` may be unknown (a new agent): every agent is then a possible boss within the depth limit.
#[tauri::command(rename_all = "snake_case")]
pub fn agent_boss_options(state: State<'_, AppState>, id: String) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(|c| Org::load(c).map(|org| org.boss_options(&id)))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_route(state: State<'_, AppState>, from: String, to: String) -> Res<Value> {
    let owner = owner(&state)?;
    let via = state.store.db(&owner)?.read(|c| Org::load(c).map(|org| org.route(&from, &to)))??;
    Ok(json!({"from": from, "to": to, "via": via}))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_profile_versions(state: State<'_, AppState>, id: String) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(|c| profile::versions(c, &id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_profile_propose(app: AppHandle, state: State<'_, AppState>, id: String, changes: Value, source_refs: Option<Value>, idempotency_key: Option<String>) -> Res<Value> {
    let owner = owner(&state)?;
    let version = profile::propose(&ctx(&state, &owner), &Actor::User, &id, &changes, &source_refs.unwrap_or(Value::Null), None, idempotency_key.as_deref())?;
    changed(&app, &[&id]);
    Ok(version)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_profile_apply(app: AppHandle, state: State<'_, AppState>, id: String, version_id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let version = profile::apply(&ctx(&state, &owner), &Actor::User, &Grant::User, &id, &version_id, None)?;
    changed(&app, &[&id]);
    Ok(version)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_profile_reject(app: AppHandle, state: State<'_, AppState>, id: String, version_id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let version = profile::reject(&ctx(&state, &owner), &Actor::User, &Grant::User, &id, &version_id)?;
    changed(&app, &[&id]);
    Ok(version)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_profile_restore(app: AppHandle, state: State<'_, AppState>, id: String, version: i64) -> Res<Value> {
    let owner = owner(&state)?;
    let restored = profile::restore(&ctx(&state, &owner), &Actor::User, &Grant::User, &id, version)?;
    changed(&app, &[&id]);
    Ok(restored)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_memory_search(state: State<'_, AppState>, id: String, query: Option<String>, project_id: Option<String>, limit: Option<i64>) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(|c| memory::search(c, &id, query.as_deref(), project_id.as_deref(), limit.unwrap_or(20)))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_memory_add(app: AppHandle, state: State<'_, AppState>, id: String, memory: Value) -> Res<Value> {
    let owner = owner(&state)?;
    let added = memory::add(&ctx(&state, &owner), &Actor::User, &id, &memory)?;
    changed(&app, &[&id]);
    Ok(added)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_memory_forget(app: AppHandle, state: State<'_, AppState>, id: String, memory_id: String) -> Res<()> {
    let owner = owner(&state)?;
    memory::forget(&ctx(&state, &owner), &Actor::User, &id, &memory_id)?;
    changed(&app, &[&id]);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_examples(state: State<'_, AppState>, id: String) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(|c| memory::examples(c, &id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_example_add(app: AppHandle, state: State<'_, AppState>, id: String, example: Value) -> Res<Value> {
    let owner = owner(&state)?;
    let added = memory::example_add(&ctx(&state, &owner), &Actor::User, &id, &example)?;
    changed(&app, &[&id]);
    Ok(added)
}

/// Runs the examples with the agent's model (or the active one) through the configured provider.
#[tauri::command(rename_all = "snake_case")]
pub async fn agent_examples_run(app: AppHandle, state: State<'_, AppState>, id: String, example_ids: Option<Vec<String>>) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    let provider = runtime::ModelProvider { client: state.client.clone(), choice: runtime::model_for(&app, &owner, &id)? };
    let cx = ctx(&state, &owner);
    let result = memory::examples_run(&cx, &Actor::User, &id, example_ids, &provider).await;
    if let Ok(activity) = cx.db().and_then(|db| db.read(|c| runtime::current(c, &id))) { runtime::emit_activity(&app, &id, &activity); }
    changed(&app, &[&id]);
    result
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_journal(state: State<'_, AppState>, id: String, limit: Option<i64>) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(|c| agents::journal_list(c, &id, limit.unwrap_or(100)))
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_messages(state: State<'_, AppState>, id: String, with: Option<String>, limit: Option<i64>) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(|c| messages::list(c, &id, with.as_deref(), limit.unwrap_or(100)))
}

/// Only this command grants mandates: the user's own action in the UI, citing the user message it comes from.
#[tauri::command(rename_all = "snake_case")]
pub fn agent_mandate_grant(app: AppHandle, state: State<'_, AppState>, grantee: String, scope: Value, limits: Option<Value>, request_ref: Value) -> Res<Value> {
    let owner = owner(&state)?;
    let mandate = mandates::grant(&ctx(&state, &owner), &grantee, &scope, &limits.unwrap_or(Value::Null), &request_ref)?;
    // The card stays in the chat of the request, where the user can revoke it.
    if let Some(chat) = mandate["request_ref"]["conversation_id"].as_str() {
        let mut message = runtime::agent_message(&grantee, String::new(), vec![json!({"id": format!("mandate_{}", mandate["id"].as_str().unwrap_or_default()), "card": mandates::card(&mandate), "kind": "card", "at": super::now()})]);
        message.author = None;
        if let Err(error) = runtime::append_when_idle(&app, &owner, chat, vec![message]) { eprintln!("Mandate card: {error}"); }
    }
    changed(&app, &[&grantee]);
    Ok(mandate)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_mandate_revoke(app: AppHandle, state: State<'_, AppState>, id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let mandate = mandates::revoke(&ctx(&state, &owner), &id)?;
    changed(&app, &[mandate["grantee"].as_str().unwrap_or_default()]);
    Ok(mandate)
}

fn live_agent(state: &AppState, owner: &str, id: &str) -> Res<std::sync::Arc<crate::localdb::LocalDb>> {
    let db = crate::account_db(state, owner)?;
    db.read(|c| Ok(agents::get(c, id)))??;
    Ok(db)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_permission_mode(state: State<'_, AppState>, id: String) -> Res<Mode> {
    let owner = owner(&state)?;
    live_agent(&state, &owner, &id)?;
    let mode = state.permissions.lock().unwrap().get_scope(&owner, &Permissions::agent_scope(&id));
    Ok(mode)
}

/// Only the user changes an agent's mode, never while one of its chats is running.
#[tauri::command(rename_all = "snake_case")]
pub fn set_agent_permission_mode(app: AppHandle, state: State<'_, AppState>, id: String, mode: Mode) -> Res<Mode> {
    let owner = owner(&state)?;
    let db = live_agent(&state, &owner, &id)?;
    let mut permissions = state.permissions.lock().unwrap();
    if running(&state, &[direct_id(&id), training_id(&id)]) { return Err("permissions_in_use".into()); }
    permissions.set_scope(&db, &owner, &Permissions::agent_scope(&id), mode)?;
    let mode = permissions.get_scope(&owner, &Permissions::agent_scope(&id));
    drop(permissions);
    changed(&app, &[&id]);
    Ok(mode)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_package_get(state: State<'_, AppState>, package_id: String) -> Res<Value> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(|c| Ok(packages::get(c, &package_id)))?
}

/// Applies a `team_package` (the user's action): each change runs, failures are reported per change.
#[tauri::command(rename_all = "snake_case")]
pub async fn agent_package_apply(app: AppHandle, state: State<'_, AppState>, package_id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let _save = state.history_save_lock.lock().await;
    let (package, touched) = packages::apply(&ctx(&state, &owner), &package_id)?;
    let chats: Vec<String> = touched.iter().flat_map(|id| [direct_id(id), training_id(id)]).collect();
    chats_changed(&app, &state, &owner, &chats);
    let mut ids: Vec<&str> = touched.iter().map(String::as_str).collect();
    ids.extend(package["changes"].as_array().into_iter().flatten().filter_map(|c| c["agent_id"].as_str()));
    changed(&app, &ids);
    Ok(package)
}

#[tauri::command(rename_all = "snake_case")]
pub fn agent_package_reject(app: AppHandle, state: State<'_, AppState>, package_id: String) -> Res<Value> {
    let owner = owner(&state)?;
    let package = packages::reject(&ctx(&state, &owner), &package_id)?;
    let ids: Vec<&str> = package["changes"].as_array().into_iter().flatten().filter_map(|c| c["agent_id"].as_str()).collect();
    changed(&app, &ids);
    Ok(package)
}

/// Client registry (`clients`): the agents write it, the user inspects, corrects and adds to it.
#[tauri::command(rename_all = "snake_case")]
pub fn clients_list(state: State<'_, AppState>) -> Res<Vec<Value>> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.read(clients::list)
}

fn clients_changed(app: &AppHandle, ids: &[&str]) { let _ = tauri::Emitter::emit(app, "clients-changed", json!({"ids": ids})); }

#[tauri::command(rename_all = "snake_case")]
pub fn client_create(app: AppHandle, state: State<'_, AppState>, name: String, role: Option<String>) -> Res<String> {
    let owner = owner(&state)?;
    let id = state.store.db(&owner)?.write(|tx| clients::create(tx, &name, role.as_deref().unwrap_or("")))?;
    clients_changed(&app, &[&id]);
    Ok(id)
}

#[tauri::command(rename_all = "snake_case")]
pub fn client_update(app: AppHandle, state: State<'_, AppState>, id: String, name: Option<String>, role: Option<String>) -> Res<()> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.write(|tx| clients::update(tx, &id, name.as_deref(), role.as_deref()))?;
    clients_changed(&app, &[&id]);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn client_delete(app: AppHandle, state: State<'_, AppState>, id: String) -> Res<()> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.write(|tx| clients::delete(tx, &id))?;
    clients_changed(&app, &[&id]);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn client_trait_delete(app: AppHandle, state: State<'_, AppState>, id: String) -> Res<()> {
    let owner = owner(&state)?;
    let client = state.store.db(&owner)?.write(|tx| clients::delete_trait(tx, &id))?;
    clients_changed(&app, &[&client]);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub fn client_unlink(app: AppHandle, state: State<'_, AppState>, id: String, project_id: String) -> Res<()> {
    let owner = owner(&state)?;
    state.store.db(&owner)?.write(|tx| clients::unlink(tx, &id, &project_id))?;
    clients_changed(&app, &[&id]);
    Ok(())
}