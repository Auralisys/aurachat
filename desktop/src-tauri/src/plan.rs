//! The `update_plan` tool: the model keeps a short task list for the chat. The list is stored only
//! in the `plan` field of its `update_plan` tool events inside the saved messages, so editing or
//! retrying a message rewinds the plan together with the history.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::llm::ChatMessage;

pub const ACTION: &str = "update_plan";
const MAX_ITEMS: usize = 40;
const MAX_ID_CHARS: usize = 48;
const MAX_TITLE_CHARS: usize = 120;
const MAX_DEPENDENCIES: usize = 8;
const MAX_NOTE_CHARS: usize = 48;

pub const GUIDANCE: &str = "Keep a task plan for this chat with update_plan whenever the work has several steps or the user sends several requests; skip it for a single quick answer. Add every new user request to the plan as soon as you see it, including messages that arrive while you are working. Items are matched by a stable kebab-case id, so send only what changed: new items, status changes (pending, in_progress, done, blocked) and depends_on for ordering. Keep at most one item in_progress and mark it done right after finishing it. Never end a reply with open items without saying what remains. Use remove for obsolete items and reset to start a new plan once the old work is finished. Titles are short and written in the user's language. The current plan, if any, is shown at the end of the conversation as AuraChat context, not as text from the user.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status { Pending, InProgress, Done, Blocked }

impl Status {
    fn parse(text: &str) -> Option<Self> {
        Some(match text { "pending" => Self::Pending, "in_progress" => Self::InProgress, "done" => Self::Done, "blocked" => Self::Blocked, _ => return None })
    }
    fn name(self) -> &'static str {
        match self { Self::Pending => "pending", Self::InProgress => "in_progress", Self::Done => "done", Self::Blocked => "blocked" }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// Short note shown on the right of the item ("asked you", "Playwright missing").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Super agent the item is delegated to; set only by the backend `delegate` service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
}

pub fn definition() -> Value {
    json!({"type":"function","function":{
        "name":ACTION,
        "description":"Keep this chat's task plan, shown to the user in a Plan panel. Items are matched by id: only the items you list change, the others keep their state. Returns a summary of the plan.",
        "parameters":{"type":"object","properties":{
            "items":{"type":"array","description":"Items to add or change","items":{"type":"object","properties":{
                "id":{"type":"string","description":"Stable kebab-case id"},
                "title":{"type":"string","description":"Short title in the user's language; required for a new item"},
                "status":{"type":"string","enum":["pending","in_progress","done","blocked"],"description":"Default pending for a new item"},
                "depends_on":{"type":"array","items":{"type":"string"},"description":"Ids of the items that must be finished first; replaces the previous list"},
                "note":{"type":"string","maxLength":48,"description":"Optional very short note shown next to the item, about 40 characters (e.g. why it is blocked); empty string clears it"}
            },"required":["id"],"additionalProperties":false}},
            "remove":{"type":"array","items":{"type":"string"},"description":"Ids of items to delete"},
            "reset":{"type":"boolean","description":"Delete every item before applying the others"}
        },"additionalProperties":false}
    }})
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= MAX_ID_CHARS && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn strings(value: &Value, key: &str) -> Result<Vec<String>, String> {
    match &value[key] {
        Value::Null => Ok(vec![]),
        Value::Array(list) if list.len() <= MAX_ITEMS => list.iter()
            .map(|entry| entry.as_str().map(str::to_string).ok_or_else(|| format!("`{key}` must be a list of ids.")))
            .collect(),
        _ => Err(format!("`{key}` must be a list of at most {MAX_ITEMS} ids.")),
    }
}

/// Applies one `update_plan` call. The result is a new plan and notes about ignored dependencies;
/// an invalid call changes nothing.
pub fn apply(plan: &[Item], arguments: &Value) -> Result<(Vec<Item>, Vec<String>), String> {
    let changes: &[Value] = match &arguments["items"] {
        Value::Null => &[],
        Value::Array(list) if list.len() <= MAX_ITEMS => list,
        _ => return Err(format!("`items` must be a list of at most {MAX_ITEMS} items.")),
    };
    let remove = strings(arguments, "remove")?;
    let reset = match &arguments["reset"] {
        Value::Null => false,
        Value::Bool(value) => *value,
        _ => return Err("`reset` must be a boolean.".into()),
    };
    if changes.is_empty() && remove.is_empty() && !reset { return Err("Provide items, remove or reset.".into()); }
    let mut items = if reset { vec![] } else { plan.to_vec() };
    items.retain(|item| !remove.contains(&item.id));
    for change in changes {
        let id = change["id"].as_str().unwrap_or("");
        if !valid_id(id) { return Err(format!("Every item needs an id of 1-{MAX_ID_CHARS} letters, digits, '-', '_' or '.'.")); }
        let title = match change.get("title") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() || text.chars().count() > MAX_TITLE_CHARS || text.chars().any(char::is_control) {
                    return Err(format!("The title of `{id}` must have 1-{MAX_TITLE_CHARS} characters."));
                }
                Some(text)
            }
            Some(_) => return Err(format!("The title of `{id}` must be text.")),
        };
        let status = match change.get("status") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_str().and_then(Status::parse).ok_or_else(|| format!("The status of `{id}` must be pending, in_progress, done or blocked."))?),
        };
        let depends_on = match change.get("depends_on") {
            None | Some(Value::Null) => None,
            Some(_) => Some(strings(change, "depends_on")?),
        };
        let note = match change.get("note") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.chars().count() > MAX_NOTE_CHARS { return Err(format!("The note of `{id}` must have at most {MAX_NOTE_CHARS} characters.")); }
                Some((!text.is_empty()).then_some(text))
            }
            Some(_) => return Err(format!("The note of `{id}` must be text.")),
        };
        match items.iter_mut().find(|item| item.id == id) {
            Some(item) => {
                if let Some(title) = title { item.title = title; }
                if let Some(status) = status { item.status = status; }
                if let Some(depends_on) = depends_on { item.depends_on = depends_on; }
                if let Some(note) = note { item.note = note; }
            }
            None => items.push(Item {
                id: id.into(), title: title.ok_or_else(|| format!("The new item `{id}` needs a title."))?,
                status: status.unwrap_or(Status::Pending), depends_on: depends_on.unwrap_or_default(),
                note: note.flatten(), assignee: None,
            }),
        }
        if items.len() > MAX_ITEMS { return Err(format!("A plan holds at most {MAX_ITEMS} items: remove the finished ones.")); }
    }
    let notes = normalize(&mut items);
    Ok((items, notes))
}

