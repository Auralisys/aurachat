//! `team_package` (contracts §4.6): several `manage_agents` changes proposed together in one card.
//! The user applies or rejects the whole package; apply runs every change through the same services
//! as the UI and reports the ones that failed (`partial`), each change journaled on its agent.
use super::{agents, journal, new_id, now, parse_json, remember, remembered, Actor, Ctx, Entry, Grant};
use crate::localdb::sql;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub(crate) const OPS: [&str; 5] = ["create", "update", "move", "pause", "resume"];
const MAX_CHANGES: usize = 20;
const COLUMNS: &str = "id,conversation_id,changes,state,errors,request_ref,author,created_at,decided_at";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({"id": r.get::<_, String>(0)?, "conversation_id": r.get::<_, String>(1)?, "changes": parse_json(&r.get::<_, String>(2)?),
        "state": r.get::<_, String>(3)?, "errors": parse_json(&r.get::<_, String>(4)?), "request_ref": r.get::<_, Option<String>>(5)?.map(|s| parse_json(&s)),
        "author": r.get::<_, String>(6)?, "created_at": r.get::<_, i64>(7)?, "decided_at": r.get::<_, Option<i64>>(8)?}))
}

pub(crate) fn get(c: &Connection, id: &str) -> Result<Value, String> {
    sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_packages WHERE id=?1"), [id], row).optional())?.ok_or_else(|| "package_not_found".into())
}

