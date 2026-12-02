//! Versioned profile (plan §8): rules grouped in sections, proposed as drafts with a diff, applied by
//! the user or inside a mandate, rejected, or restored as a new applied version. The active
//! version's `compiled` text is injected in every turn of the agent.
use super::agents::guard;
use super::{journal, new_id, now, parse_json, remember, remembered, Actor, Ctx, Entry, Grant};
use crate::localdb::sql;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};

pub(crate) const SECTIONS: [&str; 5] = ["identity", "tasks", "rules", "preferences", "limits"];
const HEADINGS: [&str; 5] = ["Identity", "Tasks", "Rules", "Preferences", "Limits"];
const MAX_RULE: usize = 2000;
const MAX_RULES: usize = 200;
const COLUMNS: &str = "id,agent_id,version,state,rules,compiled,author,mandate_id,diff,created_at,applied_at,base_version,source_refs";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({"id": r.get::<_, String>(0)?, "agent_id": r.get::<_, String>(1)?, "version": r.get::<_, i64>(2)?, "state": r.get::<_, String>(3)?,
        "rules": parse_json(&r.get::<_, String>(4)?), "compiled": r.get::<_, String>(5)?, "author": r.get::<_, String>(6)?,
        "mandate_id": r.get::<_, Option<String>>(7)?, "diff": parse_json(&r.get::<_, String>(8)?), "created_at": r.get::<_, i64>(9)?,
        "applied_at": r.get::<_, Option<i64>>(10)?, "base_version": r.get::<_, i64>(11)?, "source_refs": parse_json(&r.get::<_, String>(12)?)}))
}

pub(crate) fn active(c: &Connection, agent: &str) -> rusqlite::Result<Option<Value>> {
    c.query_row(&format!("SELECT {COLUMNS} FROM agent_profile_versions WHERE id=(SELECT active_profile_version_id FROM agents WHERE id=?1)"), [agent], row).optional()
}

/// Version number and compiled text of the active profile.
pub(crate) fn active_compiled(c: &Connection, agent: &str) -> rusqlite::Result<Option<(i64, String)>> {
    c.query_row("SELECT v.version, v.compiled FROM agents a JOIN agent_profile_versions v ON v.id=a.active_profile_version_id WHERE a.id=?1",
        [agent], |r| Ok((r.get(0)?, r.get(1)?))).optional()
}

pub(crate) fn versions(c: &Connection, agent: &str) -> rusqlite::Result<Vec<Value>> {
    c.prepare(&format!("SELECT {COLUMNS} FROM agent_profile_versions WHERE agent_id=?1 ORDER BY version DESC"))?.query_map([agent], row)?.collect()
}

fn version_by_id(c: &Connection, agent: &str, id: &str) -> Result<Value, String> {
    sql(c.query_row(&format!("SELECT {COLUMNS} FROM agent_profile_versions WHERE id=?1 AND agent_id=?2"), [id, agent], row).optional())?
        .ok_or_else(|| "version_not_found".into())
}

fn live_agent(c: &Connection, agent: &str) -> Result<(), String> {
    let live: i64 = sql(c.query_row("SELECT count(*) FROM agents WHERE id=?1 AND deleted_at IS NULL", [agent], |r| r.get(0)))?;
    if live == 0 { Err("agent_not_found".into()) } else { Ok(()) }
}

fn active_rules(c: &Connection, agent: &str) -> Result<(i64, Vec<Value>), String> {
    Ok(match sql(active(c, agent))? { Some(v) => (v["version"].as_i64().unwrap_or(0), v["rules"].as_array().cloned().unwrap_or_default()), None => (0, vec![]) })
}

fn next_version(c: &Connection, agent: &str) -> Result<i64, String> {
    sql(c.query_row("SELECT coalesce(max(version),0)+1 FROM agent_profile_versions WHERE agent_id=?1", [agent], |r| r.get(0)))
}

/// Rules as the model reads them, grouped under section headings.
pub(crate) fn compile(rules: &[Value]) -> String {
    let mut out = vec![];
    for (section, heading) in SECTIONS.iter().zip(HEADINGS) {
        let lines: Vec<String> = rules.iter().filter(|r| r["section"].as_str().unwrap_or("rules") == *section)
            .map(|r| format!("- {}", r["text"].as_str().unwrap_or("").trim())).collect();
        if !lines.is_empty() { out.push(format!("## {heading}\n{}", lines.join("\n"))); }
    }
    out.join("\n\n")
}

/// Rule-level difference from `before` to `after`.
pub(crate) fn diff(before: &[Value], after: &[Value]) -> Vec<Value> {
    let mut out = vec![];
    for rule in after {
        match before.iter().find(|b| b["id"] == rule["id"]) {
            None => out.push(json!({"op":"add","rule_id":rule["id"],"after":rule["text"],"text":rule["text"],"section":rule["section"]})),
            Some(old) if old["text"] != rule["text"] || old["section"] != rule["section"] =>
                out.push(json!({"op":"edit","rule_id":rule["id"],"before":old["text"],"after":rule["text"],"text":rule["text"],"section":rule["section"]})),
            _ => {}
        }
    }
    for old in before.iter().filter(|b| !after.iter().any(|r| r["id"] == b["id"])) {
        out.push(json!({"op":"remove","rule_id":old["id"],"before":old["text"],"text":old["text"],"section":old["section"]}));
    }
    out
}

