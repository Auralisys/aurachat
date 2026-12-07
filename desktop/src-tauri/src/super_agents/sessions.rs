//! Sessions of a Super agent's direct chat: one chat, split where the local day changes or where the user
//! closed a session. The UI folds earlier sessions and shows each one's usage; the model gets the earlier
//! sessions only as a summary (`llm::compaction`), so the request stops growing with the chat.
use super::agents::direct_id;
use crate::data::Conversation;
use crate::llm::{ChatMessage, Usage};
use chrono::{NaiveDate, TimeZone};
use serde_json::{json, Value};
use tauri::Manager;

/// A message that is not the user's starts a new day's session only after this long: inside one turn the reply
/// follows its request even across midnight, a card an agent posts the next morning does not.
const TURN_GAP_MS: u64 = 30 * 60 * 1000;

fn closes(message: &ChatMessage) -> bool {
    message.activity.iter().any(|event| event["kind"] == "session" && event["action"] == "close")
}

/// Index of the first message of every session; the first is always 0 (empty without messages).
pub(crate) fn starts(messages: &[ChatMessage]) -> Vec<usize> { starts_in(messages, &chrono::Local) }

fn starts_in<Tz: TimeZone>(messages: &[ChatMessage], zone: &Tz) -> Vec<usize> {
    let mut out = Vec::new();
    let mut day: Option<NaiveDate> = None;
    let mut last_at: Option<u64> = None;
    let mut closed = false;
    for (index, message) in messages.iter().enumerate() {
        let at = message.created_at;
        let date = at.and_then(|at| zone.timestamp_millis_opt(at as i64).single()).map(|time| time.date_naive());
        let new_day = match (day, date, at) {
            (Some(day), Some(date), Some(at)) => date != day
                && (message.role == "user" || at.saturating_sub(last_at.unwrap_or(0)) >= TURN_GAP_MS),
            _ => false,
        };
        if index == 0 || closed || new_day { out.push(index); day = date; } else if day.is_none() { day = date; }
        if at.is_some() { last_at = at; }
        closed = closes(message);
    }
    out
}

pub(crate) fn current_start(messages: &[ChatMessage]) -> usize { starts(messages).last().copied().unwrap_or(0) }

pub(crate) fn is_direct(conversation: &Conversation) -> bool {
    conversation.agent_id.as_deref().is_some_and(|agent| conversation.id == direct_id(agent))
}

/// Whether the chat of this turn is split into sessions: only an agent's direct chat, not its training,
/// the team chat or the project chats it follows.
pub(crate) fn split(runtime: &crate::agent_runs::Runtime) -> bool {
    let state = runtime.app.state::<crate::AppState>();
    let Ok(db) = state.store.db(&runtime.owner) else { return false };
    matches!(db.read(|c| super::runtime::seat(c, &runtime.conversation)),
        Ok(Some(super::runtime::Seat::Agent(agent))) if runtime.conversation == direct_id(&agent))
}

/// The user ends the current session now: the next message starts a new one. Closing twice changes nothing.
pub(crate) fn close(store: &crate::store::Store, uid: &str, id: &str) -> Result<Conversation, String> {
    let mut conversation = store.load_conversation(uid, id)?;
    if !is_direct(&conversation) { return Err("not_agent_direct_chat".into()); }
    let last = conversation.messages.last_mut().ok_or("session_empty")?;
    if closes(last) { return Ok(conversation); }
    last.activity.push(json!({"kind": "session", "action": "close", "at": crate::data::now_millis()}));
    let tree = store.load_tree(uid)?;
    store.save_conversation(uid, &conversation, &tree)
}

/// Estimated tokens of its own messages at which a session is full. Real agent sessions stayed reliable up to
/// about 45K and drifted past 50K, whatever their in-turn compactions.
const FULL_TOKENS: u64 = 40_000;

/// At the end of a turn a full session closes by itself. The next message then starts from a summary;
/// `auto` lets the UI keep the reply in view.
pub(crate) fn close_if_full(messages: &mut [ChatMessage]) -> bool {
    if crate::llm::history_tokens(&messages[current_start(messages)..]) < FULL_TOKENS { return false; }
    let Some(last) = messages.last_mut().filter(|last| !closes(last)) else { return false };
    last.activity.push(json!({"kind": "session", "action": "close", "auto": true, "at": crate::data::now_millis()}));
    true
}

