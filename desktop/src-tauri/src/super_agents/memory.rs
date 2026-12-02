//! Memories (FTS5, no embeddings) and training examples of Super agents (plan §8).
use super::{journal, new_id, now, parse_json, Actor, Ctx, Entry};
use crate::localdb::sql;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;

const KINDS: [&str; 3] = ["fact", "decision", "excerpt"];
const MAX_BODY: usize = 4000;
const MAX_PROMPT: usize = 8000;
const MAX_TOKENS: usize = 16;
const COLUMNS: &str = "m.id,m.agent_id,m.project_id,m.kind,m.body,m.source_ref,m.observed_at,m.expires_at,m.superseded_by";
const EXAMPLE_COLUMNS: &str = "id,agent_id,prompt,expected,observed,model,profile_version,status,source_ref,created_at,run_at";

fn memory_row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({"id": r.get::<_, String>(0)?, "agent_id": r.get::<_, String>(1)?, "project_id": r.get::<_, Option<String>>(2)?,
        "kind": r.get::<_, String>(3)?, "body": r.get::<_, String>(4)?, "source_ref": r.get::<_, Option<String>>(5)?.map(|s| parse_json(&s)),
        "observed_at": r.get::<_, i64>(6)?, "expires_at": r.get::<_, Option<i64>>(7)?, "superseded_by": r.get::<_, Option<String>>(8)?}))
}

fn memory_by_id(c: &Connection, agent: &str, id: &str) -> Result<Value, String> {
    sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_memory m WHERE m.id=?1 AND m.agent_id=?2"), [id, agent], memory_row).optional())?
        .ok_or_else(|| "memory_not_found".into())
}

fn live_agent(c: &Connection, agent: &str) -> Result<(), String> {
    let live: i64 = sql(c.query_row("SELECT count(*) FROM agents WHERE id=?1 AND deleted_at IS NULL", [agent], |r| r.get(0)))?;
    if live == 0 { Err("agent_not_found".into()) } else { Ok(()) }
}

fn optional_object(value: &Value, error: &str) -> Result<Option<String>, String> {
    match value { Value::Null => Ok(None), Value::Object(_) => Ok(Some(value.to_string())), _ => Err(error.into()) }
}