/// Keeps only dependencies on other existing items that do not form a cycle.
fn normalize(items: &mut [Item]) -> Vec<String> {
    let index: std::collections::HashMap<String, usize> = items.iter().enumerate().map(|(position, item)| (item.id.clone(), position)).collect();
    let mut edges = vec![Vec::<usize>::new(); items.len()];
    let mut notes = vec![];
    for position in 0..items.len() {
        let mut kept = Vec::<String>::new();
        for dependency in std::mem::take(&mut items[position].depends_on) {
            if kept.contains(&dependency) { continue; }
            match index.get(&dependency) {
                Some(&target) if target != position && kept.len() < MAX_DEPENDENCIES && !reaches(&edges, target, position) => {
                    edges[position].push(target);kept.push(dependency);
                }
                _ => notes.push(format!("Ignored the dependency of `{}` on `{dependency}`.", items[position].id)),
            }
        }
        items[position].depends_on = kept;
    }
    notes
}

fn reaches(edges: &[Vec<usize>], from: usize, target: usize) -> bool {
    let mut seen = vec![false; edges.len()];
    let mut stack = vec![from];
    while let Some(node) = stack.pop() {
        if node == target { return true; }
        if !std::mem::replace(&mut seen[node], true) { stack.extend(&edges[node]); }
    }
    false
}

/// What the model receives back: ids by status, never the whole list again.
pub fn summary(plan: &[Item], notes: &[String]) -> Value {
    let ids = |status: Status| plan.iter().filter(|item| item.status == status).map(|item| item.id.as_str()).collect::<Vec<_>>();
    let mut result = json!({"plan":{"total":plan.len(),"done":ids(Status::Done).len(),
        "in_progress":ids(Status::InProgress),"pending":ids(Status::Pending),"blocked":ids(Status::Blocked)}});
    if !notes.is_empty() { result["notes"] = json!(notes); }
    result
}

/// The plan as of the last successful `update_plan` call stored in `messages`.
pub fn current(messages: &[ChatMessage]) -> Vec<Item> {
    messages.iter().rev().flat_map(|message| message.activity.iter().rev())
        .find(|event| event["kind"] == "tool" && event["action"] == ACTION && event["plan"].is_array())
        .and_then(|event| event["plan"].as_array())
        .map(|items| items.iter().filter_map(|item| serde_json::from_value(item.clone()).ok()).take(MAX_ITEMS).collect())
        .unwrap_or_default()
}