/// What one turn cost, saved on its last message so the UI can add up any session.
pub(crate) fn usage_event(usage: &Usage) -> Option<Value> {
    if usage.is_empty() { return None; }
    let mut event = serde_json::to_value(usage).ok()?;
    let fields = event.as_object_mut()?;
    fields.remove("models");
    fields.insert("kind".into(), "usage".into());
    fields.insert("at".into(), crate::data::now_millis().into());
    Some(event)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600_000;
    /// 2026-03-02 00:00 UTC.
    const DAY: u64 = 1_772_409_600_000;

    fn message(role: &str, at: Option<u64>) -> ChatMessage {
        ChatMessage { mentions: vec![], author: None, profile_version: None, role: role.into(), content: String::new(),
            attachments: vec![], feedback: None, activity: vec![], created_at: at, pastes: vec![] }
    }

    #[test]
    fn sessions_split_by_day_and_where_the_user_closed_one() {
        let utc = chrono::Utc;
        let mut chat = vec![
            message("user", Some(DAY + 10 * HOUR)), message("assistant", Some(DAY + 10 * HOUR + 60_000)),
            // A turn sent before midnight whose reply is saved after it stays whole.
            message("user", Some(DAY + 24 * HOUR - 60_000)), message("assistant", Some(DAY + 24 * HOUR + 120_000)),
            // The next morning: the user's message starts the new day.
            message("user", Some(DAY + 33 * HOUR)), message("assistant", Some(DAY + 33 * HOUR + 60_000)),
            // Without a date a message stays in its session.
            message("user", None), message("assistant", Some(DAY + 34 * HOUR)),
            message("user", Some(DAY + 35 * HOUR)),
        ];
        assert_eq!(starts_in(&chat, &utc), [0, 4]);
        chat[7].activity.push(json!({"kind": "session", "action": "close", "at": DAY + 34 * HOUR}));
        assert_eq!(starts_in(&chat, &utc), [0, 4, 8]);
        // A card an agent posts the next day, hours after the last turn, opens that day's session.
        let cards = [message("user", Some(DAY + HOUR)), message("assistant", Some(DAY + 2 * HOUR)), message("assistant", Some(DAY + 32 * HOUR)), message("user", Some(DAY + 33 * HOUR))];
        assert_eq!(starts_in(&cards, &utc), [0, 2]);
        // Days follow the user's clock: 23:30 UTC is already the next day at UTC+1.
        let late = [message("user", Some(DAY + 10 * HOUR)), message("user", Some(DAY + 23 * HOUR + 30 * 60_000))];
        assert_eq!(starts_in(&late, &utc), [0]);
        assert_eq!(starts_in(&late, &chrono::FixedOffset::east_opt(3600).unwrap()), [0, 1]);
        assert!(starts_in(&[], &utc).is_empty());
    }

    #[test]
    fn a_full_session_closes_itself_once() {
        let mut chat = vec![message("user", None), message("assistant", None)];
        assert!(!close_if_full(&mut chat));
        chat[1].content = "x".repeat(150_000);
        assert!(close_if_full(&mut chat) && !close_if_full(&mut chat));
        assert_eq!(chat[1].activity.last().unwrap()["auto"], true);
        // The next session starts empty, then fills up with its own messages.
        chat.push(message("user", None));
        assert!(!close_if_full(&mut chat));
        chat.push(ChatMessage { content: "x".repeat(150_000), ..message("assistant", None) });
        assert!(close_if_full(&mut chat));
        assert_eq!(starts(&chat), [0, 2]);
    }

    #[test]
    fn the_usage_event_keeps_the_totals_without_the_model_rows() {
        assert!(usage_event(&Usage::default()).is_none());
        let mut usage = Usage::default();
        usage.record("deepseek-v4-pro", false, &json!({"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120}));
        usage.cost_usd = Some(0.5);
        let event = usage_event(&usage).unwrap();
        assert_eq!((event["kind"].as_str(), event["total_tokens"].as_u64(), event["cost_usd"].as_f64()), (Some("usage"), Some(120), Some(0.5)));
        assert!(event.get("models").is_none() && event["at"].is_u64());
    }
}
