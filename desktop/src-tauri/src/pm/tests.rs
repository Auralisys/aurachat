use super::*;
use crate::registry::tests::*;
use std::cell::RefCell;

fn agent(db: &LocalDb, id: &str, position: i64, state: &str, deleted: bool, follows: &str, follow_state: &str) {
    db.write(|tx| {
        sql(tx.execute("INSERT INTO agents(id, name, state, position, created_at, updated_at, deleted_at) VALUES(?1, ?2, ?3, ?4, 1, 1, ?5)",
            params![id, format!("PM {id}"), state, position, deleted.then_some(5_i64)]))?;
        sql(tx.execute("INSERT INTO agent_follows(agent_id, conversation_id, state, updated_at) VALUES(?1, ?2, ?3, 1)", params![id, follows, follow_state]))
    }).unwrap();
}

fn session(db: &LocalDb, id: &str) -> ExtSession { registry::get(db, id).unwrap().unwrap() }

fn handled(db: &LocalDb, id: &str) -> Vec<Option<i64>> {
    db.read(|c| {
        let mut statement = c.prepare("SELECT handled_at FROM ext_events WHERE session_id=?1 AND kind='blocked' ORDER BY id")?;
        let rows = statement.query_map([id], |r| r.get(0))?;
        rows.collect()
    }).unwrap()
}

fn outbox(store: &Store) -> Vec<String> {
    store.db("u").unwrap().read(|c| {
        let mut statement = c.prepare("SELECT key FROM outbox ORDER BY key")?;
        let rows = statement.query_map([], |r| r.get(0))?;
        rows.collect()
    }).unwrap()
}

fn codex_reset() -> i64 { ms("2026-12-02T15:00:00Z") }

fn claude_reset(db: &LocalDb) -> i64 { session(db, CLAUDE_ID).error.unwrap().resets_at.unwrap() }

#[test]
fn blocked_sessions_are_told_only_to_the_pm_agents_following_the_registry() {
    let switch = Switch::on();
    let Scanned { db, .. } = scanned();
    let posted = RefCell::new(Vec::new());
    let post = |agent: &str, text: String, cards: Vec<Value>| { posted.borrow_mut().push((agent.to_string(), text, cards)); Ok(()) };
    let codex = session(&db, CODEX_ID);
    assert_eq!(on_blocked_in(&db, &codex, now(), &post).unwrap(), 0, "nobody follows the registry yet");

    agent(&db, "pm1", 1, "active", false, FOLLOW, "following");
    agent(&db, "pm2", 0, "active", true, FOLLOW, "following");
    agent(&db, "pm3", 0, "paused", false, FOLLOW, "following");
    agent(&db, "pm4", 0, "active", false, "chat-1", "following");
    agent(&db, "pm5", 0, "active", false, FOLLOW, "muted");
    agent(&db, "pm6", 0, "active", false, FOLLOW, "active");
    assert_eq!(pm_agents(&db).unwrap(), ["pm6", "pm1"]);

    assert_eq!(on_blocked_in(&db, &session(&db, SESS_A), now(), &post).unwrap(), 0, "an interrupted session is not a block");
    switch.set(Some("0"));
    assert_eq!(on_blocked_in(&db, &codex, now(), &post).unwrap(), 0, "the kill-switch silences the PM");
    switch.set(None);
    assert!(posted.borrow().is_empty());
    assert_eq!(handled(&db, CODEX_ID), [None]);

    assert_eq!(on_blocked_in(&db, &codex, now(), &post).unwrap(), 2);
    let posted = posted.into_inner();
    assert_eq!(posted.iter().map(|(agent, ..)| agent.as_str()).collect::<Vec<_>>(), ["pm6", "pm1"]);
    let (_, text, cards) = &posted[0];
    assert_eq!(text, &format!("La chat Codex «Implementa il parser JSON» è ferma per il limite d'uso fino al {}. Vuoi che la riprendiamo? \
        Si può continuare in AuraChat oppure aspettando il ripristino.", when(codex_reset())));
    let card = &cards[0];
    assert_eq!((card["kind"].as_str(), card["id"].as_str(), card["at"].as_i64()), (Some("card"), Some(&*format!("dossier-{CODEX_ID}")), Some(now())));
    let body = &card["card"];
    assert_eq!(body["type"], "dossier");
    assert_eq!((body["session_id"].as_str(), body["source"].as_str(), body["status"].as_str()), (Some(CODEX_ID), Some("codex"), Some(BLOCKED)));
    assert_eq!((body["title"].as_str(), body["project"].as_str(), body["project_id"].as_str()), (Some("Implementa il parser JSON"), Some("Widget"), Some("p-widget")));
    assert_eq!(body["text"].as_str(), Some(text.as_str()));
    assert_eq!(body["status_label"].as_str().unwrap(), format!("bloccata dal limite d'uso fino al {}", when(codex_reset())));
    assert_eq!(body["error"]["code"], "usage_limit_exceeded");
    assert_eq!((body["quota"]["window"].as_str(), body["quota"]["used_percent"].as_f64(), body["quota"]["verified"].as_bool()), (Some("5h"), Some(100.0), Some(true)));
    assert_eq!(body["options"], json!([
        {"target": "aurachat", "available": true},
        {"target": "claude", "available": false, "limited_until": claude_reset(&db)},
        {"target": "wait", "available": true, "until": codex_reset()},
    ]));
    assert_eq!(posted[1].1, *text);
    assert_eq!(handled(&db, CODEX_ID), [Some(now())]);
    assert_eq!(handled(&db, CLAUDE_ID), [None], "only the told session is marked");

    let failing = |_: &str, _: String, _: Vec<Value>| Err("offline".to_string());
    assert_eq!(on_blocked_in(&db, &session(&db, CLAUDE_ID), now(), &failing).unwrap_err(), "offline");
    assert_eq!(handled(&db, CLAUDE_ID), [None], "a notice that was not delivered stays pending");
}

