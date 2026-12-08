//! Scheduled checks (`schedule_check` / `cancel_check`): when the user asks an agent to look again
//! later ("tra mezz'ora dimmi com'è") or every N minutes, a `check` row of `agent_timers` wakes the
//! agent with a real turn in the chat where it was asked. A periodic check is the sturdy one: it
//! re-arms itself and runs until cancelled, its runs end or its span passes. A one-shot check runs
//! once and the run may schedule the next one (wait as long as the next step needs), which is for
//! waits too uneven to poll: that chain lives or dies with the turn that carries it on, so a
//! watchdog picks it up when it does not.
use super::runtime::{self, Seat};
use super::timers::AgentTimer;
use super::{new_id, now, running_state};
use crate::localdb::{sql, LocalDb};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};

pub const KIND: &str = "check";
/// Active checks one agent may have at once.
pub const MAX_PER_AGENT: usize = 5;
const MINUTE: i64 = 60_000;
const MAX_MINUTES: i64 = 1440;
/// Span of a periodic check when the user names none.
const DEFAULT_SPAN_MINUTES: i64 = 240;
const MAX_RUNS: i64 = 500;
const MAX_INSTRUCTION: usize = 2000;
/// A run handed to a chat but not confirmed there yet is tried again after this long.
const RETRY_MINUTES: i64 = 1;
/// A run later than this is reported as late to the agent (suspended computer, chat busy).
const LATE_MS: i64 = 2 * MINUTE;
/// A hand-off waits at most an hour for its chat (`messages::hand_to_chat`): while one is in flight
/// the rounds are skipped, so no run is ever handed over twice. Past this the check tries again.
const IN_FLIGHT_MS: i64 = 70 * MINUTE;
/// Rounds a check survives with its chat missing before it is dropped.
const MAX_MISSES: i64 = 3;
/// Watchdog over the checks of one agent in one chat (`take_guard`): a timer of this kind asks SQL,
/// never the model, whether a check is still pending there.
pub const GUARD_KIND: &str = "check_guard";
/// How often the watchdog looks. A round that finds a check pending costs one `count(*)`.
const GUARD_MINUTES: i64 = 10;
/// Quiet needed after the last run before the watchdog calls a chain broken, and how long after a
/// run the watchdog first looks: between a run and the next check the agent schedules there is no
/// check pending, and that is normal. A turn still working holds the round off anyway (`busy`), so
/// this only has to outlast the moment between the hand-off and the start of the turn: a chain the
/// agent did not carry on is picked up two or three minutes after its last run, not ten.
const GUARD_GRACE_MS: i64 = 2 * MINUTE;
/// Events of the checks of one agent kept in `meta` and shown by `list_checks`.
const MAX_EVENTS: usize = 20;

fn function(name: &str, description: &str, parameters: Value) -> Value {
    json!({"type": "function", "function": {"name": name, "description": description, "parameters": parameters}})
}

