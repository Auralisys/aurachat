//! Scheduler of `agent_timers`: daily reports of agents with a `daily@HH:MM` cadence, the checks the
//! user asked an agent for and their watchdog (`checks`), plus the PM's `pm_retry` / `pm_wait` timers (fired by
//! `pm::fire_timer`). One tick every 30 s for the signed-in account; a timer whose time passed while
//! the computer slept or the app was closed fires at the first tick that sees it.
use super::org::Org;
use super::{messages, now, parse_json, runtime, validate, Ctx};
use crate::llm::{ChatMessage, MessageAuthor};
use crate::localdb::{sql, LocalDb};
use chrono::{Local, TimeZone};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::Manager;

const TICK: Duration = Duration::from_secs(30);
const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Debug, PartialEq)]
pub struct AgentTimer { pub id: String, pub agent_id: String, pub kind: String, pub spec: String, pub next_run_at: i64, pub payload: Value, pub created_at: i64 }

fn report_id(agent: &str) -> String { format!("report:{agent}") }

/// First local time `minutes` after midnight strictly later than `after` (ms).
pub(crate) fn next_daily(minutes: i64, after: i64) -> i64 {
    let Some(time) = chrono::NaiveTime::from_num_seconds_from_midnight_opt((minutes.clamp(0, 1439) * 60) as u32, 0) else { return after + DAY_MS };
    let mut day = Local.timestamp_millis_opt(after).single().unwrap_or_else(Local::now).date_naive();
    for _ in 0..3 {
        if let Some(at) = Local.from_local_datetime(&day.and_time(time)).earliest() {
            if at.timestamp_millis() > after { return at.timestamp_millis(); }
        }
        day = day.succ_opt().unwrap_or(day);
    }
    after + DAY_MS
}

/// Keeps the report timer of an agent in line with its cadence (only `daily@HH:MM` has one).
pub(crate) fn upsert_report_timer(tx: &Connection, agent: &str, cadence: &str) -> Result<(), String> {
    match validate::daily_minutes(cadence) {
        Some(minutes) => {
            let t = now();
            sql(tx.execute("INSERT INTO agent_timers(id,agent_id,kind,spec,next_run_at,payload,created_at) VALUES(?1,?2,'report',?3,?4,?5,?6)
                ON CONFLICT(id) DO UPDATE SET spec=excluded.spec, next_run_at=excluded.next_run_at",
                rusqlite::params![report_id(agent), agent, cadence, next_daily(minutes, t), json!({"last_at": t}).to_string(), t]))?;
        }
        None => { sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [report_id(agent)]))?; }
    }
    Ok(())
}

pub(crate) fn due(c: &Connection, at: i64) -> rusqlite::Result<Vec<AgentTimer>> {
    c.prepare("SELECT id,agent_id,kind,spec,next_run_at,payload,created_at FROM agent_timers WHERE next_run_at<=?1 ORDER BY next_run_at")?
        .query_map([at], |r| Ok(AgentTimer { id: r.get(0)?, agent_id: r.get(1)?, kind: r.get(2)?, spec: r.get(3)?, next_run_at: r.get(4)?,
            payload: parse_json(&r.get::<_, String>(5)?), created_at: r.get(6)? }))?.collect()
}

/// Rows of a report for an agent and its direct reports since `since`: titles of the tasks done, in
/// progress (running or queued) and failed (`blocked`, only when there are some).
pub(crate) fn report_rows(c: &Connection, agent: &str, since: i64) -> rusqlite::Result<Vec<Value>> {
    let org = Org::load(c)?;
    let mut ids = vec![agent.to_string()];
    ids.extend(org.reports(agent).iter().map(|n| n.id.clone()));
    let titles = |id: &str, states: &str, since: i64| -> rusqlite::Result<Vec<String>> {
        c.prepare(&format!("SELECT title FROM agent_tasks WHERE agent_id=?1 AND state IN ({states}) AND updated_at>=?2 ORDER BY updated_at"))?
            .query_map(rusqlite::params![id, since], |r| r.get(0))?.collect()
    };
    let mut rows = vec![];
    for id in ids {
        let mut row = json!({"agent_id": id, "done": titles(&id, "'done'", since)?, "doing": titles(&id, "'running','queued'", 0)?});
        let blocked = titles(&id, "'failed'", since)?;
        if !blocked.is_empty() { row["blocked"] = json!(blocked); }
        rows.push(row);
    }
    Ok(rows)
}