fn weekly(db: &LocalDb, used: f64, resets: i64) {
    db.write(|tx| sql(tx.execute("INSERT INTO ext_quotas(source, win, used_percent, resets_at, credits, plan, observed_at, verified)
        VALUES('codex', '7d', ?1, ?2, NULL, 'plus', ?3, 1) ON CONFLICT(source, win) DO UPDATE SET used_percent=excluded.used_percent,
        resets_at=excluded.resets_at, observed_at=excluded.observed_at, verified=1", params![used, resets, now()]))).unwrap();
}

#[test]
fn a_weekly_limit_near_the_end_is_announced_once_per_window() {
    let switch = Switch::on();
    let Scanned { db, .. } = scanned();
    let posted = RefCell::new(Vec::new());
    let post = |agent: &str, text: String, cards: Vec<Value>| { posted.borrow_mut().push((agent.to_string(), text, cards)); Ok(()) };
    let reset = ms("2026-12-08T09:00:00Z");
    weekly(&db, 95.0, reset);
    assert_eq!(on_quota_in(&db, now(), &post).unwrap(), 0, "nobody follows the registry yet");
    agent(&db, "pm1", 0, "active", false, FOLLOW, "following");
    switch.set(Some("0"));
    assert_eq!(on_quota_in(&db, now(), &post).unwrap(), 0, "the kill-switch silences the PM");
    switch.set(None);
    weekly(&db, 89.9, reset);
    assert_eq!(on_quota_in(&db, now(), &post).unwrap(), 0, "below the threshold");

    weekly(&db, 91.6, reset);
    let failing = |_: &str, _: String, _: Vec<Value>| Err("offline".to_string());
    assert_eq!(on_quota_in(&db, now(), &failing).unwrap_err(), "offline");
    assert_eq!(on_quota_in(&db, now(), &post).unwrap(), 1, "an undelivered notice is retried");
    assert_eq!(posted.borrow()[0], ("pm1".to_string(), format!("Codex è al 92% del limite settimanale, che si azzera il {}. \
        Prima di avviare lavori lunghi conviene decidere dove continuare.", when(reset)), vec![]));
    weekly(&db, 97.0, reset);
    assert_eq!(on_quota_in(&db, now(), &post).unwrap(), 0, "once per window");

    let next = reset + 7 * registry::util::DAY_MS;
    weekly(&db, 93.0, next);
    assert_eq!(on_quota_in(&db, reset + 1, &post).unwrap(), 1, "the next window warns again");
    assert_eq!(on_quota_in(&db, next + 1, &post).unwrap(), 0, "an expired window is unknown, never estimated");
    assert_eq!(posted.borrow().len(), 2);
}

#[test]
fn other_tools_working_on_the_project_are_flagged_before_changes() {
    let switch = Switch::on();
    let Scanned { db, .. } = scanned();
    let running = session(&db, SESS_C);
    assert_eq!(running.status, RUNNING);
    let folder = std::path::PathBuf::from(&running.cwd);
    let note = concurrent_note_in(&db, "p-gadget", &[]).unwrap().expect("same project");
    assert!(note.starts_with(&format!("Concurrent work: other tools are working on this project right now (Copilot CLI «Aggiungi il logging» in {}).", running.cwd)), "{note}");
    assert!(note.contains("ask whether to proceed"));
    assert_eq!(concurrent_note_in(&db, "p-other", &[folder.parent().unwrap().to_path_buf()]).unwrap(), Some(note.clone()), "a folder inside a root");
    assert_eq!(concurrent_note_in(&db, "p-other", &[folder.clone()]).unwrap(), Some(note), "the root itself");

    let sibling = std::path::PathBuf::from(format!("{}x", running.cwd));
    let prefix = std::path::PathBuf::from(&running.cwd[..running.cwd.len() - 1]);
    assert_eq!(concurrent_note_in(&db, "p-other", &[sibling, prefix]).unwrap(), None, "a shared name prefix is another folder");
    assert_eq!(concurrent_note_in(&db, "p-widget", &[std::path::PathBuf::from(r"C:\fixture-aurachat\widget")]).unwrap(), None,
        "a blocked session is not working");
    switch.set(Some("0"));
    assert_eq!(concurrent_note_in(&db, "p-gadget", &[]).unwrap(), None, "the kill-switch silences it");
}

#[test]
fn readable_texts_for_every_state() {
    let Scanned { db, .. } = scanned();
    let quotas = registry::quotas(&db, now()).unwrap();
    let text = |id: &str, quotas: &[Quota]| session_text(&session(&db, id), quotas, now());
    assert_eq!(text(CODEX_ID, &[]), format!("La chat Codex «Implementa il parser JSON» è ferma per il limite d'uso fino al {}. \
        Vuoi che la riprendiamo? Si può continuare in AuraChat, in Claude Code oppure aspettando il ripristino.", when(codex_reset())));
    assert_eq!(text(SESS_B, &quotas), "La chat Copilot CLI «Refactoring API» è ferma per il limite d'uso (ripristino non indicato). \
        Vuoi che la riprendiamo? Si può continuare in AuraChat.");
    assert_eq!(text(CLAUDE_ID, &[]), format!("La chat Claude Code «Bug carrello» è ferma per il limite d'uso fino al {}. \
        Vuoi che la riprendiamo? Si può continuare in AuraChat oppure aspettando il ripristino.", when(claude_reset(&db))));
    assert_eq!(text(SESS_A, &quotas), "La chat Copilot CLI «Schema database» si è interrotta. Vuoi che la riprendiamo?");
    assert_eq!(text(SESS_C, &quotas), "La chat Copilot CLI «Aggiungi il logging» è in corso.");
    assert_eq!(text(SESS_D, &quotas), "La chat Copilot CLI «Documentazione» risulta conclusa.");
    let mut failed = session(&db, SESS_A);
    failed.error = Some(registry::ExtError { code: "500".into(), message: "Errore\n  del server".into(), resets_at: None });
    assert_eq!(session_text(&failed, &quotas, now()), "La chat Copilot CLI «Schema database» si è interrotta: Errore del server. Vuoi che la riprendiamo?");

    // A limit counts only while verified, nearly used up and not yet reset.
    let window = |used: Option<f64>, reset: i64, verified: bool| Quota { used_percent: used, resets_at: Some(reset), verified, window: "5h".into(),
        ..Quota::unknown("claude") };
    let later = now() + 3_600_000;
    assert_eq!(limited_until(&[window(Some(100.0), later, true)], "claude", now()), Some(later));
    assert_eq!(limited_until(&[window(None, later, true)], "claude", now()), Some(later));
    assert_eq!(limited_until(&[window(Some(60.0), later, true)], "claude", now()), None);
    assert_eq!(limited_until(&[window(Some(100.0), later, false)], "claude", now()), None);
    assert_eq!(limited_until(&[window(Some(100.0), now() - 1, true)], "claude", now()), None);
    assert_eq!(limited_until(&[window(Some(100.0), later, true)], "codex", now()), None);
}

#[test]
fn continue_in_aurachat_seeds_a_synced_chat_in_the_project() {
    let Scanned { fx, store, db } = scanned();
    let config = TempDir::new("cfg");
    let before = snapshot(fx.dir.path());
    let never = |_: PmTimer| -> Result<(), String> { panic!("no timer for this target") };
    let result = continue_in(&store, config.path(), "u", &fx.roots, CODEX_ID, Target::AuraChat, None, now(), &never).unwrap();
    let id = result["conversation_id"].as_str().unwrap().to_string();
    assert!(id.starts_with(&format!("chat-{}-ext", now())), "{id}");
    assert_eq!(snapshot(fx.dir.path()), before);

    let chat = store.load_conversation("u", &id).unwrap();
    assert_eq!((chat.title.as_str(), chat.title_state.as_deref()), ("Ripresa: Implementa il parser JSON", Some("manual")));
    assert_eq!(chat.messages.len(), 1);
    let message = &chat.messages[0];
    assert_eq!((message.role.as_str(), message.created_at), ("assistant", Some(now() as u64)));
    assert_eq!(message.content, registry::dossier::build(&db, &fx.roots, CODEX_ID, now()).unwrap().markdown);
    assert_eq!(message.attachments.len(), 1);
    assert!(message.attachments[0].is_linked());
    assert_eq!((message.attachments[0].name.as_str(), message.attachments[0].path.as_deref()), ("spec.pdf", fx.spec.to_str()));
    assert_eq!(message.activity[0]["card"]["type"], "dossier");
    assert_eq!(message.activity[0]["card"]["project"], "Widget");

    let tree = store.load_tree("u").unwrap();
    let widget = tree.projects.iter().find(|p| p.id == "p-widget").unwrap();
    assert_eq!(widget.conversations[0].id, id);
    assert!(tree.conversations.is_empty());
    assert!(outbox(&store).contains(&format!("conversation:{id}")), "the new chat syncs");

    // A session without a project lands in the root list.
    let loose = continue_in(&store, config.path(), "u", &fx.roots, SESS_B, Target::AuraChat, None, now(), &never).unwrap();
    let loose = loose["conversation_id"].as_str().unwrap();
    assert_ne!(loose, id);
    assert_eq!(store.load_tree("u").unwrap().conversations[0].id, loose);
    assert_eq!(store.load_conversation("u", loose).unwrap().messages[0].activity[0]["card"]["project"], Value::Null);
    assert_eq!(continue_in(&store, config.path(), "u", &fx.roots, "copilot:none", Target::AuraChat, None, now(), &never).unwrap_err(), "session_not_found");

}


#[test]
fn continue_in_claude_prepares_a_handoff_without_touching_claude() {
    let Scanned { fx, store, db } = scanned();
    let config = TempDir::new("cfg");
    let before = snapshot(fx.dir.path());
    let never = |_: PmTimer| -> Result<(), String> { panic!("no timer for this target") };
    let result = continue_in(&store, config.path(), "u", &fx.roots, CODEX_ID, Target::Claude, None, now(), &never).unwrap();
    assert_eq!(snapshot(fx.dir.path()), before, "Claude's and Codex's files stay untouched");
    let path = config.path().join("accounts").join("u").join("handoffs").join(format!("codex-{CODEX_UUID}-{}.md", now()));
    assert_eq!(result["handoff_path"].as_str(), path.to_str());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), registry::dossier::build(&db, &fx.roots, CODEX_ID, now()).unwrap().markdown);
    let prompt = result["prompt"].as_str().unwrap();
    assert!(prompt.contains(&path.to_string_lossy().into_owned()));
    assert_eq!(result["command"], json!(["claude", prompt]));
    assert_eq!(result["cwd"], r"C:\fixture-aurachat\widget");
    assert_eq!((result["available"].as_bool(), result["limited_until"].as_i64()), (Some(false), Some(claude_reset(&db))), "Claude is limited too");

    let dossier = registry::dossier::build(&db, &fx.roots, SESS_A, now()).unwrap();
    let free = prepare_claude(config.path(), "u", &dossier, &[], now() + 1).unwrap();
    assert_eq!((free["available"].as_bool(), &free["limited_until"]), (Some(true), &Value::Null));
    assert!(prepare_claude(config.path(), "../x", &dossier, &[], now()).is_err(), "the owner is never a path");
}

#[test]
fn continue_by_waiting_hands_a_timer_to_the_scheduler() {
    let Scanned { fx, store, db } = scanned();
    let config = TempDir::new("cfg");
    let timers = RefCell::new(Vec::new());
    let schedule = |timer: PmTimer| { timers.borrow_mut().push(timer); Ok(()) };
    let result = continue_in(&store, config.path(), "u", &fx.roots, CODEX_ID, Target::Wait, None, now(), &schedule).unwrap();
    let id = format!("pm_wait-codex-{CODEX_UUID}-{}", now());
    assert_eq!(result, json!({"timer_id": id, "due_at": codex_reset()}));
    assert_eq!(timers.borrow().as_slice(), [PmTimer { id, agent_id: None, kind: WAIT.into(), session_id: CODEX_ID.into(), due_at: codex_reset(),
        payload: json!({"target": "wait"}) }]);
    let claude = continue_in(&store, config.path(), "u", &fx.roots, CLAUDE_ID, Target::Wait, Some("pm1"), now(), &schedule).unwrap();
    assert_eq!(claude["due_at"].as_i64(), Some(claude_reset(&db)));
    assert_eq!(timers.borrow()[1].agent_id.as_deref(), Some("pm1"));

    for (id, error) in [(SESS_B, "reset_unknown"), (SESS_A, "reset_unknown"), ("copilot:none", "session_not_found")] {
        assert_eq!(continue_in(&store, config.path(), "u", &fx.roots, id, Target::Wait, None, now(), &schedule).unwrap_err(), error, "{id}");
    }
    assert_eq!(timers.borrow().len(), 2);
    let down = |_: PmTimer| Err("scheduler_down".to_string());
    assert_eq!(continue_in(&store, config.path(), "u", &fx.roots, CODEX_ID, Target::Wait, None, now(), &down).unwrap_err(), "scheduler_down");

    let b = session(&db, SESS_B);
    let past = schedule_timer(&db, &b, RETRY, None, Some(now() - 5), json!({"target": "aurachat"}), now(), &schedule).unwrap();
    assert_eq!(past["due_at"].as_i64(), Some(now() + 60_000), "a moment already passed fires in a minute");
    assert_eq!(schedule_timer(&db, &b, RETRY, None, Some(now() + 31 * registry::util::DAY_MS), json!({}), now(), &schedule).unwrap_err(), "timer_too_far");

    assert_eq!(Target::parse("aurachat"), Ok(Target::AuraChat));
    assert_eq!(Target::parse("claude"), Ok(Target::Claude));
    assert_eq!(Target::parse("wait"), Ok(Target::Wait));
    assert_eq!(Target::parse("codex"), Err("invalid_target".into()));
}

#[test]
fn due_timers_report_or_resume() {
    let Scanned { fx, store, db } = scanned();
    let config = TempDir::new("cfg");
    let never = |_: PmTimer| -> Result<(), String> { panic!("no new timer") };
    let timer = |kind: &str, id: &str, payload: Value| PmTimer { id: format!("t-{id}"), agent_id: Some("pm1".into()), kind: kind.into(),
        session_id: id.into(), due_at: now(), payload };
    let fire = |timer: PmTimer| fire_in(&store, config.path(), &fx.roots, "u", &timer, now(), &never);

    let (text, cards, chat) = fire(timer(WAIT, CODEX_ID, json!({"target": "wait"}))).unwrap();
    assert_eq!(text, "È arrivato il momento previsto per il ripristino del limite di Codex: la chat «Implementa il parser JSON» si può riprendere.");
    assert_eq!((cards[0]["card"]["session_id"].as_str(), chat), (Some(CODEX_ID), None));
    let (text, ..) = fire(timer(WAIT, SESS_D, json!({"target": "wait"}))).unwrap();
    assert_eq!(text, "La chat Copilot CLI «Documentazione» ora risulta conclusa: nessuna attesa necessaria.");

    let (text, _, chat) = fire(timer(RETRY, SESS_C, json!({"target": "aurachat"}))).unwrap();
    assert_eq!((text.as_str(), chat), ("La chat Copilot CLI «Aggiungi il logging» ora risulta in corso: non la riprendo altrove.", None));
    let (text, _, chat) = fire(timer(RETRY, CODEX_ID, json!({}))).unwrap();
    assert_eq!(text, "Ho ripreso la chat Codex «Implementa il parser JSON» in una nuova chat AuraChat.");
    let chat = chat.unwrap();
    assert_eq!(store.load_conversation("u", &chat).unwrap().title, "Ripresa: Implementa il parser JSON");
    let (text, _, chat) = fire(timer(RETRY, SESS_A, json!({"target": "claude"}))).unwrap();
    let handoff = config.path().join("accounts").join("u").join("handoffs").join(format!("copilot-sess-a-{}.md", now()));
    assert_eq!((text, chat), (format!("Ho preparato il passaggio a Claude Code della chat «Schema database»: {}", handoff.display()), None));
    assert!(handoff.is_file());

    assert_eq!(fire(timer(RETRY, CODEX_ID, json!({"target": "wait"}))).unwrap_err(), "invalid_target");
    assert_eq!(fire(timer(RETRY, CODEX_ID, json!({"target": "codex"}))).unwrap_err(), "invalid_target");
    assert_eq!(fire(timer("agent_check", CODEX_ID, json!({}))).unwrap_err(), "invalid_timer_kind");
    assert_eq!(fire(timer(WAIT, "copilot:none", json!({}))).unwrap_err(), "session_not_found");
    assert_eq!(db.read(|c| c.query_row("SELECT COUNT(*) FROM ext_sessions", [], |r| r.get::<_, i64>(0))).unwrap(), 6);
}

#[test]
fn pm_model_tools() {
    let Scanned { fx, db, .. } = scanned();
    let config = TempDir::new("cfg");
    let timers = RefCell::new(Vec::new());
    let schedule = |timer: PmTimer| { timers.borrow_mut().push(timer); Ok(()) };
    let run = |name: &str, args: Value| tool_in(&db, &fx.roots, config.path(), "u", name, &args, Some("pm1"), now(), &schedule);
    let parsed = |name: &str, args: Value| serde_json::from_str::<Value>(&run(name, args).unwrap()).unwrap();

    let defs = tool_defs();
    let names: Vec<&str> = defs.iter().map(|d| d["function"]["name"].as_str().unwrap()).collect();
    assert_eq!(names, TOOLS);
    assert!(defs.iter().all(|d| d["type"] == "function" && d["function"]["parameters"]["additionalProperties"] == false));
    assert_eq!(defs[2]["function"]["parameters"]["required"], json!(["session_id", "kind"]));

    let found = parsed("find_sessions", json!({"query": "carrello"}));
    assert_eq!(found["sessions"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>(), [CLAUDE_ID]);
    assert_eq!(found["quotas"].as_array().unwrap().len(), 5);
    assert_eq!(found["quotas"][4], json!(Quota::unknown("copilot")));
    let blocked = parsed("find_sessions", json!({"status": BLOCKED, "limit": 2}));
    assert_eq!(blocked["sessions"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>(), [SESS_B, CODEX_ID]);
    assert_eq!(parsed("find_sessions", json!({"limit": 0}))["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(parsed("find_sessions", json!({"source": "copilot", "query": "  "}))["sessions"].as_array().unwrap().len(), 4);

    let dossier = parsed("session_dossier", json!({"session_id": CODEX_ID}));
    assert!(dossier["markdown"].as_str().unwrap().starts_with("# Ripresa: Implementa il parser JSON\n"));
    assert_eq!(dossier["attachments"], json!([fx.spec.to_string_lossy()]));
    assert_eq!((dossier["card"]["card"]["type"].as_str(), dossier["sources"].as_array().unwrap().len()), (Some("dossier"), 2));
    assert_eq!(run("session_dossier", json!({})).unwrap_err(), "session_id_required");
    assert_eq!(run("session_dossier", json!({"session_id": "claude:none"})).unwrap_err(), "session_not_found");

    assert_eq!(parsed("set_timer", json!({"session_id": CODEX_ID, "kind": WAIT}))["due_at"].as_i64(), Some(codex_reset()));
    let at = now() + 7_200_000;
    assert_eq!(parsed("set_timer", json!({"session_id": SESS_B, "kind": RETRY, "target": "claude", "at": at}))["due_at"].as_i64(), Some(at));
    {
        let timers = timers.borrow();
        assert_eq!((timers[0].kind.as_str(), timers[0].agent_id.as_deref(), &timers[0].payload), (WAIT, Some("pm1"), &json!({"target": "wait"})));
        assert_eq!((timers[1].kind.as_str(), timers[1].session_id.as_str(), &timers[1].payload), (RETRY, SESS_B, &json!({"target": "claude"})));
    }
    assert_eq!(parsed("set_timer", json!({"session_id": SESS_A, "kind": RETRY, "at": at}))["due_at"].as_i64(), Some(at));
    assert_eq!(timers.borrow()[2].payload, json!({"target": "aurachat"}));
    for (args, error) in [
        (json!({"kind": WAIT}), "session_id_required"),
        (json!({"session_id": "codex:none", "kind": WAIT}), "session_not_found"),
        (json!({"session_id": CODEX_ID, "kind": RETRY, "target": "wait"}), "invalid_target"),
        (json!({"session_id": CODEX_ID, "kind": "remind"}), "invalid_timer_kind"),
        (json!({"session_id": CODEX_ID}), "invalid_timer_kind"),
        (json!({"session_id": SESS_B, "kind": WAIT}), "reset_unknown"),
    ] {
        assert_eq!(run("set_timer", args.clone()).unwrap_err(), error, "{args}");
    }
    assert_eq!(timers.borrow().len(), 3);
    assert_eq!(run("delete_everything", json!({})).unwrap_err(), "unknown_tool");
}

#[test]
fn timers_are_stored_for_the_agents_scheduler() {
    let Scanned { fx, store, db } = scanned();
    let config = TempDir::new("cfg");
    let schedule = |timer: PmTimer| store_timer(&db, &timer, now());
    continue_in(&store, config.path(), "u", &fx.roots, CODEX_ID, Target::Wait, None, now(), &schedule).unwrap();
    let b = session(&db, SESS_B);
    schedule_timer(&db, &b, RETRY, Some("pm1"), Some(now() + 5), json!({"target": "claude"}), now(), &schedule).unwrap();

    let early = db.read(|c| crate::super_agents::timers::due(c, now() + 4)).unwrap();
    assert!(early.is_empty(), "nothing is due before its time");
    let rows = db.read(|c| crate::super_agents::timers::due(c, codex_reset())).unwrap();
    let timers: Vec<PmTimer> = rows.iter().map(|r| timer_from_row(&r.id, &r.agent_id, &r.kind, r.next_run_at, &r.payload)).collect();
    assert_eq!(timers, [
        PmTimer { id: format!("pm_retry-{SESS_B}-{}", now()).replace(':', "-"), agent_id: Some("pm1".into()), kind: RETRY.into(), session_id: SESS_B.into(),
            due_at: now() + 5, payload: json!({"target": "claude"}) },
        PmTimer { id: format!("pm_wait-codex-{CODEX_UUID}-{}", now()), agent_id: None, kind: WAIT.into(), session_id: CODEX_ID.into(),
            due_at: codex_reset(), payload: json!({"target": "wait"}) },
    ], "the rows give back the same timers, the user's without an agent");
    assert_eq!(rows[1].agent_id, "", "agent_timers.agent_id is NOT NULL");

    // Storing the same timer again moves it instead of doubling it.
    let mut again = timers[0].clone();
    again.due_at = now() + 50;
    store_timer(&db, &again, now()).unwrap();
    assert_eq!(db.read(|c| c.query_row("SELECT count(*), max(next_run_at) FROM agent_timers WHERE kind=?1", [RETRY],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))).unwrap(), (1, now() + 50));
}
fn said(role: &str, text: &str, at: i64) -> ChatMessage {
    let mut message = assistant_message(text.into(), vec![], vec![], at);
    message.role = role.into();
    message
}

#[test]
fn chats_are_searched_and_handed_back_to_codex_or_claude() {
    let Scanned { fx, store, db } = scanned();
    let config = TempDir::new("cfg");
    let never = |_: PmTimer| -> Result<(), String> { panic!("no timer for these tools") };
    let seeded = continue_in(&store, config.path(), "u", &fx.roots, CODEX_ID, Target::AuraChat, None, now(), &never).unwrap();
    let id = seeded["conversation_id"].as_str().unwrap().to_string();
    let spec = fx.spec.to_string_lossy().into_owned();
    let mut chat = store.load_conversation("u", &id).unwrap();
    chat.messages.push(said("user", "Aggiungi la validazione dello schema serde", now() + 1));
    let mut answer = said("assistant", "Fatto.\nAbbiamo deciso di usare serde_json con uno schema rigido.", now() + 2);
    answer.attachments = vec![Attachment::linked("spec.pdf", spec.clone()), Attachment::linked("spec.pdf", spec.clone()), Attachment::linked("x", "relative.txt")];
    chat.messages.push(answer);
    chat.messages.push(said("user", "Ora aggiungi i test sui casi limite", now() + 3));
    store.save_conversation("u", &chat, &store.load_tree("u").unwrap()).unwrap();
    store.edit_tree("u", |tree| { tree.conversations.insert(0, Conversation::new("chat-plain", "Appunti")); Ok(()) }).unwrap();
    let before = snapshot(fx.dir.path());
    let at = now() + 10;
    let run = |name: &str, args: Value| tool_in(&db, &fx.roots, config.path(), "u", name, &args, Some("pm1"), at, &never);
    let parsed = |name: &str, args: Value| serde_json::from_str::<Value>(&run(name, args).unwrap()).unwrap();

    let found = parsed("search_chats", json!({"query": "schema rigido"}));
    assert_eq!(found["chats"].as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found["chats"][0]["ref"], json!({"conversation_id": id, "message_index": 2}), "the ref points at the message");
    assert!(found["chats"][0]["snippet"].as_str().unwrap().contains("[rigido]"), "{found}");
    assert_eq!(found["sessions"], json!([]));
    let carrello = parsed("search_chats", json!({"query": "carrello", "limit": 500}));
    assert_eq!(carrello["sessions"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>(), [CLAUDE_ID]);
    let decided = parsed("search_chats", json!({"query": "optato"}));
    assert_eq!((decided["sessions"][0]["id"].as_str(), decided["sessions"][0]["snippet"].as_str()),
        (Some(CLAUDE_ID), Some("Abbiamo [optato] per un controllo lato server.")), "an external answer is found and quoted");
    let gadget = parsed("search_chats", json!({"query": "acme gadget"}));
    assert_eq!(gadget["sessions"][0]["id"], SESS_C);
    assert!(gadget["sessions"][0].get("snippet").is_none(), "matched on its project only");
    assert_eq!(run("search_chats", json!({"query": "  "})).unwrap_err(), "query_required");

    // Back to the tool the chat came from: Codex, limited until its verified reset.
    let dossier = parsed("chat_dossier", json!({"conversation_id": id}));
    assert_eq!((dossier["target"].as_str(), dossier["origin"].as_str()), (Some("codex"), Some(CODEX_ID)));
    assert_eq!((dossier["available"].as_bool(), dossier["limited_until"].as_i64()), (Some(false), Some(codex_reset())));
    assert_eq!(dossier["cwd"], r"C:\fixture-aurachat\widget");
    let path = config.path().join("accounts").join("u").join("handoffs").join(format!("aurachat-{id}-{at}.md"));
    assert_eq!(dossier["handoff_path"].as_str(), path.to_str());
    let markdown = dossier["markdown"].as_str().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), markdown);
    let prompt = dossier["prompt"].as_str().unwrap();
    assert!(prompt.contains(path.to_str().unwrap()));
    assert_eq!(dossier["command"], json!(["codex", prompt]), "returned, never run");
    assert!(markdown.starts_with("# Ripresa da AuraChat: Ripresa: Implementa il parser JSON\n"), "{markdown}");
    assert_eq!(markdown.matches("imported_from:").count(), 1, "the seeded dossier is not repeated: {markdown}");
    for part in ["## Obiettivo\n\n> Aggiungi la validazione dello schema serde", "- Abbiamo deciso di usare serde_json con uno schema rigido.",
        "## Richiesta in sospeso\n\n> Ora aggiungi i test sui casi limite", "Cartella non trovata su questo computer", "- **Messaggi:** 4"] {
        assert!(markdown.contains(part), "{part}: {markdown}");
    }
    assert_eq!(markdown.matches(&format!("- `{spec}`")).count(), 1, "valid linked files, once: {markdown}");
    assert!(!markdown.contains("relative.txt"));
    assert_eq!(dossier["sources"].as_array().unwrap().iter().map(|s| s["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["aurachat", "attachment"]);

    let claude = parsed("chat_dossier", json!({"conversation_id": id, "target": "claude"}));
    assert_eq!((claude["command"][0].as_str(), claude["limited_until"].as_i64()), (Some("claude"), Some(claude_reset(&db))));

    // A chat started in AuraChat has no origin: the tool must be named.
    assert_eq!(run("chat_dossier", json!({"conversation_id": "chat-plain"})).unwrap_err(), "target_required");
    let plain = parsed("chat_dossier", json!({"conversation_id": "chat-plain", "target": "codex"}));
    assert_eq!((&plain["origin"], &plain["cwd"]), (&Value::Null, &Value::Null));
    let markdown = plain["markdown"].as_str().unwrap();
    assert!(markdown.contains("Nessuna richiesta scritta in AuraChat.") && markdown.contains("Cartella di lavoro sconosciuta."), "{markdown}");
    for (args, error) in [
        (json!({}), "conversation_id_required"),
        (json!({"conversation_id": "chat-none"}), "conversation_not_found"),
        (json!({"conversation_id": "../x"}), "invalid_document_id"),
        (json!({"conversation_id": id, "target": "copilot"}), "invalid_target"),
    ] {
        assert_eq!(run("chat_dossier", args.clone()).unwrap_err(), error, "{args}");
    }
    assert_eq!(snapshot(fx.dir.path()), before, "Claude's and Codex's files stay untouched");
}