/// Adds a memory with its source; `supersedes` retires an older memory, which leaves the search.
pub(crate) fn add(cx: &Ctx, actor: &Actor, agent: &str, memory: &Value) -> Result<Value, String> {
    let kind = memory["kind"].as_str().unwrap_or("fact");
    if !KINDS.contains(&kind) { return Err("invalid_kind".into()); }
    let body = memory["body"].as_str().map(str::trim).unwrap_or("");
    if body.is_empty() { return Err("body_required".into()); }
    if body.chars().count() > MAX_BODY { return Err("body_too_long".into()); }
    let project = match &memory["project_id"] { Value::Null => None, Value::String(s) if !s.is_empty() => Some(s.clone()), _ => return Err("invalid_project".into()) };
    let source = optional_object(&memory["source_ref"], "invalid_source_ref")?;
    let t = now();
    let expires = match &memory["expires_at"] { Value::Null => None, v => Some(v.as_i64().filter(|e| *e > t).ok_or("invalid_expiry")?) };
    let observed = memory["observed_at"].as_i64().unwrap_or(t);
    cx.db()?.write(|tx| {
        live_agent(tx, agent)?;
        let old = match memory["supersedes"].as_str() {
            Some(old) => {
                let previous = memory_by_id(tx, agent, old)?;
                if !previous["superseded_by"].is_null() { return Err("memory_superseded".into()); }
                Some(old.to_string())
            }
            None => None,
        };
        let id = new_id("mem_");
        sql(tx.execute("INSERT INTO agent_memory_fts(body,agent_id,memory_id) VALUES(?1,?2,?3)", rusqlite::params![body, agent, id]))?;
        let rowid = tx.last_insert_rowid();
        sql(tx.execute("INSERT INTO agent_memory(id,agent_id,project_id,kind,body,source_ref,observed_at,expires_at,fts_rowid) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            rusqlite::params![id, agent, project, kind, body, source, observed, expires, rowid]))?;
        if let Some(old) = &old {
            sql(tx.execute("DELETE FROM agent_memory_fts WHERE rowid=(SELECT fts_rowid FROM agent_memory WHERE id=?1)", [old]))?;
            sql(tx.execute("UPDATE agent_memory SET superseded_by=?2, fts_rowid=NULL WHERE id=?1", [old, &id]))?;
        }
        journal(tx, Entry { agent, actor: actor.label(), action: "memory_add", request_ref: None, grant: None, before: None, after: None, outcome: "ok",
            detail: json!({"memory_id": id, "kind": kind, "supersedes": old}) })?;
        memory_by_id(tx, agent, &id)
    })
}

pub(crate) fn forget(cx: &Ctx, actor: &Actor, agent: &str, id: &str) -> Result<(), String> {
    cx.db()?.write(|tx| {
        memory_by_id(tx, agent, id)?;
        sql(tx.execute("DELETE FROM agent_memory_fts WHERE rowid=(SELECT fts_rowid FROM agent_memory WHERE id=?1)", [id]))?;
        sql(tx.execute("DELETE FROM agent_memory WHERE id=?1", [id]))?;
        journal(tx, Entry { agent, actor: actor.label(), action: "memory_forget", request_ref: None, grant: None, before: None, after: None, outcome: "ok",
            detail: json!({"memory_id": id}) })
    })
}

/// FTS5 query: every word quoted (no operators from the user), any of them may match.
fn match_query(query: &str) -> Option<String> {
    let tokens: Vec<String> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(MAX_TOKENS).map(|w| format!("\"{w}\"")).collect();
    (!tokens.is_empty()).then(|| tokens.join(" OR "))
}

/// Live memories (not expired, not superseded) ranked by BM25; an empty query lists the newest.
/// With a project, memories of other projects are excluded (memories without project always count).
pub(crate) fn search(c: &Connection, agent: &str, query: Option<&str>, project: Option<&str>, limit: i64) -> rusqlite::Result<Vec<Value>> {
    let limit = limit.clamp(1, 100);
    let filter = "m.agent_id=?1 AND m.superseded_by IS NULL AND (m.expires_at IS NULL OR m.expires_at>?2) AND (?3 IS NULL OR m.project_id IS NULL OR m.project_id=?3)";
    match query.and_then(match_query) {
        Some(fts) => c.prepare(&format!("SELECT {COLUMNS} FROM agent_memory_fts f JOIN agent_memory m ON m.fts_rowid=f.rowid
            WHERE agent_memory_fts MATCH ?5 AND {filter} ORDER BY bm25(agent_memory_fts) LIMIT ?4"))?
            .query_map(rusqlite::params![agent, now(), project, limit, fts], memory_row)?.collect(),
        None => c.prepare(&format!("SELECT {COLUMNS} FROM agent_memory m WHERE {filter} ORDER BY m.observed_at DESC LIMIT ?4"))?
            .query_map(rusqlite::params![agent, now(), project, limit], memory_row)?.collect(),
    }
}

fn example_row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({"id": r.get::<_, String>(0)?, "agent_id": r.get::<_, String>(1)?, "prompt": r.get::<_, String>(2)?, "expected": r.get::<_, String>(3)?,
        "observed": r.get::<_, Option<String>>(4)?, "model": r.get::<_, Option<String>>(5)?, "profile_version": r.get::<_, Option<i64>>(6)?,
        "status": r.get::<_, String>(7)?, "source_ref": r.get::<_, Option<String>>(8)?.map(|s| parse_json(&s)), "created_at": r.get::<_, i64>(9)?,
        "run_at": r.get::<_, Option<i64>>(10)?}))
}

pub(crate) fn examples(c: &Connection, agent: &str) -> rusqlite::Result<Vec<Value>> {
    c.prepare(&format!("SELECT {EXAMPLE_COLUMNS} FROM agent_examples WHERE agent_id=?1 ORDER BY created_at, id"))?.query_map([agent], example_row)?.collect()
}

fn example_by_id(c: &Connection, agent: &str, id: &str) -> Result<Value, String> {
    sql(c.query_row(&format!("SELECT {EXAMPLE_COLUMNS} FROM agent_examples WHERE id=?1 AND agent_id=?2"), [id, agent], example_row).optional())?
        .ok_or_else(|| "example_not_found".into())
}

pub(crate) fn example_add(cx: &Ctx, actor: &Actor, agent: &str, example: &Value) -> Result<Value, String> {
    let text = |key: &str, max: usize| -> Result<String, String> {
        let value = example[key].as_str().map(str::trim).unwrap_or("");
        if value.is_empty() { return Err(format!("{key}_required")); }
        if value.chars().count() > max { return Err(format!("{key}_too_long")); }
        Ok(value.into())
    };
    let (prompt, expected) = (text("prompt", MAX_PROMPT)?, text("expected", MAX_BODY)?);
    let source = optional_object(&example["source_ref"], "invalid_source_ref")?;
    cx.db()?.write(|tx| {
        live_agent(tx, agent)?;
        let id = new_id("ex_");
        sql(tx.execute("INSERT INTO agent_examples(id,agent_id,prompt,expected,source_ref,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
            rusqlite::params![id, agent, prompt, expected, source, now()]))?;
        journal(tx, Entry { agent, actor: actor.label(), action: "example_add", request_ref: None, grant: None, before: None, after: None, outcome: "ok",
            detail: json!({"example_id": id}) })?;
        example_by_id(tx, agent, &id)
    })
}

pub(crate) struct Answer { pub text: String, pub model: String, pub tokens: i64, pub cost: f64 }
pub(crate) type AnswerFuture<'a> = Pin<Box<dyn Future<Output = Result<Answer, String>> + Send + 'a>>;

/// Answers an example prompt as the agent: the configured provider, or a fake one in tests.
pub(crate) trait Provider: Send + Sync {
    fn answer<'a>(&'a self, system: &'a str, prompt: &'a str) -> AnswerFuture<'a>;
}

fn normalized(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase() }

/// `pass` when the answer contains the expected text (case and spacing ignored); a former pass that
/// now fails is `changed`.
pub(crate) fn status(previous: &str, observed: &str, expected: &str) -> &'static str {
    if normalized(observed).contains(&normalized(expected)) { "pass" } else if previous == "pass" || previous == "changed" { "changed" } else { "fail" }
}