fn source_refs(value: &Value) -> Result<Vec<Value>, String> {
    match value {
        Value::Null => Ok(vec![]),
        Value::Array(refs) if refs.len() <= 50 && refs.iter().all(|r| r["conversation_id"].as_str().is_some_and(|s| !s.is_empty())) => Ok(refs.clone()),
        _ => Err("invalid_source_refs".into()),
    }
}

fn rule_text(value: &Value) -> Result<String, String> {
    let text = value.as_str().map(str::trim).unwrap_or("");
    if text.is_empty() { return Err("text_required".into()); }
    if text.chars().count() > MAX_RULE { return Err("rule_too_long".into()); }
    Ok(text.into())
}

fn section(value: &Value, fallback: &str) -> Result<String, String> {
    match value {
        Value::Null => Ok(fallback.into()),
        Value::String(s) if SECTIONS.contains(&s.as_str()) => Ok(s.clone()),
        _ => Err("invalid_section".into()),
    }
}

/// Draft version from the active rules and `changes` (`add` / `edit` / `remove`).
pub(crate) fn propose(cx: &Ctx, actor: &Actor, agent: &str, changes: &Value, refs: &Value, request_ref: Option<&Value>, key: Option<&str>) -> Result<Value, String> {
    let changes = changes.as_array().filter(|c| !c.is_empty()).ok_or("invalid_change")?;
    let refs = source_refs(refs)?;
    let db = cx.db()?;
    db.write(|tx| {
        if let Some(done) = remembered(tx, "profile_propose", key)? { return version_by_id(tx, agent, done["id"].as_str().unwrap_or_default()); }
        live_agent(tx, agent)?;
        let (base, before) = active_rules(tx, agent)?;
        let mut rules = before.clone();
        for change in changes {
            match change["op"].as_str() {
                Some("add") => rules.push(json!({"id": new_id("r_"), "text": rule_text(&change["text"])?, "section": section(&change["section"], "rules")?,
                    "source_refs": refs, "author": actor.label()})),
                Some(op @ ("edit" | "remove")) => {
                    let id = change["rule_id"].as_str().ok_or("rule_not_found")?;
                    let index = rules.iter().position(|r| r["id"] == id).ok_or("rule_not_found")?;
                    if op == "remove" { rules.remove(index); continue; }
                    if change["text"].is_null() && change["section"].is_null() { return Err("invalid_change".into()); }
                    let rule = &mut rules[index];
                    if !change["text"].is_null() { rule["text"] = json!(rule_text(&change["text"])?); }
                    rule["section"] = json!(section(&change["section"], rule["section"].as_str().unwrap_or("rules"))?);
                    rule["source_refs"] = json!(refs);
                    rule["author"] = json!(actor.label());
                }
                _ => return Err("invalid_change".into()),
            }
        }
        if rules.len() > MAX_RULES { return Err("too_many_rules".into()); }
        let changed = diff(&before, &rules);
        if changed.is_empty() { return Err("no_changes".into()); }
        let (id, version) = (new_id("pv_"), next_version(tx, agent)?);
        sql(tx.execute("INSERT INTO agent_profile_versions(id,agent_id,version,state,rules,compiled,author,source_refs,diff,base_version,created_at)
            VALUES(?1,?2,?3,'draft',?4,?5,?6,?7,?8,?9,?10)", rusqlite::params![id, agent, version, json!(rules).to_string(), compile(&rules),
            actor.label(), json!(refs).to_string(), json!(changed).to_string(), base, now()]))?;
        journal(tx, Entry { agent, actor: actor.label(), action: "profile_propose", request_ref, grant: None, before: Some(base), after: Some(version),
            outcome: "proposed", detail: json!({"version_id": id, "changes": changed.len()}) })?;
        remember(tx, "profile_propose", key, &json!({"id": id}))?;
        version_by_id(tx, agent, &id)
    })
}

