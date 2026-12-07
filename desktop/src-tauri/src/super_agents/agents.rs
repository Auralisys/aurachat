//! Identity and lifecycle of Super agents: create, update, pause/stop/resume, safe delete, and the
//! direct and training chats every agent owns (fixed ids, contracts §4.7).
use super::org::Org;
use super::{enqueue_agent, journal, new_id, now, parse_json, remember, remembered, validate, Actor, Ctx, Entry, Grant};
use crate::data::Conversation;
use crate::llm::ChatMessage;
use crate::localdb::sql;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) const TEAM_META: &str = "team_chat_id";
const MAX_ROLE: usize = 200;
const MAX_INTRO: usize = 2000;

pub(crate) fn direct_id(agent: &str) -> String { format!("{agent}-direct") }
pub(crate) fn training_id(agent: &str) -> String { format!("{agent}-training") }

/// The chats in «Chat che segue» as rows (id, title, state, at); a chat with work running is `running`. Chats the
/// agent opened are listed only while that work runs; chats handed to it with `@` (`assign::followed`) or followed
/// with `follow_chat` also while they were touched today (`?3`, local midnight), so finished work does not linger.
const FOLLOWED: &str = "SELECT id, title, state, at FROM (SELECT c.id, coalesce(c.title,'') AS title,
        CASE WHEN EXISTS (SELECT 1 FROM agent_tasks t WHERE t.conversation_id=c.id AND t.state IN ('queued','running')
            AND t.review!='superseded' AND coalesce(json_extract(t.activity,'$.interrupted'),0)=0) THEN 'running' ELSE coalesce(f.state,'following') END AS state,
        max(c.updated_at, coalesce(f.updated_at,0)) AS at, f.agent_id IS NULL AND c.origin IS 'agent' AS own
    FROM conversations c LEFT JOIN agent_follows f ON f.agent_id=?1 AND f.conversation_id=c.id AND f.state IN ('following','active')
    WHERE c.deleted_at IS NULL AND c.id<>?2 AND (f.agent_id IS NOT NULL OR c.agent_id=?1 AND c.project_id IS NOT NULL AND c.type='chat'))
    WHERE state='running' OR NOT own AND at>=?3";

fn local_midnight() -> i64 {
    chrono::Local::now().date_naive().and_hms_opt(0, 0, 0).and_then(|day| chrono::TimeZone::from_local_datetime(&chrono::Local, &day).earliest())
        .map_or(0, |day| day.timestamp_millis())
}

/// A model turn writes only through a mandate: user grants and applied packages come from the user.
pub(crate) fn guard(actor: &Actor, grant: &Grant) -> Result<(), String> {
    match (actor, grant) { (Actor::Model { .. }, Grant::User | Grant::Package(_)) => Err("mandate_required".into()), _ => Ok(()) }
}