/// Runs examples (all, or `ids`) with the active profile; usage is charged to the agent and the
/// run stops with `budget_exceeded` when the budget runs out.
pub(crate) async fn examples_run(cx: &Ctx<'_>, actor: &Actor, agent: &str, ids: Option<Vec<String>>, provider: &dyn Provider) -> Result<Vec<Value>, String> {
    let db = cx.db()?;
    let (system, version, selected) = db.read(|c| {
        let system = super::runtime::system_for(c, agent)?;
        let all = examples(c, agent)?;
        Ok((system, super::runtime::active_version(c, agent)?, all))
    })?;
    let system = system.ok_or("agent_not_found")?;
    let selected: Vec<Value> = match &ids {
        Some(ids) => ids.iter().map(|id| selected.iter().find(|e| e["id"] == id.as_str()).cloned().ok_or_else(|| "example_not_found".to_string()))
            .collect::<Result<_, _>>()?,
        None => selected,
    };
    let mut results = vec![];
    for example in selected {
        super::runtime::check_budget(&db, agent)?;
        let answer = provider.answer(&system, example["prompt"].as_str().unwrap_or("")).await?;
        let id = example["id"].as_str().unwrap_or_default().to_string();
        let next = status(example["status"].as_str().unwrap_or("pending"), &answer.text, example["expected"].as_str().unwrap_or(""));
        let updated = db.write(|tx| {
            sql(tx.execute("UPDATE agent_examples SET observed=?2, model=?3, profile_version=?4, status=?5, run_at=?6 WHERE id=?1",
                rusqlite::params![id, answer.text, answer.model, version, next, now()]))?;
            super::runtime::record_usage(tx, agent, answer.tokens, answer.cost)?;
            example_by_id(tx, agent, &id)
        })?;
        results.push(updated);
    }
    db.write(|tx| journal(tx, Entry { agent, actor: actor.label(), action: "examples_run", request_ref: None, grant: None, before: Some(version), after: Some(version),
        outcome: "ok", detail: json!({"results": results.iter().map(|e| json!({"id": e["id"], "status": e["status"]})).collect::<Vec<_>>()}) }))?;
    Ok(results)
}