/// Makes `id` the active version (`draft` built on the current active version only). Inside a mandate,
/// rules written by the user cannot be edited or removed: that is `out_of_mandate` and the draft stays
/// for the user to decide.
pub(crate) fn apply(cx: &Ctx, actor: &Actor, grant: &Grant, agent: &str, id: &str, request_ref: Option<&Value>) -> Result<Value, String> {
    guard(actor, grant)?;
    let db = cx.db()?;
    let result = db.write(|tx| {
        live_agent(tx, agent)?;
        let draft = version_by_id(tx, agent, id)?;
        if draft["state"] != "draft" { return Err("version_not_draft".into()); }
        let (base, before) = active_rules(tx, agent)?;
        if draft["base_version"].as_i64() != Some(base) { return Err("version_conflict".into()); }
        if grant.mandate().is_some() {
            let touches_user_rule = draft["diff"].as_array().into_iter().flatten().filter(|d| d["op"] != "add")
                .any(|d| before.iter().any(|r| r["id"] == d["rule_id"] && r["author"] == "user"));
            if touches_user_rule {
                journal(tx, Entry { agent, actor: actor.label(), action: "profile_apply", request_ref, grant: Some(grant), before: Some(base),
                    after: draft["version"].as_i64(), outcome: "rejected", detail: json!({"version_id": id, "error": "out_of_mandate"}) })?;
                return Ok(Err("out_of_mandate".to_string()));
            }
        }
        let t = now();
        sql(tx.execute("UPDATE agent_profile_versions SET state='superseded' WHERE agent_id=?1 AND state='applied'", [agent]))?;
        sql(tx.execute("UPDATE agent_profile_versions SET state='applied', applied_at=?2, mandate_id=?3 WHERE id=?1", rusqlite::params![id, t, grant.mandate()]))?;
        sql(tx.execute("UPDATE agents SET active_profile_version_id=?2, updated_at=?3 WHERE id=?1", rusqlite::params![agent, id, t]))?;
        journal(tx, Entry { agent, actor: actor.label(), action: "profile_apply", request_ref, grant: Some(grant), before: Some(base),
            after: draft["version"].as_i64(), outcome: "ok", detail: json!({"version_id": id}) })?;
        super::enqueue_agent(tx, agent)?;
        Ok(Ok(version_by_id(tx, agent, id)?))
    })?;
    result
}

pub(crate) fn reject(cx: &Ctx, actor: &Actor, grant: &Grant, agent: &str, id: &str) -> Result<Value, String> {
    guard(actor, grant)?;
    cx.db()?.write(|tx| {
        let draft = version_by_id(tx, agent, id)?;
        if draft["state"] != "draft" { return Err("version_not_draft".into()); }
        sql(tx.execute("UPDATE agent_profile_versions SET state='rejected' WHERE id=?1", [id]))?;
        journal(tx, Entry { agent, actor: actor.label(), action: "profile_reject", request_ref: None, grant: Some(grant), before: draft["base_version"].as_i64(),
            after: draft["version"].as_i64(), outcome: "rejected", detail: json!({"version_id": id}) })?;
        version_by_id(tx, agent, id)
    })
}

/// New applied version with the rules of `version`.
pub(crate) fn restore(cx: &Ctx, actor: &Actor, grant: &Grant, agent: &str, version: i64) -> Result<Value, String> {
    guard(actor, grant)?;
    cx.db()?.write(|tx| {
        live_agent(tx, agent)?;
        let source: Option<(String, String)> = sql(tx.query_row("SELECT rules, state FROM agent_profile_versions WHERE agent_id=?1 AND version=?2",
            rusqlite::params![agent, version], |r| Ok((r.get(0)?, r.get(1)?))).optional())?;
        let Some((rules, state)) = source else { return Err("version_not_found".into()) };
        if !matches!(state.as_str(), "applied" | "superseded") { return Err("version_not_applied".into()); }
        let rules = parse_json(&rules).as_array().cloned().unwrap_or_default();
        let (base, before) = active_rules(tx, agent)?;
        let (id, next, t) = (new_id("pv_"), next_version(tx, agent)?, now());
        sql(tx.execute("UPDATE agent_profile_versions SET state='superseded' WHERE agent_id=?1 AND state='applied'", [agent]))?;
        sql(tx.execute("INSERT INTO agent_profile_versions(id,agent_id,version,state,rules,compiled,author,diff,base_version,created_at,applied_at)
            VALUES(?1,?2,?3,'applied',?4,?5,?6,?7,?8,?9,?9)", rusqlite::params![id, agent, next, json!(rules).to_string(), compile(&rules), actor.label(),
            json!(diff(&before, &rules)).to_string(), base, t]))?;
        sql(tx.execute("UPDATE agents SET active_profile_version_id=?2, updated_at=?3 WHERE id=?1", rusqlite::params![agent, id, t]))?;
        journal(tx, Entry { agent, actor: actor.label(), action: "profile_restore", request_ref: None, grant: Some(grant), before: Some(base), after: Some(next),
            outcome: "ok", detail: json!({"version_id": id, "restored": version}) })?;
        super::enqueue_agent(tx, agent)?;
        version_by_id(tx, agent, &id)
    })
}

/// `profile_proposal` card of a version.
pub(crate) fn card(version: &Value) -> Value {
    let diff: Vec<Value> = version["diff"].as_array().into_iter().flatten().map(|d| json!({"op": d["op"], "text": d["text"], "section": d["section"]})).collect();
    let text: Vec<String> = diff.iter().map(|d| format!("{} {}", match d["op"].as_str() { Some("add") => "+", Some("remove") => "−", _ => "~" },
        d["text"].as_str().unwrap_or(""))).collect();
    json!({"type": "profile_proposal", "agent_id": version["agent_id"], "version_id": version["id"], "version": version["version"], "diff": diff,
        "state": version["state"], "title": format!("Profilo v{}", version["version"]), "text": text.join("\n")})
}
