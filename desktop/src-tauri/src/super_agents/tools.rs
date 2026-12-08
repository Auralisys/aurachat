//! Model tools of Super agents (contracts §4.3): `manage_agents`, `train_agent`, `message_agent`,
//! `ask_agent`, `delegate`, `follow_chat`, `request_review` (in a project chat the agent follows) and
//! `open_project_chat` (in its direct chat), `create_project` (a folder on this computer bound to a new
//! project), `schedule_check` / `list_checks` / `cancel_check` (see `checks`), plus the
//! PM tools of `pm` for the agents that follow the
//! external sessions registry. They call the same services as the UI commands. A model never decides
//! by itself: without a covering mandate its writes become proposals (cards) the user applies.
//! Not to be confused with subagents (`create_subagent`, `agent-activity`), which live in `llm.rs`.
use super::agents::direct_id;
use super::mandates::{self, Target};
use super::messages::{self, Sent};
use super::org::Org;
use super::runtime::{self, Seat};
use super::{now, packages, profile, running_state, Actor, Ctx, Grant};
use crate::agent_runs::Runtime;
use crate::data::{ChatData, Conversation};
use crate::llm::{ChatMessage, MessageAuthor};
use crate::localdb::{sql, LocalDb};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager};

pub const NAMES: [&str; 15] = ["manage_agents", "train_agent", "list_project_chats", "delete_project_chats", "message_agent", "ask_agent", "delegate", "follow_chat", "request_review", "open_project_chat",
    "create_project", "task_update", "schedule_check", "list_checks", "cancel_check"];

pub fn handles(name: &str) -> bool { NAMES.contains(&name) || crate::pm::handles(name) }

/// The message each running turn answers, cited as `request_ref` by the writes of its tools.
static REQUESTS: Mutex<BTreeMap<(String, String), Value>> = Mutex::new(BTreeMap::new());

/// `{conversation_id, message_index}` of the last user-role message of the turn (with `from_agent`
/// when an agent wrote it). The index is the one the message gets when the turn is saved.
pub(crate) fn request_ref(conversation: &str, messages: &[ChatMessage]) -> Value {
    match messages.iter().rposition(|m| m.role == "user") {
        Some(index) => {
            let mut r = json!({"conversation_id": conversation, "message_index": index});
            if let Some(author) = &messages[index].author { r["from_agent"] = json!(author.agent_id); }
            r
        }
        None => Value::Null,
    }
}

pub(crate) fn remember_request(owner: &str, conversation: &str, messages: &[ChatMessage]) {
    REQUESTS.lock().unwrap().insert((owner.into(), conversation.into()), request_ref(conversation, messages));
}

pub(crate) fn current_request(owner: &str, conversation: &str) -> Value {
    REQUESTS.lock().unwrap().get(&(owner.to_string(), conversation.to_string())).cloned().unwrap_or(Value::Null)
}

fn function(name: &str, description: &str, parameters: Value) -> Value {
    json!({"type": "function", "function": {"name": name, "description": description, "parameters": parameters}})
}

fn manage_definition(can_apply: bool) -> Value {
    let mut properties = json!({
        "changes": {"type": "array", "minItems": 1, "maxItems": 20, "description": "Changes proposed together as one package.", "items": {"type": "object", "properties": {
            "op": {"type": "string", "enum": packages::OPS},
            "agent_id": {"type": "string", "description": "Agent to change (update, move, pause, resume)."},
            "ref": {"type": "string", "description": "Name for an agent created here; later changes use \"ref:<name>\" as reports_to."},
            "draft": {"type": "object", "description": "create: name (required), role, tags (areas of work, up to 12 short labels, e.g. [\"backend\",\"pagamenti\"]), intro, avatar_text, avatar_color (#RRGGBB), avatar_url (https image URL shown instead of the monogram; \"\" clears it), reports_to (agent id, \"ref:<name>\" or null = the user), report_cadence (on_task | on_decision | daily@HH:MM), budget {daily_tokens, monthly_cost}."},
            "patch": {"type": "object", "description": "update: the fields to change, same names as draft."},
            "reports_to": {"type": ["string", "null"], "description": "move: the new boss (null = the user)."}
        }, "required": ["op"]}},
        "idempotency_key": {"type": "string"}
    });
    if can_apply { properties["apply"] = json!({"type": "boolean", "default": false, "description": "Apply now inside a mandate the user granted you; otherwise the user decides."}); }
    function("manage_agents", "Propose changes to the Super agents team (create, update, move, pause, resume). The user applies or rejects the package from its card. \
        The card lists the changes: after proposing them, do not repeat the roster in your reply unless asked.",
        json!({"type": "object", "properties": properties, "required": ["changes"], "additionalProperties": false}))
}