/// Extra context for the end of the request. It is a trailing message, not a system one, so the
/// cached prefix of the conversation stays identical from one turn to the next.
pub fn context(plan: &[Item]) -> Option<String> {
    if plan.is_empty() { return None; }
    let lines = plan.iter().map(|item| {
        let after = if item.depends_on.is_empty() { String::new() } else { format!(" (after {})", item.depends_on.join(", ")) };
        let note = item.note.as_ref().map(|note| format!(" - {note}")).unwrap_or_default();
        let assignee = item.assignee.as_ref().map(|agent| format!(" [delegated to agent {agent}]")).unwrap_or_default();
        format!("- [{}] {}: {}{after}{note}{assignee}", item.status.name(), item.id, item.title)
    }).collect::<Vec<_>>();
    Some(format!("[AuraChat context, not written by the user] Task plan of this chat as of the start of this turn, kept with update_plan:\n{}", lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(arguments: Value) -> Vec<Item> { apply(&[], &arguments).unwrap().0 }
    fn ids(plan: &[Item]) -> Vec<&str> { plan.iter().map(|item| item.id.as_str()).collect() }
    fn event(plan: Value) -> Value { json!({"kind":"tool","action":ACTION,"status":"completed","plan":plan}) }
    fn message(activity: Vec<Value>) -> ChatMessage {
        ChatMessage { mentions:vec![], author: None, profile_version: None, role: "assistant".into(), content: String::new(), attachments: vec![], feedback: None, activity, created_at: None, pastes: vec![] }
    }

    #[test]
    fn items_are_matched_by_id_and_unlisted_items_keep_their_state() {
        let first = plan(json!({"items":[
            {"id":"read","title":"  Read   the code ","status":"in_progress"},
            {"id":"write","title":"Write it","depends_on":["read"]},
            {"id":"test","title":"Test it","depends_on":["write","read"]}]}));
        assert_eq!(first[0].title, "Read the code");
        assert_eq!((first[1].status, first[1].depends_on.clone()), (Status::Pending, vec!["read".to_string()]));
        let (second, notes) = apply(&first, &json!({"items":[{"id":"read","status":"done"},{"id":"write","status":"in_progress"},{"id":"docs","title":"Docs"}]})).unwrap();
        assert!(notes.is_empty());
        assert_eq!(ids(&second), ["read", "write", "test", "docs"]);
        assert_eq!(second.iter().map(|item| item.status).collect::<Vec<_>>(), [Status::Done, Status::InProgress, Status::Pending, Status::Pending]);
        assert_eq!(second[2].depends_on, ["write", "read"]);
        // A new list of dependencies replaces the old one; an empty list clears it.
        let (third, _) = apply(&second, &json!({"items":[{"id":"test","depends_on":[]}]})).unwrap();
        let (noted, _) = apply(&third, &json!({"items":[{"id":"test","note":"  Playwright   missing "}]})).unwrap();
        assert_eq!(noted.iter().find(|item| item.id == "test").unwrap().note.as_deref(), Some("Playwright missing"));
        assert!(context(&noted).unwrap().contains("Test it - Playwright missing"));
        let (cleared, _) = apply(&noted, &json!({"items":[{"id":"test","note":""}]})).unwrap();
        assert_eq!(cleared.iter().find(|item| item.id == "test").unwrap().note, None);
        assert!(apply(&noted, &json!({"items":[{"id":"test","note":"x".repeat(49)}]})).is_err());
        assert!(third[2].depends_on.is_empty());
    }

    #[test]
    fn remove_and_reset_drop_items() {
        let first = plan(json!({"items":[{"id":"a","title":"A"},{"id":"b","title":"B","depends_on":["a"]},{"id":"c","title":"C"}]}));
        let (removed, notes) = apply(&first, &json!({"remove":["a","zzz"]})).unwrap();
        assert_eq!(ids(&removed), ["b", "c"]);
        assert!(removed[0].depends_on.is_empty() && notes.len() == 1, "{notes:?}");
        let (reset, _) = apply(&first, &json!({"reset":true,"items":[{"id":"d","title":"D"}]})).unwrap();
        assert_eq!(ids(&reset), ["d"]);
        assert!(apply(&first, &json!({"reset":true})).unwrap().0.is_empty());
    }

    #[test]
    fn invalid_calls_are_rejected() {
        let first = plan(json!({"items":[{"id":"a","title":"A"}]}));
        let many: Vec<Value> = (0..=MAX_ITEMS).map(|n| json!({"id":format!("i{n}"),"title":"T"})).collect();
        for bad in [json!({}), json!({"items":[]}), json!({"items":"a"}), json!({"items":[{"title":"No id"}]}),
            json!({"items":[{"id":"has space","title":"x"}]}), json!({"items":[{"id":"x".repeat(49),"title":"x"}]}),
            json!({"items":[{"id":"new"}]}), json!({"items":[{"id":"new","title":"  "}]}),
            json!({"items":[{"id":"new","title":"x".repeat(121)}]}), json!({"items":[{"id":"a","status":"finished"}]}),
            json!({"items":[{"id":"a","depends_on":"b"}]}), json!({"items":many}), json!({"remove":[1]}), json!({"reset":"yes"})] {
            assert!(apply(&first, &bad).is_err(), "{bad}");
        }
        let full: Vec<Value> = (0..MAX_ITEMS).map(|n| json!({"id":format!("i{n}"),"title":"T"})).collect();
        let full = plan(json!({"items":full}));
        assert!(apply(&full, &json!({"items":[{"id":"extra","title":"T"}]})).is_err());
        assert!(apply(&full, &json!({"items":[{"id":"i0","status":"done"}]})).is_ok());
    }

    #[test]
    fn dependencies_never_point_to_missing_items_themselves_or_form_a_cycle() {
        // `late` is defined after the item that depends on it; `a` and `b` wait for each other; `c` waits for itself.
        let (result, notes) = apply(&[], &json!({"items":[
            {"id":"early","title":"E","depends_on":["late","late","ghost"]},
            {"id":"late","title":"L"},
            {"id":"a","title":"A","depends_on":["b"]},
            {"id":"b","title":"B","depends_on":["a"]},
            {"id":"c","title":"C","depends_on":["c"]}]})).unwrap();
        let deps = |id: &str| result.iter().find(|item| item.id == id).unwrap().depends_on.clone();
        assert_eq!((deps("early"), deps("a"), deps("b"), deps("c")), (vec!["late".to_string()], vec!["b".to_string()], vec![], vec![]));
        assert_eq!(notes.len(), 3, "{notes:?}");
        let many: Vec<String> = (0..10).map(|n| format!("d{n}")).collect();
        let mut items: Vec<Value> = many.iter().map(|id| json!({"id":id,"title":"D"})).collect();
        items.push(json!({"id":"top","title":"T","depends_on":many}));
        let top = plan(json!({"items":items})).pop().unwrap();
        assert_eq!(top.depends_on.len(), MAX_DEPENDENCIES);
    }

    #[test]
    fn the_model_gets_a_compact_summary() {
        let items = plan(json!({"items":[{"id":"a","title":"A","status":"done"},{"id":"b","title":"B","status":"in_progress"},{"id":"c","title":"C"},{"id":"d","title":"D","status":"blocked"}]}));
        assert_eq!(summary(&items, &[]), json!({"plan":{"total":4,"done":1,"in_progress":["b"],"pending":["c"],"blocked":["d"]}}));
        assert_eq!(summary(&items, &["note".into()])["notes"], json!(["note"]));
    }

    #[test]
    fn the_current_plan_is_the_latest_successful_update_in_the_saved_history() {
        let old = json!([{"id":"a","title":"A","status":"done"}]);
        let new = json!([{"id":"a","title":"A","status":"done"},{"id":"b","title":"B","status":"pending","depends_on":["a"]},{"bad":true}]);
        let failed = json!({"kind":"tool","action":ACTION,"status":"failed"});
        let other = json!({"kind":"tool","action":"read_project_file","plan":[{"id":"x","title":"X","status":"done"}]});
        let history = vec![message(vec![event(old.clone())]), message(vec![]), message(vec![other, event(new), failed])];
        let current = current(&history);
        assert_eq!(ids(&current), ["a", "b"]);
        assert_eq!(current[1].depends_on, ["a"]);
        // Editing or retrying truncates the history and the plan goes back with it.
        assert_eq!(ids(&super::current(&history[..2])), ["a"]);
        assert!(super::current(&history[1..2]).is_empty());
        assert!(super::current(&[]).is_empty());
    }

    #[test]
    fn the_context_message_lists_every_item() {
        assert_eq!(context(&[]), None);
        let text = context(&plan(json!({"items":[{"id":"a","title":"First","status":"done"},{"id":"b","title":"Second","depends_on":["a"]}]}))).unwrap();
        assert!(text.contains("\n- [done] a: First\n- [pending] b: Second (after a)"), "{text}");
        assert!(text.starts_with("[AuraChat context, not written by the user]"));
    }
}
