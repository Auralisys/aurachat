//! Mandates (plan §10): granted only by the user's own action in the UI, tied to a real user message,
//! limited in scope, count and time, revocable. A boss with a mandate applies changes for agents
//! below it without asking each time; outside it the change becomes a proposal for the user.
//! Messages between agents never reach this module's `grant`.
use super::org::Org;
use super::{journal, new_id, now, parse_json, Ctx, Entry, Grant};
use crate::localdb::sql;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Map, Value};

pub(crate) const ACTIONS: [&str; 3] = ["create", "train", "organize"];
const DEFAULT_DAYS: i64 = 30;
const COLUMNS: &str = "id,grantee,scope,limits,request_ref,created_at,expires_at,revoked_at";

/// What a mandate must cover: an existing agent, a new agent under `boss`, or a move.
pub(crate) enum Target<'a> { Agent(&'a str), Create { boss: Option<&'a str>, role: &'a str }, Move { agent: &'a str, boss: Option<&'a str> } }

fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let (expires, revoked): (Option<i64>, Option<i64>) = (r.get(6)?, r.get(7)?);
    let state = if revoked.is_some() { "revoked" } else if expires.is_some_and(|e| e <= now()) { "expired" } else { "active" };
    Ok(json!({"id": r.get::<_, String>(0)?, "grantee": r.get::<_, String>(1)?, "scope": parse_json(&r.get::<_, String>(2)?),
        "limits": parse_json(&r.get::<_, String>(3)?), "request_ref": parse_json(&r.get::<_, String>(4)?), "created_at": r.get::<_, i64>(5)?,
        "expires_at": expires, "revoked_at": revoked, "state": state}))
}

fn by_id(c: &Connection, id: &str) -> Result<Value, String> {
    sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_mandates WHERE id=?1"), [id], row).optional())?.ok_or_else(|| "mandate_not_found".into())
}

pub(crate) fn list(c: &Connection, grantee: Option<&str>) -> rusqlite::Result<Vec<Value>> {
    c.prepare(&format!("SELECT {COLUMNS} FROM agent_mandates WHERE ?1 IS NULL OR grantee=?1 ORDER BY created_at DESC"))?.query_map([grantee], row)?.collect()
}

pub(crate) fn active(c: &Connection, grantee: &str, at: i64) -> rusqlite::Result<Vec<Value>> {
    c.prepare(&format!("SELECT {COLUMNS} FROM agent_mandates WHERE grantee=?1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>?2) ORDER BY created_at"))?
        .query_map(rusqlite::params![grantee, at], row)?.collect()
}

fn strings(value: Option<&Value>, error: &str) -> Result<Option<Vec<String>>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) if !items.is_empty() => items.iter().map(|v| v.as_str().filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string())
            .ok_or_else(|| error.to_string())).collect::<Result<Vec<_>, _>>().map(Some),
        _ => Err(error.into()),
    }
}

fn scope(value: &Value) -> Result<Value, String> {
    let object = value.as_object().ok_or("invalid_scope")?;
    if object.keys().any(|k| !["actions", "agents", "roles", "project_id"].contains(&k.as_str())) { return Err("invalid_scope".into()); }
    let mut actions = strings(object.get("actions"), "invalid_scope")?.ok_or("invalid_scope")?;
    if actions.iter().any(|a| !ACTIONS.contains(&a.as_str())) { return Err("invalid_scope".into()); }
    actions.sort();
    actions.dedup();
    let mut out = Map::new();
    out.insert("actions".into(), json!(actions));
    if let Some(agents) = strings(object.get("agents"), "invalid_scope")? { out.insert("agents".into(), json!(agents)); }
    if let Some(roles) = strings(object.get("roles"), "invalid_scope")? { out.insert("roles".into(), json!(roles)); }
    match object.get("project_id") { None | Some(Value::Null) => {}, Some(Value::String(p)) if !p.is_empty() => { out.insert("project_id".into(), json!(p)); }, _ => return Err("invalid_scope".into()) }
    Ok(Value::Object(out))
}

fn limits(value: &Value, t: i64) -> Result<Value, String> {
    let empty = Map::new();
    let object = match value { Value::Null => &empty, Value::Object(o) => o, _ => return Err("invalid_limits".into()) };
    if object.keys().any(|k| k != "max_agents" && k != "expires_at") { return Err("invalid_limits".into()); }
    let mut out = Map::new();
    match object.get("max_agents") { None | Some(Value::Null) => {}, Some(v) => { out.insert("max_agents".into(), json!(v.as_i64().filter(|n| *n > 0).ok_or("invalid_limits")?)); } }
    let expires = match object.get("expires_at") { None | Some(Value::Null) => t + DEFAULT_DAYS * 86_400_000, Some(v) => v.as_i64().filter(|e| *e > t).ok_or("invalid_limits")? };
    out.insert("expires_at".into(), json!(expires));
    Ok(Value::Object(out))
}

/// The user message a mandate comes from: it must exist, be written by the user (role `user`, no
/// author) and not be a message relayed from an agent.
fn user_message(c: &Connection, request_ref: &Value) -> Result<Value, String> {
    let (Some(chat), Some(index)) = (request_ref["conversation_id"].as_str(), request_ref["message_index"].as_u64()) else { return Err("invalid_request_ref".into()) };
    let live: i64 = sql(c.query_row("SELECT count(*) FROM conversations WHERE id=?1 AND deleted_at IS NULL", [chat], |r| r.get(0)))?;
    if live == 0 { return Err("invalid_request_ref".into()); }
    let messages = crate::store::read_messages(c, chat)?;
    match messages.get(index as usize) {
        Some(m) if m.role == "user" && m.author.is_none() && !m.content.trim().is_empty() => Ok(json!({"conversation_id": chat, "message_index": index})),
        _ => Err("invalid_request_ref".into()),
    }
}