pub(crate) fn definitions() -> Vec<Value> {
    vec![
        function("schedule_check", "Wake yourself later to check something again, when the user asks for it (\"tra mezz'ora dimmi com'è\", \
            \"alle 13:30 mandami un aggiornamento\", \"aggiornami ogni 5 minuti\"). One-shot: in_minutes and/or in_seconds (added up, e.g. 1 \
            and 30 for a minute and a half; runs within about 30 seconds of that time), or at for a clock time. Periodic: \
            every_minutes (first run after in_minutes or at, default every_minutes), optionally times or for_minutes (default 240, at most 1440). \
            Each run starts a new turn of yours in this chat with the instruction: do the check then and report briefly. Call it at once when \
            asked: never promise a later or periodic check without it, and treat it as scheduled only once the call answers with a \
            check_id. For a job you follow until it is done (a video that has to end before the next one starts), use ONE periodic check: \
            every_minutes short enough to catch the moment, for_minutes long enough for the whole job, and a self-contained instruction \
            that also says what to do when there is nothing to do (\"if it has not ended, do nothing and wait for the next run\"). A \
            periodic check re-arms itself, so nothing stops when one turn forgets to schedule the next one; a chain of one-shot checks \
            breaks there, so keep it only for waits too long or too uneven to poll, scheduling the next one at each run. A watchdog looks, \
            with no turn of yours, whether a check of yours is still pending in this chat, and wakes you once, two or three minutes after \
            the last run, if none is left (a chain you did not carry on, a check that was dropped). Call cancel_check when the job is done, \
            to close it.",
            json!({"type": "object", "properties": {
                "instruction": {"type": "string", "description": "What to check and report at each run, self-contained."},
                "in_minutes": {"type": "integer", "minimum": 1, "maximum": MAX_MINUTES, "description": "First run after these minutes."},
                "in_seconds": {"type": "integer", "minimum": 1, "maximum": MAX_MINUTES * 60, "description": "First run after these seconds, added to in_minutes when both are given."},
                "at": {"type": "string", "description": "First run at this local time instead of in_minutes: \"HH:MM\" (today, or tomorrow once past) or \"YYYY-MM-DD HH:MM\", within 24 hours."},
                "every_minutes": {"type": "integer", "minimum": 1, "maximum": MAX_MINUTES, "description": "Repeat every these minutes; omit for one check."},
                "times": {"type": "integer", "minimum": 1, "maximum": MAX_RUNS, "description": "Periodic: at most this many runs."},
                "for_minutes": {"type": "integer", "minimum": 1, "maximum": MAX_MINUTES, "description": "Periodic: stop after these minutes."}
            }, "required": ["instruction"], "additionalProperties": false})),
        function("list_checks", "List your scheduled checks: id, instruction, next run and, when a run did not reach the chat, the \
            reason. It also returns recent_events, the log of your checks (scheduled, ran, dropped, not delivered, chain broken): a check \
            you believe you scheduled and that has no \"scheduled\" event there was never scheduled, whatever an earlier turn of yours \
            said. Use it to make sure a check you promised is really there, or before scheduling another one. It only reads: asking \
            changes nothing.",
            json!({"type": "object", "properties": {}, "additionalProperties": false})),
        function("cancel_check", "Stop scheduled checks: the one named, otherwise all of yours in this chat. Call it when the user asks to stop or \
            when a periodic check reached its goal.",
            json!({"type": "object", "properties": {"check_id": {"type": "string"}}, "additionalProperties": false})),
    ]
}

fn minutes(args: &Value, key: &str) -> Result<Option<i64>, String> {
    match &args[key] {
        Value::Null => Ok(None),
        value => value.as_i64().filter(|m| (1..=MAX_MINUTES).contains(m)).map(Some).ok_or_else(|| format!("invalid_{key}")),
    }
}

/// `at` as epoch milliseconds: "HH:MM" today (tomorrow once past) or "YYYY-MM-DD HH:MM", in the future and within a day.
fn first_run_at<Tz: chrono::TimeZone>(text: &str, now: &chrono::DateTime<Tz>) -> Option<i64> {
    use chrono::{Duration, NaiveDateTime, NaiveTime};
    let text = text.trim();
    let naive = match NaiveTime::parse_from_str(text, "%H:%M") {
        Ok(time) => {
            let today = now.date_naive().and_time(time);
            if today <= now.naive_local() { today + Duration::days(1) } else { today }
        }
        Err(_) => NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").ok()?,
    };
    let at = now.timezone().from_local_datetime(&naive).earliest()?.timestamp_millis();
    let delay = at - now.timestamp_millis();
    (delay > 0 && delay <= MAX_MINUTES * MINUTE).then_some(at)
}