/// A daily report that fell due: moves the timer to the next day and returns the `report` card and the
/// boss it goes to (`None` = the user). Paused, stopped or deleted agents send nothing.
pub(crate) fn take_report(db: &LocalDb, timer: &AgentTimer) -> Result<Option<(Value, Option<String>)>, String> {
    db.write(|tx| {
        let agent: Option<(String, String, Option<String>)> = sql(tx.query_row("SELECT name, state, reports_to FROM agents WHERE id=?1 AND deleted_at IS NULL",
            [&timer.agent_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional())?;
        let Some((name, state, boss)) = agent else {
            sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [&timer.id]))?;
            return Ok(None);
        };
        let Some(minutes) = validate::daily_minutes(&timer.spec) else {
            sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [&timer.id]))?;
            return Ok(None);
        };
        let t = now();
        let since = timer.payload["last_at"].as_i64().unwrap_or(t - DAY_MS);
        sql(tx.execute("UPDATE agent_timers SET next_run_at=?2, payload=?3 WHERE id=?1",
            rusqlite::params![timer.id, next_daily(minutes, t), json!({"last_at": t}).to_string()]))?;
        if state != "active" { return Ok(None); }
        let rows = sql(report_rows(tx, &timer.agent_id, since))?;
        let org = sql(Org::load(tx))?;
        let label = |id: &str| org.get(id).map_or_else(|| id.to_string(), |n| n.name.clone());
        let text: Vec<String> = rows.iter().map(|row| {
            let count = |k: &str| row[k].as_array().map_or(0, Vec::len);
            format!("{}: {} fatti, {} in corso{}", label(row["agent_id"].as_str().unwrap_or("")), count("done"), count("doing"),
                if count("blocked") > 0 { format!(", {} bloccati", count("blocked")) } else { String::new() })
        }).collect();
        let card = json!({"type": "report", "id": format!("report:{}:{t}", timer.agent_id), "agent_id": timer.agent_id, "to_agent": boss,
            "period": {"from": since, "to": t, "spec": timer.spec}, "rows": rows, "title": format!("Report di {name}"), "text": text.join("\n")});
        Ok(Some((card, boss)))
    })
}

fn fire(app: &tauri::AppHandle, owner: &str, db: &LocalDb, timer: &AgentTimer) -> Result<(), String> {
    match timer.kind.as_str() {
        "report" => {
            let Some((card, boss)) = take_report(db, timer)? else { return Ok(()) };
            let text = card["text"].as_str().unwrap_or_default().to_string();
            match boss {
                None => runtime::post_to_direct_chat(app, owner, &timer.agent_id, text, vec![card]).map(|_| ()),
                Some(boss) => {
                    let state = app.state::<crate::AppState>();
                    let sent = messages::send(&Ctx::new(&state.store, owner), &timer.agent_id, &boss, "report",
                        &format!("{}\n{text}", card["title"].as_str().unwrap_or("Report")), &messages::Provenance::default())?;
                    messages::deliver_later(app, owner, sent);
                    Ok(())
                }
            }
        }
        crate::pm::RETRY | crate::pm::WAIT => {
            let Some(pm) = take_pm_timer(db, timer)? else { return Ok(()) };
            let (app, owner) = (app.clone(), owner.to_string());
            // `fire_timer` waits on the history lock: it must not run on the async scheduler.
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(error) = crate::pm::fire_timer(&app, &owner, &pm) { eprintln!("PM timer {}: {error}", pm.id); }
            });
            Ok(())
        }
        super::checks::KIND | super::checks::GUARD_KIND => {
            let state = app.state::<crate::AppState>();
            let chat = timer.payload["conversation_id"].as_str().unwrap_or_default();
            // A lock another panic poisoned must not stop the checks: the set behind it is still sound.
            let running = state.running_chats.lock().unwrap_or_else(|e| e.into_inner()).contains(chat);
            let busy = running || state.spawned_chats.lock().unwrap_or_else(|e| e.into_inner()).contains_key(chat);
            // The watchdog round is the same hand-off, and usually returns nothing at all: it only
            // speaks when no check of the agent is left in that chat.
            let taken = if timer.kind == super::checks::KIND { super::checks::take(db, timer, busy)? } else { super::checks::take_guard(db, timer, busy)? };
            let Some((chat, text)) = taken else { return Ok(()) };
            // Written as the agent, so the turn it starts cannot follow chats; it may chain its own next check.
            let message = ChatMessage { mentions: vec![], author: Some(MessageAuthor { agent_id: timer.agent_id.clone(), via: vec![], on_behalf_of_user: false }),
                profile_version: None, role: "user".into(), content: text, attachments: vec![], feedback: None, activity: vec![],
                created_at: Some(crate::data::now_millis()), pastes: vec![] };
            let (app, owner, agent, id) = (app.clone(), owner.to_string(), timer.agent_id.clone(), timer.id.clone());
            tauri::async_runtime::spawn(async move {
                let handed = messages::hand_to_chat(&app, &owner, &agent, &chat, message, messages::Provenance::default()).await;
                // The check row is still there: it goes away once the run is in the chat, and stays
                // for the next round when the hand-off failed, so a chain of checks never breaks.
                let settled = app.state::<crate::AppState>().store.db(&owner).and_then(|db| match &handed {
                    Ok(()) => super::checks::done(&db, &id),
                    Err(error) => {
                        eprintln!("Super agent check in {chat}: {error}");
                        super::checks::failed(&db, &id, error)
                    }
                });
                if let Err(error) = settled { eprintln!("Super agent check {id}: {error}"); }
            });
            Ok(())
        }
        _ => delete(db, &timer.id),
    }
}