/// `agent_mandate_grant`: only the UI command calls this, on the user's own action.
pub(crate) fn grant(cx: &Ctx, grantee: &str, scope_value: &Value, limits_value: &Value, request_ref: &Value) -> Result<Value, String> {
    let t = now();
    let (scope, limits) = (scope(scope_value)?, limits(limits_value, t)?);
    cx.db()?.write(|tx| {
        let live: i64 = sql(tx.query_row("SELECT count(*) FROM agents WHERE id=?1 AND deleted_at IS NULL", [grantee], |r| r.get(0)))?;
        if live == 0 { return Err("agent_not_found".into()); }
        let request_ref = user_message(tx, request_ref)?;
        let id = new_id("md_");
        sql(tx.execute("INSERT INTO agent_mandates(id,grantee,scope,limits,request_ref,created_at,expires_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![id, grantee, scope.to_string(), limits.to_string(), request_ref.to_string(), t, limits["expires_at"].as_i64()]))?;
        journal(tx, Entry { agent: grantee, actor: "user".into(), action: "mandate_grant", request_ref: Some(&request_ref), grant: Some(&Grant::User),
            before: None, after: None, outcome: "ok", detail: json!({"mandate_id": id, "scope": scope, "limits": limits}) })?;
        by_id(tx, &id)
    })
}

pub(crate) fn revoke(cx: &Ctx, id: &str) -> Result<Value, String> {
    cx.db()?.write(|tx| {
        let mandate = by_id(tx, id)?;
        if mandate["revoked_at"].is_null() {
            sql(tx.execute("UPDATE agent_mandates SET revoked_at=?2 WHERE id=?1", rusqlite::params![id, now()]))?;
            journal(tx, Entry { agent: mandate["grantee"].as_str().unwrap_or_default(), actor: "user".into(), action: "mandate_revoke", request_ref: None,
                grant: Some(&Grant::User), before: None, after: None, outcome: "ok", detail: json!({"mandate_id": id}) })?;
        }
        by_id(tx, id)
    })
}

fn listed(org: &Org, filter: &Value, id: &str) -> bool {
    filter.as_array().is_none_or(|ids| ids.iter().filter_map(Value::as_str).any(|f| f == id || org.is_above(f, id)))
}

fn role_ok(filter: &Value, role: &str) -> bool {
    filter.as_array().is_none_or(|roles| roles.iter().filter_map(Value::as_str).any(|r| r.eq_ignore_ascii_case(role.trim())))
}

/// Whether `m` lets `grantee` do `action` on `target`, from a turn in a chat of `project`.
fn covers(c: &Connection, org: &Org, grantee: &str, m: &Value, action: &str, target: &Target, project: Option<&str>) -> rusqlite::Result<bool> {
    let scope = &m["scope"];
    if !scope["actions"].as_array().is_some_and(|a| a.iter().any(|x| x == action)) { return Ok(false); }
    if scope["project_id"].as_str().is_some_and(|p| project != Some(p)) { return Ok(false); }
    let under = |id: &str| org.is_above(grantee, id);
    let boss_ok = |boss: Option<&str>| boss.is_some_and(|b| b == grantee || under(b));
    let role_of = |id: &str| -> rusqlite::Result<String> { c.query_row("SELECT role FROM agents WHERE id=?1", [id], |r| r.get(0)) };
    Ok(match target {
        Target::Agent(id) => under(id) && listed(org, &scope["agents"], id) && role_ok(&scope["roles"], &role_of(id)?),
        Target::Move { agent, boss } => under(agent) && boss_ok(*boss) && listed(org, &scope["agents"], agent) && role_ok(&scope["roles"], &role_of(agent)?),
        Target::Create { boss, role } => {
            let within_count = match m["limits"]["max_agents"].as_i64() {
                Some(max) => c.query_row("SELECT count(*) FROM agent_journal WHERE action='create' AND outcome='ok' AND authorization=?1",
                    [format!("mandate:{}", m["id"].as_str().unwrap_or_default())], |r| r.get::<_, i64>(0))? < max,
                None => true,
            };
            boss_ok(*boss) && within_count && role_ok(&scope["roles"], role)
                && boss.is_some_and(|b| b == grantee || listed(org, &scope["agents"], b) || scope["agents"].is_null())
        }
    })
}

/// The active mandate of `grantee` that covers the change requested in `conversation` (a mandate
/// scoped to a project covers only turns in that project's chats): `mandate_required` without any
/// active mandate, `out_of_mandate` when none covers it.
pub(crate) fn authorize(c: &Connection, grantee: &str, action: &str, target: &Target, conversation: Option<&str>) -> Result<String, String> {
    let mandates = sql(active(c, grantee, now()))?;
    if mandates.is_empty() { return Err("mandate_required".into()); }
    let org = sql(Org::load(c))?;
    let project: Option<String> = match conversation {
        Some(id) => sql(c.query_row("SELECT project_id FROM conversations WHERE id=?1", [id], |r| r.get(0)).optional())?.flatten(),
        None => None,
    };
    for m in &mandates {
        if sql(covers(c, &org, grantee, m, action, target, project.as_deref()))? { return Ok(m["id"].as_str().unwrap_or_default().to_string()); }
    }
    Err("out_of_mandate".into())
}

/// `mandate` card.
pub(crate) fn card(m: &Value) -> Value {
    json!({"type": "mandate", "mandate_id": m["id"], "grantee": m["grantee"], "scope": m["scope"], "limits": m["limits"], "state": m["state"],
        "title": "Mandato", "text": format!("Azioni: {}", m["scope"]["actions"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))})
}
