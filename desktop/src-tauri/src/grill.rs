//! Grilling: in training chats every question the agent asks with `ask_user` becomes a persistent decision
//! node (question, options, recommendation, answer, round, state). The Decisioni panel lists and edits them
//! through the same functions the question flow uses.
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{Emitter, Manager};

use crate::localdb::{sql, LocalDb};
use crate::questions::{Answer, Question};

pub const STATES: [&str; 5] = ["open", "decided", "skipped", "deferred", "changed"];

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct GrillNode {
    pub id: String,
    pub chat_id: String,
    pub agent_id: Option<String>,
    pub parent_id: Option<String>,
    pub question: String,
    pub title: Option<String>,
    pub options: Vec<String>,
    pub recommended: Option<String>,
    pub why: Option<String>,
    pub answer: Option<String>,
    pub state: String,
    pub round: i64,
    pub source_message_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Default, Deserialize)]
pub struct Patch {
    #[serde(default)]
    pub answer: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

const COLUMNS: &str = "id, chat_id, agent_id, parent_id, question, title, options, recommended, why, answer, state, round, source_message_id, created_at, updated_at";

fn node(row: &rusqlite::Row) -> rusqlite::Result<GrillNode> {
    let options: String = row.get(6)?;
    Ok(GrillNode {
        id: row.get(0)?, chat_id: row.get(1)?, agent_id: row.get(2)?, parent_id: row.get(3)?, question: row.get(4)?,
        title: row.get(5)?, options: serde_json::from_str(&options).unwrap_or_default(), recommended: row.get(7)?,
        why: row.get(8)?, answer: row.get(9)?, state: row.get(10)?, round: row.get(11)?, source_message_id: row.get(12)?,
        created_at: row.get(13)?, updated_at: row.get(14)?,
    })
}

fn get(c: &rusqlite::Connection, id: &str) -> rusqlite::Result<Option<GrillNode>> {
    c.query_row(&format!("SELECT {COLUMNS} FROM grill_nodes WHERE id=?1"), [id], node).optional()
}

fn uid() -> String {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!("grill-{}-{}", crate::data::now_millis(), SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// The text kept as the decision: chosen options joined by " | ", then the free text.
fn answer_text(answer: &Answer) -> Option<String> {
    let mut parts: Vec<String> = answer.selected.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if !answer.custom.trim().is_empty() { parts.push(answer.custom.trim().to_string()); }
    (!parts.is_empty()).then(|| parts.join(" | "))
}

/// Writes one node per question of an answered form. Returns false when the chat is not a training chat or
/// the question came from a subagent: only the training conversation itself grills the user.
pub fn record_in(db: &LocalDb, chat_id: &str, subagent: bool, form: &Question, answer: &Answer, source: Option<&str>) -> Result<bool, String> {
    if subagent { return Ok(false); }
    let chat: Option<(String, Option<String>)> = db.read(|c| c.query_row(
        "SELECT type, agent_id FROM conversations WHERE id=?1 AND deleted_at IS NULL", [chat_id], |r| Ok((r.get(0)?, r.get(1)?))).optional())?;
    let Some((kind, agent_id)) = chat else { return Ok(false) };
    if kind != "training" { return Ok(false); }
    let batch = !form.questions.is_empty();
    let questions: Vec<&Question> = if batch { form.questions.iter().collect() } else { vec![form] };
    let answers: Vec<&Answer> = if batch { answer.answers.iter().collect() } else { vec![answer] };
    let round = form.round.unwrap_or(1).max(1) as i64;
    let now = crate::data::now_millis() as i64;
    db.write(|tx| {
        for (index, question) in questions.iter().enumerate() {
            let reply = answers.get(index).copied();
            let parent = match question.title.as_deref().filter(|t| !t.trim().is_empty()) {
                None => None,
                Some(title) => {
                    let found: Option<String> = sql(tx.query_row("SELECT id FROM grill_nodes WHERE chat_id=?1 AND parent_id IS NULL AND title=?2 AND question=''",
                        params![chat_id, title], |r| r.get(0)).optional())?;
                    Some(match found {
                        Some(id) => { sql(tx.execute("UPDATE grill_nodes SET updated_at=?2, round=MIN(round, ?3) WHERE id=?1", params![id, now, round]))?; id }
                        None => {
                            let id = uid();
                            sql(tx.execute("INSERT INTO grill_nodes(id, chat_id, agent_id, parent_id, question, title, options, state, round, created_at, updated_at)
                                VALUES(?1,?2,?3,NULL,'',?4,'[]','open',?5,?6,?6)", params![id, chat_id, agent_id, title, round, now]))?;
                            id
                        }
                    })
                }
            };
            let text = reply.and_then(answer_text);
            let state = match reply.map(|r| r.action.as_str()) {
                Some("answer") => "decided",
                Some("skip") => "skipped",
                _ => "open",
            };
            let options = serde_json::to_string(&question.choices).map_err(|e| e.to_string())?;
            let previous: Option<(String, Option<String>, String)> = sql(tx.query_row(
                "SELECT id, answer, state FROM grill_nodes WHERE chat_id=?1 AND question=?2 AND question<>''",
                params![chat_id, question.question], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional())?;
            match previous {
                None => {
                    sql(tx.execute("INSERT INTO grill_nodes(id, chat_id, agent_id, parent_id, question, title, options, recommended, why, answer, state, round, source_message_id, created_at, updated_at)
                        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14)",
                        params![uid(), chat_id, agent_id, parent, question.question, question.title, options, question.recommended, question.why, text, state, round, source, now]))?;
                }
                Some((id, old_answer, old_state)) => {
                    let was_decided = matches!(old_state.as_str(), "decided" | "changed");
                    // A decision asked again keeps its answer unless the user gives a new one.
                    let (answer, state) = match state {
                        "decided" if was_decided && old_answer != text => (text, "changed"),
                        "decided" => (text, if was_decided { old_state.as_str() } else { "decided" }),
                        _ if was_decided => (old_answer, old_state.as_str()),
                        _ => (old_answer.or(text), state),
                    };
                    sql(tx.execute("UPDATE grill_nodes SET parent_id=COALESCE(?2,parent_id), title=COALESCE(?3,title), options=?4, recommended=?5, why=?6,
                        answer=?7, state=?8, round=MAX(round, ?9), source_message_id=COALESCE(?10,source_message_id), updated_at=?11 WHERE id=?1",
                        params![id, parent, question.title, options, question.recommended, question.why, answer, state, round, source, now]))?;
                }
            }
        }
        Ok(())
    })?;
    Ok(true)
}

/// Hook of `questions::ask`: records the answered form and tells the UI.
pub fn record(runtime: &crate::agent_runs::Runtime, subagent: bool, form: &Question, answer: &Answer, source: Option<&str>) {
    let state = runtime.app.state::<crate::AppState>();
    let Ok(db) = state.store.db(&runtime.owner) else { return };
    match record_in(&db, &runtime.conversation, subagent, form, answer, source) {
        Ok(true) => { let _ = runtime.app.emit("grill-changed", json!({"chat_id": runtime.conversation})); }
        Ok(false) => {}
        Err(error) => eprintln!("grill: {error}"),
    }
}

pub fn list_in(db: &LocalDb, chat_id: Option<&str>, agent_id: Option<&str>) -> Result<Vec<GrillNode>, String> {
    db.read(|c| {
        let (filter, key) = match (chat_id, agent_id) {
            (Some(chat), _) => ("chat_id=?1", chat),
            (None, Some(agent)) => ("(agent_id=?1 OR chat_id IN (SELECT id FROM conversations WHERE agent_id=?1 AND type='training' AND deleted_at IS NULL))", agent),
            (None, None) => return Ok(vec![]),
        };
        let mut stmt = c.prepare(&format!("SELECT {COLUMNS} FROM grill_nodes WHERE {filter} ORDER BY round, created_at, rowid"))?;
        let rows = stmt.query_map([key], node)?.collect::<rusqlite::Result<Vec<_>>>();
        rows
    })
}

pub fn update_in(db: &LocalDb, id: &str, patch: Patch) -> Result<GrillNode, String> {
    if patch.answer.is_none() && patch.state.is_none() { return Err("invalid_grill_patch".into()); }
    if patch.state.as_deref().is_some_and(|s| !STATES.contains(&s)) || patch.answer.as_ref().is_some_and(|a| a.len() > 16000) {
        return Err("invalid_grill_patch".into());
    }
    db.write(|tx| {
        let current = sql(get(tx, id))?.ok_or("grill_node_not_found")?;
        if current.question.is_empty() { return Err("invalid_grill_patch".into()); }
        let answer = match patch.answer.as_deref().map(str::trim) {
            None => current.answer.clone(),
            Some("") => None,
            Some(text) => Some(text.to_string()),
        };
        let state = match patch.state.as_deref() {
            Some(state) => state.to_string(),
            None if answer.is_none() => "open".into(),
            None if answer == current.answer => current.state.clone(),
            None if matches!(current.state.as_str(), "decided" | "changed") => "changed".into(),
            None => "decided".into(),
        };
        if matches!(state.as_str(), "decided" | "changed") && answer.is_none() { return Err("invalid_grill_patch".into()); }
        sql(tx.execute("UPDATE grill_nodes SET answer=?2, state=?3, updated_at=?4 WHERE id=?1",
            params![id, answer, state, crate::data::now_millis() as i64]))?;
        Ok(sql(get(tx, id))?.unwrap())
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn grill_nodes(state: tauri::State<'_, crate::AppState>, chat_id: Option<String>, agent_id: Option<String>) -> Result<Vec<GrillNode>, String> {
    let owner = state.firestore.uid().ok_or("login_required")?;
    list_in(&*state.store.db(&owner)?, chat_id.as_deref(), agent_id.as_deref())
}

#[tauri::command(rename_all = "snake_case")]
pub fn grill_node_update(app: tauri::AppHandle, state: tauri::State<'_, crate::AppState>, id: String, patch: Patch) -> Result<GrillNode, String> {
    let owner = state.firestore.uid().ok_or("login_required")?;
    let node = update_in(&*state.store.db(&owner)?, &id, patch)?;
    app.emit("grill-changed", json!({"chat_id": node.chat_id})).map_err(|e| e.to_string())?;
    Ok(node)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> LocalDb {
        let db = LocalDb::memory().unwrap();
        db.write(|tx| {
            for (id, kind, agent) in [("train", "training", Some("rodrigo")), ("direct", "chat", Some("rodrigo")), ("plain", "chat", None)] {
                sql(tx.execute("INSERT INTO conversations(id, type, agent_id) VALUES(?1,?2,?3)", params![id, kind, agent]))?;
            }
            Ok(())
        }).unwrap();
        db
    }
    fn form(value: serde_json::Value) -> Question { serde_json::from_value(value).unwrap() }
    fn reply(value: serde_json::Value) -> Answer { serde_json::from_value(value).unwrap() }
    fn batch() -> Question {
        form(json!({"round":2,"questions":[
            {"question":"Dove continuo?","title":"Limiti d'uso","choices":["Claude Code","AuraChat"],"recommended":"Claude Code","why":"Dal registro"},
            {"question":"Avviso prima del blocco?","title":"Limiti d'uso","choices":["90%","95%"],"multi_select":true},
            {"question":"Aprire PR senza chiedere?","title":"Pull request","choices":["Sì","No"]},
            {"question":"Lingua?"}]}))
    }

    #[test]
    fn answers_become_decisions_only_in_training_chats() {
        let db = db();
        let answer = reply(json!({"action":"answer","answers":[
            {"action":"answer","selected":["Claude Code"]},
            {"action":"answer","selected":["90%","95%"],"custom":"solo di giorno"},
            {"action":"skip"},
            {"action":"answer","custom":"italiano"}]}));
        for chat in ["direct", "plain", "missing"] {
            assert!(!record_in(&db, chat, false, &batch(), &answer, Some("call:1")).unwrap());
        }
        assert!(!record_in(&db, "train", true, &batch(), &answer, None).unwrap(), "subagent questions are not grilling");
        assert!(list_in(&db, None, Some("rodrigo")).unwrap().is_empty());
        assert!(record_in(&db, "train", false, &batch(), &answer, Some("call:1")).unwrap());
        let nodes = list_in(&db, Some("train"), None).unwrap();
        let topics: Vec<_> = nodes.iter().filter(|n| n.question.is_empty()).map(|n| n.title.clone().unwrap()).collect();
        assert_eq!(topics, vec!["Limiti d'uso", "Pull request"]);
        let leaf = |q: &str| nodes.iter().find(|n| n.question == q).unwrap().clone();
        let first = leaf("Dove continuo?");
        assert_eq!((first.state.as_str(), first.answer.as_deref(), first.round), ("decided", Some("Claude Code"), 2));
        assert_eq!((first.recommended.as_deref(), first.why.as_deref(), first.source_message_id.as_deref()), (Some("Claude Code"), Some("Dal registro"), Some("call:1")));
        assert_eq!(first.options, vec!["Claude Code", "AuraChat"]);
        assert_eq!(first.agent_id.as_deref(), Some("rodrigo"));
        assert_eq!(first.parent_id, leaf("Avviso prima del blocco?").parent_id, "same title, same topic");
        assert_eq!(leaf("Avviso prima del blocco?").answer.as_deref(), Some("90% | 95% | solo di giorno"));
        assert_eq!(leaf("Aprire PR senza chiedere?").state, "skipped");
        assert_eq!((leaf("Lingua?").parent_id, leaf("Lingua?").answer), (None, Some("italiano".into())));
        assert_eq!(list_in(&db, None, Some("rodrigo")).unwrap(), nodes, "an agent sees the nodes of its training chats");
    }

    #[test]
    fn partial_exits_leave_open_nodes_and_reanswers_mark_changes() {
        let db = db();
        let discuss = reply(json!({"action":"discuss","answers":[{"action":"answer","selected":["AuraChat"]},{"action":"discuss"}]}));
        record_in(&db, "train", false, &batch(), &discuss, Some("call:1")).unwrap();
        let states = |db: &LocalDb| list_in(db, Some("train"), None).unwrap().into_iter().filter(|n| !n.question.is_empty())
            .map(|n| (n.question, n.state, n.answer)).collect::<Vec<_>>();
        assert_eq!(states(&db), vec![
            ("Dove continuo?".into(), "decided".into(), Some("AuraChat".into())),
            ("Avviso prima del blocco?".into(), "open".into(), None),
            ("Aprire PR senza chiedere?".into(), "open".into(), None),
            ("Lingua?".into(), "open".into(), None)]);
        let again = form(json!({"question":"Dove continuo?","title":"Limiti d'uso","choices":["Claude Code","AuraChat"],"round":3}));
        record_in(&db, "train", false, &again, &reply(json!({"action":"answer","selected":["Claude Code"]})), Some("call:2")).unwrap();
        record_in(&db, "train", false, &again, &reply(json!({"action":"skip"})), Some("call:3")).unwrap();
        let node = list_in(&db, Some("train"), None).unwrap().into_iter().find(|n| n.question == "Dove continuo?").unwrap();
        assert_eq!((node.state.as_str(), node.answer.as_deref(), node.round), ("changed", Some("Claude Code"), 3), "a skip keeps an earlier decision");
        assert_eq!(list_in(&db, Some("train"), None).unwrap().iter().filter(|n| n.question == "Dove continuo?").count(), 1);
        let cancel = reply(json!({"action":"cancel","answers":[]}));
        record_in(&db, "train", false, &batch(), &cancel, None).unwrap();
        assert_eq!(list_in(&db, Some("train"), None).unwrap().into_iter().find(|n| n.question == "Dove continuo?").unwrap().state, "changed");
    }

    #[test]
    fn updates_validate_patches_and_track_changes() {
        let db = db();
        record_in(&db, "train", false, &batch(), &reply(json!({"action":"cancel","answers":[]})), None).unwrap();
        let nodes = list_in(&db, Some("train"), None).unwrap();
        let leaf = nodes.iter().find(|n| n.question == "Dove continuo?").unwrap();
        let topic = nodes.iter().find(|n| n.question.is_empty()).unwrap();
        assert_eq!(update_in(&db, "nope", Patch {state:Some("decided".into()),..Default::default()}).unwrap_err(), "grill_node_not_found");
        for patch in [Patch::default(), Patch {state:Some("closed".into()),..Default::default()}, Patch {state:Some("decided".into()),..Default::default()}] {
            assert_eq!(update_in(&db, &leaf.id, patch).unwrap_err(), "invalid_grill_patch");
        }
        assert_eq!(update_in(&db, &topic.id, Patch {state:Some("deferred".into()),..Default::default()}).unwrap_err(), "invalid_grill_patch");
        let decided = update_in(&db, &leaf.id, Patch {answer:Some(" AuraChat ".into()),..Default::default()}).unwrap();
        assert_eq!((decided.state.as_str(), decided.answer.as_deref()), ("decided", Some("AuraChat")));
        let changed = update_in(&db, &leaf.id, Patch {answer:Some("Claude Code".into()),..Default::default()}).unwrap();
        assert_eq!(changed.state, "changed");
        let deferred = update_in(&db, &leaf.id, Patch {state:Some("deferred".into()),..Default::default()}).unwrap();
        assert_eq!((deferred.state.as_str(), deferred.answer.as_deref()), ("deferred", Some("Claude Code")));
        let cleared = update_in(&db, &leaf.id, Patch {answer:Some(String::new()),..Default::default()}).unwrap();
        assert_eq!((cleared.state.as_str(), cleared.answer.as_deref()), ("open", None));
        assert!(serde_json::from_value::<Patch>(json!({"state":"open"})).is_ok());
        let value = serde_json::to_value(&cleared).unwrap();
        for key in ["id","chat_id","parent_id","question","title","recommended","why","answer","state","round","source_message_id","created_at","updated_at"] {
            assert!(value.get(key).is_some(), "GrillNode keeps the contract field {key}");
        }
    }

    #[test]
    fn old_question_forms_still_parse_and_record() {
        let db = db();
        let legacy = form(json!({"question":"Procedo?","choices":["Sì","No"]}));
        assert!(record_in(&db, "train", false, &legacy, &reply(json!({"action":"answer","selected":["Sì"]})), None).unwrap());
        let node = list_in(&db, Some("train"), None).unwrap().pop().unwrap();
        assert_eq!((node.parent_id, node.round, node.title, node.recommended), (None, 1, None, None));
        let definition = crate::questions::definition();
        let fields = &definition["function"]["parameters"]["properties"]["questions"]["items"]["properties"];
        for key in ["question","choices","multi_select","title","recommended","why"] { assert!(fields.get(key).is_some(), "{key}"); }
        assert!(definition["function"]["parameters"]["properties"].get("round").is_some());
        assert!(definition["function"]["parameters"].get("required").is_none(), "no new required field");
    }
}