/// `schedule_check` in `conversation`, for a turn that answers the user or one of the agent's own
/// messages (a check run chaining the next check), never for another agent.
pub(crate) fn schedule(db: &LocalDb, agent: &str, conversation: &str, args: &Value, request: Option<&Value>) -> Result<Value, String> {
    request.filter(|r| r["from_agent"].is_null() || r["from_agent"] == agent).ok_or("user_request_required")?;
    let instruction = args["instruction"].as_str().unwrap_or_default().trim();
    if instruction.is_empty() { return Err("instruction_required".into()); }
    if instruction.chars().count() > MAX_INSTRUCTION { return Err("instruction_too_long".into()); }
    let every = minutes(args, "every_minutes")?;
    let clock = chrono::Local::now();
    let at = match &args["at"] {
        Value::Null => None,
        value => Some(value.as_str().and_then(|text| first_run_at(text, &clock)).ok_or("invalid_at")?),
    };
    if at.is_some() && !(args["in_minutes"].is_null() && args["in_seconds"].is_null()) { return Err("at_or_in_minutes".into()); }
    let max_runs = match (&args["times"], every) {
        (Value::Null, Some(_)) => None,
        (Value::Null, None) => Some(1),
        (_, None) => return Err("times_needs_every_minutes".into()),
        (times, Some(_)) => Some(times.as_i64().filter(|n| (1..=MAX_RUNS).contains(n)).ok_or("invalid_times")?),
    };
    let t = now();
    let first_at = match at {
        Some(at) => at,
        None => {
            let seconds = match &args["in_seconds"] {
                Value::Null => None,
                value => Some(value.as_i64().filter(|s| (1..=MAX_MINUTES * 60).contains(s)).ok_or("invalid_in_seconds")?),
            };
            let delay = match (minutes(args, "in_minutes")?, seconds) {
                (None, None) => every.ok_or("in_minutes_required")? * MINUTE,
                (m, s) => m.unwrap_or(0) * MINUTE + s.unwrap_or(0) * 1000,
            };
            if delay > MAX_MINUTES * MINUTE { return Err("invalid_in_seconds".into()); }
            t + delay
        }
    };
    let until = match every {
        Some(_) => first_at + minutes(args, "for_minutes")?.unwrap_or(DEFAULT_SPAN_MINUTES) * MINUTE,
        None => first_at,
    };
    let id = new_id("check_");
    // A check the agent scheduled inside its own run is a link of a chain: nobody but the agent will
    // schedule the next one, so that is what the watchdog has to watch.
    let chained = request.is_some_and(|r| r["from_agent"].as_str() == Some(agent));
    let payload = json!({"conversation_id": conversation, "instruction": instruction, "every_minutes": every, "until": until, "runs": 0,
        "max_runs": max_runs, "chained": chained});
    db.write(|tx| {
        if sql(rows(tx, agent))?.len() >= MAX_PER_AGENT { return Err("too_many_checks".into()); }
        sql(tx.execute("INSERT INTO agent_timers(id,agent_id,kind,spec,next_run_at,payload,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![id, agent, KIND, every.map_or("once".into(), |m| format!("every:{m}")), first_at, payload.to_string(), t]))?;
        // The row is read back inside the same transaction: a check reported as scheduled that is
        // not in the table would leave the agent waiting for a wake-up that can never come.
        if sql(tx.query_row("SELECT count(*) FROM agent_timers WHERE id=?1", [&id], |r| r.get::<_, i64>(0)))? != 1 {
            return Err("check_not_stored".into());
        }
        // A single check the user asked for needs no watchdog: once it has run there is nothing to
        // carry on, and waking the agent to tell it so would be the one thing a watchdog must not do.
        if chained || every.is_some() { arm_guard(tx, agent, conversation, t, true)?; }
        note(tx, agent, "scheduled", json!({"check_id": id, "first_at": first_at, "every_minutes": every, "chained": chained}))?;
        Ok(())
    })?;
    let first_local = chrono::DateTime::from_timestamp_millis(first_at).map(|at| at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string());
    Ok(json!({"check_id": id, "status": "scheduled", "first_at": first_at, "first_local": first_local, "every_minutes": every, "until": until, "max_runs": max_runs,
        "note": "Tell the user briefly when you will check and, if periodic, that they can ask you to stop."}))
}

/// `(id, next_run_at, payload)` of the agent's checks.
fn rows(c: &Connection, agent: &str) -> rusqlite::Result<Vec<(String, i64, Value)>> {
    c.prepare("SELECT id, next_run_at, payload FROM agent_timers WHERE agent_id=?1 AND kind=?2 ORDER BY next_run_at")?
        .query_map([agent, KIND], |r| Ok((r.get(0)?, r.get(1)?, super::parse_json(&r.get::<_, String>(2)?))))?.collect()
}

/// Whether the agent still sits in the chat of a check. Reading the checks deletes none of them: a
/// chat missing for a moment (a sync in progress, the first ticks after start) must never cost a
/// check, and `list_checks` has to say what is scheduled without changing it. Only the scheduler
/// drops a check, after `MAX_MISSES` rounds, which also frees the quota within minutes.
fn seated(c: &Connection, agent: &str, payload: &Value) -> rusqlite::Result<bool> {
    let chat = payload["conversation_id"].as_str().unwrap_or_default();
    Ok(runtime::seat(c, chat)? == Some(Seat::Agent(agent.to_string())))
}

/// `list_checks`: what is scheduled, the chat of each check, why a run did not arrive and what has
/// happened to the agent's checks lately. It only reads: nothing is scheduled, moved or dropped by
/// asking, so the answer is what the scheduler sees.
pub(crate) fn list(db: &LocalDb, agent: &str, conversation: &str) -> Result<Value, String> {
    let (mine, log, guard) = db.read(|c| {
        let mut mine = vec![];
        for (id, next_at, p) in rows(c, agent)? {
            let seated = seated(c, agent, &p)?;
            mine.push((id, next_at, p, seated));
        }
        let guard: Option<i64> = c.query_row("SELECT next_run_at FROM agent_timers WHERE id=?1",
            [guard_id(agent, conversation)], |r| r.get(0)).optional()?;
        Ok((mine, events(c, agent)?, guard))
    })?;
    let checks: Vec<Value> = mine.into_iter().map(|(id, next_at, p, seated)| {
        let local = chrono::DateTime::from_timestamp_millis(next_at).map(|at| at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string());
        json!({"check_id": id, "instruction": p["instruction"], "next_at": next_at, "next_local": local, "every_minutes": p["every_minutes"],
            "runs": p["runs"], "max_runs": p["max_runs"], "this_chat": p["conversation_id"].as_str() == Some(conversation),
            "awaiting_delivery": !p["awaiting"].is_null(), "last_error": p["last_error"], "chat_unavailable": !seated})
    }).collect();
    let count = checks.len();
    Ok(json!({"checks": checks, "count": count, "max_per_agent": MAX_PER_AGENT, "watchdog_armed": guard.is_some(),
        "watchdog_next_at": guard, "recent_events": log,
        "note": "recent_events is the log of your checks, oldest first: a check you believe you scheduled and that has no \"scheduled\" event here was never scheduled, whatever an earlier turn said."}))
}

/// What is already set to happen later in one chat, whoever scheduled it: the card the chat shows
/// at its end reads this, so the user sees a check without having to ask the agent. It only reads.
pub(crate) fn pending(db: &LocalDb, conversation: &str) -> Result<Vec<Value>, String> {
    db.read(|c| {
        let rows = c.prepare("SELECT id, next_run_at, payload FROM agent_timers WHERE kind=?1 ORDER BY next_run_at")?
            .query_map([KIND], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, super::parse_json(&r.get::<_, String>(2)?))))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().filter(|(_, _, p)| p["conversation_id"].as_str() == Some(conversation)).map(|(id, next_at, p)| {
            json!({"check_id": id, "instruction": p["instruction"], "next_at": next_at, "every_minutes": p["every_minutes"],
                "until": p["until"], "runs": p["runs"], "max_runs": p["max_runs"], "awaiting_delivery": !p["awaiting"].is_null()})
        }).collect())
    })
}