/// One change in its stored shape: `{op, agent_id?, ref?, draft?|patch?|reports_to?}`.
pub(crate) fn normalize(change: &Value, c: &Connection, refs: &[String]) -> Result<Value, String> {
    let object = change.as_object().ok_or("invalid_change")?;
    let op = object.get("op").and_then(Value::as_str).filter(|op| OPS.contains(op)).ok_or("invalid_change")?;
    let rest = |skip: &[&str]| -> Map<String, Value> { object.iter().filter(|(k, _)| !skip.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect() };
    let boss_ok = |boss: &Value| -> Result<(), String> {
        match boss {
            Value::Null => Ok(()),
            Value::String(b) if b.starts_with("ref:") => if refs.iter().any(|x| Some(x.as_str()) == b.strip_prefix("ref:")) { Ok(()) } else { Err("invalid_ref".into()) },
            Value::String(b) => if agent_live(c, b)? { Ok(()) } else { Err("agent_not_found".into()) },
            _ => Err("invalid_change".into()),
        }
    };
    if op == "create" {
        let draft = match object.get("draft") { Some(Value::Object(d)) => d.clone(), Some(_) => return Err("invalid_change".into()), None => rest(&["op", "ref"]) };
        if draft.get("name").and_then(Value::as_str).is_none_or(|n| n.trim().is_empty()) { return Err("name_required".into()); }
        boss_ok(draft.get("reports_to").unwrap_or(&Value::Null))?;
        let mut out = json!({"op": "create", "draft": draft});
        if let Some(r) = object.get("ref") { out["ref"] = json!(r.as_str().filter(|r| !r.is_empty() && !refs.iter().any(|x| x == r)).ok_or("invalid_ref")?); }
        return Ok(out);
    }
    let agent = object.get("agent_id").or(object.get("id")).and_then(Value::as_str).ok_or("agent_not_found")?;
    if !agent_live(c, agent)? { return Err("agent_not_found".into()); }
    Ok(match op {
        "update" => {
            let patch = match object.get("patch") { Some(Value::Object(p)) => p.clone(), Some(_) => return Err("invalid_change".into()), None => rest(&["op", "agent_id", "id"]) };
            if patch.is_empty() { return Err("invalid_change".into()); }
            if let Some(boss) = patch.get("reports_to") { boss_ok(boss)?; }
            json!({"op": "update", "agent_id": agent, "patch": patch})
        }
        "move" => {
            let boss = object.get("reports_to").cloned().unwrap_or(Value::Null);
            boss_ok(&boss)?;
            json!({"op": "move", "agent_id": agent, "reports_to": boss})
        }
        _ => json!({"op": op, "agent_id": agent}),
    })
}

fn agent_live(c: &Connection, id: &str) -> Result<bool, String> {
    Ok(sql(c.query_row("SELECT count(*) FROM agents WHERE id=?1 AND deleted_at IS NULL", [id], |r| r.get::<_, i64>(0)))? > 0)
}

/// Stores a package proposed in `conversation` (the team chat or an agent's chat).
pub(crate) fn propose(cx: &Ctx, actor: &Actor, conversation: &str, changes: &Value, request_ref: Option<&Value>, key: Option<&str>) -> Result<Value, String> {
    let list = changes.as_array().filter(|c| !c.is_empty()).ok_or("invalid_change")?;
    if list.len() > MAX_CHANGES { return Err("too_many_changes".into()); }
    cx.db()?.write(|tx| {
        if let Some(done) = remembered(tx, "package_propose", key)? { return get(tx, done["id"].as_str().unwrap_or_default()); }
        let mut refs = vec![];
        let mut normalized = vec![];
        for (index, change) in list.iter().enumerate() {
            let change = normalize(change, tx, &refs).map_err(|error| format!("{error}@{index}"))?;
            if let Some(r) = change["ref"].as_str() { refs.push(r.to_string()); }
            normalized.push(change);
        }
        let id = new_id("pkg_");
        sql(tx.execute("INSERT INTO agent_packages(id,conversation_id,changes,state,request_ref,author,created_at) VALUES(?1,?2,?3,'proposed',?4,?5,?6)",
            rusqlite::params![id, conversation, json!(normalized).to_string(), request_ref.filter(|r| !r.is_null()).map(Value::to_string), actor.label(), now()]))?;
        for change in &normalized {
            if let Some(agent) = change["agent_id"].as_str() {
                journal(tx, Entry { agent, actor: actor.label(), action: change["op"].as_str().unwrap_or("update"), request_ref, grant: None, before: None, after: None,
                    outcome: "proposed", detail: json!({"package_id": id, "change": change}) })?;
            }
        }
        remember(tx, "package_propose", key, &json!({"id": id}))?;
        get(tx, &id)
    })
}

/// Replaces `ref:<name>` bosses with the ids created earlier in the same package.
fn resolve(value: &Value, created: &HashMap<String, String>) -> Result<Value, String> {
    match value.as_str().and_then(|b| b.strip_prefix("ref:")) {
        Some(r) => created.get(r).map(|id| json!(id)).ok_or_else(|| "invalid_ref".into()),
        None => Ok(value.clone()),
    }
}

/// Runs one normalized change through the agent services; returns the agent it touched.
pub(crate) fn run(cx: &Ctx, actor: &Actor, grant: &Grant, change: &Value, request_ref: Option<&Value>, created: &mut HashMap<String, String>) -> Result<String, String> {
    let actor = actor.clone();
    let agent = change["agent_id"].as_str().unwrap_or_default();
    match change["op"].as_str().unwrap_or_default() {
        "create" => {
            let mut draft = change["draft"].clone();
            if let Some(boss) = draft.get("reports_to") { draft["reports_to"] = resolve(boss, created)?; }
            let made = agents::create(cx, &actor, grant, &draft, request_ref, None)?;
            let id = made["id"].as_str().unwrap_or_default().to_string();
            if let Some(r) = change["ref"].as_str() { created.insert(r.into(), id.clone()); }
            Ok(id)
        }
        "update" => {
            let mut patch = change["patch"].clone();
            if let Some(boss) = patch.get("reports_to") { patch["reports_to"] = resolve(boss, created)?; }
            agents::update(cx, &actor, grant, agent, &patch, request_ref).map(|_| agent.into())
        }
        "move" => agents::update(cx, &actor, grant, agent, &json!({"reports_to": resolve(&change["reports_to"], created)?}), request_ref).map(|_| agent.into()),
        "pause" => agents::set_state(cx, &actor, grant, agent, "paused", request_ref).map(|_| agent.into()),
        "resume" => agents::set_state(cx, &actor, grant, agent, "active", request_ref).map(|_| agent.into()),
        _ => Err("invalid_change".into()),
    }
}

/// `agent_package_apply` (the user's action): runs every change; failures are reported per change
/// (`{index, op, error}`) and the package becomes `partial`. Returns the package and the touched agents.
pub(crate) fn apply(cx: &Ctx, id: &str) -> Result<(Value, Vec<String>), String> {
    let grant = Grant::Package(id.to_string());
    apply_as(cx, id, &Actor::User, &|_, _| Ok(grant.clone()))
}

/// Applies a proposed package as `actor`; `grant_for` authorizes each change right before it runs
/// (the package itself for the user, a covering mandate for a boss agent).
pub(crate) fn apply_as(cx: &Ctx, id: &str, actor: &Actor, grant_for: &dyn Fn(&Value, &HashMap<String, String>) -> Result<Grant, String>) -> Result<(Value, Vec<String>), String> {
    let db = cx.db()?;
    let package = db.read(|c| Ok(get(c, id)))??;
    if package["state"] != "proposed" { return Ok((package, vec![])); }
    let request_ref = package["request_ref"].clone();
    let request_ref = (!request_ref.is_null()).then_some(&request_ref);
    let (mut errors, mut touched, mut created) = (vec![], vec![], HashMap::new());
    for (index, change) in package["changes"].as_array().into_iter().flatten().enumerate() {
        let grant = grant_for(change, &created);
        let result = match &grant { Ok(grant) => run(cx, actor, grant, change, request_ref, &mut created), Err(error) => Err(error.clone()) };
        match result {
            Ok(agent) => touched.push(agent),
            Err(error) => {
                if let Some(agent) = change["agent_id"].as_str() {
                    db.write(|tx| journal(tx, Entry { agent, actor: actor.label(), action: change["op"].as_str().unwrap_or("update"), request_ref,
                        grant: grant.as_ref().ok(), before: None, after: None, outcome: "failed", detail: json!({"package_id": id, "error": error}) }))?;
                }
                errors.push(json!({"index": index, "op": change["op"], "error": error}));
            }
        }
    }
    let state = if errors.is_empty() { "applied" } else { "partial" };
    let package = db.write(|tx| {
        sql(tx.execute("UPDATE agent_packages SET state=?2, errors=?3, decided_at=?4 WHERE id=?1", rusqlite::params![id, state, json!(errors).to_string(), now()]))?;
        get(tx, id)
    })?;
    Ok((package, touched))
}

pub(crate) fn reject(cx: &Ctx, id: &str) -> Result<Value, String> {
    cx.db()?.write(|tx| {
        let package = get(tx, id)?;
        match package["state"].as_str() {
            Some("rejected") => return Ok(package),
            Some("proposed") => {}
            _ => return Err("package_decided".into()),
        }
        sql(tx.execute("UPDATE agent_packages SET state='rejected', decided_at=?2 WHERE id=?1", rusqlite::params![id, now()]))?;
        for change in package["changes"].as_array().into_iter().flatten() {
            if let Some(agent) = change["agent_id"].as_str() {
                journal(tx, Entry { agent, actor: "user".into(), action: change["op"].as_str().unwrap_or("update"), request_ref: None, grant: Some(&Grant::User),
                    before: None, after: None, outcome: "rejected", detail: json!({"package_id": id}) })?;
            }
        }
        get(tx, id)
    })
}

/// `team_package` card.
pub(crate) fn card(package: &Value, c: &Connection) -> Value {
    let name = |id: &str| -> String { c.query_row("SELECT name FROM agents WHERE id=?1", [id], |r| r.get(0)).unwrap_or_else(|_| id.to_string()) };
    let lines: Vec<String> = package["changes"].as_array().into_iter().flatten().map(|change| {
        let who = change["agent_id"].as_str().map(name).or_else(|| change["draft"]["name"].as_str().map(str::to_string)).unwrap_or_default();
        format!("{} {who}", change["op"].as_str().unwrap_or(""))
    }).collect();
    json!({"type": "team_package", "id": format!("package:{}", package["id"].as_str().unwrap_or("")), "package_id": package["id"], "changes": package["changes"],
        "state": package["state"], "errors": package["errors"], "title": "Modifiche alla squadra", "text": lines.join("\n")})
}