fn delete(db: &LocalDb, id: &str) -> Result<(), String> {
    db.write(|tx| sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [id])).map(|_| ()))
}

/// A due PM timer, removed so it fires at most once. The timer of a deleted agent is dropped; a paused
/// or stopped agent keeps it, and it fires once the agent is active again.
pub(crate) fn take_pm_timer(db: &LocalDb, timer: &AgentTimer) -> Result<Option<crate::pm::PmTimer>, String> {
    if !timer.agent_id.is_empty() {
        match super::running_state(db, &timer.agent_id) {
            Ok(()) => {}
            Err(error) if error == "agent_not_found" => { delete(db, &timer.id)?; return Ok(None); }
            Err(_) => return Ok(None),
        }
    }
    delete(db, &timer.id)?;
    Ok(Some(crate::pm::timer_from_row(&timer.id, &timer.agent_id, &timer.kind, timer.next_run_at, &timer.payload)))
}

/// Runs `work` and turns a panic into a log line: one bad round (a poisoned lock, a panic inside a
/// timer) must not stop the scheduler for the rest of the session, which would freeze every timer.
fn guarded(what: &str, work: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() {
        eprintln!("Super agent scheduler: {what} panicked, the scheduler keeps going");
    }
}

/// Starts the scheduler (once, at app setup). It never exits: every round is guarded, and a round
/// that failed is simply the next one's work again.
pub fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut resumed: Option<String> = None;
        loop {
            tokio::time::sleep(TICK).await;
            // Agents stay asleep while AuraChat runs as dictation only; overdue timers fire on reopening.
            if crate::tray_mode::active() { continue; }
            let state = app.state::<crate::AppState>();
            let Some(owner) = state.firestore.uid() else { continue };
            let Ok(db) = state.store.db(&owner) else { continue };
            if resumed.as_deref() != Some(owner.as_str()) {
                // Checks whose hand-off the app was in the middle of when it closed go again now.
                match super::checks::resume(&db) {
                    Ok(count) => {
                        if count > 0 { eprintln!("Super agent checks: {count} picked up again after a restart"); }
                        resumed = Some(owner.clone());
                    }
                    Err(error) => eprintln!("Super agent checks: {error}"),
                }
            }
            // Board upkeep: start parked tasks, settle waiting objectives, clear week-old completed ones.
            guarded("board upkeep", || super::board::kick(&app));
            let timers = match db.read(|c| due(c, now())) { Ok(t) => t, Err(error) => { eprintln!("Super agent timers: {error}"); continue } };
            for timer in timers {
                guarded(&format!("timer {}", timer.id), || {
                    if let Err(error) = fire(&app, &owner, &db, &timer) { eprintln!("Super agent timer {}: {error}", timer.id); }
                });
            }
        }
    });
}