/// `cancel_check`: the named check of the agent, otherwise all its checks in `conversation`.
pub(crate) fn cancel(db: &LocalDb, agent: &str, conversation: &str, args: &Value) -> Result<Value, String> {
    let named = args["check_id"].as_str().map(str::trim).filter(|id| !id.is_empty());
    let cancelled = db.write(|tx| {
        let mine = sql(rows(tx, agent))?;
        let mut n = 0;
        let mut chats = std::collections::BTreeSet::new();
        for (id, _, payload) in mine {
            let hit = match named { Some(named) => id == named, None => payload["conversation_id"] == conversation };
            if hit {
                chats.insert(payload["conversation_id"].as_str().unwrap_or_default().to_string());
                n += sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [&id]))?;
            }
        }
        if named.is_none() { chats.insert(conversation.to_string()); }
        // Stopping the checks of a chat stops its watchdog: nothing is left for it to watch, and the
        // user (or the agent, once the job is done) asked for quiet.
        let left = sql(rows(tx, agent))?;
        for chat in chats {
            if left.iter().any(|(_, _, p)| p["conversation_id"].as_str() == Some(chat.as_str())) { continue; }
            sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [guard_id(agent, &chat)]))?;
        }
        Ok(n)
    })?;
    if named.is_some() && cancelled == 0 { return Err("check_not_found".into()); }
    Ok(json!({"cancelled": cancelled}))
}