fn train_definition(seat_agent: bool, can_apply: bool) -> Value {
    let mut properties = json!({
        "changes": {"type": "array", "minItems": 1, "items": {"type": "object", "properties": {
            "op": {"type": "string", "enum": ["add", "edit", "remove"]}, "text": {"type": "string"},
            "section": {"type": "string", "enum": profile::SECTIONS}, "rule_id": {"type": "string", "description": "Rule to edit or remove."}
        }, "required": ["op"]}},
        "source_refs": {"type": "array", "description": "Messages the rules come from.", "items": {"type": "object", "properties": {
            "conversation_id": {"type": "string"}, "message_index": {"type": "integer"}}, "required": ["conversation_id"]}}
    });
    properties["agent_id"] = json!({"type": "string", "description": if seat_agent { "Agent to train; defaults to the agent of this chat." } else { "Agent to train." }});
    if can_apply { properties["apply"] = json!({"type": "boolean", "default": false, "description": "Apply now inside a training mandate for an agent below you."}); }
    let required = if seat_agent { json!(["changes"]) } else { json!(["agent_id", "changes"]) };
    function("train_agent", "Propose a new version of a Super agent's profile (rules by section). It becomes active only when the user accepts the card, or inside a mandate.",
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false}))
}

fn agent_definitions() -> Vec<Value> {
    vec![
        function("list_project_chats", "List real chats in an AuraChat project, including their ids, assigned agents, linked source, tasks and whether work is still open. \
            Use this before cleanup; never invent ids or infer task membership from the agent alone. Archive is not currently supported.",
            json!({"type":"object","properties":{"project":{"type":"string","description":"Project id or exact name."},
                "query":{"type":"string","description":"Optional title filter."},"offset":{"type":"integer","minimum":0,"description":"next_offset from the previous page."}},
                "required":["project"],"additionalProperties":false})),
        function("delete_project_chats", "Delete only explicitly selected project chats when the user asks for cleanup. A native confirmation lists every chat and is required even in full access. \
            This deletes messages, not an archive; it does not delete project files. Current, training, team, busy or unfinished-task chats cannot be deleted. \
            Never retry or work around a denial. Success is reported only after the confirmed selection is deleted.",
            json!({"type":"object","properties":{"project":{"type":"string","description":"Project id or exact name."},
                "conversation_ids":{"type":"array","minItems":1,"maxItems":20,"items":{"type":"string"},"description":"Exact ids returned by list_project_chats; no wildcard or all option."}},
                "required":["project","conversation_ids"],"additionalProperties":false})),
        function("message_agent", "Write to another Super agent (boss, report or sibling directly; others through the agents in between). Does not wait for a reply.",
            json!({"type": "object", "properties": {"to": {"type": "string", "description": "Agent id or name."}, "text": {"type": "string"},
                "kind": {"type": "string", "enum": messages::KINDS, "default": "message"}}, "required": ["to", "text"], "additionalProperties": false})),
        function("ask_agent", "Ask your boss, a report or a sibling a question and get its answer now.",
            json!({"type": "object", "properties": {"to": {"type": "string", "description": "Agent id or name."}, "question": {"type": "string"}},
                "required": ["to", "question"], "additionalProperties": false})),
        function("delegate", "Give a concrete objective to one of your reports. Its result comes back to you as a report. It appears automatically in Activities; \
            delegations within your current objective stay inside it. Use update_plan for checklist steps, not a new delegation for each step.",
            json!({"type": "object", "properties": {"to": {"type": "string", "description": "Report id or name."}, "task": {"type": "string"}},
                "required": ["to", "task"], "additionalProperties": false})),
        function("follow_chat", "Follow a chat, or stop following it, when the user asks you to. \"ext:registry\" follows the coding sessions of Codex, \
            Claude Code and Copilot CLI on this computer (read-only): you are told when one stops on a usage limit and get tools to search them and resume them.",
            json!({"type": "object", "properties": {"conversation_id": {"type": "string", "description": "AuraChat chat id, or \"ext:registry\"."},
                "follow": {"type": "boolean", "default": true, "description": "false stops following."}}, "required": ["conversation_id"], "additionalProperties": false})),
        function("request_review", "When your work in this chat is done and checked, ask your bosses to review it here, nearest first, before the user checks it. \
            The review starts when your reply ends: finish your reply right after calling it.",
            json!({"type": "object", "properties": {"summary": {"type": "string", "description": "What you did and how you checked it, briefly."}},
                "required": ["summary"], "additionalProperties": false})),
        function("open_project_chat", "Open a chat in one of the user's projects and work there on a task: you follow that chat and the work starts at once in a new turn. \
            Use it when a task needs real work inside a project (its files, code, a fix). The chat belongs to your current objective in Activities (no card of its own): \
            the objective is delivered for the user's check only when all its chats have finished.",
            json!({"type": "object", "properties": {"project": {"type": "string", "description": "Project id or name."},
                "title": {"type": "string", "description": "Short title of the chat."},
                "task": {"type": "string", "description": "The task, self-contained: the chat does not see this conversation."}},
                "required": ["project", "title", "task"], "additionalProperties": false})),
        function("create_project", "Create a folder on this computer (or use an existing one) and a new AuraChat project bound to it, with access to that folder. \
            Use it when work needs a place that is not one of the user's projects yet, e.g. a folder on the Desktop where to save files; \
            then work there with open_project_chat. Returns the project id.",
            json!({"type": "object", "properties": {"name": {"type": "string", "description": "Project name, unique among the user's projects."},
                "folder": {"type": "string", "description": "Absolute path of the folder, created if missing (e.g. C:\\Users\\name\\Desktop\\Course)."}},
                "required": ["name", "folder"], "additionalProperties": false})),
        function("task_update", "Correct the Activities objective of this chat without asking the user: its title (max 60 characters, concise, same language as the request), \
            estimate_minutes (realistic duration of the work) and project (id or name). Keep a title that already describes the objective; do not rewrite it every turn. \
            Follow-ups of the same activity continue the current or delivered objective on their own. Set new_task=true only for genuinely different work, \
            before update_plan: it opens a new objective (optionally with title and estimate_minutes) and leaves the delivered one for the user's check.",
            json!({"type": "object", "properties": {"title": {"type": "string", "description": "At most 60 characters."},
                "estimate_minutes": {"type": "integer", "minimum": 1, "maximum": 10080},
                "project": {"type": "string", "description": "Project id or exact name to associate with the objective."},
                "new_task": {"type": "boolean", "default": false, "description": "The request is different work: a new objective."}},
                "additionalProperties": false})),
    ]
}