/// The full `Agent` of contracts §4.1, or `None` for an unknown or deleted agent.
pub(crate) fn agent_json(c: &Connection, id: &str) -> rusqlite::Result<Option<Value>> {
    let row = c.query_row("SELECT id,name,role,avatar_text,avatar_color,intro,model,reports_to,report_cadence,state,position,last_used_at,
        created_at,updated_at,direct_chat_id,training_chat_id,unread,budget,avatar_url,tags FROM agents WHERE id=?1 AND deleted_at IS NULL", [id], |r| Ok((json!({
        "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?, "avatar_text": r.get::<_, String>(3)?,
        "avatar_color": r.get::<_, String>(4)?, "intro": r.get::<_, String>(5)?, "model": r.get::<_, Option<String>>(6)?,
        "reports_to": r.get::<_, Option<String>>(7)?, "report_cadence": r.get::<_, String>(8)?, "state": r.get::<_, String>(9)?,
        "position": r.get::<_, i64>(10)?, "last_used_at": r.get::<_, i64>(11)?, "created_at": r.get::<_, i64>(12)?, "updated_at": r.get::<_, i64>(13)?,
        "direct_chat_id": r.get::<_, Option<String>>(14)?, "training_chat_id": r.get::<_, Option<String>>(15)?, "unread": r.get::<_, i64>(16)?,
        "avatar_url": r.get::<_, String>(18)?, "tags": tags_of(&r.get::<_, String>(19)?)}),
        r.get::<_, String>(17)?))).optional()?;
    let Some((mut agent, budget)) = row else { return Ok(None) };
    let mut budget = parse_json(&budget);
    if !budget.is_object() { budget = json!({}); }
    budget["used_today_tokens"] = json!(super::runtime::spend(c, id)?.0);
    agent["budget"] = budget;
    agent["last_message"] = last_message(c, agent["direct_chat_id"].as_str())?;
    agent["follows"] = json!(c.query_row(&format!("SELECT count(*) FROM ({FOLLOWED})"), rusqlite::params![id, crate::pm::FOLLOW, local_midnight()], |r| r.get::<_, i64>(0))?
        + external_follows(c, id, FOLLOWED_EXTERNAL)?.len() as i64);
    agent["rules"] = json!(c.query_row("SELECT coalesce(json_array_length(v.rules),0) FROM agents a LEFT JOIN agent_profile_versions v ON v.id=a.active_profile_version_id
        WHERE a.id=?1", [id], |r| r.get::<_, i64>(0))?);
    agent["profile_version"] = json!(super::runtime::active_version(c, id)?);
    agent["activity"] = super::runtime::current(c, id)?;
    agent["active_chat_ids"] = json!(active_project_chats(c, id)?);
    agent["projects"] = json!(known_projects(c, id, KNOWN_PROJECTS)?);
    Ok(Some(agent))
}

pub(super) fn active_project_chats(c: &Connection, agent: &str) -> rusqlite::Result<Vec<String>> {
    c.prepare("SELECT c.id FROM conversations c WHERE c.agent_id=?1 AND c.origin='agent'
        AND c.project_id IS NOT NULL AND c.deleted_at IS NULL AND EXISTS (SELECT 1 FROM agent_tasks t
        WHERE t.conversation_id=c.id AND t.state IN ('queued','running') AND t.review!='superseded'
          AND coalesce(json_extract(t.activity,'$.interrupted'),0)=0)
        ORDER BY c.updated_at DESC,c.id")?.query_map([agent], |r| r.get(0))?.collect()
}

/// Stored tags column as a JSON array (anything else reads as no tags).
pub(crate) fn tags_of(stored: &str) -> Value {
    let tags = parse_json(stored);
    if tags.is_array() { tags } else { json!([]) }
}

/// Projects an agent has worked on, most recent first: its project chats (assigned or followed),
/// tasks and memories. Know-how only: none of it is an assignment.
pub(crate) fn known_projects(c: &Connection, agent: &str, limit: usize) -> rusqlite::Result<Vec<Value>> {
    let mut statement = c.prepare("SELECT p.id, p.name, max(w.at) AS at FROM (
            SELECT project_id AS project, updated_at AS at FROM conversations WHERE agent_id=?1 AND project_id IS NOT NULL AND deleted_at IS NULL
            UNION ALL SELECT c.project_id, f.updated_at FROM agent_follows f JOIN conversations c ON c.id=f.conversation_id
                WHERE f.agent_id=?1 AND c.project_id IS NOT NULL AND c.deleted_at IS NULL
            UNION ALL SELECT project_id, updated_at FROM agent_tasks WHERE agent_id=?1 AND project_id IS NOT NULL
            UNION ALL SELECT project_id, observed_at FROM agent_memory WHERE agent_id=?1 AND project_id IS NOT NULL AND superseded_by IS NULL
        ) w JOIN projects p ON p.id=w.project AND p.deleted_at IS NULL GROUP BY p.id ORDER BY at DESC, p.name LIMIT ?2")?;
    let rows = statement.query_map(rusqlite::params![agent, limit as i64], |r| Ok(json!({"id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "at": r.get::<_, i64>(2)?})))?;
    rows.collect()
}

fn last_message(c: &Connection, chat: Option<&str>) -> rusqlite::Result<Value> {
    let Some(chat) = chat else { return Ok(Value::Null) };
    let body: Option<String> = c.query_row("SELECT m.body FROM messages m JOIN conversations c ON c.id=m.conversation_id
        WHERE m.conversation_id=?1 AND c.deleted_at IS NULL ORDER BY m.seq DESC LIMIT 1", [chat], |r| r.get(0)).optional()?;
    Ok(match body.and_then(|b| serde_json::from_str::<ChatMessage>(&b).ok()) {
        Some(m) => json!({"text": m.content.chars().take(200).collect::<String>(), "at": m.created_at.unwrap_or_default(),
            "from": if m.role == "user" && m.author.is_none() { "user" } else { "agent" }}),
        None => Value::Null,
    })
}

pub(crate) fn list(c: &Connection) -> rusqlite::Result<Vec<Value>> {
    let ids: Vec<String> = c.prepare("SELECT id FROM agents WHERE deleted_at IS NULL ORDER BY position, created_at")?
        .query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids.iter().map(|id| agent_json(c, id)).collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten().collect())
}

pub(crate) fn get(c: &Connection, id: &str) -> Result<Value, String> { sql(agent_json(c, id))?.ok_or_else(|| "agent_not_found".into()) }

/// `agent_get`: the agent with its active profile, tasks, followed chats, mandates and reports.
pub(crate) fn detail(c: &Connection, id: &str) -> Result<Value, String> {
    let agent = get(c, id)?;
    let profile = sql(super::profile::active(c, id))?;
    let tasks: Vec<Value> = sql(c.prepare("SELECT id,agent_id,from_agent,title,state,project_id,conversation_id,note,created_at,updated_at FROM agent_tasks
        WHERE agent_id=?1 ORDER BY created_at DESC LIMIT 50").and_then(|mut s| s.query_map([id], |r| Ok(json!({"id":r.get::<_, String>(0)?,
        "agent_id":r.get::<_, String>(1)?,"from_agent":r.get::<_, Option<String>>(2)?,"title":r.get::<_, String>(3)?,"state":r.get::<_, String>(4)?,
        "project_id":r.get::<_, Option<String>>(5)?,"conversation_id":r.get::<_, Option<String>>(6)?,"note":r.get::<_, Option<String>>(7)?,
        "created_at":r.get::<_, i64>(8)?,"updated_at":r.get::<_, i64>(9)?})))?.collect()))?;
    let mut follows: Vec<Value> = sql(c.prepare(&format!("{FOLLOWED} ORDER BY at DESC, id")).and_then(|mut s| s.query_map(
        rusqlite::params![id, crate::pm::FOLLOW, local_midnight()], |r| Ok(json!({"conversation_id":r.get::<_, String>(0)?,"title":r.get::<_, String>(1)?,"state":r.get::<_, String>(2)?})))?.collect()))?;
    follows.extend(sql(external_follows(c, id, FOLLOWED_EXTERNAL))?);
    let mandates = sql(super::mandates::list(c, Some(id)))?;
    let report_ids: Vec<String> = sql(Org::load(c))?.reports(id).iter().map(|n| n.id.clone()).collect();
    let reports = report_ids.iter().map(|r| get(c, r)).collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"agent": agent, "profile": profile, "tasks": tasks, "follows": follows, "mandates": mandates, "reports": reports}))
}