/// What happened to the checks of one agent, oldest first: every check scheduled, run, dropped or
/// not delivered, and every chain the watchdog found broken. `list_checks` shows it, so the agent
/// can tell a check that was never scheduled (a turn that only talked about it) from one that was
/// scheduled and then dropped, instead of guessing.
fn note(tx: &Connection, agent: &str, event: &str, detail: Value) -> Result<(), String> {
    let key = format!("check_events:{agent}");
    let stored: Option<String> = sql(tx.query_row("SELECT value FROM meta WHERE key=?1", [&key], |r| r.get(0)).optional())?;
    let mut log = match stored.as_deref().map(super::parse_json) { Some(Value::Array(log)) => log, _ => vec![] };
    log.push(json!({"at": now(), "event": event, "detail": detail}));
    let extra = log.len().saturating_sub(MAX_EVENTS);
    log.drain(..extra);
    sql(tx.execute("INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [&key, &Value::Array(log).to_string()]))?;
    Ok(())
}

fn events(c: &Connection, agent: &str) -> rusqlite::Result<Vec<Value>> {
    let stored: Option<String> = c.query_row("SELECT value FROM meta WHERE key=?1", [format!("check_events:{agent}")], |r| r.get(0)).optional()?;
    let log = match stored.as_deref().map(super::parse_json) { Some(Value::Array(log)) => log, _ => vec![] };
    Ok(log.into_iter().map(|mut event| {
        let local = event["at"].as_i64().and_then(chrono::DateTime::from_timestamp_millis)
            .map(|at| at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string());
        event["local"] = json!(local);
        event
    }).collect())
}

fn guard_id(agent: &str, conversation: &str) -> String { format!("guard:{agent}:{conversation}") }

/// Arms (or re-arms) the watchdog of `agent` in `conversation`. `since` is when the last run was
/// handed over: the start of the quiet the watchdog waits out before it calls a chain broken.
/// `watch` says whether something is still meant to follow: `false` disarms it (the periodic check
/// reached its end, the single check the user asked for has run), and a round of a disarmed
/// watchdog removes it without a word.
fn arm_guard(tx: &Connection, agent: &str, conversation: &str, since: i64, watch: bool) -> Result<(), String> {
    let payload = json!({"conversation_id": conversation, "last_run_at": since, "watch": watch});
    sql(tx.execute("INSERT INTO agent_timers(id,agent_id,kind,spec,next_run_at,payload,created_at) VALUES(?1,?2,?3,'watchdog',?4,?5,?6)
        ON CONFLICT(id) DO UPDATE SET next_run_at=excluded.next_run_at, payload=excluded.payload",
        rusqlite::params![guard_id(agent, conversation), agent, GUARD_KIND, since + GUARD_GRACE_MS, payload.to_string(), since]))?;
    Ok(())
}

/// A due watchdog round. It never starts a turn while a check of the agent is pending in that chat:
/// such a round is one `count(*)` and nothing more. The model is woken only when every condition
/// holds — no check left, the chat is not working, no hand-off in flight, the agent is active and
/// within budget, and the last run was handed over at least `GUARD_GRACE_MS` ago — and the row is
/// then consumed, so a chain that stays broken (the job was simply over) never becomes a loop.
pub(crate) fn take_guard(db: &LocalDb, timer: &AgentTimer, busy: bool) -> Result<Option<(String, String)>, String> {
    let remove = || db.write(|tx| sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [&timer.id])).map(|_| ()));
    let move_to = |next: i64, payload: &Value| db.write(|tx| sql(tx.execute("UPDATE agent_timers SET next_run_at=?2, payload=?3 WHERE id=?1",
        rusqlite::params![timer.id, next, payload.to_string()])).map(|_| ()));
    let p = &timer.payload;
    let chat = p["conversation_id"].as_str().unwrap_or_default().to_string();
    let state = running_state(db, &timer.agent_id);
    let seat = db.read(|c| runtime::seat(c, &chat))?;
    if matches!(&state, Err(e) if e == "agent_not_found") || seat != Some(Seat::Agent(timer.agent_id.clone())) {
        remove()?;
        return Ok(None);
    }
    let t = now();
    if p["awaiting"].as_i64().is_some_and(|since| t - since < IN_FLIGHT_MS) {
        move_to(t + RETRY_MINUTES * MINUTE, p)?;
        return Ok(None);
    }
    if p["watch"] != json!(true) {
        // Nothing is meant to follow: the watchdog leaves without starting a turn.
        remove()?;
        return Ok(None);
    }
    let pending: i64 = db.read(|c| c.query_row("SELECT count(*) FROM agent_timers WHERE agent_id=?1 AND kind=?2
        AND json_extract(payload,'$.conversation_id')=?3", rusqlite::params![&timer.agent_id, KIND, &chat], |r| r.get(0)))?;
    let quiet = t - p["last_run_at"].as_i64().unwrap_or(t);
    if pending > 0 || busy || state.is_err() || quiet < GUARD_GRACE_MS || runtime::check_budget(db, &timer.agent_id).is_err() {
        // All is well, or this is not the moment: look again later, without a turn of the agent.
        move_to(t + if pending > 0 { GUARD_MINUTES } else { RETRY_MINUTES } * MINUTE, p)?;
        return Ok(None);
    }
    let mut payload = p.clone();
    payload["last"] = json!(true);
    payload["awaiting"] = json!(t);
    move_to(t + RETRY_MINUTES * MINUTE, &payload)?;
    db.write(|tx| note(tx, &timer.agent_id, "chain_broken", json!({"conversation_id": chat, "quiet_ms": quiet})))?;
    let text = format!("[Controllo di sicurezza · {}, automatico, non scritto dall'utente]

La catena di controlli programmati in questa chat si è interrotta: l'ultimo controllo è stato eseguito (o è stato scartato) e adesso non ne hai nessuno in attesa. Succede anche quando il turno precedente ha detto di aver programmato il prossimo controllo senza chiamare davvero schedule_check: non fidarti di quello che hai scritto, fidati solo dei tool.

Se il lavoro chiesto dall'utente è finito o non serve più, dillo in una riga e non programmare nulla. Altrimenti riprendi: verifica adesso con i tool come sta davvero la cosa che seguivi (potrebbe non essere nello stato che hai dichiarato), poi riprogramma. Se il lavoro è un ciclo che si ripete uguale (guarda, e se non è il momento aspetta), non incatenare altri controlli singoli: programmane uno solo periodico con every_minutes e for_minutes, con un'istruzione che dice anche cosa fare quando non c'è niente da fare, così si riarma da solo e non dipende più da te. Controlla poi con list_checks che ci sia. Questo avviso arriva una volta sola.", timer.id);
    Ok(Some((chat, text)))
}

/// A due check: moves the timer and returns the chat and the text of the run, or `None` when nothing
/// runs now. A deleted agent or a chat it no longer acts in drops the check; a paused, stopped or
/// over-budget agent, or a busy chat, skips the round: a one-shot check retries every minute for up
/// to a day, a periodic one waits for its next run. The row of a run that has no next one is kept
/// and tried again every minute until `done` says the run reached its chat: a hand-off that fails
/// (no login, chat unavailable, chat busy for an hour) must not break a chain of one-shot checks.
pub(crate) fn take(db: &LocalDb, timer: &AgentTimer, busy: bool) -> Result<Option<(String, String)>, String> {
    let remove = || db.write(|tx| sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [&timer.id])).map(|_| ()));
    let log = |event: &str, detail: Value| db.write(|tx| note(tx, &timer.agent_id, event, detail));
    let move_to = |next: i64, payload: &Value| db.write(|tx| sql(tx.execute("UPDATE agent_timers SET next_run_at=?2, payload=?3 WHERE id=?1",
        rusqlite::params![timer.id, next, payload.to_string()])).map(|_| ()));
    let p = &timer.payload;
    let chat = p["conversation_id"].as_str().unwrap_or_default().to_string();
    let state = running_state(db, &timer.agent_id);
    let seat = db.read(|c| runtime::seat(c, &chat))?;
    if matches!(&state, Err(e) if e == "agent_not_found") {
        eprintln!("Super agent check {}: the agent is gone, check dropped", timer.id);
        log("dropped", json!({"check_id": timer.id, "reason": "agent_gone"}))?;
        remove()?;
        return Ok(None);
    }
    let t = now();
    if seat != Some(Seat::Agent(timer.agent_id.clone())) {
        // The chat may be missing for a moment (the first ticks after start, a sync in progress), and
        // a check lost that way never comes back: drop it only when the seat is still wrong later.
        let misses = p["misses"].as_i64().unwrap_or(0) + 1;
        if misses >= MAX_MISSES {
            eprintln!("Super agent check {}: chat {chat} is not the agent's, check dropped", timer.id);
            log("dropped", json!({"check_id": timer.id, "reason": "chat_unavailable", "conversation_id": chat}))?;
            remove()?;
        } else {
            let mut payload = p.clone();
            payload["misses"] = json!(misses);
            move_to(t + RETRY_MINUTES * MINUTE, &payload)?;
        }
        return Ok(None);
    }
    // A hand-off still on its way keeps the round: `done` and `failed` clear the mark as soon as it
    // settles, and `resume` clears what a crash left behind, so this is a ceiling, not a wait.
    if p["awaiting"].as_i64().is_some_and(|since| t - since < IN_FLIGHT_MS) {
        move_to(t + RETRY_MINUTES * MINUTE, p)?;
        return Ok(None);
    }
    let until = p["until"].as_i64().unwrap_or(t);
    let every = p["every_minutes"].as_i64().filter(|m| (1..=MAX_MINUTES).contains(m));
    let next = t + every.unwrap_or(1) * MINUTE;
    let end = until + if every.is_some() { 0 } else { MAX_MINUTES * MINUTE };
    if t > end {
        eprintln!("Super agent check {}: not run within its span, check dropped", timer.id);
        log("dropped", json!({"check_id": timer.id, "reason": "span_over"}))?;
        remove()?;
        return Ok(None);
    }
    if busy || state.is_err() || runtime::check_budget(db, &timer.agent_id).is_err() {
        if next > end {
            log("dropped", json!({"check_id": timer.id, "reason": "span_over"}))?;
            remove()?;
        } else { move_to(next, p)?; }
        return Ok(None);
    }
    let runs = p["runs"].as_i64().unwrap_or(0) + 1;
    let max_runs = p["max_runs"].as_i64().filter(|_| every.is_some());
    let last = every.is_none() || max_runs.is_some_and(|max| runs >= max) || next > until;
    let mut payload = p.clone();
    payload["runs"] = json!(runs);
    payload["last_error"] = Value::Null;
    payload["misses"] = Value::Null;
    if last {
        // Kept until the run is really in the chat (`done`), so a failed hand-off retries.
        payload["last"] = json!(true);
        payload["awaiting"] = json!(t);
        move_to(t + RETRY_MINUTES * MINUTE, &payload)?;
    } else {
        payload["awaiting"] = Value::Null;
        move_to(next, &payload)?;
    }
    let late = t - timer.next_run_at;
    log("ran", json!({"check_id": timer.id, "run": runs, "late_ms": late, "last": last}))?;
    let head = match (every, max_runs) {
        (None, _) => "Controllo programmato".to_string(),
        (Some(m), Some(max)) => format!("Controllo programmato {runs}/{max} · ogni {m} min"),
        (Some(m), None) => format!("Controllo programmato n. {runs} · ogni {m} min"),
    };
    let head = if late > LATE_MS { format!("{head} · in ritardo di {} min", late / MINUTE) } else { head };
    let tail = if every.is_none() { "Fai il controllo adesso con i tool, in questo turno, e riferisci in breve: non dire che hai guardato, cliccato o programmato qualcosa senza averlo fatto adesso con una chiamata. Se serve un altro controllo più avanti, programmalo ora con schedule_check (in_minutes e/o in_seconds secondo quanto serve): è programmato solo quando la chiamata ti risponde con un check_id, e list_checks te lo conferma. Se invece il lavoro è un ciclo che si ripete uguale, smetti di incatenare controlli singoli: programmane uno solo periodico (every_minutes, con for_minutes per tutta la durata) e scrivi nell'istruzione anche cosa fare quando non c'è niente da fare. Quello si riarma da solo e non si spezza." }
        else if last { "Fai il controllo adesso e riferisci in breve. È l'ultimo: dillo all'utente." }
        else { "Fai il controllo adesso e riferisci in breve. Se l'obiettivo è raggiunto o non serve più, chiama cancel_check." };
    let tail = if late > LATE_MS { format!("{tail} Il controllo arriva in ritardo (computer sospeso o chat occupata): guarda l'ora adesso e dillo all'utente se cambia qualcosa.") } else { tail.to_string() };
    let instruction = p["instruction"].as_str().unwrap_or_default();
    Ok(Some((chat, format!("[{head} · {}, impostato su richiesta dell'utente, non scritto dall'utente]\n\n{instruction}\n\n{tail}", timer.id))))
}

/// The run of `id` reached its chat: a check with no next run goes away, any other drops the mark.
/// A check that leaves this way re-arms the watchdog, whose quiet starts now: the agent has the
/// whole turn to schedule the next one.
pub(crate) fn done(db: &LocalDb, id: &str) -> Result<(), String> {
    db.write(|tx| {
        let row: Option<(String, String, String)> = sql(tx.query_row("SELECT agent_id, kind, payload FROM agent_timers WHERE id=?1",
            [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional())?;
        let Some((agent, kind, payload)) = row else { return Ok(()) };
        let mut p = super::parse_json(&payload);
        if p["last"] == json!(true) {
            sql(tx.execute("DELETE FROM agent_timers WHERE id=?1", [id]))?;
            if kind == KIND {
                // A chain link is gone: from here on only the agent can carry the chain on, so the
                // watchdog starts its quiet now. A check that ended as designed disarms it instead;
                // any chain still running in this chat re-arms it at its own next run.
                let chat = p["conversation_id"].as_str().unwrap_or_default();
                let chained = p["chained"] == json!(true);
                if chained { arm_guard(tx, &agent, chat, now(), true)?; }
                else if sql(tx.query_row("SELECT count(*) FROM agent_timers WHERE id=?1", [guard_id(&agent, chat)], |r| r.get::<_, i64>(0)))? > 0 {
                    arm_guard(tx, &agent, chat, now(), false)?;
                }
            }
        }
        else if !p["awaiting"].is_null() {
            p["awaiting"] = Value::Null;
            sql(tx.execute("UPDATE agent_timers SET payload=?2 WHERE id=?1", rusqlite::params![id, p.to_string()]))?;
        }
        Ok(())
    })
}

/// The run of `id` never reached its chat: the row stays, so the next round tries again, and the
/// reason becomes visible to the agent in `list_checks`.
pub(crate) fn failed(db: &LocalDb, id: &str, error: &str) -> Result<(), String> {
    db.write(|tx| {
        let row: Option<(String, String)> = sql(tx.query_row("SELECT agent_id, payload FROM agent_timers WHERE id=?1",
            [id], |r| Ok((r.get(0)?, r.get(1)?))).optional())?;
        let Some((agent, payload)) = row else { return Ok(()) };
        let mut p = super::parse_json(&payload);
        p["awaiting"] = Value::Null;
        p["last_error"] = json!(error);
        sql(tx.execute("UPDATE agent_timers SET payload=?2 WHERE id=?1", rusqlite::params![id, p.to_string()]))?;
        note(tx, &agent, "not_delivered", json!({"check_id": id, "error": error}))?;
        Ok(())
    })
}

/// At start the `awaiting` marks left by a previous run of the app are stale: clearing them hands
/// those runs over again at the next tick instead of waiting out `IN_FLIGHT_MS`.
pub(crate) fn resume(db: &LocalDb) -> Result<usize, String> {
    db.write(|tx| {
        let rows = sql(tx.prepare("SELECT id, payload FROM agent_timers WHERE kind IN (?1,?2)").and_then(|mut q| {
            q.query_map([KIND, GUARD_KIND], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()
        }))?;
        let mut resumed = 0;
        for (id, payload) in rows {
            let mut p = super::parse_json(&payload);
            if p["awaiting"].is_null() { continue; }
            p["awaiting"] = Value::Null;
            sql(tx.execute("UPDATE agent_timers SET payload=?2, next_run_at=min(next_run_at,?3) WHERE id=?1",
                rusqlite::params![id, p.to_string(), now()]))?;
            resumed += 1;
        }
        Ok(resumed)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn at_is_the_next_such_time_within_a_day() {
        let zone = chrono::FixedOffset::east_opt(3600).unwrap();
        let now = zone.with_ymd_and_hms(2026, 12, 3, 12, 11, 0).unwrap();
        let ms = |d, h, m| zone.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap().timestamp_millis();
        assert_eq!(first_run_at("13:30", &now), Some(ms(3, 13, 30)));
        assert_eq!(first_run_at(" 09:00 ", &now), Some(ms(4, 9, 0)), "a time already past today is tomorrow");
        assert_eq!(first_run_at("2026-12-04 12:00", &now), Some(ms(4, 12, 0)));
        for wrong in ["2026-12-04 12:12", "2026-12-03 12:00", "25:00", "1:30pm", ""] {
            assert_eq!(first_run_at(wrong, &now), None, "{wrong}");
        }
    }
}