/// `request_review` belongs to a project chat the agent follows, `open_project_chat` to its direct chat.
fn fits(runtime: &Runtime, agent: &str, name: &str) -> bool {
    match name {
        "open_project_chat" => runtime.conversation == direct_id(agent),
        "request_review" => super::assign::followed(&runtime.app.state::<crate::AppState>().data.lock().unwrap(), &runtime.conversation).as_deref() == Some(agent),
        _ => true,
    }
}

/// An agent gets the PM tools while it follows the external sessions registry.
pub(crate) fn pm_tools(db: &LocalDb, seat: Option<&Seat>) -> Vec<Value> {
    match seat {
        Some(Seat::Agent(agent)) if crate::registry::enabled() && crate::pm::pm_agents(db).is_ok_and(|ids| ids.contains(agent)) => crate::pm::tool_defs(),
        _ => vec![],
    }
}

/// Tools of a chat: the team chat proposes team changes and training; a training chat trains its
/// agent; an agent's own chats get every tool, applying inside its mandates.
pub(crate) fn tools_for(seat: Option<&Seat>) -> Vec<Value> {
    match seat {
        None => vec![],
        Some(Seat::Team) => vec![manage_definition(false), train_definition(false, false)],
        Some(Seat::Training(_)) => vec![train_definition(true, false)],
        Some(Seat::Agent(_)) => {
            let mut tools = vec![manage_definition(true), train_definition(true, true)];
            tools.extend(agent_definitions());
            tools.extend(super::checks::definitions());
            tools
        }
    }
}

fn seat_of(runtime: &Runtime) -> Result<(Arc<LocalDb>, Option<Seat>), String> {
    let db = runtime.app.state::<crate::AppState>().store.db(&runtime.owner)?;
    let seat = db.read(|c| runtime::seat(c, &runtime.conversation))?;
    Ok((db, seat))
}

pub fn definitions(runtime: &Runtime) -> Vec<Value> {
    match seat_of(runtime) {
        Ok((db, seat)) => {
            let mut tools = tools_for(seat.as_ref());
            if let Some(Seat::Agent(agent)) = &seat { tools.retain(|tool| fits(runtime, agent, tool["function"]["name"].as_str().unwrap_or_default())); }
            tools.extend(pm_tools(&db, seat.as_ref()));
            tools
        }
        Err(_) => vec![],
    }
}

