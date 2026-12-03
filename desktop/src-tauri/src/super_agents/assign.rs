//! A project chat followed by a Super agent. The user hands a plain project chat to one agent by
//! mentioning it alone (`@Patrizio …`): from that turn on the agent answers there with its own
//! profile, tools, permissions and budget, and asks its bosses for a review at the end (`review`).
//! The user takes the chat back with `agent_release_chat`.
use super::agents::ensure_chats;
use super::mentions::{reach, Reach};
use super::Ctx;
use crate::data::ChatData;
use crate::llm::Mention;
use crate::AppState;
use rusqlite::OptionalExtension;

/// The agent a message hands its chat to: one Super agent mentioned alone, in a plain project chat
/// no agent follows yet. More agents in one message stay quick `@` answers.
pub(crate) fn candidate(tree: &ChatData, conversation: &str, mentions: &[Mention]) -> Option<String> {
    let mut agents = crate::llm::agent_mentions(mentions);
    let first = agents.next()?;
    if agents.any(|id| id != first) { return None; }
    tree.project_of(conversation)?;
    let chat = tree.find_conversation(conversation)?;
    (chat.kind == "chat" && chat.agent_id.is_none()).then(|| first.to_string())
}

/// Hands the chat to the mentioned agent when `candidate` finds one that can act now (a paused or
/// over-budget agent only answers the mention). Returns the agent the chat was handed to.
pub(crate) async fn on_mention(state: &AppState, uid: &str, conversation: &str, mentions: &[Mention], models: &[String]) -> Result<Option<String>, String> {
    let Some(agent) = candidate(&state.data.lock().unwrap(), conversation, mentions) else { return Ok(None) };
    let db = state.store.db(uid)?;
    if reach(&db, &agent)? != Reach::Ready { return Ok(None); }
    let model: Option<String> = db.read(|c| c.query_row("SELECT model FROM agents WHERE id=?1", [&agent], |r| r.get(0)).optional())?
        .flatten().filter(|m: &String| models.contains(m));
    let _save = state.history_save_lock.lock().await;
    ensure_chats(&Ctx::new(&state.store, uid), &agent)?;
    let local = state.data.lock().unwrap().clone();
    state.store.edit_conversation(uid, conversation, |c| {
        c.agent_id = Some(agent.clone());
        if model.is_some() { c.model = model.clone(); }
    })?;
    *state.data.lock().unwrap() = state.store.refreshed(uid, &local)?;
    Ok(Some(agent))
}

/// Whether `conversation` is a project chat an agent follows (not a direct, training or team chat).
pub(crate) fn followed(tree: &ChatData, conversation: &str) -> Option<String> {
    tree.project_of(conversation)?;
    let chat = tree.find_conversation(conversation)?;
    chat.agent_id.clone().filter(|agent| chat.kind == "chat" && chat.id != super::agents::direct_id(agent))
}