/// Most projects listed as an agent's know-how, in its profile and in the prompts of its colleagues.
pub(crate) const KNOWN_PROJECTS: usize = 6;

/// Most external sessions listed for an agent that follows the registry.
const FOLLOWED_EXTERNAL: usize = 5;

/// The registry sessions an agent following `pm::FOLLOW` shows as followed chats. A registry that
/// cannot be read (disabled, first draft of its table) shows none rather than failing the agent.
fn external_follows(c: &Connection, id: &str, limit: usize) -> rusqlite::Result<Vec<Value>> {
    let follows = c.query_row("SELECT 1 FROM agent_follows WHERE agent_id=?1 AND conversation_id=?2 AND state IN ('following','active')",
        [id, crate::pm::FOLLOW], |_| Ok(())).optional()?.is_some();
    Ok(if follows { crate::registry::followed(c, now(), limit).unwrap_or_default() } else { vec![] })
}

/// Starts or stops following a chat; `pm::FOLLOW` follows the external sessions registry (and gives
/// the agent the PM tools). Only the `follow_chat` tool calls it, for a turn the user asked for.
pub(crate) fn set_follow(tx: &Connection, actor: &Actor, agent: &str, conversation: &str, on: bool, request_ref: Option<&Value>) -> Result<Value, String> {
    if sql(tx.query_row("SELECT 1 FROM agents WHERE id=?1 AND deleted_at IS NULL", [agent], |_| Ok(())).optional())?.is_none() { return Err("agent_not_found".into()); }
    let conversation = conversation.trim();
    if conversation.is_empty() { return Err("conversation_required".into()); }
    if on && conversation != crate::pm::FOLLOW
        && sql(tx.query_row("SELECT 1 FROM conversations WHERE id=?1 AND deleted_at IS NULL", [conversation], |_| Ok(())).optional())?.is_none() {
        return Err("conversation_not_found".into());
    }
    let changed = if on {
        sql(tx.execute("INSERT INTO agent_follows(agent_id, conversation_id, state, updated_at) VALUES(?1, ?2, 'following', ?3)
            ON CONFLICT(agent_id, conversation_id) DO UPDATE SET state='following', updated_at=excluded.updated_at", rusqlite::params![agent, conversation, now()]))?
    } else {
        sql(tx.execute("DELETE FROM agent_follows WHERE agent_id=?1 AND conversation_id=?2", [agent, conversation]))?
    };
    let status = if on { "following" } else if changed > 0 { "unfollowed" } else { "not_following" };
    journal(tx, Entry { agent, actor: actor.label(), action: if on { "follow" } else { "unfollow" }, request_ref, grant: None, before: None, after: None,
        outcome: "ok", detail: json!({"conversation_id": conversation, "status": status}) })?;
    Ok(json!({"status": status, "conversation_id": conversation}))
}

/// Editable identity fields of an agent as stored.
struct Identity { name: String, role: String, avatar_text: String, avatar_color: String, avatar_url: String, intro: String, model: Option<String>,
    reports_to: Option<String>, report_cadence: String, budget: Value, position: i64, tags: Value }

impl Identity {
    fn load(c: &Connection, id: &str) -> Result<Self, String> {
        sql(c.query_row("SELECT name,role,avatar_text,avatar_color,intro,model,reports_to,report_cadence,budget,position,avatar_url,tags FROM agents WHERE id=?1 AND deleted_at IS NULL",
            [id], |r| Ok(Self { name: r.get(0)?, role: r.get(1)?, avatar_text: r.get(2)?, avatar_color: r.get(3)?, intro: r.get(4)?, model: r.get(5)?,
            reports_to: r.get(6)?, report_cadence: r.get(7)?, budget: parse_json(&r.get::<_, String>(8)?), position: r.get(9)?, avatar_url: r.get(10)?,
            tags: tags_of(&r.get::<_, String>(11)?) })).optional())?
            .ok_or_else(|| "agent_not_found".into())
    }

    /// Applies one field of a draft or patch, validated like the UI.
    fn set(&mut self, cx: &Ctx, key: &str, value: &Value) -> Result<(), String> {
        let text = || value.as_str().ok_or_else(|| format!("invalid_{key}"));
        let optional = || -> Result<Option<String>, String> {
            match value { Value::Null => Ok(None), Value::String(s) if s.trim().is_empty() => Ok(None), Value::String(s) => Ok(Some(s.trim().into())), _ => Err(format!("invalid_{key}")) }
        };
        match key {
            "name" => self.name = validate::name(text().map_err(|_| "name_required")?)?,
            "role" => { let role = text()?.trim(); if role.chars().count() > MAX_ROLE { return Err("invalid_role".into()); } self.role = role.into(); }
            "avatar_text" => self.avatar_text = validate::monogram(text().map_err(|_| "invalid_monogram")?)?,
            "avatar_color" => self.avatar_color = validate::color(text().map_err(|_| "invalid_color")?)?,
            "avatar_url" => self.avatar_url = validate::avatar_url(optional().map_err(|_| "invalid_avatar_url")?.as_deref().unwrap_or(""))?,
            "intro" => { let intro = text()?.trim(); if intro.chars().count() > MAX_INTRO { return Err("invalid_intro".into()); } self.intro = intro.into(); }
            "model" => {
                let model = optional()?;
                if let (Some(model), Some(models)) = (&model, &cx.models) { if !models.contains(model) { return Err("model_not_found".into()); } }
                self.model = model;
            }
            "reports_to" => self.reports_to = optional()?,
            "report_cadence" => self.report_cadence = validate::cadence(text().map_err(|_| "invalid_cadence")?)?,
            "budget" => self.budget = validate::budget(value)?,
            "tags" => self.tags = json!(validate::tags(value)?),
            "position" => self.position = value.as_i64().ok_or("invalid_position")?,
            _ => return Err("invalid_patch".into()),
        }
        Ok(())
    }
}

/// Default monogram: the first visible character of the name, upper-cased.
fn monogram_of(name: &str) -> String { name.trim().graphemes(true).next().unwrap_or("").to_uppercase() }

pub(crate) fn create(cx: &Ctx, actor: &Actor, grant: &Grant, draft: &Value, request_ref: Option<&Value>, key: Option<&str>) -> Result<Value, String> {
    guard(actor, grant)?;
    let object = draft.as_object().ok_or("invalid_draft")?;
    let name = validate::name(object.get("name").and_then(Value::as_str).unwrap_or(""))?;
    let mut identity = Identity { avatar_text: monogram_of(&name), name, role: String::new(), avatar_color: validate::DEFAULT_COLOR.into(), avatar_url: String::new(), intro: String::new(),
        model: None, reports_to: None, report_cadence: "on_task".into(), budget: json!({}), position: 0, tags: json!([]) };
    for (field, value) in object {
        if field == "position" { return Err("invalid_draft".into()); }
        if !value.is_null() || matches!(field.as_str(), "model" | "reports_to" | "budget") { identity.set(cx, field, value)?; }
    }
    let db = cx.db()?;
    let id = db.write(|tx| {
        if let Some(done) = remembered(tx, "agent_create", key)? { return Ok(done["id"].as_str().unwrap_or_default().to_string()); }
        sql(Org::load(tx))?.check_boss(None, identity.reports_to.as_deref())?;
        let id = new_id("a_");
        let t = now();
        let position: i64 = sql(tx.query_row("SELECT coalesce(max(position),-1)+1 FROM agents WHERE deleted_at IS NULL", [], |r| r.get(0)))?;
        sql(tx.execute("INSERT INTO agents(id,name,role,avatar_text,avatar_color,intro,model,reports_to,report_cadence,budget,position,direct_chat_id,training_chat_id,created_at,updated_at,avatar_url,tags)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14,?15,?16)", rusqlite::params![id, identity.name, identity.role, identity.avatar_text,
            identity.avatar_color, identity.intro, identity.model, identity.reports_to, identity.report_cadence, identity.budget.to_string(), position,
            direct_id(&id), training_id(&id), t, identity.avatar_url, identity.tags.to_string()]))?;
        super::timers::upsert_report_timer(tx, &id, &identity.report_cadence)?;
        journal(tx, Entry { agent: &id, actor: actor.label(), action: "create", request_ref, grant: Some(grant), before: None, after: None, outcome: "ok",
            detail: json!({"name": identity.name, "role": identity.role, "reports_to": identity.reports_to}) })?;
        remember(tx, "agent_create", key, &json!({"id": id}))?;
        enqueue_agent(tx, &id)?;
        Ok(id)
    })?;
    ensure_chats(cx, &id)?;
    db.read(|c| agent_json(c, &id))?.ok_or_else(|| "agent_not_found".into())
}

/// Creates the agent's direct and training chats if missing; returns the agent's name.
pub(crate) fn ensure_chats(cx: &Ctx, agent: &str) -> Result<String, String> {
    let (name, model): (String, Option<String>) = cx.db()?.read(|c| c.query_row("SELECT name, model FROM agents WHERE id=?1 AND deleted_at IS NULL",
        [agent], |r| Ok((r.get(0)?, r.get(1)?))).optional())?.ok_or("agent_not_found")?;
    let chats = [(direct_id(agent), "chat", name.clone()), (training_id(agent), "training", training_title(&name))];
    let tree = cx.store.load_tree(cx.uid)?;
    if chats.iter().all(|(id, _, _)| tree.find_conversation(id).is_some()) { return Ok(name); }
    cx.store.edit_tree(cx.uid, |tree| {
        for (id, kind, title) in &chats {
            if tree.find_conversation(id).is_some() { continue; }
            let mut chat = Conversation::new(id, title);
            chat.kind = (*kind).into();
            chat.agent_id = Some(agent.into());
            chat.title_state = Some("manual".into());
            chat.model = model.clone();
            tree.conversations.insert(0, chat);
        }
        Ok(())
    })?;
    Ok(name)
}

fn training_title(name: &str) -> String { format!("{name} · Addestramento") }

/// The permanent team chat (`team_management`), created on first use; its id is kept in local meta.
pub(crate) fn team_chat(cx: &Ctx) -> Result<String, String> {
    let db = cx.db()?;
    let tree = cx.store.load_tree(cx.uid)?;
    if let Some(id) = db.meta(TEAM_META)? { if tree.find_conversation(&id).is_some() { return Ok(id); } }
    if let Some(found) = tree.conversations_all().find(|c| c.kind == "team_management") { let id = found.id.clone(); db.set_meta(TEAM_META, &id)?; return Ok(id); }
    let id = new_id("team_");
    cx.store.edit_tree(cx.uid, |tree| {
        let mut chat = Conversation::new(&id, "Gestisci squadra");
        chat.kind = "team_management".into();
        chat.title_state = Some("manual".into());
        tree.conversations.insert(0, chat);
        Ok(())
    })?;
    db.set_meta(TEAM_META, &id)?;
    Ok(id)
}

/// Resolving a navigation target is not a read receipt.
pub(crate) fn open_chat(cx: &Ctx, agent: &str, kind: &str) -> Result<String, String> {
    let id = match kind { "direct" => direct_id(agent), "training" => training_id(agent), _ => return Err("invalid_kind".into()) };
    ensure_chats(cx, agent)?;
    Ok(id)
}

/// A delayed phone/window receipt may acknowledge its displayed prefix, never later arrivals.
pub(crate) fn mark_read(tx: &Connection, chat: &str, count: i64, last_at: Option<i64>) -> Result<bool, String> {
    let Some(agent) = chat.strip_suffix("-direct") else { return Ok(false) };
    if count <= 0 { return Ok(false); }
    let params = rusqlite::params![agent, chat, count - 1, last_at];
    let updated = sql(tx.execute("WITH remaining(n) AS (
        SELECT count(*) FROM messages WHERE conversation_id=?2 AND seq>?3 AND
        (json_extract(body,'$.role')='assistant' OR json_type(body,'$.author')='object'))
        UPDATE agents SET unread=(SELECT n FROM remaining)
        WHERE id=?1 AND direct_chat_id=?2 AND deleted_at IS NULL AND unread>(SELECT n FROM remaining)
        AND EXISTS(SELECT 1 FROM messages WHERE conversation_id=?2 AND seq=?3 AND json_extract(body,'$.created_at') IS ?4)", params))?;
    if updated == 0 { return Ok(false); }
    sql(tx.execute("UPDATE agent_messages SET read_at=?2 WHERE from_agent=?1 AND to_agent IS NULL AND read_at IS NULL AND created_at<=?3",
        rusqlite::params![agent, now(), last_at]))?;
    enqueue_agent(tx, agent)?;
    Ok(true)
}

/// Applies a patch; returns the agent and whether chat titles or models changed.
pub(crate) fn update(cx: &Ctx, actor: &Actor, grant: &Grant, id: &str, patch: &Value, request_ref: Option<&Value>) -> Result<Value, String> {
    guard(actor, grant)?;
    let object = patch.as_object().ok_or("invalid_patch")?;
    let db = cx.db()?;
    let (name, model, chats_changed) = db.write(|tx| {
        let before = Identity::load(tx, id)?;
        let mut after = Identity::load(tx, id)?;
        for (field, value) in object { after.set(cx, field, value)?; }
        if after.reports_to != before.reports_to { sql(Org::load(tx))?.check_boss(Some(id), after.reports_to.as_deref())?; }
        sql(tx.execute("UPDATE agents SET name=?2,role=?3,avatar_text=?4,avatar_color=?5,intro=?6,model=?7,reports_to=?8,report_cadence=?9,budget=?10,position=?11,updated_at=?12,avatar_url=?13,tags=?14
            WHERE id=?1", rusqlite::params![id, after.name, after.role, after.avatar_text, after.avatar_color, after.intro, after.model, after.reports_to,
            after.report_cadence, after.budget.to_string(), after.position, now(), after.avatar_url, after.tags.to_string()]))?;
        if after.report_cadence != before.report_cadence { super::timers::upsert_report_timer(tx, id, &after.report_cadence)?; }
        let action = if object.len() == 1 && object.contains_key("reports_to") { "move" } else { "update" };
        journal(tx, Entry { agent: id, actor: actor.label(), action, request_ref, grant: Some(grant), before: None, after: None, outcome: "ok",
            detail: json!({"fields": object.keys().collect::<Vec<_>>(), "reports_to": {"before": before.reports_to, "after": after.reports_to}}) })?;
        enqueue_agent(tx, id)?;
        Ok((after.name.clone(), after.model.clone(), after.name != before.name || after.model != before.model))
    })?;
    if chats_changed {
        let (direct, training) = (direct_id(id), training_id(id));
        cx.store.edit_tree(cx.uid, |tree| {
            for chat in [direct.as_str(), training.as_str()] {
                if let Some(c) = tree.find_conversation_mut(chat) {
                    c.title = if chat == direct { name.clone() } else { training_title(&name) };
                    c.model = model.clone();
                }
            }
            Ok(())
        })?;
    }
    db.read(|c| agent_json(c, id))?.ok_or_else(|| "agent_not_found".into())
}

pub(crate) fn set_state(cx: &Ctx, actor: &Actor, grant: &Grant, id: &str, state: &str, request_ref: Option<&Value>) -> Result<Value, String> {
    guard(actor, grant)?;
    if !["active", "paused", "stopped"].contains(&state) { return Err("invalid_state".into()); }
    let db = cx.db()?;
    db.write(|tx| {
        let before: String = sql(tx.query_row("SELECT state FROM agents WHERE id=?1 AND deleted_at IS NULL", [id], |r| r.get(0)).optional())?.ok_or("agent_not_found")?;
        if before == state { return Ok(()); }
        let activity = if state == "active" { json!({"kind":"idle"}) } else { json!({"kind":"paused"}) };
        sql(tx.execute("UPDATE agents SET state=?2, activity=?3, updated_at=?4 WHERE id=?1", rusqlite::params![id, state, activity.to_string(), now()]))?;
        journal(tx, Entry { agent: id, actor: actor.label(), action: "set_state", request_ref, grant: Some(grant), before: None, after: None, outcome: "ok",
            detail: json!({"before": before, "after": state}) })?;
        enqueue_agent(tx, id)
    })?;
    db.read(|c| agent_json(c, id))?.ok_or_else(|| "agent_not_found".into())
}

/// Who would move up when `id` is deleted, and to which boss (`null` = the user).
pub(crate) fn delete_preview(c: &Connection, id: &str) -> Result<Value, String> {
    let org = sql(Org::load(c))?;
    let node = org.get(id).ok_or("agent_not_found")?;
    let new_boss = node.boss.as_deref().and_then(|b| org.get(b)).map(|b| json!({"id": b.id, "name": b.name}));
    let reassigned: Vec<Value> = org.reports(id).iter().map(|n| json!({"id": n.id, "name": n.name})).collect();
    Ok(json!({"reassigned": reassigned, "new_boss": new_boss}))
}

/// Safe delete: reports move to the deleted agent's boss; profile, versions, training data, memory,
/// timers, follows, tasks and usage are removed; mandates are revoked; the `agent:{id}` mode is
/// removed; the training chat is deleted and the direct chat stays as an ordinary chat (archived).
/// Project chats it followed stay where they are and go back to the user.
pub(crate) fn delete(cx: &Ctx, actor: &Actor, grant: &Grant, id: &str, request_ref: Option<&Value>) -> Result<Value, String> {
    guard(actor, grant)?;
    let db = cx.db()?;
    let reassigned = db.write(|tx| {
        let org = sql(Org::load(tx))?;
        let node = org.get(id).ok_or("agent_not_found")?.clone();
        let reports: Vec<String> = org.reports(id).iter().map(|n| n.id.clone()).collect();
        let t = now();
        for report in &reports {
            sql(tx.execute("UPDATE agents SET reports_to=?2, updated_at=?3 WHERE id=?1", rusqlite::params![report, node.boss, t]))?;
            journal(tx, Entry { agent: report, actor: actor.label(), action: "move", request_ref, grant: Some(grant), before: None, after: None, outcome: "ok",
                detail: json!({"reports_to": {"before": id, "after": node.boss}, "reason": "boss_deleted"}) })?;
            enqueue_agent(tx, report)?;
        }
        let version = sql(super::runtime::active_version(tx, id))?;
        for statement in ["DELETE FROM agent_profile_versions WHERE agent_id=?1", "DELETE FROM agent_examples WHERE agent_id=?1",
            "DELETE FROM agent_memory_fts WHERE agent_id=?1", "DELETE FROM agent_memory WHERE agent_id=?1", "DELETE FROM agent_timers WHERE agent_id=?1",
            "DELETE FROM agent_follows WHERE agent_id=?1", "DELETE FROM agent_tasks WHERE agent_id=?1", "DELETE FROM agent_usage WHERE agent_id=?1"] {
            sql(tx.execute(statement, [id]))?;
        }
        sql(tx.execute("UPDATE agent_mandates SET revoked_at=?2 WHERE grantee=?1 AND revoked_at IS NULL", rusqlite::params![id, t]))?;
        sql(tx.execute("DELETE FROM permissions WHERE scope=?1", [crate::permissions::Permissions::agent_scope(id)]))?;
        sql(tx.execute("UPDATE agents SET deleted_at=?2, updated_at=?2, reports_to=NULL, active_profile_version_id=NULL, unread=0, activity='{\"kind\":\"idle\"}'
            WHERE id=?1", rusqlite::params![id, t]))?;
        journal(tx, Entry { agent: id, actor: actor.label(), action: "delete", request_ref, grant: Some(grant), before: Some(version), after: None, outcome: "ok",
            detail: json!({"reassigned": reports, "new_boss": node.boss}) })?;
        enqueue_agent(tx, id)?;
        Ok(reports)
    })?;
    let tree = cx.store.load_tree(cx.uid)?;
    if tree.find_conversation(&training_id(id)).is_some() { cx.store.delete_conversation(cx.uid, &training_id(id))?; }
    // Its direct chat and the project chats it followed go back to the user.
    let followed: Vec<String> = tree.conversations_all().filter(|c| c.kind == "chat" && c.agent_id.as_deref() == Some(id)).map(|c| c.id.clone()).collect();
    for chat in followed { cx.store.edit_conversation(cx.uid, &chat, |c| c.agent_id = None)?; }
    Ok(json!({"reassigned": reassigned}))
}

pub(crate) fn journal_list(c: &Connection, id: &str, limit: i64) -> rusqlite::Result<Vec<Value>> {
    c.prepare("SELECT id,agent_id,actor,action,request_ref,authorization,before_version,after_version,outcome,detail,created_at FROM agent_journal
        WHERE agent_id=?1 ORDER BY id DESC LIMIT ?2")?.query_map(rusqlite::params![id, limit.clamp(1, 500)], |r| Ok(json!({
        "id": r.get::<_, i64>(0)?, "agent_id": r.get::<_, String>(1)?, "actor": r.get::<_, String>(2)?, "action": r.get::<_, String>(3)?,
        "request_ref": r.get::<_, Option<String>>(4)?.map(|s| parse_json(&s)), "authorization": r.get::<_, Option<String>>(5)?,
        "before_version": r.get::<_, Option<i64>>(6)?, "after_version": r.get::<_, Option<i64>>(7)?, "outcome": r.get::<_, String>(8)?,
        "detail": parse_json(&r.get::<_, String>(9)?), "created_at": r.get::<_, i64>(10)?})))?.collect()
}