/// Activity event that shows a card inline in the chat.
pub fn card_event(card: &Value) -> Value {
    let id = card["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("card:{}", card["type"].as_str().unwrap_or("card")));
    json!({"kind": "card", "id": id, "at": now(), "card": card})
}

/// Runs a tool; returns its result for the model and the cards to show.
pub async fn dispatch(runtime: &Runtime, name: &str, args: &Value, links: &mut usize) -> (Value, Vec<Value>) {
    match run(runtime, name, args, links).await {
        Ok(outcome) => outcome,
        Err(error) => (json!({"error": error}), vec![]),
    }
}

async fn run(runtime: &Runtime, name: &str, args: &Value, links: &mut usize) -> Result<(Value, Vec<Value>), String> {
    let (db, seat) = seat_of(runtime)?;
    let seat = seat.ok_or("tool_unavailable")?;
    if crate::pm::handles(name) {
        let (Seat::Agent(me), false) = (&seat, pm_tools(&db, Some(&seat)).is_empty()) else { return Err("tool_unavailable".into()) };
        let text = crate::pm::dispatch(&runtime.app, &runtime.owner, me, name, args).await.ok_or("tool_unavailable")??;
        return Ok((serde_json::from_str(&text).unwrap_or(Value::String(text)), vec![]));
    }
    if !tools_for(Some(&seat)).iter().any(|tool| tool["function"]["name"] == name) { return Err("tool_unavailable".into()); }
    if let Seat::Agent(agent) = &seat { if !fits(runtime, agent, name) { return Err("tool_unavailable".into()); } }
    let state = runtime.app.state::<crate::AppState>();
    let cx = Ctx::new(&state.store, &runtime.owner).with_models(state.user.lock().unwrap().as_ref().map(|u| u.models.keys().cloned().collect::<Vec<_>>()).unwrap_or_default());
    let me = match &seat { Seat::Agent(a) => Some(a.clone()), _ => None };
    let actor = Actor::Model { agent: me.clone(), conversation: runtime.conversation.clone() };
    let request = current_request(&runtime.owner, &runtime.conversation);
    let request = (!request.is_null()).then_some(&request);
    let touched = |ids: &[&str]| runtime::emit_agents(&runtime.app, ids);
    match name {
        "manage_agents" => {
            let (result, cards, ids) = manage(&cx, &actor, &runtime.conversation, args, request)?;
            touched(&ids.iter().map(String::as_str).collect::<Vec<_>>());
            Ok((result, cards))
        }
        "train_agent" => {
            let seat_agent = match &seat { Seat::Agent(a) | Seat::Training(a) => Some(a.as_str()), Seat::Team => None };
            let (result, cards) = train(&cx, &actor, seat_agent, matches!(seat, Seat::Training(_)), args, request)?;
            if let Some(id) = result["agent_id"].as_str() { touched(&[id]); }
            Ok((result, cards))
        }
        "message_agent" | "delegate" | "ask_agent" => {
            let me = me.ok_or("tool_unavailable")?;
            let to = db.read(|c| Ok(resolve_agent(c, args["to"].as_str().unwrap_or_default())))??;
            messages::check_links(links)?;
            let current = messages::provenance(&runtime.owner, &runtime.conversation);
            match name {
                "message_agent" => {
                    let kind = args["kind"].as_str().unwrap_or("message");
                    let sent = messages::send(&cx, &me, &to, kind, args["text"].as_str().unwrap_or_default(), &current)?;
                    Ok(sent_outcome(runtime, &db, &me, &to, sent, None)?)
                }
                "delegate" => {
                    if let Some(source) = request {
                        db.write(|tx| super::tasks::ensure(tx, &me, &runtime.conversation, source, &runtime.execution.intent, None))?;
                    }
                    let (sent, task) = messages::delegate(&cx, &me, &to, args["task"].as_str().unwrap_or_default(), &current, request)?;
                    let (mut result, cards) = sent_outcome(runtime, &db, &me, &to, sent, task["id"].as_str())?;
                    result["task"] = task;
                    Ok((result, cards))
                }
                _ => ask(runtime, &cx, &db, &me, &to, args["question"].as_str().unwrap_or_default(), &current).await,
            }
        }
        "follow_chat" => {
            let me = me.ok_or("tool_unavailable")?;
            let result = follow(&db, &actor, &me, args, request)?;
            touched(&[me.as_str()]);
            Ok((result, vec![]))
        }
        "request_review" => {
            let me = me.ok_or("tool_unavailable")?;
            let summary = args["summary"].as_str().unwrap_or_default().trim();
            if summary.is_empty() { return Err("summary_required".into()); }
            super::review::request(&runtime.owner, &runtime.conversation, &me, summary);
            Ok((json!({"status": "review_requested", "note": "Your bosses review this chat when your reply ends: finish it now, briefly."}), vec![]))
        }
        "open_project_chat" => {
            let me = me.ok_or("tool_unavailable")?;
            messages::check_links(links)?;
            let result = open_project_chat(runtime, &cx, &me, args).await?;
            let card = json!({"type":"agent_project_chat","id":format!("project-chat:{}", result["chat_id"].as_str().unwrap_or_default()),
                "conversation_id":result["chat_id"],"project_id":result["project_id"],"title":result["title"]});
            Ok((result, vec![card_event(&card)]))
        }
        "task_update" => {
            let me = me.ok_or("tool_unavailable")?;
            Ok((task_update(runtime, &db, &me, args, request)?, vec![]))
        }
        "create_project" => Ok((create_project(runtime, args).await?, vec![])),
        "list_project_chats" | "delete_project_chats" => Ok((super::project_chats::dispatch(runtime, name, args).await?, vec![])),
        "schedule_check" => Ok((super::checks::schedule(&db, &me.ok_or("tool_unavailable")?, &runtime.conversation, args, request)?, vec![])),
        "list_checks" => Ok((super::checks::list(&db, &me.ok_or("tool_unavailable")?, &runtime.conversation)?, vec![])),
        "cancel_check" => Ok((super::checks::cancel(&db, &me.ok_or("tool_unavailable")?, &runtime.conversation, args)?, vec![])),
        _ => Err("tool_unavailable".into()),
    }
}

/// Adds a project bound to `folder` on `device`; names stay unique so `find_project` resolves them.
pub(crate) fn add_project(tree: &mut ChatData, id: &str, name: &str, folder: &str, device: &str) -> Result<(), String> {
    if !matches!(find_project(tree, name), Err(e) if e == "project_not_found") {
        return Err(format!("A project named «{name}» already exists: use it with open_project_chat, or choose another name."));
    }
    tree.projects.push(crate::data::Project { id: id.into(), name: name.into(), source_folders: vec![folder.into()],
        folders_by_device: [(device.to_string(), vec![folder.to_string()])].into(), repo_origins: vec![], conversations: vec![] });
    Ok(())
}

/// `create_project`: the folder (created if missing) becomes a new project with this device's folder
/// consent, like a folder the user picks. It passes the agent's permission mode first (no prompt in full access).
async fn create_project(runtime: &Runtime, args: &Value) -> Result<Value, String> {
    let name = args["name"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let folder = std::path::PathBuf::from(args["folder"].as_str().unwrap_or_default().trim());
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) || !folder.is_absolute() {
        return Err("Provide a short project name and an absolute folder path.".into());
    }
    let state = runtime.app.state::<crate::AppState>();
    let (device, _) = crate::companion::identity();
    let id = super::new_id("");
    add_project(&mut state.data.lock().unwrap().clone(), &id, &name, "", &device)?;
    let action = json!({"kind": "create_project", "program": "create_project", "arguments": [&name, &folder], "path": &folder});
    let execution = runtime.execution.clone();
    tauri::async_runtime::spawn_blocking(move || execution.approve(action, false)).await.map_err(|e| e.to_string())??;
    std::fs::create_dir_all(&folder).map_err(|e| format!("folder: {e}"))?;
    let path = crate::folder_access::canonical_folder(&folder)?;
    {
        let _account = state.account_lock.lock().await;
        let _save = state.history_save_lock.lock().await;
        if state.firestore.uid().as_deref() != Some(runtime.owner.as_str()) { return Err("login_required".into()); }
        {
            let mut grants = state.folder_access.lock().unwrap();
            grants.grant(&runtime.owner, &id, path.clone());
            grants.save(&state.config_dir)?;
        }
        let local = state.data.lock().unwrap().clone();
        state.store.edit_tree(&runtime.owner, |tree| add_project(tree, &id, &name, &path, &device))?;
        *state.data.lock().unwrap() = state.store.refreshed(&runtime.owner, &local)?;
    }
    let _ = runtime.app.emit("data-changed", json!({"owner": runtime.owner}));
    Ok(json!({"project_id": id, "name": name, "folder": path, "status": "created",
        "note": "The project and its folder are ready: work there with open_project_chat (or your file tools on that path)."}))
}

/// Project id from an id or an exact (case-insensitive) name.
pub(crate) fn find_project(tree: &ChatData, value: &str) -> Result<String, String> {
    let value = value.trim();
    if let Some(project) = tree.projects.iter().find(|p| p.id == value) { return Ok(project.id.clone()); }
    let mut named = tree.projects.iter().filter(|p| p.name.trim().eq_ignore_ascii_case(value));
    match (named.next(), named.next()) {
        (Some(p), None) => Ok(p.id.clone()),
        (Some(_), Some(_)) => Err("project_ambiguous".into()),
        _ => Err("project_not_found".into()),
    }
}

/// `open_project_chat`: a new project chat the agent follows, started with the task as a message of
/// the agent. The chat belongs to the objective it was opened for (`origin`/`task_id`): the objective
/// stays in the direct chat and is delivered when its chats have finished. A delegation instead moves
/// there, so it closes (and reports) in the project chat.
async fn open_project_chat(runtime: &Runtime, cx: &Ctx<'_>, me: &str, args: &Value) -> Result<Value, String> {
    let request = crate::chat_links::parse(&json!({"title": args["title"], "message": args["task"]}))?;
    let state = runtime.app.state::<crate::AppState>();
    let db = cx.db()?;
    let (name, model): (String, Option<String>) = db.read(|c| c.query_row("SELECT name, model FROM agents WHERE id=?1", [me], |r| Ok((r.get(0)?, r.get(1)?))).optional())?
        .ok_or("agent_not_found")?;
    let model = model.filter(|m| cx.models.as_ref().is_some_and(|models| models.contains(m)));
    let id = crate::chat_links::new_id();
    let project = {
        let _account = state.account_lock.lock().await;
        let _save = state.history_save_lock.lock().await;
        if state.firestore.uid().as_deref() != Some(runtime.owner.as_str()) { return Err("login_required".into()); }
        let local = state.data.lock().unwrap().clone();
        let source = current_request(&runtime.owner, &runtime.conversation);
        let project = db.write(|tx| persist_project_chat(tx, me, &runtime.conversation, &source,
            args["project"].as_str().unwrap_or_default(), &id, &request, model))?;
        *state.data.lock().unwrap() = state.store.refreshed(&runtime.owner, &local)?;
        project
    };
    super::tasks::changed(&runtime.app);
    super::board::summarize_kick(&runtime.app);
    let message = ChatMessage { mentions: vec![], author: Some(MessageAuthor { agent_id: me.into(), via: vec![], on_behalf_of_user: false }), profile_version: None,
        role: "user".into(), content: format!("[Compito aperto da {name} dalla sua chat diretta, non scritto dall'utente]\n\n{}", request.message),
        attachments: vec![], feedback: None, activity: vec![], created_at: Some(crate::data::now_millis()), pastes: vec![] };
    let provenance = messages::provenance(&runtime.owner, &runtime.conversation);
    let (app, owner, agent, chat) = (runtime.app.clone(), runtime.owner.clone(), me.to_string(), id.clone());
    tauri::async_runtime::spawn(async move {
        if let Err(error) = messages::hand_to_chat(&app, &owner, &agent, &chat, message, provenance).await {
            eprintln!("Super agent project chat {chat}: {error}");
            if let Err(error) = db.write(|tx| super::tasks::fail_chat(tx, &chat, &error)) { eprintln!("Super agent task: {error}"); }
            super::tasks::changed(&app);
            runtime::emit_agents(&app, &[&agent]);
        }
    });
    runtime::emit_agents(&runtime.app, &[me]);
    Ok(json!({"chat_id": id, "project_id": project, "title": request.title, "status": "started",
        "note": "You follow that chat now and the work starts there in a new turn. The chat belongs to your objective in Activities: it is delivered to the user when the chat finishes. Tell the user briefly."}))
}

/// Store both ends of a project handoff in the same transaction. An ambiguous objective gets no private chat.
pub(crate) fn persist_project_chat(tx: &Connection, me: &str, from: &str, source: &Value, project: &str,
    id: &str, request: &crate::chat_links::Request, model: Option<String>) -> Result<String, String> {
    let mut tree = sql(crate::store::read_tree(tx))?;
    let project = find_project(&tree, project)?;
    let root = super::tasks::ensure(tx, me, from, source, &request.message, Some(&request.title))?.ok_or("task_unavailable")?;
    let mut chat = Conversation::new(id, &request.title);
    chat.title_state = Some("manual".into());
    chat.agent_id = Some(me.into());
    chat.model = model.or_else(|| tree.find_conversation(from).and_then(|c| c.model.clone()));
    chat.origin = Some("agent".into());
    chat.task_id = Some(root.clone());
    tree.projects.iter_mut().find(|p| p.id == project).ok_or("project_not_found")?.conversations.push(chat);
    tree.index()?;
    crate::store::apply_index(tx, &tree)?;
    if super::tasks::get(tx, &root)?.kind == "objective" {
        super::tasks::open_chat(tx, &root, me, id, &project, &request.title, &request.message)?;
    } else {
        super::tasks::move_to_project(tx, me, from, id, &project)?;
    }
    Ok(project)
}

/// `task_update`: the agent corrects title, estimate and project of the objective of this chat, or says the
/// request is different work (`new_task`). No confirmation is asked of the user.
fn task_update(runtime: &Runtime, db: &LocalDb, me: &str, args: &Value, request: Option<&Value>) -> Result<Value, String> {
    let title = args["title"].as_str().filter(|t| !t.trim().is_empty());
    let estimate = match &args["estimate_minutes"] {
        Value::Null => None,
        value => Some(value.as_i64().or_else(|| value.as_f64().map(|m| m.round() as i64)).ok_or("estimate_invalid")?),
    };
    let project = match args["project"].as_str().filter(|p| !p.trim().is_empty()) {
        Some(value) => Some(find_project(&runtime.app.state::<crate::AppState>().data.lock().unwrap(), value)?),
        None => None,
    };
    let fresh = args["new_task"].as_bool().unwrap_or(false);
    if !fresh && title.is_none() && estimate.is_none() && project.is_none() { return Err("nothing_to_update".into()); }
    let chat = &runtime.conversation;
    let task = db.write(|tx| {
        let id = if fresh {
            let source = request.cloned().unwrap_or_else(|| json!({"conversation_id": chat}));
            super::tasks::fresh(tx, me, chat, &source, &runtime.execution.intent, title, runtime.previous_delivery.as_deref())?
        } else {
            super::tasks::target(tx, me, chat)?.ok_or("no_task")?.id
        };
        super::tasks::describe(tx, me, &id, title, estimate, project.as_deref())
    })?;
    super::tasks::changed(&runtime.app);
    super::board::summarize_kick(&runtime.app);
    Ok(json!({"status": if fresh { "created" } else { "updated" }, "task_id": task.id, "title": task.title, "estimate_minutes": task.estimate_minutes, "project_id": task.project_id}))
}

/// `follow_chat`: only for a turn that answers the user, never a message from another agent, so an
/// agent cannot be made to follow chats (or get the PM tools) by other agents.
pub(crate) fn follow(db: &LocalDb, actor: &Actor, me: &str, args: &Value, request: Option<&Value>) -> Result<Value, String> {
    let request = request.filter(|r| r["from_agent"].is_null()).ok_or("user_request_required")?;
    let conversation = args["conversation_id"].as_str().unwrap_or_default();
    let on = args["follow"].as_bool().unwrap_or(true);
    if on && conversation.trim() == crate::pm::FOLLOW && !crate::registry::enabled() { return Err("registry_disabled".into()); }
    db.write(|tx| super::agents::set_follow(tx, actor, me, conversation, on, Some(request)))
}

/// Agent id from an id or an exact (case-insensitive) name.
pub(crate) fn resolve_agent(c: &Connection, value: &str) -> Result<String, String> {
    let org = sql(Org::load(c))?;
    let value = value.trim();
    if org.get(value).is_some() { return Ok(value.into()); }
    let mut named = org.nodes.iter().filter(|n| n.name.eq_ignore_ascii_case(value));
    match (named.next(), named.next()) {
        (Some(n), None) => Ok(n.id.clone()),
        (Some(_), Some(_)) => Err("agent_ambiguous".into()),
        _ => Err("agent_not_found".into()),
    }
}

fn sent_outcome(runtime: &Runtime, db: &LocalDb, me: &str, to: &str, sent: Sent, task: Option<&str>) -> Result<(Value, Vec<Value>), String> {
    let asked_user = sent.to.is_none();
    let result = json!({"status": if asked_user { "asked_user" } else { "sent" }, "message_id": sent.message["id"], "to": to, "via": sent.via,
        "hop": sent.provenance.hop, "note": if asked_user { "Too many hops between agents: the user was asked to forward it." } else { "Does not wait: any reply arrives later as a message." }});
    messages::deliver_later(&runtime.app, &runtime.owner, sent);
    let card = db.read(|c| messages::thread_card(c, me, to, task))?;
    Ok((result, vec![card_event(&card)]))
}

/// `ask_agent`: the question goes on record and the agent answers now, with its own profile, model and budget.
async fn ask(runtime: &Runtime, cx: &Ctx<'_>, db: &Arc<LocalDb>, me: &str, to: &str, question: &str, current: &messages::Provenance) -> Result<(Value, Vec<Value>), String> {
    let direct = db.read(|c| Org::load(c).map(|org| org.direct(me, to)))?;
    if !direct { return Err("not_direct".into()); }
    running_state(db, to)?;
    runtime::check_budget(db, to)?;
    let sent = messages::send(cx, me, to, "request", question, current)?;
    if sent.to.is_none() { return sent_outcome(runtime, db, me, to, sent, None); }
    let system = db.read(|c| runtime::system_for(c, to))?.ok_or("agent_not_found")?;
    let choice = runtime::model_for(&runtime.app, &runtime.owner, to)?.in_chat(&runtime.conversation)?;
    let client = runtime.app.state::<crate::AppState>().client.clone();
    let typing = runtime::set_activity(db, to, json!({"kind": "typing", "conversation_id": direct_id(to), "since": now()}))?;
    runtime::emit_activity(&runtime.app, to, &typing);
    let prompt = format!("{}\n\nAnswer this question now, briefly: your answer goes back to the agent that asked.", sent.text);
    let answered = runtime::complete(&client, &choice, vec![json!({"role": "system", "content": system}), json!({"role": "user", "content": prompt})]).await;
    let after = db.write(|tx| {
        if let Ok((_, usage)) = &answered { runtime::record_usage(tx, to, usage.total_tokens as i64, usage.cost_usd.unwrap_or(0.0))?; }
        Ok(())
    }).and_then(|_| {
        let next = if db.read(|c| runtime::over_budget(c, to))? { json!({"kind": "blocked", "reason": "budget", "since": now()}) } else { json!({"kind": "idle"}) };
        runtime::set_activity(db, to, next)
    });
    if let Ok(activity) = &after { runtime::emit_activity(&runtime.app, to, activity); }
    let (text, _) = answered?;
    if text.is_empty() { return Err("empty_answer".into()); }
    let message = messages::answer(cx, &sent, &text)?;
    use tauri::Emitter;
    let _ = runtime.app.emit("agent-message", json!({"id": me, "message": message}));
    let card = db.read(|c| messages::thread_card(c, me, to, None))?;
    Ok((json!({"from": to, "answer": text}), vec![card_event(&card)]))
}

/// `train_agent`: a draft profile version; applied at once only inside a training mandate.
pub(crate) fn train(cx: &Ctx, actor: &Actor, seat_agent: Option<&str>, training_chat: bool, args: &Value, request: Option<&Value>) -> Result<(Value, Vec<Value>), String> {
    let db = cx.db()?;
    let agent = match args["agent_id"].as_str().filter(|s| !s.trim().is_empty()) {
        Some(value) => db.read(|c| Ok(resolve_agent(c, value)))??,
        None => seat_agent.map(str::to_string).ok_or("agent_id_required")?,
    };
    if training_chat && Some(agent.as_str()) != seat_agent { return Err("invalid_recipient".into()); }
    if let Some(me) = actor.agent() {
        let allowed = me == agent || db.read(|c| Org::load(c).map(|org| org.is_above(me, &agent)))?;
        if !allowed { return Err("not_your_report".into()); }
    }
    let draft = profile::propose(cx, actor, &agent, &args["changes"], &args["source_refs"], request, None)?;
    let version_id = draft["id"].as_str().unwrap_or_default().to_string();
    let mut result = json!({"status": "proposed", "agent_id": agent, "version_id": version_id, "version": draft["version"], "diff": draft["diff"]});
    let mut version = draft;
    if args["apply"].as_bool() == Some(true) {
        match actor.agent() {
            None => result["note"] = json!("Only the user applies this proposal, from its card."),
            Some(me) => {
                let applied = db.read(|c| Ok(mandates::authorize(c, me, "train", &Target::Agent(&agent), actor.conversation())))?
                    .and_then(|mandate| profile::apply(cx, actor, &Grant::Mandate(mandate), &agent, &version_id, request));
                match applied {
                    Ok(v) => { version = v; result["status"] = json!("applied"); }
                    Err(error) => { result["error"] = json!(error); result["note"] = json!("Not covered by your mandates: the user decides from the card."); }
                }
            }
        }
    }
    Ok((result, vec![card_event(&profile::card(&version))]))
}

/// What a change needs from a mandate: `create` for creations, `organize` for the rest (and a move
/// when the boss changes).
fn checks(change: &Value, boss_of: &dyn Fn(&Value) -> Option<String>) -> Vec<(&'static str, Check)> {
    let agent = change["agent_id"].as_str().unwrap_or_default().to_string();
    match change["op"].as_str().unwrap_or_default() {
        "create" => vec![("create", Check::Create { boss: boss_of(&change["draft"]["reports_to"]), role: change["draft"]["role"].as_str().unwrap_or("").into() })],
        "move" => vec![("organize", Check::Move { agent, boss: boss_of(&change["reports_to"]) })],
        "update" => {
            let mut out = vec![];
            if let Some(boss) = change["patch"].get("reports_to") { out.push(("organize", Check::Move { agent: agent.clone(), boss: boss_of(boss) })); }
            if change["patch"].as_object().is_some_and(|p| p.keys().any(|k| k != "reports_to")) { out.push(("organize", Check::Agent(agent))); }
            out
        }
        _ => vec![("organize", Check::Agent(agent))],
    }
}

enum Check { Agent(String), Create { boss: Option<String>, role: String }, Move { agent: String, boss: Option<String> } }

impl Check {
    fn target(&self) -> Target<'_> {
        match self {
            Check::Agent(id) => Target::Agent(id),
            Check::Create { boss, role } => Target::Create { boss: boss.as_deref(), role },
            Check::Move { agent, boss } => Target::Move { agent, boss: boss.as_deref() },
        }
    }
}

fn authorize_change(c: &Connection, me: &str, conversation: &str, change: &Value, boss_of: &dyn Fn(&Value) -> Option<String>) -> Result<String, String> {
    let mut mandate = None;
    for (action, check) in checks(change, boss_of) {
        let id = mandates::authorize(c, me, action, &check.target(), Some(conversation))?;
        mandate.get_or_insert(id);
    }
    mandate.ok_or_else(|| "invalid_change".into())
}

/// Before anything runs, a boss `ref:<name>` counts as the boss of that new agent: an agent created
/// under someone the mandate covers is covered too.
fn planned_boss(value: &Value, changes: &[Value]) -> Option<String> {
    let mut value = value.clone();
    for _ in 0..=changes.len() {
        match value.as_str() {
            Some(b) => match b.strip_prefix("ref:") {
                Some(r) => value = changes.iter().find(|c| c["ref"] == r).map(|c| c["draft"]["reports_to"].clone()).unwrap_or(Value::Null),
                None => return Some(b.into()),
            },
            None => return None,
        }
    }
    None
}

/// `manage_agents`: a package of changes. A boss agent applies it at once when every change is inside
/// its mandates (checked again right before each change runs); otherwise it waits for the user.
pub(crate) fn manage(cx: &Ctx, actor: &Actor, conversation: &str, args: &Value, request: Option<&Value>) -> Result<(Value, Vec<Value>, Vec<String>), String> {
    let db = cx.db()?;
    let key = args["idempotency_key"].as_str();
    let package = packages::propose(cx, actor, conversation, &args["changes"], request, key)?;
    let id = package["id"].as_str().unwrap_or_default().to_string();
    let changes = package["changes"].as_array().cloned().unwrap_or_default();
    let mut ids: Vec<String> = changes.iter().filter_map(|c| c["agent_id"].as_str().map(str::to_string)).collect();
    let mut result = json!({"status": "proposed", "package_id": id});
    let mut package = package;
    if args["apply"].as_bool() == Some(true) && package["state"] == "proposed" {
        match actor.agent() {
            None => result["note"] = json!("Only the user applies this package, from its card."),
            Some(me) => {
                let planned = |value: &Value| planned_boss(value, &changes);
                let covered = db.read(|c| Ok(changes.iter().try_for_each(|change| authorize_change(c, me, conversation, change, &planned).map(|_| ()))))?;
                match covered {
                    Err(error) => { result["error"] = json!(error); result["note"] = json!("Not covered by your mandates: the user decides from the card."); }
                    Ok(()) => {
                        let grant_for = |change: &Value, created: &HashMap<String, String>| -> Result<Grant, String> {
                            let boss_of = |value: &Value| match value.as_str() {
                                Some(b) => Some(b.strip_prefix("ref:").and_then(|r| created.get(r).cloned()).unwrap_or_else(|| b.to_string())),
                                None => None,
                            };
                            db.read(|c| Ok(authorize_change(c, me, conversation, change, &boss_of)))?.map(Grant::Mandate)
                        };
                        let (applied, touched) = packages::apply_as(cx, &id, actor, &grant_for)?;
                        ids.extend(touched);
                        result["status"] = applied["state"].clone();
                        result["errors"] = applied["errors"].clone();
                        package = applied;
                    }
                }
            }
        }
    }
    let card = db.read(|c| Ok(packages::card(&package, c)))?;
    ids.sort();
    ids.dedup();
    Ok((result, vec![card_event(&card)], ids))
}
