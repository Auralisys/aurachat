use super::agents::{self, direct_id, training_id};
use super::memory::{self, Answer, AnswerFuture, Provider};
use super::messages::{self, Provenance};
use super::org::Org;
use super::runtime::{self, AgentTurn, Seat};
use super::{mandates, packages, profile, tools, validate, Actor, Ctx, Grant};
use crate::llm::{ChatMessage, MessageAuthor, Usage};
use crate::store::Store;
use serde_json::{json, Value};

const UID: &str = "u";

fn store() -> Store { Store::memory(UID) }

fn create(cx: &Ctx, name: &str, boss: Option<&str>) -> String {
    let agent = agents::create(cx, &Actor::User, &Grant::User, &json!({"name": name, "reports_to": boss}), None, None).unwrap();
    agent["id"].as_str().unwrap().to_string()
}

fn message(role: &str, text: &str, author: Option<&str>) -> ChatMessage {
    ChatMessage { mentions:vec![], role: role.into(), content: text.into(), attachments: vec![], feedback: None, activity: vec![], created_at: Some(1), pastes: vec![],
        author: author.map(|a| MessageAuthor { agent_id: a.into(), via: vec![], on_behalf_of_user: false }), profile_version: None }
}

/// Appends a message to a chat; returns its `request_ref`.
fn say(cx: &Ctx, chat: &str, m: ChatMessage) -> Value {
    let saved = runtime::append_to_chat(cx.store, UID, chat, vec![m]).unwrap();
    json!({"conversation_id": chat, "message_index": saved.messages.len() - 1})
}

fn model(agent: &str) -> Actor { Actor::Model { agent: Some(agent.into()), conversation: direct_id(agent) } }

fn agent(cx: &Ctx, id: &str) -> Value { cx.db().unwrap().read(|c| Ok(agents::get(c, id))).unwrap().unwrap() }

fn org(cx: &Ctx) -> Org { cx.db().unwrap().read(Org::load).unwrap() }

#[test]
fn manual_task_estimate_starts_at_claim_and_never_renames_the_users_title() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let agent = create(&cx, "Ada", None);
    cx.db().unwrap().write(|tx| {
        let task = tasks::add(tx, &Actor::User, "Check the invoice", "", None, None)?;
        tasks::assign(tx, &Actor::User, &task.id, &agent)?;
        assert!(tasks::to_summarize(tx)?.is_empty());
        assert!(tasks::claim(tx, &task.id, &direct_id(&agent))?);
        assert_eq!(tasks::to_summarize(tx)?[0].id, task.id);
        assert!(tasks::apply_summary(tx, &task.id, Some("A different title"), Some(12))?);
        let summary = tasks::get(tx, &task.id)?;
        assert_eq!(summary.estimate_minutes, Some(12));
        assert_eq!(summary.title, "Check the invoice");
        assert!(tasks::to_summarize(tx)?.is_empty());
        tasks::start(tx, &agent, &direct_id(&agent), false)?;
        tasks::finish(tx, &tasks::get(tx, &task.id)?, "done", "Checked")?;
        tasks::complete(tx, &Actor::User, &task.id, tasks::get(tx, &task.id)?.revision)?;
        tasks::remove(tx, &task.id, &Default::default())?;
        assert!(!tasks::apply_summary(tx, &task.id, Some("Late answer"), Some(45))?);
        Ok(())
    }).unwrap();
}

#[test]
fn private_project_handoff_commits_both_ends_or_neither() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Ada", None);
    let direct = direct_id(&a);
    let db = cx.db().unwrap();
    s.edit_tree(UID, |tree| { tree.projects.push(project("p", "P", vec![])); Ok(()) }).unwrap();
    let request = crate::chat_links::parse(&json!({"title":"Check", "message":"Check the draft"})).unwrap();
    let source = json!({"conversation_id":direct,"message_index":0});
    let open = || db.write(|tx| tools::persist_project_chat(tx, &a, &direct, &source, "p", "child", &request, None));
    db.write(|tx| crate::localdb::sql(tx.execute_batch("CREATE TRIGGER reject_child BEFORE INSERT ON agent_tasks WHEN NEW.kind='chat'
        BEGIN SELECT RAISE(ABORT,'execution unavailable'); END;"))).unwrap();
    assert!(open().unwrap_err().contains("execution unavailable"));
    assert!(s.load_tree(UID).unwrap().find_conversation("child").is_none());
    assert!(db.write(|tx| tasks::list(tx, &Default::default())).unwrap().is_empty());
    db.write(|tx| crate::localdb::sql(tx.execute_batch("DROP TRIGGER reject_child"))).unwrap();
    assert_eq!(open().unwrap(), "p");
    db.write(|tx| {
        let parent = crate::localdb::sql(tasks::single(tx, &a, &direct))?.unwrap();
        let child = crate::localdb::sql(tasks::single(tx, &a, "child"))?.unwrap();
        assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
        tasks::finish(tx, &parent, "done", "In the project")?;
        tasks::fail_chat(tx, "child", "handoff unavailable")?;
        assert_eq!(tasks::get(tx, &parent.id)?.activity["reason"], "error");
        assert_eq!(tasks::get(tx, &child.id)?.state, "failed");
        tasks::create(tx, &a, &direct, &source, "Separate job", None)?;
        assert_eq!(tools::persist_project_chat(tx, &a, &direct, &source, "p", "ambiguous", &request, None).unwrap_err(), "task_unavailable");
        assert!(crate::localdb::sql(crate::store::read_tree(tx))?.find_conversation("ambiguous").is_none());
        Ok(())
    }).unwrap();
}

#[test]
fn nested_work_does_not_spend_offline_time_or_deliver_a_lost_chat() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Ada", None);
    let direct = direct_id(&a);
    s.edit_tree(UID, |tree| { tree.projects.push(project("p","P",vec![chat("child",Some(&a))])); Ok(()) }).unwrap();
    cx.db().unwrap().write(|tx| {
        let root = tasks::create(tx, &a, &direct, &json!({"conversation_id":direct,"message_index":0}), "Parent", None)?;
        let child = tasks::open_chat(tx, &root, &a, "child", "p", "Work", "")?;
        tasks::start(tx, &a, "child", false)?;
        tasks::finish(tx, &tasks::get(tx, &root)?, "done", "Working in the child")?;
        crate::localdb::sql(tx.execute("UPDATE agent_tasks SET active_since=1000,updated_at=6000,active_ms=2000", []))?;
        tasks::recover(tx, &Default::default())?;
        assert_eq!(tasks::get(tx, &root)?.active_ms, 7000);
        assert_eq!(tasks::get(tx, &child)?.active_ms, 7000);
        tasks::request_resume(tx, &tasks::resumable(tx, &Actor::User, &root)?)?;
        tasks::start(tx, &a, "child", false)?;
        tasks::wait(tx, &a, "child", Some("question"))?;
        assert!(!tasks::finish(tx, &tasks::get(tx, &child)?, "done", "Which file?")?);
        assert!(tasks::get(tx, &root)?.active_since.is_none());
        crate::store::tombstone_conversation(tx, "child", super::now())?;
        tasks::settle_orphans(tx)?;
        let goal = tasks::get(tx, &root)?;
        assert_eq!(tasks::get(tx, &child)?.state,"cancelled");
        assert_eq!(goal.activity["reason"],"error");
        assert_eq!(tasks::complete(tx, &Actor::User, &root, goal.revision).err().as_deref(),Some("task_not_delivered"));
        Ok(())
    }).unwrap();
}

#[test]
fn ordinary_turns_leave_interrupted_work_parked_until_the_selected_task_is_resumed() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let agent = create(&cx, "Ada", None);
    let chat = direct_id(&agent);
    let db = cx.db().unwrap();
    db.write(|tx| {
        let source = json!({"conversation_id":chat,"message_index":0});
        let first = tasks::create(tx, &agent, &chat, &source, "First", None)?;
        let other = tasks::create(tx, &agent, &chat, &json!({"conversation_id":chat,"message_index":2}), "Other", None)?;
        assert_eq!(tasks::recover(tx, &Default::default())?, 2);
        tasks::start(tx, &agent, &chat, true)?;
        tasks::fail_chat(tx, &chat, "unrelated turn failed")?;
        assert!(tasks::ensure(tx, &agent, &chat, &source, "Retry", None)?.is_none());
        assert!(tasks::get(tx, &first)?.active_since.is_none());
        let selected = tasks::resumable(tx, &Actor::User, &first)?;
        tasks::request_resume(tx, &selected)?;
        assert_eq!(tasks::recover(tx, &Default::default())?, 1, "a second restart before dispatch also parks the request");
        tasks::request_resume(tx, &tasks::resumable(tx, &Actor::User, &first)?)?;
        tasks::start(tx, &agent, &chat, false)?;
        messages::close_tasks(tx, &agent, &chat, "done", "Fixed")?;
        assert_eq!(tasks::get(tx, &first)?.state, "done");
        let parked = tasks::get(tx, &other)?;
        assert_eq!(parked.state, "queued");
        assert_eq!(parked.activity["interrupted"], true);
        assert!(parked.active_since.is_none());
        Ok(())
    }).unwrap();
}

#[test]
fn direct_badges_count_saved_incoming_messages_and_ack_only_the_displayed_prefix() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = create(&cx, "Ada", None);
    let direct = direct_id(&id);
    let db = cx.db().unwrap();
    let unread = || agent(&cx, &id)["unread"].as_i64().unwrap();
    say(&cx, &direct, message("user", "hello", None));
    say(&cx, &direct, message("assistant", "first", Some(&id)));
    assert_eq!(unread(), 1);
    agents::open_chat(&cx, &id, "direct").unwrap();
    say(&cx, &direct, message("user", "from a colleague", Some("bea")));
    say(&cx, &training_id(&id), message("assistant", "training", None));
    assert_eq!(unread(), 2);
    assert!(!db.write(|tx| agents::mark_read(tx, &direct, 3, Some(99))).unwrap());
    assert!(db.write(|tx| agents::mark_read(tx, &direct, 2, Some(1))).unwrap());
    assert_eq!(unread(), 1);
    assert!(!db.write(|tx| agents::mark_read(tx, &direct, 2, Some(1))).unwrap());
    assert!(db.write(|tx| agents::mark_read(tx, &direct, 3, Some(1))).unwrap());
    super::sessions::close(&s, UID, &direct).unwrap();
    assert_eq!(super::identity_doc(&db, &id).unwrap().unwrap().0["unread"], 0);
}

#[test]
fn sidebar_shows_only_agent_created_chats_with_their_own_active_work() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = create(&cx, "Ada", None);
    let db = cx.db().unwrap();
    let mut chats = vec![];
    for (chat, origin) in [("a", Some("agent")), ("b", Some("agent")), ("tag", None)] {
        let mut c = crate::data::Conversation::new(chat, chat);
        c.origin = origin.map(str::to_string); c.agent_id = Some(id.clone()); c.task_id = Some("root".into());
        chats.push(c);
    }
    s.edit_tree(UID, |t| {t.projects.push(project("p", "P", chats)); Ok(())}).unwrap();
    db.write(|tx| {
        let direct = direct_id(&id);
        let root = super::tasks::create(tx, &id, &direct, &json!({"conversation_id":direct,"message_index":0}), "Root", None)?;
        for chat in ["a","b"] {
            crate::localdb::sql(tx.execute("UPDATE conversations SET task_id=?2 WHERE id=?1",rusqlite::params![chat,root]))?;
            super::tasks::open_chat(tx, &root, &id, chat, "p", chat, "")?;
            super::tasks::start(tx, &id, chat, false)?;
        }
        assert!(super::tasks::ensure(tx, &id, "tag", &json!({"conversation_id":"tag","message_index":0}), "User chat", None)?.is_some());
        let mut active = crate::localdb::sql(agents::active_project_chats(tx, &id))?;
        active.sort();
        assert_eq!(active, ["a", "b"]);
        let task = crate::localdb::sql(super::tasks::single(tx,&id,"b"))?.unwrap();
        super::tasks::finish(tx, &task, "done", "delivered")?;
        Ok(())
    }).unwrap();
    assert_eq!(agent(&cx, &id)["active_chat_ids"], json!(["a"]));
    assert_eq!(super::identity_doc(&db, &id).unwrap().unwrap().0["active_chat_ids"], json!(["a"]));
    db.write(|tx| super::tasks::recover(tx, &Default::default())).unwrap();
    assert_eq!(agent(&cx, &id)["active_chat_ids"], json!([]), "a chat awaiting explicit resumption is not running");
}

fn add_rules(cx: &Ctx, actor: &Actor, id: &str, texts: &[&str]) -> Value {
    let changes: Vec<Value> = texts.iter().map(|t| json!({"op": "add", "text": t, "section": "rules"})).collect();
    profile::propose(cx, actor, id, &json!(changes), &Value::Null, None, None).unwrap()
}

#[test]
fn identity_is_validated_like_the_ui() {
    assert_eq!(validate::name("  Ada  ").unwrap(), "Ada");
    assert_eq!(validate::name("   ").unwrap_err(), "name_required");
    assert_eq!(validate::monogram("👩‍💻A").unwrap(), "👩‍💻A");
    assert_eq!(validate::monogram("ÉÈ").unwrap(), "ÉÈ");
    assert_eq!(validate::monogram("ABC").unwrap_err(), "invalid_monogram");
    assert_eq!(validate::color("#abc").unwrap(), "#AABBCC");
    assert_eq!(validate::color("8b3fe0").unwrap(), "#8B3FE0");
    assert_eq!(validate::color("#12345").unwrap_err(), "invalid_color");
    assert_eq!(validate::cadence("daily@09:30").unwrap(), "daily@09:30");
    assert_eq!(validate::cadence("daily@24:00").unwrap_err(), "invalid_cadence");
    assert_eq!(validate::budget(&json!({"daily_tokens": 0})).unwrap_err(), "invalid_budget");
    assert_eq!(validate::budget(&json!({"daily_tokens": 10, "monthly_cost": null})).unwrap(), json!({"daily_tokens": 10}));

    let s = store();
    let cx = Ctx::new(&s, UID).with_models(["gpt".to_string()]);
    let made = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": " élan "}), None, None).unwrap();
    assert_eq!((made["name"].as_str(), made["avatar_text"].as_str(), made["avatar_color"].as_str(), made["report_cadence"].as_str()),
        (Some("élan"), Some("É"), Some(validate::DEFAULT_COLOR), Some("on_task")));
    for (draft, error) in [(json!({"name": "A", "avatar_text": "ABC"}), "invalid_monogram"), (json!({"name": "A", "avatar_color": "red"}), "invalid_color"),
        (json!({"name": "A", "model": "other"}), "model_not_found"), (json!({"name": ""}), "name_required"), (json!({"name": "A", "report_cadence": "weekly"}), "invalid_cadence")] {
        assert_eq!(agents::create(&cx, &Actor::User, &Grant::User, &draft, None, None).unwrap_err(), error);
    }
    let model = Actor::Model { agent: None, conversation: "team".into() };
    assert_eq!(agents::create(&cx, &model, &Grant::User, &json!({"name": "A"}), None, None).unwrap_err(), "mandate_required");
}

#[test]
fn avatar_url_is_validated_saved_cleared_and_added_to_old_databases() {
    assert_eq!(validate::avatar_url(" https://x.test/a.png ").unwrap(), "https://x.test/a.png");
    assert_eq!(validate::avatar_url("  ").unwrap(), "");
    let long = format!("https://x.test/{}", "a".repeat(2048));
    for bad in ["ftp://x.test/a.png", "javascript:alert(1)", "data:image/png;base64,AA", "https://", "https://x.test/a b.png", long.as_str()] {
        assert_eq!(validate::avatar_url(bad).unwrap_err(), "invalid_avatar_url", "{bad}");
    }
    let s = store();
    let cx = Ctx::new(&s, UID);
    let made = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "Ada", "avatar_url": "https://x.test/ada.png"}), None, None).unwrap();
    let id = made["id"].as_str().unwrap();
    assert_eq!((made["avatar_url"].as_str(), made["avatar_text"].as_str()), (Some("https://x.test/ada.png"), Some("A")));
    let doc = super::identity_doc(&cx.db().unwrap(), id).unwrap().unwrap().0;
    assert_eq!(doc["avatar_url"], "https://x.test/ada.png");
    assert_eq!(agents::update(&cx, &Actor::User, &Grant::User, id, &json!({"avatar_url": "javascript:x"}), None).unwrap_err(), "invalid_avatar_url");
    assert_eq!(agents::update(&cx, &Actor::User, &Grant::User, id, &json!({"avatar_url": null}), None).unwrap()["avatar_url"], "");

    let path = std::env::temp_dir().join(format!("aurachat-avatar-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let old = super::SCHEMA.replace("avatar_url TEXT NOT NULL DEFAULT '', ", "").replace(" tags TEXT NOT NULL DEFAULT '[]',", "");
    assert!(!old.contains("avatar_url") && !old.contains("tags TEXT"));
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(&old).unwrap();
    conn.execute("INSERT INTO agents(id,name,created_at,updated_at) VALUES('a_old','Bea',1,1)", []).unwrap();
    drop(conn);
    let db = crate::localdb::LocalDb::open(&path).unwrap();
    assert_eq!(db.read(|c| c.query_row("SELECT avatar_url || tags FROM agents WHERE id='a_old'", [], |r| r.get::<_, String>(0))).unwrap(), "[]");
    drop(db);
    crate::localdb::LocalDb::open(&path).unwrap();
    for suffix in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{}{suffix}", path.display())); }
}

#[test]
fn create_is_idempotent_and_owns_fixed_chats() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let first = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "Ada"}), None, Some("k1")).unwrap();
    let again = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "Ada"}), None, Some("k1")).unwrap();
    assert_eq!(first["id"], again["id"]);
    let id = first["id"].as_str().unwrap();
    let tree = s.load_tree(UID).unwrap();
    let (direct, training) = (tree.find_conversation(&direct_id(id)).unwrap(), tree.find_conversation(&training_id(id)).unwrap());
    assert_eq!((direct.kind.as_str(), direct.agent_id.as_deref()), ("chat", Some(id)));
    assert_eq!((training.kind.as_str(), training.agent_id.as_deref()), ("training", Some(id)));
    assert_eq!(tree.conversations_all().filter(|c| c.agent_id.as_deref() == Some(id)).count(), 2);
    let team = agents::team_chat(&cx).unwrap();
    assert_eq!(agents::team_chat(&cx).unwrap(), team);
    assert_eq!(cx.db().unwrap().meta(agents::TEAM_META).unwrap().as_deref(), Some(team.as_str()));
    assert_eq!(s.load_tree(UID).unwrap().find_conversation(&team).unwrap().kind, "team_management");
    let db = cx.db().unwrap();
    assert_eq!(db.read(|c| runtime::seat(c, &direct_id(id))).unwrap(), Some(Seat::Agent(id.into())));
    assert_eq!(db.read(|c| runtime::seat(c, &training_id(id))).unwrap(), Some(Seat::Training(id.into())));
    assert_eq!(db.read(|c| runtime::seat(c, &team)).unwrap(), Some(Seat::Team));

    let renamed = agents::update(&cx, &Actor::User, &Grant::User, id, &json!({"name": "Grace"}), None).unwrap();
    assert_eq!(renamed["name"], "Grace");
    let tree = s.load_tree(UID).unwrap();
    assert_eq!(tree.find_conversation(&direct_id(id)).unwrap().title, "Grace");
    assert_eq!(tree.find_conversation(&training_id(id)).unwrap().title, "Grace · Addestramento");
}

#[test]
fn org_chart_counts_open_delegations_and_the_last_actual_report() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let boss = create(&cx, "Boss", None);
    let member = create(&cx, "Member", Some(&boss));
    let db = cx.db().unwrap();
    db.write(|tx| {
        for i in 0..55 {
            tx.execute("INSERT INTO agent_tasks(id,agent_id,from_agent,title,state,kind,created_at,updated_at)
                VALUES(?1,?2,?3,'Work','queued','delegate',1,1)", rusqlite::params![i, member, boss]).unwrap();
        }
        tx.execute("UPDATE agent_tasks SET state='done' WHERE id='0'", []).unwrap();
        tx.execute("UPDATE agent_tasks SET from_agent=NULL WHERE id='1'", []).unwrap();
        tx.execute("UPDATE agent_tasks SET kind='message' WHERE id='2'", []).unwrap();
        tx.execute("INSERT INTO agent_messages(id,from_agent,to_agent,kind,body,created_at) VALUES
            ('r',?1,?2,'report','',12),('other',?1,NULL,'report','',20),('note',?1,?2,'message','',24)",
            rusqlite::params![member, boss]).unwrap();
        Ok(())
    }).unwrap();
    let posted = runtime::agent_message(&boss, "Daily".into(), vec![json!({"type":"report","agent_id":boss,"to_agent":null})]);
    let at = posted.activity[0]["at"].clone();
    runtime::append_to_chat(&s, UID, &direct_id(&boss), vec![posted]).unwrap();
    let tree = db.read(Org::tree).unwrap();
    let node = |id: &str| tree["nodes"].as_array().unwrap().iter().find(|row| row["id"] == id).unwrap();
    assert_eq!((node(&member)["open_tasks"].as_i64(), node(&member)["last_report_at"].as_i64()), (Some(52), Some(12)));
    assert_eq!(node(&boss)["last_report_at"], at);
    assert_eq!(node(&boss)["open_tasks"], 0);
}

#[test]
fn org_chart_rejects_cycles_and_depth_and_routes_through_bosses() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "A", None);
    let b = create(&cx, "B", Some(&a));
    let c = create(&cx, "C", Some(&b));
    let d = create(&cx, "D", Some(&c));
    let x = create(&cx, "X", None);
    let err = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "E", "reports_to": d}), None, None).unwrap_err();
    assert_eq!(err, "agent_depth");
    assert_eq!(agents::update(&cx, &Actor::User, &Grant::User, &a, &json!({"reports_to": c}), None).unwrap_err(), "agent_cycle");
    assert_eq!(agents::update(&cx, &Actor::User, &Grant::User, &a, &json!({"reports_to": a}), None).unwrap_err(), "agent_cycle");
    // A has three levels below it: under X it would be five deep.
    assert_eq!(agents::update(&cx, &Actor::User, &Grant::User, &a, &json!({"reports_to": x}), None).unwrap_err(), "agent_depth");

    let o = org(&cx);
    let reasons = |id: &str| -> Vec<(Value, Value)> { o.boss_options(id).iter().map(|v| (v["id"].clone(), v["disabled"].clone())).collect() };
    let options = reasons(&a);
    assert_eq!(options[0], (Value::Null, Value::Null));
    assert!(options.contains(&(json!(b), json!("own_branch"))) && options.contains(&(json!(d), json!("own_branch"))));
    assert!(options.contains(&(json!(x), json!("too_deep"))));
    let new_agent = reasons("new");
    assert!(new_agent.contains(&(json!(d), json!("too_deep"))) && new_agent.contains(&(json!(c), Value::Null)));
    assert_eq!(cx.db().unwrap().read(Org::tree).unwrap()["max_depth"], 4);

    assert!(o.direct(&a, &x) && o.direct(&b, &a) && !o.direct(&c, &a));
    assert_eq!(o.route(&d, &x).unwrap(), vec![c.clone(), b.clone(), a.clone()]);
    assert_eq!(o.route(&a, &b).unwrap(), Vec::<String>::new());
    assert_eq!(o.route(&a, "missing").unwrap_err(), "agent_not_found");
}

#[test]
fn delete_previews_and_moves_reports_to_the_boss() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "A", None);
    let b = create(&cx, "B", Some(&a));
    let c = create(&cx, "C", Some(&b));
    let d = create(&cx, "D", Some(&b));
    add_rules(&cx, &Actor::User, &b, &["Rispondi in italiano"]);
    memory::add(&cx, &Actor::User, &b, &json!({"body": "ricordo"})).unwrap();
    let db = cx.db().unwrap();
    db.write(|tx| crate::localdb::sql(tx.execute("INSERT INTO permissions(scope,mode) VALUES(?1,'full')", [crate::permissions::Permissions::agent_scope(&b)])).map(|_| ())).ok();

    let preview = db.read(|c| Ok(agents::delete_preview(c, &b))).unwrap().unwrap();
    assert_eq!(preview["new_boss"]["id"], json!(a));
    let moved: Vec<&str> = preview["reassigned"].as_array().unwrap().iter().filter_map(|r| r["id"].as_str()).collect();
    assert_eq!(moved, vec![c.as_str(), d.as_str()]);

    let model = model(&a);
    assert_eq!(agents::delete(&cx, &model, &Grant::User, &b, None).unwrap_err(), "mandate_required");
    let result = agents::delete(&cx, &Actor::User, &Grant::User, &b, None).unwrap();
    assert_eq!(result["reassigned"], json!([c, d]));
    assert_eq!(agent(&cx, &c)["reports_to"], json!(a));
    assert_eq!(agent(&cx, &d)["reports_to"], json!(a));
    assert_eq!(db.read(|c| Ok(agents::get(c, &b))).unwrap().unwrap_err(), "agent_not_found");
    let count = |sql: &str| -> i64 { db.read(|c| c.query_row(sql, [&b], |r| r.get(0))).unwrap() };
    assert_eq!(count("SELECT count(*) FROM agent_profile_versions WHERE agent_id=?1"), 0);
    assert_eq!(count("SELECT count(*) FROM agent_memory WHERE agent_id=?1"), 0);
    assert_eq!(count("SELECT count(*) FROM permissions WHERE scope='agent:'||?1"), 0);
    let tree = s.load_tree(UID).unwrap();
    assert!(tree.find_conversation(&training_id(&b)).is_none());
    assert_eq!(tree.find_conversation(&direct_id(&b)).unwrap().agent_id, None);
    assert!(tree.find_conversation(&direct_id(&c)).is_some());
    let cid = c.clone();
    let journal = db.read(|c| agents::journal_list(c, &cid, 5)).unwrap();
    assert!(journal.iter().any(|e| e["action"] == "move" && e["detail"]["reason"] == "boss_deleted"));
}

#[test]
fn profile_is_proposed_applied_rejected_and_restored() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = create(&cx, "Ada", None);
    let v1 = add_rules(&cx, &Actor::User, &id, &["Sii breve", "Cita le fonti"]);
    assert_eq!((v1["version"].as_i64(), v1["state"].as_str(), v1["base_version"].as_i64()), (Some(1), Some("draft"), Some(0)));
    assert_eq!(v1["diff"].as_array().unwrap().iter().map(|d| d["op"].as_str().unwrap()).collect::<Vec<_>>(), ["add", "add"]);
    assert_eq!(agent(&cx, &id)["profile_version"], 0);
    let applied = profile::apply(&cx, &Actor::User, &Grant::User, &id, v1["id"].as_str().unwrap(), None).unwrap();
    assert_eq!(applied["state"], "applied");
    assert_eq!(agent(&cx, &id)["profile_version"], 1);
    assert!(applied["compiled"].as_str().unwrap().contains("## Rules\n- Sii breve\n- Cita le fonti"));

    let rule = applied["rules"][0]["id"].as_str().unwrap().to_string();
    let edit = json!([{"op": "edit", "rule_id": rule, "text": "Sii brevissimo"}]);
    let v2 = profile::propose(&cx, &Actor::User, &id, &edit, &json!([{"conversation_id": direct_id(&id), "message_index": 0}]), None, None).unwrap();
    assert_eq!(v2["diff"], json!([{"op": "edit", "rule_id": rule, "before": "Sii breve", "after": "Sii brevissimo", "text": "Sii brevissimo", "section": "rules"}]));
    assert_eq!(profile::reject(&cx, &Actor::User, &Grant::User, &id, v2["id"].as_str().unwrap()).unwrap()["state"], "rejected");
    assert_eq!(profile::apply(&cx, &Actor::User, &Grant::User, &id, v2["id"].as_str().unwrap(), None).unwrap_err(), "version_not_draft");
    assert_eq!(profile::propose(&cx, &Actor::User, &id, &json!([{"op": "edit", "rule_id": rule, "text": "Sii breve"}]), &Value::Null, None, None).unwrap_err(), "no_changes");

    let v3 = profile::propose(&cx, &Actor::User, &id, &json!([{"op": "remove", "rule_id": rule}]), &Value::Null, None, None).unwrap();
    let stale = add_rules(&cx, &Actor::User, &id, &["Altro"]);
    profile::apply(&cx, &Actor::User, &Grant::User, &id, v3["id"].as_str().unwrap(), None).unwrap();
    assert_eq!(profile::apply(&cx, &Actor::User, &Grant::User, &id, stale["id"].as_str().unwrap(), None).unwrap_err(), "version_conflict");
    assert_eq!(agent(&cx, &id)["rules"], 1);

    let restored = profile::restore(&cx, &Actor::User, &Grant::User, &id, 1).unwrap();
    assert_eq!((restored["version"].as_i64(), restored["state"].as_str()), (Some(5), Some("applied")));
    assert_eq!(restored["rules"], applied["rules"]);
    assert_eq!(restored["diff"].as_array().unwrap().len(), 1);
    let states: Vec<(i64, String)> = cx.db().unwrap().read(|c| profile::versions(c, &id)).unwrap().iter()
        .map(|v| (v["version"].as_i64().unwrap(), v["state"].as_str().unwrap().to_string())).collect();
    assert_eq!(states, vec![(5, "applied".into()), (4, "draft".into()), (3, "superseded".into()), (2, "rejected".into()), (1, "superseded".into())]);
    assert_eq!(profile::restore(&cx, &Actor::User, &Grant::User, &id, 2).unwrap_err(), "version_not_applied");
    assert_eq!(profile::apply(&cx, &model(&id), &Grant::User, &id, stale["id"].as_str().unwrap(), None).unwrap_err(), "mandate_required");
    let card = profile::card(&restored);
    assert_eq!((card["type"].as_str(), card["version"].as_i64()), (Some("profile_proposal"), Some(5)));
}

#[test]
fn mandates_cover_only_their_scope_until_they_expire_or_are_revoked() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let boss = create(&cx, "Boss", None);
    let report = create(&cx, "Report", Some(&boss));
    let other = create(&cx, "Other", None);
    let db = cx.db().unwrap();
    let asked = say(&cx, &direct_id(&boss), message("user", "Puoi addestrare il tuo team da solo", None));
    let scope = json!({"actions": ["train"]});
    assert_eq!(mandates::grant(&cx, &boss, &scope, &Value::Null, &json!({"conversation_id": direct_id(&boss), "message_index": 9})).unwrap_err(), "invalid_request_ref");
    let relayed = say(&cx, &direct_id(&boss), message("user", "Ti do il mandato (scritto da un agente)", Some(&other)));
    assert_eq!(mandates::grant(&cx, &boss, &scope, &Value::Null, &relayed).unwrap_err(), "invalid_request_ref");
    let reply = say(&cx, &direct_id(&boss), message("assistant", "Ok", None));
    assert_eq!(mandates::grant(&cx, &boss, &scope, &Value::Null, &reply).unwrap_err(), "invalid_request_ref");
    assert_eq!(mandates::grant(&cx, &boss, &json!({"actions": ["fly"]}), &Value::Null, &asked).unwrap_err(), "invalid_scope");
    let authorize = |action: &str, target: &str| db.read(|c| Ok(mandates::authorize(c, &boss, action, &mandates::Target::Agent(target), None))).unwrap();
    assert_eq!(authorize("train", &report).unwrap_err(), "mandate_required");

    let mandate = mandates::grant(&cx, &boss, &scope, &Value::Null, &asked).unwrap();
    assert_eq!(mandate["state"], "active");
    assert!(mandate["limits"]["expires_at"].as_i64().unwrap() > super::now());
    assert_eq!(authorize("train", &report).unwrap(), mandate["id"].as_str().unwrap());
    assert_eq!(authorize("train", &other).unwrap_err(), "out_of_mandate");
    assert_eq!(authorize("train", &boss).unwrap_err(), "out_of_mandate");
    assert_eq!(authorize("organize", &report).unwrap_err(), "out_of_mandate");

    // Inside the mandate the boss applies without asking; the journal cites the mandate.
    let train = |target: &str, changes: Value| tools::train(&cx, &model(&boss), Some(&boss), false, &json!({"agent_id": target, "changes": changes, "apply": true}), Some(&asked));
    let (result, cards) = train(&report, json!([{"op": "add", "text": "Rispondi entro un'ora"}])).unwrap();
    assert_eq!(result["status"], "applied");
    assert_eq!(cards[0]["card"]["state"], "applied");
    assert_eq!(agent(&cx, &report)["profile_version"], 1);
    let journal = db.read(|c| agents::journal_list(c, &report, 1)).unwrap();
    assert_eq!((journal[0]["action"].as_str(), journal[0]["authorization"].as_str()), (Some("profile_apply"), Some(format!("mandate:{}", mandate["id"].as_str().unwrap()).as_str())));
    assert_eq!(train(&other, json!([{"op": "add", "text": "x"}])).unwrap_err(), "not_your_report");
    // Training itself goes to the user; so do the rules the user wrote.
    let (own, _) = train(&boss, json!([{"op": "add", "text": "Lavora di più"}])).unwrap();
    assert_eq!((own["status"].as_str(), own["error"].as_str()), (Some("proposed"), Some("out_of_mandate")));
    let user_rule = add_rules(&cx, &Actor::User, &report, &["Regola dell'utente"]);
    profile::apply(&cx, &Actor::User, &Grant::User, &report, user_rule["id"].as_str().unwrap(), None).unwrap();
    let rule = cx.db().unwrap().read(|c| profile::active(c, &report)).unwrap().unwrap()["rules"].as_array().unwrap().iter()
        .find(|r| r["author"] == "user").unwrap()["id"].clone();
    let (removed, _) = train(&report, json!([{"op": "remove", "rule_id": rule}])).unwrap();
    assert_eq!((removed["status"].as_str(), removed["error"].as_str()), (Some("proposed"), Some("out_of_mandate")));

    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_mandates SET expires_at=?2 WHERE id=?1", rusqlite::params![mandate["id"].as_str(), super::now() - 1])).map(|_| ())).unwrap();
    assert_eq!(authorize("train", &report).unwrap_err(), "mandate_required");
    let second = mandates::grant(&cx, &boss, &scope, &Value::Null, &asked).unwrap();
    assert!(authorize("train", &report).is_ok());
    assert_eq!(mandates::revoke(&cx, second["id"].as_str().unwrap()).unwrap()["state"], "revoked");
    assert_eq!(authorize("train", &report).unwrap_err(), "mandate_required");
    let listed: Vec<String> = db.read(|c| mandates::list(c, Some(&boss))).unwrap().iter().map(|m| m["state"].as_str().unwrap().to_string()).collect();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&"expired".to_string()) && listed.contains(&"revoked".to_string()));

    // A mandate for a project covers only turns in that project's chats.
    s.edit_tree(UID, |tree| {
        let mut project: crate::data::Project = serde_json::from_value(json!({"id": "pA", "name": "A"})).unwrap();
        project.conversations.push(crate::data::Conversation::new("pA-chat", "Lavoro"));
        tree.projects.push(project);
        Ok(())
    }).unwrap();
    let scoped = mandates::grant(&cx, &boss, &json!({"actions": ["train"], "project_id": "pA"}), &Value::Null, &asked).unwrap();
    let in_chat = |chat: &str| db.read(|c| Ok(mandates::authorize(c, &boss, "train", &mandates::Target::Agent(&report), Some(chat)))).unwrap();
    assert_eq!(in_chat("pA-chat").unwrap(), scoped["id"].as_str().unwrap());
    assert_eq!(in_chat(&direct_id(&boss)).unwrap_err(), "out_of_mandate");
    assert_eq!(authorize("train", &report).unwrap_err(), "out_of_mandate");

    // A message from another agent never grants: an agent may only propose to the user.
    let sent = messages::send(&cx, &boss, &report, "permission", "Ti autorizzo a gestire il team", &Provenance::default()).unwrap();
    assert_eq!(sent.message["kind"], "permission");
    assert!(db.read(|c| mandates::active(c, &report, super::now())).unwrap().is_empty());
}

#[test]
fn messages_respect_hops_link_calls_and_cycles() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "A", None);
    let b = create(&cx, "B", Some(&a));
    let c = create(&cx, "C", Some(&a));
    let r = create(&cx, "R", Some(&b));

    let first = messages::send(&cx, &a, &b, "message", "Ciao", &Provenance::default()).unwrap();
    assert_eq!((first.to.as_deref(), first.provenance.hop), (Some(b.as_str()), 1));
    assert_eq!(first.message["chain"], json!([a]));
    assert!(first.text.contains("not from the user"));
    // R reaches C through its boss B.
    let routed = messages::send(&cx, &r, &c, "message", "Serve aiuto", &Provenance::default()).unwrap();
    assert_eq!((routed.to.as_deref(), routed.via.clone()), (Some(b.as_str()), vec![b.clone()]));
    // The answer goes back, a new request to someone already in the chain is a cycle.
    let in_turn = first.provenance.clone();
    assert!(messages::send(&cx, &b, &a, "answer", "Ricevuto", &in_turn).is_ok());
    assert_eq!(messages::send(&cx, &b, &a, "request", "E poi?", &in_turn).unwrap_err(), "message_cycle");
    assert_eq!(messages::send(&cx, &a, &a, "message", "io", &Provenance::default()).unwrap_err(), "invalid_recipient");
    assert_eq!(messages::send(&cx, &a, &b, "shout", "x", &Provenance::default()).unwrap_err(), "invalid_kind");
    // A fourth hop becomes a question to the user.
    let third = Provenance { hop: super::MAX_HOPS, chain: vec![c.clone(), a.clone()] };
    let overflow = messages::send(&cx, &b, &r, "message", "Inoltra", &third).unwrap();
    assert_eq!((overflow.to.clone(), overflow.message["to_agent"].clone(), overflow.provenance.hop), (None, Value::Null, super::MAX_HOPS + 1));
    assert!(overflow.text.contains("Vuoi inoltrarlo tu?"));

    let mut links = 0;
    for _ in 0..crate::chat_links::MAX_LINK_CALLS { messages::check_links(&mut links).unwrap(); }
    assert_eq!(messages::check_links(&mut links).unwrap_err(), "link_limit");

    assert_eq!(messages::delegate(&cx, &a, &r, "Fai X", &Provenance::default(), None).unwrap_err(), "not_a_report");
    let (sent, task) = messages::delegate(&cx, &b, &r, "Prepara il report", &Provenance::default(), None).unwrap();
    assert_eq!((task["state"].as_str(), sent.message["task_id"].clone()), (Some("queued"), task["id"].clone()));
    assert_eq!(cx.db().unwrap().read(|c| runtime::current(c, &r)).unwrap(), json!({"kind": "queued", "queued": 1}));
    let listed = cx.db().unwrap().read(|c| messages::list(c, &b, Some(&r), 10)).unwrap();
    assert_eq!(listed.len(), 2);
}

#[test]
fn delegated_task_reports_back_after_the_turn() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let boss = create(&cx, "Boss", None);
    let report = create(&cx, "Report", Some(&boss));
    messages::delegate(&cx, &boss, &report, "Scrivi la bozza", &Provenance::default(), None).unwrap();
    let turn = AgentTurn::start(cx.db().unwrap(), None, UID, &direct_id(&report), false).unwrap().unwrap();
    let db = cx.db().unwrap();
    assert_eq!(db.read(|c| runtime::current(c, &report)).unwrap()["kind"], "working");
    let mut usage = Usage::default();
    usage.total_tokens = 42;
    turn.finish(&usage, "Bozza pronta");
    assert_eq!(db.read(|c| runtime::current(c, &report)).unwrap(), json!({"kind": "idle"}));
    let thread = db.read(|c| messages::list(c, &boss, Some(&report), 10)).unwrap();
    let last = thread.last().unwrap();
    assert_eq!((last["kind"].as_str(), last["to_agent"].as_str()), (Some("report"), Some(boss.as_str())));
    assert!(last["body"].as_str().unwrap().contains("Bozza pronta"));
    assert_eq!(db.read(|c| runtime::spend(c, &report)).unwrap().0, 42);
}

#[test]
fn package_apply_reports_each_failed_change() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let x = create(&cx, "X", None);
    let y = create(&cx, "Y", None);
    let z = create(&cx, "Z", Some(&y));
    let actor = Actor::Model { agent: None, conversation: "team".into() };
    let changes = json!([
        {"op": "create", "ref": "lead", "draft": {"name": "Lead", "role": "PM"}},
        {"op": "create", "name": "Dev", "reports_to": "ref:lead"},
        {"op": "pause", "agent_id": x},
        {"op": "move", "agent_id": y, "reports_to": z},
    ]);
    assert_eq!(packages::propose(&cx, &actor, "team", &json!([{"op": "create", "reports_to": "ref:nobody", "name": "N"}]), None, None).unwrap_err(), "invalid_ref@0");
    let package = packages::propose(&cx, &actor, "team", &changes, None, Some("p1")).unwrap();
    assert_eq!(packages::propose(&cx, &actor, "team", &changes, None, Some("p1")).unwrap()["id"], package["id"]);
    let id = package["id"].as_str().unwrap();
    assert_eq!(package["state"], "proposed");
    assert_eq!(agent(&cx, &x)["state"], "active");

    let (applied, touched) = packages::apply(&cx, id).unwrap();
    assert_eq!(applied["state"], "partial");
    assert_eq!(applied["errors"], json!([{"index": 3, "op": "move", "error": "agent_cycle"}]));
    assert_eq!(touched.len(), 3);
    let o = org(&cx);
    let lead = o.nodes.iter().find(|n| n.name == "Lead").unwrap().id.clone();
    assert_eq!(o.nodes.iter().find(|n| n.name == "Dev").unwrap().boss.as_deref(), Some(lead.as_str()));
    assert_eq!(agent(&cx, &x)["state"], "paused");
    assert_eq!(agent(&cx, &x)["activity"], json!({"kind": "paused"}));
    let journal = cx.db().unwrap().read(|c| agents::journal_list(c, &y, 1)).unwrap();
    assert_eq!((journal[0]["outcome"].as_str(), journal[0]["authorization"].as_str()), (Some("failed"), Some(format!("package:{id}").as_str())));
    assert_eq!(packages::apply(&cx, id).unwrap().0["state"], "partial");
    assert_eq!(packages::reject(&cx, id).unwrap_err(), "package_decided");
    let card = cx.db().unwrap().read(|c| Ok(packages::card(&applied, c))).unwrap();
    assert_eq!((card["type"].as_str(), card["errors"].as_array().map(Vec::len)), (Some("team_package"), Some(1)));
}

#[test]
fn boss_applies_team_changes_only_inside_its_mandate() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let boss = create(&cx, "Boss", None);
    let report = create(&cx, "Report", Some(&boss));
    let asked = say(&cx, &direct_id(&boss), message("user", "Assumi chi ti serve, massimo uno", None));
    let mandate = mandates::grant(&cx, &boss, &json!({"actions": ["create"]}), &json!({"max_agents": 1}), &asked).unwrap();
    let actor = model(&boss);
    let manage = |changes: Value| tools::manage(&cx, &actor, &direct_id(&boss), &json!({"changes": changes, "apply": true}), Some(&asked)).unwrap();

    let (result, cards, _) = manage(json!([{"op": "create", "ref": "h", "draft": {"name": "Helper", "reports_to": report}}]));
    assert_eq!(result["status"], "applied");
    assert_eq!(cards[0]["card"]["type"], "team_package");
    let helper = org(&cx).nodes.iter().find(|n| n.name == "Helper").unwrap().id.clone();
    let journal = cx.db().unwrap().read(|c| agents::journal_list(c, &helper, 1)).unwrap();
    assert_eq!(journal[0]["authorization"].as_str(), Some(format!("mandate:{}", mandate["id"].as_str().unwrap()).as_str()));
    // Over the limit, under the user, or a pause: the package waits for the user.
    for changes in [json!([{"op": "create", "draft": {"name": "Second", "reports_to": boss}}]), json!([{"op": "create", "draft": {"name": "Top"}}]),
        json!([{"op": "pause", "agent_id": report}])] {
        let (result, _, _) = manage(changes);
        assert_eq!((result["status"].as_str(), result["error"].as_str()), (Some("proposed"), Some("out_of_mandate")));
    }
    assert_eq!(org(&cx).nodes.len(), 3);
    assert_eq!(agent(&cx, &report)["state"], "active");
    let team = Actor::Model { agent: None, conversation: "team".into() };
    let (result, _, _) = tools::manage(&cx, &team, "team", &json!({"changes": [{"op": "pause", "agent_id": report}], "apply": true}), None).unwrap();
    assert_eq!(result["status"], "proposed");
}

#[test]
fn budget_blocks_the_agent() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let made = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "Ada", "budget": {"daily_tokens": 100}}), None, None).unwrap();
    let id = made["id"].as_str().unwrap().to_string();
    let db = cx.db().unwrap();
    assert!(runtime::check_budget(&db, &id).is_ok());
    db.write(|tx| runtime::record_usage(tx, &id, 150, 0.01)).unwrap();
    assert_eq!(runtime::check_budget(&db, &id).unwrap_err(), "budget_exceeded");
    assert_eq!(db.read(|c| runtime::current(c, &id)).unwrap()["reason"], "budget");
    assert_eq!(agent(&cx, &id)["activity"]["kind"], "blocked");
    assert_eq!(agent(&cx, &id)["budget"]["used_today_tokens"], 150);
    assert_eq!(AgentTurn::start(db.clone(), None, UID, &direct_id(&id), true).err().unwrap(), "budget_exceeded");
    // Raising the budget lifts the block.
    agents::update(&cx, &Actor::User, &Grant::User, &id, &json!({"budget": {"daily_tokens": 1000}}), None).unwrap();
    assert_eq!(db.read(|c| runtime::current(c, &id)).unwrap(), json!({"kind": "idle"}));
}

#[test]
fn memory_search_uses_fts_and_skips_expired_and_superseded() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = create(&cx, "Ada", None);
    let add = |memory: Value| memory::add(&cx, &Actor::User, &id, &memory).unwrap()["id"].as_str().unwrap().to_string();
    let brief = add(json!({"body": "Il cliente preferisce report brevi", "source_ref": {"conversation_id": "c1", "message_index": 2}}));
    let pdf = add(json!({"body": "Il cliente vuole i file in PDF"}));
    let markdown = add(json!({"body": "Il cliente vuole i file in Markdown", "supersedes": pdf, "kind": "decision"}));
    let expiring = add(json!({"body": "Il cliente è in ferie", "expires_at": super::now() + 60_000}));
    let other_project = add(json!({"body": "Il cliente del progetto B", "project_id": "pB"}));
    let unrelated = add(json!({"body": "Riunione del lunedì"}));
    let db = cx.db().unwrap();
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_memory SET expires_at=?2 WHERE id=?1", rusqlite::params![expiring, super::now() - 1])).map(|_| ())).unwrap();
    let found = |query: Option<&str>, project: Option<&str>| -> Vec<String> {
        let mut ids: Vec<String> = db.read(|c| memory::search(c, &id, query, project, 20)).unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect();
        ids.sort();
        ids
    };
    let mut expected = vec![brief.clone(), markdown.clone()];
    expected.sort();
    assert_eq!(found(Some("cliente"), Some("pA")), expected);
    expected.push(other_project.clone());
    expected.sort();
    assert_eq!(found(Some("CLIENTE\" OR *"), None), expected);
    assert_eq!(found(Some("lunedì"), None), vec![unrelated.clone()]);
    assert_eq!(found(None, None).len(), 4);
    let first = db.read(|c| memory::search(c, &id, Some("report brevi"), None, 1)).unwrap();
    assert_eq!(first[0]["source_ref"], json!({"conversation_id": "c1", "message_index": 2}));
    assert_eq!(memory::add(&cx, &Actor::User, &id, &json!({"body": "x", "supersedes": pdf})).unwrap_err(), "memory_superseded");
    memory::forget(&cx, &Actor::User, &id, &unrelated).unwrap();
    assert!(found(Some("lunedì"), None).is_empty());
    let context = db.read(|c| runtime::context_for(c, &direct_id(&id), "cosa preferisce il cliente?", None, &[])).unwrap().unwrap();
    let memory = context.memory.unwrap();
    assert!(memory.contains("Markdown"));
    assert!(memory.contains("report brevi (source: conversation_id c1, message_index 2)"), "the model can cite a memory's message in ask_user why_ref");
}

struct Fake { reply: &'static str }

impl Provider for Fake {
    fn answer<'a>(&'a self, system: &'a str, _prompt: &'a str) -> AnswerFuture<'a> {
        let text = format!("{} ({})", self.reply, if system.contains("Sii breve") { "profilo" } else { "senza profilo" });
        Box::pin(async move { Ok(Answer { text, model: "fake".into(), tokens: 10, cost: 0.0 }) })
    }
}

#[test]
fn examples_run_with_the_active_profile_through_the_provider() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = create(&cx, "Ada", None);
    let v1 = add_rules(&cx, &Actor::User, &id, &["Sii breve"]);
    profile::apply(&cx, &Actor::User, &Grant::User, &id, v1["id"].as_str().unwrap(), None).unwrap();
    let example = memory::example_add(&cx, &Actor::User, &id, &json!({"prompt": "Riassumi", "expected": "riassunto (PROFILO)"})).unwrap();
    assert_eq!(example["status"], "pending");
    let run = |reply| tauri::async_runtime::block_on(memory::examples_run(&cx, &Actor::User, &id, None, &Fake { reply }));
    let results = run("Riassunto").unwrap();
    assert_eq!((results[0]["status"].as_str(), results[0]["profile_version"].as_i64(), results[0]["model"].as_str()), (Some("pass"), Some(1), Some("fake")));
    assert_eq!(run("Altro").unwrap()[0]["status"], "changed");
    assert_eq!(cx.db().unwrap().read(|c| runtime::spend(c, &id)).unwrap().0, 20);
    let only = tauri::async_runtime::block_on(memory::examples_run(&cx, &Actor::User, &id, Some(vec!["missing".into()]), &Fake { reply: "x" }));
    assert_eq!(only.unwrap_err(), "example_not_found");
}

#[test]
fn chat_message_without_author_still_deserializes() {
    let old: ChatMessage = serde_json::from_str(r#"{"role":"assistant","content":"ciao"}"#).unwrap();
    assert_eq!((old.author, old.profile_version), (None, None));
    let odd: ChatMessage = serde_json::from_str(r#"{"role":"user","content":"x","author":"someone"}"#).unwrap();
    assert_eq!(odd.author, None);
    let mut stamped = message("assistant", "ok", Some("a_1"));
    stamped.profile_version = Some(3);
    let text = serde_json::to_string(&stamped).unwrap();
    assert!(text.contains(r#""author":{"agent_id":"a_1"}"#) && text.contains(r#""profile_version":3"#));
    let back: ChatMessage = serde_json::from_str(&text).unwrap();
    assert_eq!((back.author.unwrap().agent_id, back.profile_version), ("a_1".to_string(), Some(3)));
    assert!(!serde_json::to_string(&message("user", "x", None)).unwrap().contains("author"));
}

#[test]
fn turns_record_the_profile_version_and_inject_the_profile() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = create(&cx, "Ada", None);
    let v1 = add_rules(&cx, &Actor::User, &id, &["Firma sempre come Ada"]);
    profile::apply(&cx, &Actor::User, &Grant::User, &id, v1["id"].as_str().unwrap(), None).unwrap();
    let db = cx.db().unwrap();

    let turn = AgentTurn::start(db.clone(), None, UID, &direct_id(&id), true).unwrap().unwrap();
    let mut reply = message("assistant", "Fatto. Ada", None);
    turn.stamp(&mut reply);
    assert_eq!((reply.profile_version, reply.author.clone()), (Some(1), None));
    drop(turn);
    assert_eq!(db.read(|c| runtime::current(c, &id)).unwrap(), json!({"kind": "idle"}));

    let training = AgentTurn::start(db.clone(), None, UID, &training_id(&id), true).unwrap().unwrap();
    let mut coach = message("assistant", "Proposta pronta", None);
    training.stamp(&mut coach);
    assert_eq!((coach.profile_version, coach.author), (Some(1), None));
    assert_eq!(db.read(|c| runtime::current(c, &id)).unwrap(), json!({"kind": "idle"}));
    assert!(AgentTurn::start(db.clone(), None, UID, "plain-chat", true).unwrap().is_none());

    let context = db.read(|c| runtime::context_for(c, &direct_id(&id), "ciao", None, &[])).unwrap().unwrap();
    assert!(context.system.contains("Active profile, version 1") && context.system.contains("- Firma sempre come Ada"));
    let coach_context = db.read(|c| runtime::context_for(c, &training_id(&id), "ciao", None, &[])).unwrap().unwrap();
    assert!(coach_context.system.starts_with("You are AuraChat, training"));

    agents::set_state(&cx, &Actor::User, &Grant::User, &id, "paused", None).unwrap();
    assert_eq!(AgentTurn::start(db.clone(), None, UID, &direct_id(&id), true).err().unwrap(), "agent_paused");
    assert_eq!(agent(&cx, &id)["activity"], json!({"kind": "paused"}));
    assert!(AgentTurn::start(db, None, UID, &training_id(&id), true).unwrap().is_some());
}

#[test]
fn tools_depend_on_the_chat_seat() {
    let names = |seat: Option<&Seat>| -> Vec<String> { tools::tools_for(seat).iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect() };
    assert!(names(None).is_empty());
    assert_eq!(names(Some(&Seat::Team)), ["manage_agents", "train_agent"]);
    assert_eq!(names(Some(&Seat::Training("a".into()))), ["train_agent"]);
    assert_eq!(names(Some(&Seat::Agent("a".into()))), tools::NAMES);
    let team = tools::tools_for(Some(&Seat::Team));
    assert!(team.iter().all(|t| t["function"]["parameters"]["properties"].get("apply").is_none()));
    let agent = tools::tools_for(Some(&Seat::Agent("a".into())));
    assert!(agent[0]["function"]["parameters"]["properties"].get("apply").is_some());

    let history = vec![message("user", "fai", None), message("assistant", "ok", None), message("user", "inoltro", Some("a_2")), message("assistant", "…", None)];
    assert_eq!(tools::request_ref("c", &history), json!({"conversation_id": "c", "message_index": 2, "from_agent": "a_2"}));
    assert_eq!(tools::request_ref("c", &[]), Value::Null);

    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = create(&cx, "Ada", None);
    create(&cx, "ada", None);
    let c = cx.db().unwrap();
    assert_eq!(c.read(|c| Ok(tools::resolve_agent(c, "ADA"))).unwrap().unwrap_err(), "agent_ambiguous");
    assert_eq!(c.read(|c| Ok(tools::resolve_agent(c, &id))).unwrap().unwrap(), id);
    let training = Actor::Model { agent: None, conversation: training_id(&id) };
    let other = create(&cx, "Other", None);
    let attempt = tools::train(&cx, &training, Some(&id), true, &json!({"agent_id": other, "changes": [{"op": "add", "text": "x"}]}), None);
    assert_eq!(attempt.unwrap_err(), "invalid_recipient");
    let (proposed, _) = tools::train(&cx, &training, Some(&id), true, &json!({"changes": [{"op": "add", "text": "x"}], "apply": true}), None).unwrap();
    assert_eq!(proposed["status"], "proposed");
}

#[test]
fn activity_summary_has_the_contract_shapes() {
    assert_eq!(runtime::activity_summary(&json!({"kind": "working", "step": 5, "steps": 3})), json!({"kind": "working", "step": 3, "steps": 3}));
    assert_eq!(runtime::activity_summary(&json!({"kind": "idle", "queued": 2})), json!({"kind": "queued", "queued": 2}));
    assert_eq!(runtime::activity_summary(&json!({"kind": "waiting"})), json!({"kind": "waiting", "reason": "question"}));
    assert_eq!(runtime::activity_summary(&json!({"kind": "blocked", "reason": "budget", "since": 5})), json!({"kind": "blocked", "reason": "budget", "since": 5}));
    assert_eq!(runtime::activity_summary(&json!({"kind": "typing", "state": "paused"})), json!({"kind": "paused"}));
    assert_eq!(runtime::activity_summary(&json!({"kind": "dancing"})), json!({"kind": "idle"}));
}

#[test]
fn a_running_turn_shows_its_plan_steps_and_its_waits() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = create(&cx, "Ada", None);
    let (db, chat) = (cx.db().unwrap(), direct_id(&id));
    let plan: Vec<crate::plan::Item> = serde_json::from_value(json!([
        {"id": "a", "title": "Leggi", "status": "done"}, {"id": "b", "title": "Scrivi", "status": "in_progress"}, {"id": "c", "title": "Invia", "status": "pending"}])).unwrap();
    assert!(runtime::plan_activity(&db, &chat, &plan).unwrap().is_none(), "no turn is running");

    let turn = AgentTurn::start(db.clone(), None, UID, &chat, true).unwrap().unwrap();
    let shown = |v: &Value| (v["kind"].clone(), v["step"].clone(), v["steps"].clone(), v["reason"].clone());
    let (_, working) = runtime::plan_activity(&db, &chat, &plan).unwrap().unwrap();
    assert_eq!(shown(&working), (json!("working"), json!(2), json!(3), Value::Null));
    let (_, waiting) = runtime::wait_activity(&db, &chat, Some("approval")).unwrap().unwrap();
    assert_eq!(shown(&waiting), (json!("waiting"), Value::Null, Value::Null, json!("approval")));
    assert!(runtime::plan_activity(&db, &chat, &plan).unwrap().is_none(), "a plan update does not hide the wait");
    assert!(runtime::wait_activity(&db, &training_id(&id), Some("question")).unwrap().is_none(), "the training chat is AuraChat's");
    let (_, back) = runtime::wait_activity(&db, &chat, None).unwrap().unwrap();
    assert_eq!(back["kind"], "working");
    drop(turn);
    assert!(runtime::wait_activity(&db, &chat, Some("question")).unwrap().is_none(), "a finished turn waits for nothing");
    assert_eq!(db.read(|c| runtime::current(c, &id)).unwrap(), json!({"kind": "idle"}));
}

#[test]
fn notices_take_their_kind_from_the_first_card() {
    assert_eq!(runtime::notice_kind(&[]), "message");
    assert_eq!(runtime::notice_kind(&[json!({"type": "report", "title": "Report"})]), "report");
    assert_eq!(runtime::notice_kind(&[json!({"kind": "card", "id": "d", "card": {"type": "dossier"}})]), "blocked");
    assert_eq!(runtime::notice_kind(&[json!({"type": "team_package"}), json!({"type": "report"})]), "question");
    assert_eq!(runtime::notice_kind(&[json!({"type": "agent_thread"})]), "message");
}

#[test]
fn agent_notices_carry_the_identity_until_the_agent_is_deleted() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let id = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "Rodrigo", "avatar_text": "RD", "avatar_color": "#1F9D55", "avatar_url": "https://example.com/rodrigo.png"}), None, None).unwrap()["id"].as_str().unwrap().to_string();
    let db = cx.db().unwrap();
    let notice = runtime::agent_notice(&db, &id, &direct_id(&id), "Fatto".into(), "report").unwrap().unwrap();
    assert_eq!((notice.name.as_str(), notice.avatar_text.as_str(), notice.avatar_color.as_str(), notice.avatar_url.as_str()), ("Rodrigo", "RD", "#1F9D55", "https://example.com/rodrigo.png"));
    assert_eq!((notice.conversation_id, notice.body.as_str(), notice.kind.as_str(), notice.via), (direct_id(&id), "Fatto", "report", None));
    agents::delete(&cx, &Actor::User, &Grant::User, &id, None).unwrap();
    assert!(runtime::agent_notice(&db, &id, &direct_id(&id), "Fatto".into(), "message").unwrap().is_none());
}

#[test]
fn only_the_agent_the_user_spoke_to_notifies_the_end_of_delegated_work() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let ceo = create(&cx, "Rodrigo", None);
    let cto = create(&cx, "Kiba", Some(&ceo));
    let db = cx.db().unwrap();
    let (ceo_chat, cto_chat) = (direct_id(&ceo), direct_id(&cto));
    let turn = |agent: &str, chat: &str, from: Option<Provenance>| {
        if let Some(p) = from { messages::arrive(UID, chat, p); }
        messages::enter(UID, chat);
        db.read(|c| runtime::delegated(c, agent, messages::origin(UID, chat).as_deref())).unwrap()
    };
    assert!(!turn(&ceo, &ceo_chat, None), "the user writes to Rodrigo");
    let asked = Provenance::default().next(&ceo);
    assert!(turn(&cto, &cto_chat, Some(asked.clone())), "Kiba works on Rodrigo's delegation: no notice");
    assert!(!turn(&ceo, &ceo_chat, Some(asked.next(&cto))), "Rodrigo gets the report and answers the user");
    assert!(!turn(&ceo, &ceo_chat, Some(Provenance::default().next(&cto))), "Rodrigo has no boss: it always speaks to the user");
    assert!(!turn(&cto, &cto_chat, None), "the user writes to Kiba directly");
    assert!(!turn(&cto, &cto_chat, Some(Provenance::default().next(&cto).next(&ceo))), "an answer to Kiba's own question");
}

#[test]
fn following_the_registry_needs_the_user_and_gives_the_pm_tools() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let pm = create(&cx, "PM", None);
    let db = cx.db().unwrap();
    let names = |seat: &Seat| -> Vec<String> { tools::pm_tools(&db, Some(seat)).iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect() };
    assert!(names(&Seat::Agent(pm.clone())).is_empty(), "no PM tools before following the registry");
    let actor = model(&pm);
    let follow = json!({"conversation_id": crate::pm::FOLLOW});
    let from_agent = json!({"conversation_id": direct_id(&pm), "message_index": 0, "from_agent": "other"});
    assert_eq!(tools::follow(&db, &actor, &pm, &follow, Some(&from_agent)).unwrap_err(), "user_request_required");
    assert_eq!(tools::follow(&db, &actor, &pm, &follow, None).unwrap_err(), "user_request_required");
    let asked = json!({"conversation_id": direct_id(&pm), "message_index": 0});
    assert_eq!(tools::follow(&db, &actor, &pm, &json!({"conversation_id": "nope"}), Some(&asked)).unwrap_err(), "conversation_not_found");
    assert_eq!(tools::follow(&db, &actor, &pm, &follow, Some(&asked)).unwrap()["status"], "following");
    assert_eq!(names(&Seat::Agent(pm.clone())), ["find_sessions", "session_dossier", "set_timer", "search_chats", "chat_dossier"]);
    assert!(names(&Seat::Training(pm.clone())).is_empty() && names(&Seat::Team).is_empty(), "only the agent's own chats");

    // The registry is listed as the external sessions that need attention, with their tool.
    let t = super::now();
    db.write(|tx| crate::localdb::sql(tx.execute_batch(&format!("INSERT INTO ext_sessions(id, source, native_id, title, status, updated_at) VALUES
        ('codex:1', 'codex', '1', 'Checkout', 'bloccata_limite', {t}), ('claude:2', 'claude', '2', 'Docs', 'in_corso', {}),
        ('copilot:3', 'copilot', '3', 'Vecchia', 'interrotta', {}), ('codex:4', 'codex', '4', 'Fatta', 'conclusa', {t});", t - 1, t - 8 * 86_400_000)))).unwrap();
    let detail = db.read(|c| Ok(agents::detail(c, &pm))).unwrap().unwrap();
    assert_eq!(detail["follows"], json!([
        {"conversation_id": "codex:1", "title": "Checkout", "tool": "Codex", "state": "blocked", "external": true},
        {"conversation_id": "claude:2", "title": "Docs", "tool": "Claude Code", "state": "running", "external": true},
    ]));
    assert_eq!(agent(&cx, &pm)["follows"], 2);

    let journal = db.read(|c| c.query_row("SELECT actor, action, request_ref FROM agent_journal WHERE agent_id=?1 AND action='follow'", [&pm],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(2)?)))).unwrap();
    assert_eq!(journal, (format!("agent:{pm}"), asked.to_string()));
    assert_eq!(tools::follow(&db, &actor, &pm, &json!({"conversation_id": crate::pm::FOLLOW, "follow": false}), Some(&asked)).unwrap()["status"], "unfollowed");
    assert!(names(&Seat::Agent(pm.clone())).is_empty());
    assert_eq!(db.read(|c| Ok(agents::detail(c, &pm))).unwrap().unwrap()["follows"], json!([]));
}

#[test]
fn pm_timers_wait_for_a_paused_agent_and_die_with_a_deleted_one() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let pm = create(&cx, "PM", None);
    let db = cx.db().unwrap();
    let timer = |id: &str, agent: Option<&str>| crate::pm::PmTimer { id: id.into(), agent_id: agent.map(str::to_string), kind: crate::pm::WAIT.into(),
        session_id: "codex:1".into(), due_at: 10, payload: json!({"target": "wait"}) };
    for t in [timer("a", Some(&pm)), timer("user", None)] { crate::pm::store_timer(&db, &t, 1).unwrap(); }
    let due = |id: &str| db.read(|c| super::timers::due(c, 20)).unwrap().into_iter().find(|t| t.id == id);
    let count = || db.read(|c| c.query_row("SELECT count(*) FROM agent_timers", [], |r| r.get::<_, i64>(0))).unwrap();

    agents::set_state(&cx, &Actor::User, &Grant::User, &pm, "paused", None).unwrap();
    assert_eq!(super::timers::take_pm_timer(&db, &due("a").unwrap()).unwrap(), None);
    assert_eq!(count(), 2, "a paused agent keeps its timer for later");
    agents::set_state(&cx, &Actor::User, &Grant::User, &pm, "active", None).unwrap();
    assert_eq!(super::timers::take_pm_timer(&db, &due("a").unwrap()).unwrap(), Some(timer("a", Some(&pm))));
    assert_eq!(super::timers::take_pm_timer(&db, &due("user").unwrap()).unwrap(), Some(timer("user", None)));
    assert_eq!(count(), 0, "fired timers are removed before running, so they run once");

    crate::pm::store_timer(&db, &timer("b", Some(&pm)), 1).unwrap();
    agents::delete(&cx, &Actor::User, &Grant::User, &pm, None).unwrap();
    assert_eq!(count(), 0, "deleting the agent deletes its timers");
    crate::pm::store_timer(&db, &timer("c", Some("gone")), 1).unwrap();
    assert_eq!(super::timers::take_pm_timer(&db, &due("c").unwrap()).unwrap(), None);
    assert_eq!(count(), 0, "the timer of an unknown agent is dropped");
}

#[test]
fn checks_run_once_or_periodically_and_stop() {
    use super::checks::{cancel, done, failed, list, resume, schedule, take};
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Rodrigo", None);
    let (db, chat) = (cx.db().unwrap(), direct_id(&a));
    let asked = say(&cx, &chat, message("user", "Aggiornami ogni 5 minuti", None));
    let check = |args: Value| schedule(&db, &a, &chat, &args, Some(&asked));
    let id = |args: Value| check(args).unwrap()["check_id"].as_str().unwrap().to_string();
    let timer = |id: &str| db.read(|c| super::timers::due(c, i64::MAX)).unwrap().into_iter().find(|t| t.id == id);
    let run = |id: &str, busy: bool| take(&db, &timer(id).unwrap(), busy).unwrap();

    let relayed = json!({"conversation_id": chat, "message_index": 0, "from_agent": "other"});
    for request in [None, Some(&relayed)] {
        assert_eq!(schedule(&db, &a, &chat, &json!({"instruction": "x", "in_minutes": 5}), request).unwrap_err(), "user_request_required");
    }
    let chained = json!({"conversation_id": chat, "message_index": 0, "from_agent": a});
    let next = schedule(&db, &a, &chat, &json!({"instruction": "Prossimo video", "in_minutes": 9}), Some(&chained)).unwrap();
    cancel(&db, &a, &chat, &json!({"check_id": next["check_id"]})).unwrap();
    assert_eq!(check(json!({"instruction": "x"})).unwrap_err(), "in_minutes_required");
    assert_eq!(check(json!({"instruction": " ", "in_minutes": 5})).unwrap_err(), "instruction_required");
    assert_eq!(check(json!({"instruction": "x", "every_minutes": 0})).unwrap_err(), "invalid_every_minutes");
    assert_eq!(check(json!({"instruction": "x", "in_minutes": 5, "times": 2})).unwrap_err(), "times_needs_every_minutes");
    assert_eq!(check(json!({"instruction": "x", "at": "25:00"})).unwrap_err(), "invalid_at");
    assert_eq!(check(json!({"instruction": "x", "at": "13:30", "in_minutes": 5})).unwrap_err(), "at_or_in_minutes");
    assert_eq!(check(json!({"instruction": "x", "at": "13:30", "in_seconds": 30})).unwrap_err(), "at_or_in_minutes");
    assert_eq!(check(json!({"instruction": "x", "in_seconds": 0})).unwrap_err(), "invalid_in_seconds");
    assert_eq!(check(json!({"instruction": "x", "in_minutes": 1440, "in_seconds": 1})).unwrap_err(), "invalid_in_seconds");
    let before = super::now();
    let soon = check(json!({"instruction": "Fine del video?", "in_minutes": 1, "in_seconds": 30})).unwrap();
    assert!((90_000..92_000).contains(&(soon["first_at"].as_i64().unwrap() - before)), "a minute and a half");
    cancel(&db, &a, &chat, &json!({"check_id": soon["check_id"]})).unwrap();
    let timed = check(json!({"instruction": "Update generale", "at": "13:30"})).unwrap();
    assert!(timed["first_local"].as_str().unwrap().ends_with(" 13:30:00"));
    cancel(&db, &a, &chat, &json!({"check_id": timed["check_id"]})).unwrap();

    let once = id(json!({"instruction": "Com'è la build?", "in_minutes": 30}));
    assert_eq!(timer(&once).unwrap().spec, "once");
    assert_eq!(run(&once, true), None);
    assert!(timer(&once).is_some(), "a busy chat delays a one-shot check");
    let (to, text) = run(&once, false).unwrap();
    assert_eq!(to, chat);
    assert!(text.contains("Com'è la build?") && text.contains(&once) && !text.contains("cancel_check"));
    assert!(timer(&once).is_some(), "the check stays until its run is really in the chat");
    assert_eq!(run(&once, false), None, "a hand-off still on its way is never handed over twice");
    assert_eq!(resume(&db).unwrap(), 1, "a restart picks up a hand-off that was in flight");
    assert!(run(&once, false).is_some(), "and hands it over again");
    failed(&db, &once, "chat_busy").unwrap();
    assert_eq!(list(&db, &a, &chat).unwrap()["checks"][0]["last_error"], "chat_busy");
    assert!(run(&once, false).unwrap().1.contains("Com'è la build?"), "a hand-off that failed is tried again");
    done(&db, &once).unwrap();
    assert!(timer(&once).is_none(), "a one-shot check runs once, and goes away once its run arrived");

    let late = id(json!({"instruction": "Ancora lì?", "in_minutes": 30}));
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_timers SET next_run_at=?2 WHERE id=?1",
        rusqlite::params![late, super::now() - 20 * 60_000]))).unwrap();
    assert!(run(&late, false).unwrap().1.contains("in ritardo di 20 min"), "a check the computer slept through says so");
    done(&db, &late).unwrap();

    let every = id(json!({"instruction": "Stato delle chat?", "every_minutes": 5, "times": 2}));
    assert_eq!(timer(&every).unwrap().spec, "every:5");
    agents::set_state(&cx, &Actor::User, &Grant::User, &a, "paused", None).unwrap();
    assert_eq!(run(&every, false), None);
    agents::set_state(&cx, &Actor::User, &Grant::User, &a, "active", None).unwrap();
    assert!(timer(&every).is_some(), "a paused agent skips the round, the check stays");
    assert!(run(&every, false).unwrap().1.contains("1/2 · ogni 5 min"));
    assert_eq!(timer(&every).unwrap().payload["runs"], 1);
    assert!(run(&every, false).unwrap().1.contains("È l'ultimo"));
    done(&db, &every).unwrap();
    assert!(timer(&every).is_none(), "a periodic check stops after its runs");

    let open = id(json!({"instruction": "Stato?", "every_minutes": 5}));
    assert!(run(&open, false).unwrap().1.contains("cancel_check"));
    let mut payload = timer(&open).unwrap().payload;
    payload["until"] = json!(1);
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_timers SET payload=?2 WHERE id=?1", [&open, &payload.to_string()]))).unwrap();
    assert_eq!(run(&open, false), None);
    assert!(timer(&open).is_none(), "a periodic check stops after its span");

    let ids: Vec<String> = (0..5).map(|_| id(json!({"instruction": "x", "every_minutes": 5}))).collect();
    assert_eq!(check(json!({"instruction": "x", "in_minutes": 5})).unwrap_err(), "too_many_checks");
    assert_eq!(cancel(&db, &a, &chat, &json!({"check_id": "nope"})).unwrap_err(), "check_not_found");
    assert_eq!(cancel(&db, &a, &chat, &json!({"check_id": ids[0]})).unwrap(), json!({"cancelled": 1}));
    let elsewhere = schedule(&db, &a, "other", &json!({"instruction": "x", "in_minutes": 5}), Some(&asked)).unwrap()["check_id"].as_str().unwrap().to_string();
    assert_eq!(cancel(&db, &a, &chat, &json!({})).unwrap(), json!({"cancelled": 4}), "without an id only this chat's checks stop");
    assert_eq!(run(&elsewhere, false), None);
    assert!(timer(&elsewhere).is_some(), "a chat missing for a round does not lose the check");
    assert_eq!(run(&elsewhere, false), None);
    assert_eq!(run(&elsewhere, false), None);
    assert!(timer(&elsewhere).is_none(), "a chat the agent does not act in drops the check after a few rounds");
    let stale = schedule(&db, &a, "other", &json!({"instruction": "x", "in_minutes": 5}), Some(&asked)).unwrap()["check_id"].as_str().unwrap().to_string();
    let listed = list(&db, &a, &chat).unwrap();
    assert_eq!(listed["count"], 1, "listing the checks drops none of them, whatever their chat looks like now");
    assert_eq!(listed["checks"][0]["chat_unavailable"], json!(true), "a chat the agent does not act in is reported, not acted upon");
    assert!(timer(&stale).is_some(), "only the scheduler drops a check, after a few rounds");
    for _ in 0..3 { assert_eq!(run(&stale, false), None); }
    assert!(timer(&stale).is_none(), "and then the quota is free again");
    let log = list(&db, &a, &chat).unwrap()["recent_events"].as_array().unwrap().clone();
    let last = log.last().unwrap();
    assert_eq!(last["event"], "dropped", "every drop is written down for the agent to see");
    assert_eq!(last["detail"]["reason"], "chat_unavailable");
    assert!(log.iter().any(|e| e["event"] == json!("scheduled") && e["detail"]["check_id"] == json!(stale)),
        "and so is every check scheduled: a check with no such event was never scheduled");

    let gone = schedule(&db, "gone", &chat, &json!({"instruction": "x", "in_minutes": 5}), Some(&asked)).unwrap()["check_id"].as_str().unwrap().to_string();
    assert_eq!(run(&gone, false), None);
    assert!(timer(&gone).is_none(), "the check of a deleted agent is dropped");
    let last = id(json!({"instruction": "x", "in_minutes": 5}));
    agents::delete(&cx, &Actor::User, &Grant::User, &a, None).unwrap();
    assert!(timer(&last).is_none(), "deleting the agent deletes its checks");
}

#[test]
fn the_watchdog_wakes_the_agent_only_when_no_check_is_left() {
    use super::checks::{cancel, done, list, schedule, take, take_guard, GUARD_KIND};
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Rodrigo", None);
    let (db, chat) = (cx.db().unwrap(), direct_id(&a));
    let asked = say(&cx, &chat, message("user", "Guarda i video uno dopo l'altro e dimmi quando sono finiti", None));
    let chained = json!({"conversation_id": chat, "message_index": 0, "from_agent": a});
    let plan = |args: Value, by: &Value| schedule(&db, &a, &chat, &args, Some(by)).unwrap()["check_id"].as_str().unwrap().to_string();
    let timers = |kind: &str| db.read(|c| super::timers::due(c, i64::MAX)).unwrap().into_iter().filter(|t| t.kind == kind).collect::<Vec<_>>();
    let guard = || timers(GUARD_KIND).into_iter().next();
    let checks = || timers(super::checks::KIND);
    let run = |id: &str| { let t = checks().into_iter().find(|t| t.id == id).unwrap(); assert!(take(&db, &t, false).unwrap().is_some()); done(&db, id).unwrap(); };
    // The watchdog waits out the quiet after a run; the test does not.
    let quiet_over = || {
        let g = guard().unwrap();
        let mut payload = g.payload.clone();
        payload["last_run_at"] = json!(super::now() - 10 * 60_000);
        db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_timers SET payload=?2 WHERE id=?1", [&g.id, &payload.to_string()]))).unwrap();
        guard().unwrap()
    };

    // A single check the user asked for: nothing to carry on, so no watchdog and no extra turn.
    let plain = plan(json!({"instruction": "Com'è la build?", "in_minutes": 30}), &asked);
    assert!(guard().is_none(), "a single check the user asked for arms no watchdog");
    run(&plain);
    assert!(guard().is_none() && checks().is_empty(), "and none appears once it has run");

    // A chain: the agent scheduled this one inside its own run.
    let link = plan(json!({"instruction": "Fine del video?", "in_minutes": 30}), &chained);
    assert!(guard().is_some(), "a link the agent scheduled is watched");
    assert_eq!(list(&db, &a, &chat).unwrap()["watchdog_armed"], true);
    let armed = guard().unwrap().next_run_at - super::now();
    assert!(armed > 0 && armed <= 2 * 60_000 + 1_000, "the first look comes two minutes after the run, not ten: {armed} ms");
    assert_eq!(take_guard(&db, &quiet_over(), false).unwrap(), None, "a round with a check pending wakes nobody");
    assert!(guard().is_some(), "and it keeps looking");
    run(&link);
    assert!(checks().is_empty(), "no check is pending now");
    assert_eq!(take_guard(&db, &guard().unwrap(), false).unwrap(), None, "the quiet right after a run is not a broken chain");
    assert_eq!(take_guard(&db, &quiet_over(), true).unwrap(), None, "a chat that is working is not a broken chain either");
    let (to, text) = take_guard(&db, &quiet_over(), false).unwrap().unwrap();
    assert_eq!(to, chat);
    assert!(text.contains("si è interrotta") && text.contains("una volta sola") && text.contains("schedule_check"));
    done(&db, &guard().unwrap().id).unwrap();
    assert!(guard().is_none(), "the watchdog is consumed: one warning, never a loop");

    // A periodic check is watched while it lives and disarms the watchdog when it ends as asked.
    let every = plan(json!({"instruction": "Stato?", "every_minutes": 5, "times": 1}), &asked);
    assert!(guard().is_some(), "a periodic check is watched");
    assert_eq!(take_guard(&db, &quiet_over(), false).unwrap(), None);
    run(&every);
    assert_eq!(take_guard(&db, &quiet_over(), false).unwrap(), None, "a periodic check that reached its end wakes nobody");
    assert!(guard().is_none(), "the watchdog leaves on its own");

    // Stopping the checks stops the watchdog: the user asked for quiet.
    let last = plan(json!({"instruction": "Fine del video?", "in_minutes": 9}), &chained);
    assert!(guard().is_some());
    assert_eq!(cancel(&db, &a, &chat, &json!({"check_id": last})).unwrap(), json!({"cancelled": 1}));
    assert!(guard().is_none(), "stopping the last check of a chat stops its watchdog");

    // The watchdog of a chat looks only at that chat: work the agent has elsewhere is not this chain
    // carrying on, and what the watchdog had to do is written down for the agent to read.
    let here = plan(json!({"instruction": "Fine del video?", "in_minutes": 9}), &chained);
    run(&here);
    let far = schedule(&db, &a, "altrove", &json!({"instruction": "x", "in_minutes": 30}), Some(&asked)).unwrap()["check_id"].as_str().unwrap().to_string();
    assert_eq!(take_guard(&db, &quiet_over(), false).unwrap().map(|(to, _)| to), Some(chat.clone()),
        "a check in another chat does not stand in for the broken chain of this one");
    let log = list(&db, &a, &chat).unwrap()["recent_events"].as_array().unwrap().clone();
    assert_eq!(log.last().unwrap()["event"], "chain_broken");
    assert!(log.iter().any(|e| e["event"] == json!("ran") && e["detail"]["check_id"] == json!(here)),
        "every run is written down too, so a chain that stopped can be read back");
    cancel(&db, &a, "altrove", &json!({"check_id": far})).unwrap();
}

// §12 — `@` mentions.

#[test]
fn mentions_are_validated_and_deduplicated() {
    use crate::llm::{parse_mentions, MAX_MENTIONS};
    assert!(parse_mentions(None).unwrap().is_empty());
    assert!(parse_mentions(Some(Value::Null)).unwrap().is_empty());
    let parsed = parse_mentions(Some(json!([{"kind": "agent", "agent_id": "a_1"}, {"kind": "agent", "agent_id": " a_1 "}, {"kind": "agent", "agent_id": "a-2"}]))).unwrap();
    assert_eq!(parsed.iter().map(|m| m.agent_id.as_str()).collect::<Vec<_>>(), ["a_1", "a-2"]);
    assert_eq!(parse_mentions(Some(json!([{"kind": "agent", "agent_id": "a/../b"}]))).unwrap_err(), "invalid_mentions");
    assert_eq!(parse_mentions(Some(json!([{"kind": "file", "agent_id": "a"}]))).unwrap_err(), "invalid_mentions");
    assert_eq!(parse_mentions(Some(json!("a_1"))).unwrap_err(), "invalid_mentions");
    let many: Vec<Value> = (0..=MAX_MENTIONS).map(|i| json!({"kind": "agent", "agent_id": format!("a_{i}")})).collect();
    assert_eq!(parse_mentions(Some(json!(many))).unwrap_err(), "too_many_mentions");
    // `#` projects: validated on their own id, counted apart from agents.
    let mixed = parse_mentions(Some(json!([{"kind": "project", "project_id": "p_1"}, {"kind": "agent", "agent_id": "p_1"}, {"kind": "project", "project_id": "p_1"}]))).unwrap();
    assert_eq!(mixed, [crate::llm::Mention::project("p_1"), crate::llm::Mention::agent("p_1")]);
    assert_eq!(parse_mentions(Some(json!([{"kind": "project", "agent_id": "a"}]))).unwrap_err(), "invalid_mentions");
    let projects: Vec<Value> = (0..=crate::llm::MAX_PROJECT_MENTIONS).map(|i| json!({"kind": "project", "project_id": format!("p_{i}")})).collect();
    assert_eq!(parse_mentions(Some(json!(projects))).unwrap_err(), "too_many_mentions");
}

#[test]
fn mentions_round_trip_and_unknown_kinds_are_dropped() {
    let mut m = message("user", "@Ada ciao", None);
    assert!(serde_json::to_value(&m).unwrap().get("mentions").is_none());
    m.mentions = crate::llm::parse_mentions(Some(json!([{"kind": "agent", "agent_id": "a_1"}]))).unwrap();
    let stored = serde_json::to_value(&m).unwrap();
    assert_eq!(stored["mentions"], json!([{"kind": "agent", "agent_id": "a_1"}]));
    let mut newer = stored.clone();
    newer["mentions"] = json!([{"kind": "team", "agent_id": "t"}, {"kind": "project", "agent_id": "a_1"}, {"kind": "agent", "agent_id": "a_1"}]);
    let read: ChatMessage = serde_json::from_value(newer).unwrap();
    assert_eq!(read.mentions, m.mentions);
    m.mentions.push(crate::llm::Mention::project("p_1"));
    assert_eq!(serde_json::to_value(&m).unwrap()["mentions"][1], json!({"kind": "project", "project_id": "p_1"}));
    let mut broken = stored;
    broken["mentions"] = json!("x");
    assert!(serde_json::from_value::<ChatMessage>(broken).unwrap().mentions.is_empty());
}

#[test]
fn mention_reach_follows_state_budget_and_deletion() {
    use super::mentions::{identity, reach, Reach};
    let s = store();
    let cx = Ctx::new(&s, UID);
    let made = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "Ada", "budget": {"daily_tokens": 100}}), None, None).unwrap();
    let ada = made["id"].as_str().unwrap().to_string();
    let bea = create(&cx, "Bea", None);
    let db = cx.db().unwrap();
    assert_eq!(reach(&db, &ada).unwrap(), Reach::Ready);
    db.write(|tx| runtime::record_usage(tx, &ada, 150, 0.0)).unwrap();
    assert_eq!(reach(&db, &ada).unwrap(), Reach::Blocked);
    agents::set_state(&cx, &Actor::User, &Grant::User, &bea, "paused", None).unwrap();
    assert_eq!(reach(&db, &bea).unwrap(), Reach::Paused);
    agents::delete(&cx, &Actor::User, &Grant::User, &bea, None).unwrap();
    assert_eq!(reach(&db, &bea).unwrap(), Reach::Deleted);
    assert_eq!(reach(&db, "a_missing").unwrap(), Reach::Deleted);
    // A deleted agent's card still says who was mentioned.
    assert_eq!(identity(&db, &bea).unwrap().unwrap().name, "Bea");
    assert!(identity(&db, "a_missing").unwrap().is_none());
}

#[test]
fn mention_answers_hand_off_with_the_marker() {
    use super::mentions::{split_hand_off, HAND_OFF};
    assert_eq!(split_hand_off("Fatto.  "), ("Fatto.".to_string(), false));
    assert_eq!(split_hand_off(&format!("Preparo il report.\n{HAND_OFF}")), ("Preparo il report.".to_string(), true));
    assert_eq!(split_hand_off(&format!("Ci penso io {HAND_OFF}.")), ("Ci penso io".to_string(), true));
    assert_eq!(split_hand_off(HAND_OFF), (String::new(), true));
    assert_eq!(split_hand_off(&format!("{HAND_OFF} poi altro")).1, false);
}

#[test]
fn mention_excerpt_is_recent_bounded_and_skips_the_request() {
    use super::mentions::{excerpt, prompt};
    let mut history: Vec<ChatMessage> = (0..20).map(|i| message(if i % 2 == 0 { "user" } else { "assistant" }, &format!("m{i}"), None)).collect();
    history.insert(5, message("tool", "segreto", None));
    history.push(message("user", "@Ada richiesta", None));
    let text = excerpt(&history);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 12);
    assert_eq!(lines[0], "Utente: m8");
    assert_eq!(lines[11], "Assistente: m19");
    assert!(!text.contains("richiesta") && !text.contains("segreto"));
    let long = vec![message("user", &"x".repeat(9000), None), message("assistant", &"y".repeat(9000), None), message("user", "@Ada", None)];
    let clipped = excerpt(&long);
    assert!(clipped.chars().count() <= 6000 + 20);
    assert!(clipped.starts_with("Assistente: yyy") && clipped.ends_with('…'));
    assert!(excerpt(&[message("user", "@Ada", None)]).is_empty());
    let asked = prompt("Utente: ciao", "@Ada riassumi", &[("Bea".into(), "fatto".into())]);
    assert!(asked.contains("Utente: ciao") && asked.ends_with("- Bea: fatto") && asked.contains("@Ada riassumi"));
}

#[test]
fn mention_card_has_the_contract_shape() {
    use super::mentions::{card, Identity};
    let who = Identity { name: "Ada".into(), role: "Analista".into(), avatar_text: "AD".into(), avatar_color: "#5b8def".into() };
    let shown = card("a_1", &who, "answered", "Ciao", None);
    assert_eq!(shown, json!({"type": "agent_reply", "id": "mention:a_1", "agent_id": "a_1", "name": "Ada", "role": "Analista", "avatar_text": "AD",
        "avatar_color": "#5b8def", "status": "answered", "text": "Ciao", "conversation_id": direct_id("a_1")}));
    assert_eq!(card("a_1", &who, "failed", "", Some("no_api_key"))["error"], "no_api_key");
    assert_eq!(tools::card_event(&shown)["id"], "mention:a_1");
}

fn project(id: &str, name: &str, chats: Vec<crate::data::Conversation>) -> crate::data::Project {
    crate::data::Project { id: id.into(), name: name.into(), source_folders: vec![], folders_by_device: Default::default(), repo_origins: vec![], conversations: chats }
}

fn chat(id: &str, agent: Option<&str>) -> crate::data::Conversation {
    let mut chat = crate::data::Conversation::new(id, "Fix");
    chat.agent_id = agent.map(str::to_string);
    chat
}

#[test]
fn a_project_chat_is_handed_to_one_mentioned_agent() {
    use super::assign::{candidate, followed};
    use crate::llm::Mention;
    let tree = crate::data::ChatData {
        projects: vec![project("p", "Centro cinofilo", vec![chat("c", None), chat("f", Some("a")), chat(&direct_id("a"), Some("a"))]),
            project("q", " centro CINOFILO ", vec![])],
        conversations: vec![chat("free", None)],
    };
    let m = |a: &str| Mention::agent(a);
    assert_eq!(candidate(&tree, "c", &[m("a")]).as_deref(), Some("a"));
    assert_eq!(candidate(&tree, "c", &[m("a"), m("a")]).as_deref(), Some("a"));
    assert_eq!(candidate(&tree, "c", &[m("a"), m("b")]), None);
    assert_eq!(candidate(&tree, "c", &[Mention::project("q"), m("a")]).as_deref(), Some("a"), "a tagged project is not an agent");
    assert_eq!(candidate(&tree, "c", &[Mention::project("q")]), None);
    assert_eq!(candidate(&tree, "free", &[m("a")]), None);
    assert_eq!(candidate(&tree, "f", &[m("b")]), None);
    assert_eq!((followed(&tree, "f").as_deref(), followed(&tree, "c"), followed(&tree, &direct_id("a"))), (Some("a"), None, None));
    assert_eq!(tools::find_project(&tree, " q ").unwrap(), "q");
    assert_eq!(tools::find_project(&tree, "centro cinofilo").unwrap_err(), "project_ambiguous");
    assert_eq!(tools::find_project(&tree, "Altro").unwrap_err(), "project_not_found");
    let mut tree = tree;
    assert!(tools::add_project(&mut tree, "n", "centro cinofilo", "C:/x", "d").is_err(), "a duplicate name would make the project ambiguous");
    tools::add_project(&mut tree, "n", "Corso video", "C:/x", "d").unwrap();
    assert_eq!(tools::find_project(&tree, "corso video").unwrap(), "n");
    assert_eq!((&tree.projects[2].source_folders, &tree.projects[2].folders_by_device["d"]), (&vec!["C:/x".to_string()], &vec!["C:/x".to_string()]));
}

#[test]
fn review_verdict_and_pending_summary() {
    use super::review::{forget, request, take, verdict};
    assert_eq!(verdict("APPROVATO\nHo controllato i test."), (Some(true), "Ho controllato i test.".into()));
    assert_eq!(verdict("**Da rivedere**: manca il caso vuoto\nPoi riprova."), (Some(false), "manca il caso vuoto\nPoi riprova.".into()));
    assert_eq!(verdict("Approved."), (Some(true), String::new()));
    assert_eq!(verdict("Mi sembra ok"), (None, "Mi sembra ok".into()));
    request("review-owner", "chat", "a", "Fix fatto");
    assert_eq!(take("review-owner", "chat", "b"), None);
    assert_eq!(take("review-owner", "chat", "a").as_deref(), Some("Fix fatto"));
    assert_eq!(take("review-owner", "chat", "a"), None);
    request("review-owner", "chat", "a", "Di nuovo");
    forget("review-owner", "chat");
    assert_eq!(take("review-owner", "chat", "a"), None);
}

#[test]
fn tasks_close_in_the_chat_where_they_run() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let boss = create(&cx, "Boss", None);
    let report = create(&cx, "Report", Some(&boss));
    let db = cx.db().unwrap();
    db.write(|tx| {
        tx.execute("INSERT INTO agent_tasks(id,agent_id,from_agent,title,state,kind,conversation_id,created_at,updated_at) VALUES
            ('direct',?1,?2,'A','running','delegate',NULL,1,1),('project',?1,?2,'B','running','delegate','pc',1,1)", rusqlite::params![report, boss]).unwrap();
        Ok(())
    }).unwrap();
    let state = |id: &str| db.read(|c| Ok(c.query_row("SELECT state FROM agent_tasks WHERE id=?1", [id], |r| r.get::<_, String>(0)).unwrap())).unwrap();
    let sent = db.write(|tx| messages::close_tasks(tx, &report, &direct_id(&report), "done", "Fatto")).unwrap();
    assert_eq!((sent.len(), state("direct"), state("project")), (1, "done".to_string(), "running".to_string()));
    let sent = db.write(|tx| messages::close_tasks(tx, &report, "pc", "cancelled", "")).unwrap();
    assert_eq!((sent.len(), state("project")), (1, "cancelled".to_string()));
    assert!(sent[0].text.contains("non completato"));
}

#[test]
fn task_board_groups_delegations_without_automatically_accepting_delivery() {
    use super::tasks;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let boss = create(&cx, "Responsabile", None);
    let report = create(&cx, "Sviluppo", Some(&boss));
    let db = cx.db().unwrap();
    let chat = direct_id(&boss);
    let source = say(&cx, &chat, message("user", "Correggi le notifiche", None));
    let root = db.write(|tx| tasks::ensure(tx, &boss, &chat, &source, "Correggi le notifiche", None)).unwrap().unwrap();
    let plan = crate::plan::apply(&[], &json!({"items":[{"id":"verify","title":"Verificare il risultato","status":"in_progress"}]})).unwrap().0;
    db.write(|tx| tasks::set_plan(tx, &boss, &chat, &plan)).unwrap();
    let (_, child) = messages::delegate(&cx, &boss, &report, "Collega le notifiche native", &Provenance::default(), Some(&source)).unwrap();
    let child_id = child["id"].as_str().unwrap();
    let child_chat = direct_id(&report);
    let turn = AgentTurn::start(db.clone(), None, UID, &child_chat, false).unwrap().unwrap();
    let live = HashSet::from([chat.clone(), child_chat.clone()]);
    let board = || db.read(|c| Ok(tasks::list(c, &live))).unwrap().unwrap();
    assert_eq!(board().len(), 1, "one objective, not one board card per delegated step");
    assert_eq!(board()[0]["children"][0]["id"], child_id);
    assert_eq!(board()[0]["performer_id"], child_id);
    db.write(|tx| messages::close_tasks(tx, &boss, &chat, "done", "Ho delegato il lavoro")).unwrap();
    assert_eq!(board()[0]["stage"], "active", "delegation is not delivery");
    assert_eq!(board()[0]["activity"]["reason"], "delegation");
    runtime::wait_activity(&db, &child_chat, Some("question")).unwrap();
    assert_eq!(board()[0]["children"][0]["activity"]["kind"], "waiting");
    assert_eq!(board()[0]["needs_input"], true);
    runtime::wait_activity(&db, &child_chat, None).unwrap();
    turn.finish(&Usage::default(), "Notifiche collegate");
    let done = crate::plan::apply(&plan, &json!({"items":[{"id":"verify","status":"done"}]})).unwrap().0;
    db.write(|tx| { tasks::set_plan(tx, &boss, &chat, &done)?; messages::close_tasks(tx, &boss, &chat, "done", "Risultato verificato") }).unwrap();
    assert_eq!(board()[0]["stage"], "review");
    assert_eq!(board()[0]["children"][0]["activity"]["kind"], "idle");
    let revision = board()[0]["revision"].as_i64().unwrap();
    assert_eq!(db.write(|tx| tasks::complete(tx, &model(&boss), &root, revision)).err().as_deref(), Some("user_decision_required"));
    assert_eq!(db.write(|tx| tasks::complete(tx, &Actor::User, &root, revision - 1)).err().as_deref(), Some("task_revision_conflict"));
    db.write(|tx| tasks::complete(tx, &Actor::User, &root, revision)).unwrap();
    assert_eq!(board()[0]["stage"], "done");
    let detail = db.read(|c| Ok(tasks::detail(c, &root, &live))).unwrap().unwrap();
    assert_eq!(detail["result"], "Risultato verificato");
    assert_eq!(detail["events"].as_array().unwrap().last().unwrap()["kind"], "accepted");
}

#[test]
fn project_chat_cleanup_is_explicit_scoped_and_revision_checked() {
    use super::project_chats;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Responsabile", None);
    s.edit_tree(UID, |tree| {
        tree.projects.push(project("p", "Progetto", vec![chat("one", Some(&a)), chat("two", Some(&a))]));
        tree.projects.push(project("other", "Altro", vec![chat("outside", None)]));
        Ok(())
    }).unwrap();
    say(&cx, "one", message("user", "Contenuto da conservare fino alla conferma", None));
    let db = cx.db().unwrap();
    let args = json!({"project":"Progetto","conversation_ids":["one","two"]});
    let empty = HashSet::new();
    let preview = |args: &Value, live: &HashSet<String>| db.read(|c| Ok(project_chats::preview(c, &direct_id(&a), args, live))).unwrap();
    let selected = preview(&args, &empty).unwrap();
    assert!(preview(&json!({"project":"p","conversation_ids":[]}), &empty).is_err());
    assert!(preview(&json!({"project":"p","conversation_ids":["outside"]}), &empty).is_err());
    assert!(preview(&args, &HashSet::from(["two".into()])).is_err());
    assert!(db.read(|c| Ok(project_chats::preview(c, "one", &args, &empty))).unwrap().is_err());
    let listed = db.read(|c| Ok(project_chats::list(c, &json!({"project":"p"}), &empty))).unwrap().unwrap();
    assert_eq!(listed["total"], 2);
    assert_eq!(listed["archive_supported"], false);
    s.edit_conversation(UID, "two", |chat| chat.title = "Rinominata mentre chiede conferma".into()).unwrap();
    assert_eq!(db.write(|tx| project_chats::remove(tx, &direct_id(&a), &selected, &empty)).unwrap_err(), "conversation_changed");
    assert_eq!(s.load_conversation(UID, "one").unwrap().messages.len(), 1, "no partial deletion");
    let selected = preview(&args, &empty).unwrap();
    say(&cx, "one", message("user", "Un nuovo messaggio invalida la selezione approvata", None));
    assert_eq!(db.write(|tx| project_chats::remove(tx, &direct_id(&a), &selected, &empty)).unwrap_err(), "conversation_changed");
    let selected = preview(&args, &empty).unwrap();
    db.write(|tx| project_chats::remove(tx, &direct_id(&a), &selected, &empty)).unwrap();
    assert!(s.load_conversation(UID, "one").is_err());
    assert!(s.load_conversation(UID, "two").is_err());
    assert!(s.load_conversation(UID, "outside").is_ok());
    assert!(s.load_conversation(UID, &direct_id(&a)).is_ok());
    assert_eq!(db.read(|c| c.query_row("SELECT count(*) FROM messages WHERE conversation_id IN ('one','two')", [], |r| r.get::<_, i64>(0))).unwrap(), 0);
    assert_eq!(db.read(|c| c.query_row("SELECT count(*) FROM outbox WHERE key IN ('conversation:one','conversation:two')", [], |r| r.get::<_, i64>(0))).unwrap(), 2);
}

#[test]
fn task_plans_and_waits_are_scoped_to_the_task_not_the_agent() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let boss = create(&cx, "Responsabile", None);
    let a = create(&cx, "Sviluppo", Some(&boss));
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    s.edit_tree(UID, |tree| { tree.projects.push(project("p", "Progetto", vec![chat("pc", Some(&a))])); Ok(()) }).unwrap();
    let source = say(&cx, &direct, message("user", "Obiettivo diretto", None));
    let source2 = say(&cx, "pc", message("user", "Obiettivo progetto", None));
    let first = db.write(|tx| tasks::ensure(tx, &a, &direct, &source, "Obiettivo diretto", None)).unwrap().unwrap();
    let second = db.write(|tx| tasks::ensure(tx, &a, "pc", &source2, "Obiettivo progetto", None)).unwrap().unwrap();
    let plan = crate::plan::apply(&[], &json!({"items":[{"id":"read","title":"Leggere","status":"done"},{"id":"write","title":"Scrivere","status":"in_progress"}]})).unwrap().0;
    db.write(|tx| tasks::set_plan(tx, &a, &direct, &plan)).unwrap();
    runtime::set_activity(&db, &a, json!({"kind":"working","conversation_id":"pc"})).unwrap();
    runtime::wait_activity(&db, &direct, Some("approval")).unwrap();
    let one = db.read(|c| Ok(tasks::get(c, &first))).unwrap().unwrap();
    let two = db.read(|c| Ok(tasks::get(c, &second))).unwrap().unwrap();
    assert_eq!(one.plan, plan);
    assert_eq!(one.activity["reason"], "approval", "another chat's agent activity must not hide this wait");
    assert!(two.plan.is_empty());
    assert_eq!(two.activity["kind"], "working");
    let (_, third) = messages::delegate(&cx, &boss, &a, "Altro obiettivo", &Provenance::default(), None).unwrap();
    let third_id = third["id"].as_str().unwrap();
    db.write(|tx| { tasks::activate(tx, third_id)?; tasks::set_plan(tx, &a, &direct, &[]) }).unwrap();
    assert_eq!(db.read(|c| Ok(tasks::get(c, &first))).unwrap().unwrap().plan, plan, "an ambiguous shared plan is not copied");
    assert!(db.read(|c| Ok(tasks::get(c, third_id))).unwrap().unwrap().plan.is_empty());
    let board = db.read(|c| Ok(tasks::list(c, &Default::default()))).unwrap().unwrap();
    assert!(board.iter().all(|t| t["activity"]["kind"] != "working"), "a persisted working snapshot without a live turn must not spin");
}

#[test]
fn a_failed_attempt_waits_for_the_user_and_a_new_one_keeps_it_as_evidence() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let boss = create(&cx, "Responsabile", None);
    let report = create(&cx, "Sviluppo", Some(&boss));
    let db = cx.db().unwrap();
    let chat = direct_id(&boss);
    let source = say(&cx, &chat, message("user", "Correggi il problema", None));
    let root = db.write(|tx| tasks::ensure(tx, &boss, &chat, &source, "Correggi il problema", None)).unwrap().unwrap();
    let (_, child) = messages::delegate(&cx, &boss, &report, "Riproduci il problema", &Provenance::default(), Some(&source)).unwrap();
    let child_id = child["id"].as_str().unwrap();
    db.write(|tx| { tasks::fail_chat(tx, &direct_id(&report), "model_not_found")?; messages::close_tasks(tx, &boss, &chat, "done", "Non ho finito") }).unwrap();
    let current = || db.read(|c| Ok(tasks::get(c, &root))).unwrap().unwrap();
    let shown = || db.read(|c| Ok(tasks::list(c, &Default::default()))).unwrap().unwrap().remove(0);
    assert_eq!(current().state, "running");
    assert_eq!((shown()["stage"].as_str(), shown()["needs_input"].clone(), shown()["activity"]["reason"].clone()), (Some("review"), json!(true), json!("error")));
    let revision = current().revision;
    assert_eq!(db.write(|tx| tasks::complete(tx, &Actor::User, &root, revision)).err().as_deref(), Some("task_not_delivered"), "an error is never completed");
    // The user answers in the chat: the same objective tries again.
    db.write(|tx| { tasks::start(tx, &boss, &chat, true)?; messages::close_tasks(tx, &boss, &chat, "done", "Corretto anche il caso segnalato") }).unwrap();
    assert_eq!((current().state.as_str(), current().review.as_str()), ("done", "pending"));
    let previous = db.read(|c| Ok(tasks::get(c, child_id))).unwrap().unwrap();
    assert_eq!((previous.state.as_str(), previous.review.as_str()), ("failed", "superseded"));
    let revision = current().revision;
    db.write(|tx| tasks::complete(tx, &Actor::User, &root, revision)).unwrap();
    let board = db.read(|c| Ok(tasks::list(c, &Default::default()))).unwrap().unwrap();
    assert_eq!((board[0]["stage"].clone(), board[0]["needs_input"].clone(), board[0]["children"][0]["state"].clone()), (json!("done"), json!(false), json!("failed")));
}

#[test]
fn task_move_keeps_the_objective_and_source_and_closes_only_in_its_project() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Sviluppo", None);
    s.edit_tree(UID, |tree| { tree.projects.push(project("p", "Progetto", vec![chat("pc", Some(&a))])); Ok(()) }).unwrap();
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    let source = say(&cx, &direct, message("user", "Lavora nel progetto", None));
    let id = db.write(|tx| {
        let id = tasks::ensure(tx, &a, &direct, &source, "Lavora nel progetto", Some("Correggere il salvataggio"))?.unwrap();
        tasks::move_to_project(tx, &a, &direct, "pc", "p")?;
        Ok(id)
    }).unwrap();
    assert!(db.write(|tx| tasks::ensure(tx, &a, &direct, &source, "Lavora nel progetto", None)).unwrap().is_none());
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Lavoro spostato")).unwrap();
    let task = db.read(|c| Ok(tasks::get(c, &id))).unwrap().unwrap();
    assert_eq!(task.state, "running");
    assert_eq!(task.source_ref, source);
    db.write(|tx| messages::close_tasks(tx, &a, "pc", "cancelled", "Interrotto")).unwrap();
    let shown = db.read(|c| Ok(tasks::detail(c, &id, &Default::default()))).unwrap().unwrap();
    assert_eq!(shown["state"], "cancelled");
    assert_eq!(shown["stage"], "review", "a cancelled objective waits for the user but can never be completed");
    assert_eq!(shown["project_name"], "Progetto");
    assert_eq!(shown["needs_input"], true);
}

#[test]
fn task_titles_stay_short_and_the_estimate_is_filled_in_once() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Sviluppo", None);
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    let long = format!("{}\nseconda riga", "parola ".repeat(30));
    assert_eq!(tasks::clean_title(&long).chars().count(), tasks::TITLE_MAX);
    assert!(!tasks::clean_title(&long).contains("seconda"));
    let source = say(&cx, &direct, message("user", &long, None));
    let id = db.write(|tx| tasks::ensure(tx, &a, &direct, &source, &long, None)).unwrap().unwrap();
    let task = db.read(|c| Ok(tasks::get(c, &id))).unwrap().unwrap();
    assert_eq!((task.title.chars().count(), task.title_state.as_str(), task.estimate_minutes), (tasks::TITLE_MAX, "pending", None));
    assert_eq!(db.write(|tx| tasks::to_summarize(tx)).unwrap().len(), 1);
    // The short request to the model: title while provisional, estimate while missing.
    assert!(db.write(|tx| tasks::apply_summary(tx, &id, Some("Correggere le notifiche"), Some(45))).unwrap());
    let task = db.read(|c| Ok(tasks::get(c, &id))).unwrap().unwrap();
    assert_eq!((task.title.as_str(), task.estimate_minutes, task.title_state.as_str()), ("Correggere le notifiche", Some(45), "ready"));
    assert!(!db.write(|tx| tasks::apply_summary(tx, &id, Some("Un altro titolo"), Some(5))).unwrap(), "nothing left to fill");
    assert!(db.write(|tx| tasks::to_summarize(tx)).unwrap().is_empty());

    // What the agent states explicitly wins; the model only completes what is missing.
    let source = say(&cx, &direct, message("user", "Altro lavoro", None));
    let other = db.write(|tx| tasks::fresh(tx, &a, &direct, &source, "Altro lavoro", None, None)).unwrap();
    db.write(|tx| tasks::describe(tx, &a, &other, Some("Titolo deciso dall'agente"), None, None)).unwrap();
    assert!(db.write(|tx| tasks::apply_summary(tx, &other, Some("Titolo del modello"), Some(30))).unwrap());
    let task = db.read(|c| Ok(tasks::get(c, &other))).unwrap().unwrap();
    assert_eq!((task.title.as_str(), task.estimate_minutes, task.title_state.as_str()), ("Titolo deciso dall'agente", Some(30), "ready"));
    for bad in [0, -3, tasks::MAX_ESTIMATE + 1] {
        assert_eq!(db.write(|tx| tasks::describe(tx, &a, &other, None, Some(bad), None)).err().as_deref(), Some("estimate_invalid"));
    }
    assert_eq!(db.write(|tx| tasks::describe(tx, &a, &other, None, None, Some("nope"))).err().as_deref(), Some("project_not_found"));
    let shown = db.read(|c| Ok(tasks::list(c, &Default::default()))).unwrap().unwrap();
    assert!(shown.iter().all(|t| t["title"].as_str().unwrap().chars().count() <= tasks::TITLE_MAX));
}

#[test]
fn the_effective_time_counts_only_the_intervals_of_real_work() {
    use super::tasks;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Sviluppo", None);
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    let source = say(&cx, &direct, message("user", "Scrivi il report", None));
    let id = db.write(|tx| tasks::ensure(tx, &a, &direct, &source, "Scrivi il report", None)).unwrap().unwrap();
    let get = || db.read(|c| Ok(tasks::get(c, &id))).unwrap().unwrap();
    let past = |ms: i64| db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_tasks SET active_since=?2 WHERE id=?1 AND active_since IS NOT NULL", rusqlite::params![id, super::now() - ms]))).unwrap();
    assert!(get().active_since.is_some(), "working: the clock runs");
    past(10_000);
    db.write(|tx| tasks::wait(tx, &a, &direct, Some("question"))).unwrap();
    let waited = get();
    assert!(waited.active_since.is_none() && waited.active_ms >= 10_000, "a question stops the clock and keeps what was spent");
    let spent = waited.active_ms;
    db.write(|tx| tasks::wait(tx, &a, &direct, Some("approval"))).unwrap();
    assert_eq!((get().active_since, get().active_ms), (None, spent), "waiting for the user does not count");
    db.write(|tx| tasks::wait(tx, &a, &direct, None)).unwrap();
    assert!(get().active_since.is_some());
    past(5_000);
    let shown = db.read(|c| Ok(tasks::detail(c, &id, &HashSet::from([direct.clone()])))).unwrap().unwrap();
    assert_eq!(shown["timer_running"], true);
    assert!(shown["elapsed_ms"].as_i64().unwrap() >= spent + 5_000);
    // Delivered: the interval is closed; a correction on the same objective goes on from the time already spent.
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Fatto")).unwrap();
    let delivered = get();
    assert!(delivered.active_since.is_none() && delivered.active_ms >= spent + 5_000);
    db.write(|tx| tasks::start(tx, &a, &direct, false)).unwrap();
    assert_eq!(get().active_ms, delivered.active_ms, "a task in review that nobody works on has no running clock");
    // A restart closes the interval too.
    let source = say(&cx, &direct, message("user", "Un altro giro", None));
    assert_eq!(db.write(|tx| tasks::ensure(tx, &a, &direct, &source, "Un altro giro", None)).unwrap().as_deref(), Some(id.as_str()));
    past(3_000);
    db.write(|tx| tasks::recover(tx, &HashSet::new())).unwrap();
    assert!(get().active_since.is_none());
}

#[test]
fn the_same_activity_reuses_its_objective_and_only_different_work_opens_a_new_one() {
    use super::tasks;
    use super::Actor;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Sviluppo", None);
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    let live = HashSet::from([direct.clone()]);
    let list = || db.read(|c| Ok(tasks::list(c, &live))).unwrap().unwrap();
    let source = say(&cx, &direct, message("user", "Correggi le notifiche", None));
    let first = db.write(|tx| tasks::ensure(tx, &a, &direct, &source, "Correggi le notifiche", None)).unwrap().unwrap();
    // Still in progress: the next plan is the same objective.
    let again = say(&cx, &direct, message("user", "E aggiungi il suono", None));
    assert_eq!(db.write(|tx| tasks::ensure(tx, &a, &direct, &again, "E aggiungi il suono", None)).unwrap().as_deref(), Some(first.as_str()));
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Fatto")).unwrap();
    // Delivered and waiting for the user's check: a follow-up reopens it instead of adding a card.
    let follow = say(&cx, &direct, message("user", "Manca il suono su Windows", None));
    let turn = AgentTurn::start(db.clone(), None, UID, &direct, true).unwrap().unwrap();
    assert_eq!(list()[0]["stage"], "active", "an ordinary message reopens the delivery before any tool");
    turn.finish(&Usage::default(), "Corretto senza strumenti");
    assert_eq!(list()[0]["stage"], "review");
    assert_eq!(db.write(|tx| tasks::ensure(tx, &a, &direct, &follow, "Manca il suono su Windows", None)).unwrap().as_deref(), Some(first.as_str()));
    assert_eq!((list().len(), list()[0]["stage"].clone()), (1, json!("active")));
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Fatto anche questo")).unwrap();

    // Different work is the agent's explicit choice, and the delivered one stays for the user's check.
    let other = say(&cx, &direct, message("user", "Prepara il preventivo", None));
    let previous = db.write(|tx| tasks::start(tx, &a, &direct, true)).unwrap().unwrap();
    let second = db.write(|tx| tasks::fresh(tx, &a, &direct, &other, "Prepara il preventivo", Some("Preventivo"), Some(&previous))).unwrap();
    assert_ne!(second, first);
    assert_eq!(list().len(), 2);
    assert_eq!(db.read(|c| Ok(tasks::get(c, &first))).unwrap().unwrap().state, "done");
    assert_eq!(db.read(|c| Ok(tasks::target(c, &a, &direct))).unwrap().unwrap().unwrap().id, second);
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Preventivo pronto")).unwrap();
    let unchanged = db.write(|tx| tasks::get(tx, &first)).unwrap();
    assert_eq!((unchanged.result, unchanged.active_ms), (previous.result, previous.active_ms));

    // Two delivered objectives in one chat: the one the user opened is the one that reopens.
    let revision = db.read(|c| Ok(tasks::get(c, &first))).unwrap().unwrap().revision;
    assert!(db.write(|tx| tasks::anchor(tx, &model(&a), &first)).is_err());
    assert_eq!(db.write(|tx| tasks::anchor(tx, &Actor::User, &first)).unwrap()["anchored"], true);
    let plain = say(&cx, &direct, message("user", "Controlla anche il volume", None));
    assert_eq!(db.write(|tx| tasks::ensure(tx, &a, &direct, &plain, "Controlla anche il volume", None)).unwrap().as_deref(), Some(first.as_str()),
        "the anchor wins over the newest delivered objective");
    assert!(db.read(|c| Ok(tasks::get(c, &first))).unwrap().unwrap().revision > revision);
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Volume controllato")).unwrap();
    // A plain text answer after «Apri chat» (no tool at all) reopens that objective on its own, once.
    assert_eq!(db.write(|tx| tasks::anchor(tx, &Actor::User, &first)).unwrap()["anchored"], true);
    db.write(|tx| tasks::start(tx, &a, &direct, true)).unwrap();
    assert_eq!(db.read(|c| Ok(tasks::get(c, &first))).unwrap().unwrap().state, "running");
    assert_eq!(db.read(|c| Ok(tasks::get(c, &second))).unwrap().unwrap().state, "done");
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Corretto")).unwrap();
    let revision = db.read(|c| Ok(tasks::get(c, &first))).unwrap().unwrap().revision;
    db.write(|tx| tasks::complete(tx, &Actor::User, &first, revision)).unwrap();
    // Completed work is never reopened: the next request is a new objective.
    assert_eq!(db.write(|tx| tasks::anchor(tx, &Actor::User, &first)).unwrap()["anchored"], false);
    let late = say(&cx, &direct, message("user", "Un'altra richiesta", None));
    let third = db.write(|tx| tasks::ensure(tx, &a, &direct, &late, "Un'altra richiesta", None)).unwrap().unwrap();
    assert_eq!(third, second, "the newest delivered objective of the chat is reused, never the completed one");
    assert_eq!(db.read(|c| Ok(tasks::get(c, &first))).unwrap().unwrap().review, "accepted");

    // A closed session takes its deliveries with it: the next message starts new work, never revives them.
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Fatto di nuovo")).unwrap();
    super::sessions::close(&s, UID, &direct).unwrap();
    assert!(db.write(|tx| tasks::start(tx, &a, &direct, true)).unwrap().is_none());
    let next = json!({"conversation_id": direct, "message_index": 999});
    let fourth = db.write(|tx| tasks::ensure(tx, &a, &direct, &next, "Tutt'altro", None)).unwrap().unwrap();
    assert_ne!(fourth, second);
    assert_eq!(db.read(|c| Ok(tasks::get(c, &second))).unwrap().unwrap().state, "done");
}

#[test]
fn project_chats_and_delegations_are_part_of_the_objective_and_never_cards() {
    use super::tasks;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Responsabile", None);
    let report = create(&cx, "Sviluppo", Some(&a));
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    let source = say(&cx, &direct, message("user", "Correggi il login nel progetto", None));
    let root = db.write(|tx| tasks::ensure(tx, &a, &direct, &source, "Correggi il login nel progetto", None)).unwrap().unwrap();
    s.edit_tree(UID, |tree| {
        let child = |id: &str, origin: Option<&str>, task: &str, agent: Option<&str>| {
            let mut c = chat(id, agent);
            c.origin = origin.map(str::to_string);
            c.task_id = Some(task.to_string());
            c
        };
        tree.projects.push(project("p", "Progetto", vec![child("c1", Some("agent"), &root, Some(&a)), child("c2", Some("agent"), &root, Some(&a)),
            child("mine", None, &root, Some(&a)), child("released", Some("agent"), &root, None), child("elsewhere", Some("agent"), "t_other", Some(&a))]));
        Ok(())
    }).unwrap();
    db.write(|tx| { tasks::open_chat(tx, &root, &a, "c1", "p", "Parte uno", "Nota uno")?; tasks::open_chat(tx, &root, &a, "c2", "p", "Parte due", "Nota due").map(|_| ()) }).unwrap();
    let (_, delegated) = messages::delegate(&cx, &a, &report, "Controlla i test", &Provenance::default(), Some(&source)).unwrap();
    let live = HashSet::new();
    let running = HashSet::from([direct.clone(), "c1".to_string(), "c2".to_string(), direct_id(&report)]);
    let board = || db.read(|c| Ok(tasks::list(c, &running))).unwrap().unwrap();
    let card = board();
    assert_eq!(card.len(), 1, "two chats and a delegation are one card");
    assert_eq!(card[0]["id"], root.as_str());
    assert_eq!(card[0]["project_id"], "p", "the objective takes the project of its chats");
    assert_eq!(card[0]["chat_links"].as_array().unwrap().iter().map(|l| l["conversation_id"].as_str().unwrap()).collect::<Vec<_>>(), ["c1", "c2"]);
    assert_eq!(card[0]["conversation_id"], direct.as_str(), "the objective stays in the chat it came from");

    // The objective's own turn ends while its chats work: waiting, not delivered.
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Ho aperto due chat")).unwrap();
    assert_eq!((board()[0]["stage"].clone(), board()[0]["activity"]["reason"].clone()), (json!("active"), json!("delegation")));
    // The plan of a chat of the objective is the progress of that chat's row; it never starts a card.
    let inside = say(&cx, "c1", message("user", "Lavora qui", None));
    let inside_row = db.write(|tx| tasks::ensure(tx, &a, "c1", &inside, "Lavora qui", None)).unwrap().unwrap();
    assert_ne!(inside_row, root);
    assert_eq!(db.read(|c| Ok(tasks::get(c, &inside_row))).unwrap().unwrap().kind, "chat");
    assert_eq!(board().len(), 1);
    db.write(|tx| tasks::activate(tx, &delegated["id"].as_str().unwrap().to_string())).unwrap();
    db.write(|tx| { tasks::start(tx, &a, "c1", false)?; tasks::start(tx, &a, "c2", false) }).unwrap();
    assert_eq!(board().len(), 1);
    // One chat ends while the other goes on: still not delivered. Real work only: waiting is not working.
    db.write(|tx| messages::close_tasks(tx, &a, "c1", "done", "Uno finito")).unwrap();
    let state = board();
    assert_eq!((state[0]["state"].clone(), state[0]["stage"].clone()), (json!("running"), json!("active")));
    let working: Vec<&Value> = state[0]["children"].as_array().unwrap().iter().filter(|c| c["activity"]["kind"] == "working").map(|c| &c["id"]).collect();
    assert_eq!(working.len(), 2, "the second chat and the delegation");
    assert!(working.contains(&&state[0]["performer_id"]), "who executes is someone who really works, never the chat that already ended");
    // The last chat ends: the objective is delivered once, never before.
    db.write(|tx| messages::close_tasks(tx, &report, &direct_id(&report), "done", "Test controllati")).unwrap();
    db.write(|tx| messages::close_tasks(tx, &a, "c2", "done", "Due finito")).unwrap();
    let state = board();
    assert_eq!((state[0]["state"].clone(), state[0]["stage"].clone(), state[0]["needs_input"].clone()), (json!("done"), json!("review"), json!(false)));
    assert!(db.write(|tx| tasks::ensure(tx, &a, "c1", &inside, "Lavora qui", None)).unwrap().is_none(), "a finished chat of the objective still never makes a card");

    // «Elimina» is only for completed work and takes only the chats the agent opened for it. is only for completed work and takes only the chats the agent opened for it.
    assert_eq!(db.write(|tx| tasks::remove(tx, &root, &live)).err().as_deref(), Some("task_not_completed"));
    let revision = state[0]["revision"].as_i64().unwrap();
    db.write(|tx| tasks::complete(tx, &Actor::User, &root, revision)).unwrap();
    assert_eq!(db.write(|tx| tasks::remove(tx, &root, &HashSet::from(["c2".to_string()]))).err().as_deref(), Some("chat_in_progress"));
    assert!(s.load_conversation(UID, "c1").is_ok(), "a refused deletion changes nothing");
    let mut hidden = db.write(|tx| tasks::remove(tx, &root, &live)).unwrap();
    hidden.sort();
    assert_eq!(hidden, ["c1", "c2"]);
    for kept in [direct.as_str(), "mine", "released", "elsewhere"] { assert!(s.load_conversation(UID, kept).is_ok(), "{kept} must be kept"); }
    for gone in ["c1", "c2"] { assert!(s.load_conversation(UID, gone).is_err(), "{gone} is hidden"); }
    assert!(board().is_empty());
    let left: i64 = db.read(|c| c.query_row("SELECT (SELECT count(*) FROM agent_tasks)+(SELECT count(*) FROM agent_task_events)", [], |r| r.get(0))).unwrap();
    assert_eq!(left, 0, "delegations and history go with the task");
}

#[test]
fn work_that_failed_leaves_the_board_only_by_being_deleted() {
    use super::tasks;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let agent = create(&cx, "Ada", None);
    let direct = direct_id(&agent);
    let db = cx.db().unwrap();
    let board = || db.read(|c| Ok(tasks::list(c, &Default::default()))).unwrap().unwrap();
    db.write(|tx| {
        let task = tasks::add(tx, &Actor::User, "Finire il corso", "", None, None)?;
        tasks::assign(tx, &Actor::User, &task.id, &agent)?;
        assert!(tasks::claim(tx, &task.id, &direct)?);
        tasks::start(tx, &agent, &direct, false)?;
        assert_eq!(tasks::remove(tx, &task.id, &Default::default()).err().as_deref(), Some("task_running"),
            "work in progress is not thrown away: stopping it is another action");
        tasks::finish(tx, &tasks::get(tx, &task.id)?, "failed", "no_api_key")?;
        // It cannot be marked completed, because it was not completed.
        let revision = tasks::get(tx, &task.id)?.revision;
        assert_eq!(tasks::complete(tx, &Actor::User, &task.id, revision).err().as_deref(), Some("task_not_delivered"));
        Ok(())
    }).unwrap();
    let card = board().remove(0);
    assert_eq!((card["state"].clone(), card["deletable"].clone()), (json!("failed"), json!(true)),
        "an attempt that failed offers «Elimina»: without it the card would stay on the board for ever");
    db.write(|tx| tasks::remove(tx, card["id"].as_str().unwrap(), &Default::default())).unwrap();
    assert!(board().is_empty());
}

#[test]
fn activities_added_by_hand_wait_for_an_agent_and_start_on_dispatch() {
    use super::tasks;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Sviluppo", None);
    s.edit_tree(UID, |tree| { tree.projects.push(project("p", "Progetto", vec![])); Ok(()) }).unwrap();
    let db = cx.db().unwrap();
    let user = Actor::User;
    let add = |title: &str, project: Option<&str>, agent: Option<&str>| db.write(|tx| tasks::add(tx, &user, title, "", project, agent));
    assert_eq!(add("  ", None, None).err().as_deref(), Some("task_title_required"));
    assert_eq!(add("Titolo", Some("nope"), None).err().as_deref(), Some("project_not_found"));
    assert_eq!(add("Titolo", None, Some("nope")).err().as_deref(), Some("agent_not_found"));
    assert_eq!(db.write(|tx| tasks::add(tx, &model(&a), "Titolo", "", None, None)).err().as_deref(), Some("user_decision_required"));
    let loose = add(&"x".repeat(90), Some("p"), None).unwrap();
    assert_eq!((loose.title.chars().count(), loose.state.as_str(), loose.agent_id.as_str()), (tasks::TITLE_MAX, "queued", ""));
    let board = || db.read(|c| Ok(tasks::list(c, &HashSet::new()))).unwrap().unwrap();
    assert_eq!((board()[0]["stage"].clone(), board()[0]["unassigned"].clone(), board()[0]["activity"]["kind"].clone()), (json!("todo"), json!(true), json!("unassigned")));
    assert!(db.write(|tx| tasks::parked(tx)).unwrap().is_empty(), "nobody is assigned: nothing starts");
    assert_eq!(db.write(|tx| tasks::complete(tx, &user, &loose.id, loose.revision)).err().as_deref(), Some("task_not_delivered"));
    assert_eq!(db.write(|tx| tasks::assign(tx, &user, &loose.id, "nope")).err().as_deref(), Some("agent_not_found"));
    assert_eq!(db.write(|tx| tasks::assign(tx, &model(&a), &loose.id, &a)).err().as_deref(), Some("user_decision_required"));

    // Assigned (now or at creation): it waits only for its agent to be free.
    let assigned = db.write(|tx| tasks::assign(tx, &user, &loose.id, &a)).unwrap();
    assert_eq!((assigned.agent_id.as_str(), assigned.activity["kind"].clone()), (a.as_str(), json!("queued")));
    let direct = add("Con agente", None, Some(&a)).unwrap();
    let parked = db.write(|tx| tasks::parked(tx)).unwrap();
    assert_eq!(parked.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [loose.id.as_str(), direct.id.as_str()]);
    let chat = direct_id(&a);
    assert!(db.write(|tx| tasks::claim(tx, &loose.id, &chat)).unwrap());
    assert!(!db.write(|tx| tasks::claim(tx, &loose.id, &chat)).unwrap(), "a task is dispatched once");
    assert_eq!(db.write(|tx| tasks::parked(tx)).unwrap().len(), 0, "one chat at a time per agent: the second waits until the first is no longer queued");
    assert_eq!(db.write(|tx| tasks::assign(tx, &user, &loose.id, &a)).err().as_deref(), Some("task_not_assignable"), "once started it cannot change agent");
    db.write(|tx| tasks::start(tx, &a, &chat, false)).unwrap();
    assert_eq!(db.read(|c| Ok(tasks::get(c, &loose.id))).unwrap().unwrap().state, "running");
    db.write(|tx| messages::close_tasks(tx, &a, &chat, "done", "Fatto")).unwrap();
    assert_eq!(db.read(|c| Ok(tasks::get(c, &loose.id))).unwrap().unwrap().state, "done");
    assert_eq!(db.write(|tx| tasks::parked(tx)).unwrap().iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [direct.id.as_str()]);
    let revision = db.read(|c| Ok(tasks::get(c, &loose.id))).unwrap().unwrap().revision;
    assert_eq!(db.write(|tx| tasks::complete(tx, &user, &loose.id, revision)).unwrap().review, "accepted");
    assert_eq!(db.write(|tx| tasks::complete(tx, &user, &loose.id, revision + 5)).err().as_deref(), Some("task_revision_conflict"));
}

#[test]
fn after_a_restart_nothing_runs_until_the_user_resumes_it() {
    use super::tasks;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Sviluppo", None);
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    let source = say(&cx, &direct, message("user", "Rifai il report", None));
    let root = db.write(|tx| tasks::ensure(tx, &a, &direct, &source, "Rifai il report", None)).unwrap().unwrap();
    let board = || db.read(|c| Ok(tasks::list(c, &HashSet::new()))).unwrap().unwrap().remove(0);
    assert_eq!(db.write(|tx| tasks::recover(tx, &HashSet::from([direct.clone()]))).unwrap(), 0, "a chat that is really running is not interrupted");
    assert_eq!(db.write(|tx| tasks::recover(tx, &HashSet::new())).unwrap(), 1);
    let card = board();
    assert_eq!((card["stage"].clone(), card["interrupted"].clone(), card["state"].clone(), card["timer_running"].clone()), (json!("todo"), json!(true), json!("queued"), json!(false)));
    assert_eq!(db.write(|tx| tasks::recover(tx, &HashSet::new())).unwrap(), 0, "recovering twice changes nothing");
    assert_eq!(db.write(|tx| tasks::resumable(tx, &model(&a), &root)).err().as_deref(), Some("user_decision_required"));
    let plan = db.write(|tx| tasks::resumable(tx, &Actor::User, &root)).unwrap();
    assert_eq!((plan.nested, plan.targets.iter().map(|t| t.chat.as_str()).collect::<Vec<_>>()), (false, vec![direct.as_str()]));
    db.write(|tx| tasks::request_resume(tx, &plan)).unwrap();
    db.write(|tx| tasks::start(tx, &a, &direct, false)).unwrap();
    assert_eq!(board()["state"], "running");
    assert_eq!(db.write(|tx| tasks::resumable(tx, &Actor::User, &root)).err().as_deref(), Some("task_not_interrupted"), "only an interrupted task can be resumed");
    db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Fatto")).unwrap();
    assert_eq!(db.write(|tx| tasks::resumable(tx, &Actor::User, &root)).err().as_deref(), Some("task_not_interrupted"));
}

#[test]
fn an_interrupted_project_chat_is_resumed_through_its_objective() {
    use super::tasks;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Responsabile", None);
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    let source = say(&cx, &direct, message("user", "Sistema il progetto", None));
    let root = db.write(|tx| tasks::ensure(tx, &a, &direct, &source, "Sistema il progetto", None)).unwrap().unwrap();
    s.edit_tree(UID, |tree| {
        let mut c = chat("c1", Some(&a));
        c.origin = Some("agent".into());
        c.task_id = Some(root.clone());
        tree.projects.push(project("p", "Progetto", vec![c]));
        Ok(())
    }).unwrap();
    db.write(|tx| {
        tasks::open_chat(tx, &root, &a, "c1", "p", "Parte", "Nota")?;
        messages::close_tasks(tx, &a, &direct, "done", "Aperta una chat")?;
        Ok(())
    }).unwrap();
    let card = || db.read(|c| Ok(tasks::list(c, &HashSet::new()))).unwrap().unwrap().remove(0);
    assert_eq!(card()["activity"]["reason"], "delegation");
    // The restart happened between opening the child and actually starting its turn.
    assert_eq!(db.write(|tx| tasks::recover(tx, &HashSet::new())).unwrap(), 2);
    assert_eq!((card()["stage"].clone(), card()["interrupted"].clone()), (json!("todo"), json!(true)));
    let plan = db.write(|tx| tasks::resumable(tx, &Actor::User, &root)).unwrap();
    assert_eq!((plan.nested, plan.targets.iter().map(|t| t.chat.as_str()).collect::<Vec<_>>()), (true, vec!["c1"]), "the work goes on in the chat where it ran");
    s.edit_conversation(UID, "c1", |c| c.agent_id = None).unwrap();
    assert_eq!(db.write(|tx| tasks::request_resume(tx, &plan)).unwrap_err(), "task_chat_unavailable");
    assert_eq!(card()["interrupted"], true, "never resume into a chat released to its user");
    s.edit_conversation(UID, "c1", |c| c.agent_id = Some(a.clone())).unwrap();
    db.write(|tx| tasks::request_resume(tx, &plan)).unwrap();
    assert_eq!((card()["state"].clone(), card()["activity"]["reason"].clone()), (json!("running"), json!("delegation")));
    db.write(|tx| tasks::start(tx, &a, "c1", false)).unwrap();
    db.write(|tx| messages::close_tasks(tx, &a, "c1", "done", "Finita")).unwrap();
    assert_eq!((card()["state"].clone(), card()["stage"].clone()), (json!("done"), json!("review")));
}

#[test]
fn completed_tasks_are_cleaned_up_after_a_week_with_the_same_effects() {
    use super::tasks;
    use std::collections::HashSet;
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Sviluppo", None);
    let db = cx.db().unwrap();
    let direct = direct_id(&a);
    let deliver = |text: &str| {
        let source = say(&cx, &direct, message("user", text, None));
        let id = db.write(|tx| tasks::fresh(tx, &a, &direct, &source, text, None, None)).unwrap();
        db.write(|tx| messages::close_tasks(tx, &a, &direct, "done", "Fatto")).unwrap();
        id
    };
    let old = deliver("Vecchio lavoro");
    let unchecked = deliver("Consegnato ma non verificato");
    let recent = deliver("Completato ieri");
    let complete = |id: &str| { let revision = db.read(|c| Ok(tasks::get(c, id))).unwrap().unwrap().revision; db.write(|tx| tasks::complete(tx, &Actor::User, id, revision)).unwrap(); };
    complete(&old);
    complete(&recent);
    assert!(db.write(|tx| tasks::expired(tx)).unwrap().is_empty(), "a task completed just now stays");
    let day = 24 * 60 * 60 * 1000;
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_tasks SET reviewed_at=?2 WHERE id=?1", rusqlite::params![old, super::now() - 8 * day]))).unwrap();
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_tasks SET reviewed_at=?2 WHERE id=?1", rusqlite::params![recent, super::now() - day]))).unwrap();
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_tasks SET updated_at=?2 WHERE id=?1", rusqlite::params![unchecked, super::now() - 30 * day]))).unwrap();
    assert_eq!(db.write(|tx| tasks::expired(tx)).unwrap(), [old.clone()], "only completed work expires, never one that still waits for the user");
    assert!(db.write(|tx| tasks::remove(tx, &old, &HashSet::new())).unwrap().is_empty());
    assert!(db.read(|c| Ok(tasks::get(c, &old))).unwrap().is_err());
    assert!(s.load_conversation(UID, &direct).is_ok(), "the chat the work came from is never deleted");
    assert_eq!(db.read(|c| Ok(tasks::list(c, &HashSet::new()))).unwrap().unwrap().len(), 2);
}

#[test]
fn a_followed_project_chat_asks_for_a_review() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Patrizio", None);
    s.edit_tree(UID, |tree| { tree.projects.push(project("p", "Centro cinofilo", vec![chat("pc", Some(&a))])); Ok(()) }).unwrap();
    let db = cx.db().unwrap();
    let followed = db.read(|c| Ok(runtime::context_for(c, "pc", "", None, &[]).unwrap().unwrap().system)).unwrap();
    assert!(followed.contains("\"Fix\" in the project \"Centro cinofilo\"") && followed.contains("request_review"));
    let direct = db.read(|c| Ok(runtime::context_for(c, &direct_id(&a), "", None, &[]).unwrap().unwrap().system)).unwrap();
    assert!(direct.contains("Centro cinofilo (p)") && direct.contains("open_project_chat") && !direct.contains("request_review"));

    // «Contesto di X» lists the handed chat with the chats it follows, once even when `follow_chat` follows it too.
    let follows = || (db.read(|c| Ok(agents::detail(c, &a))).unwrap().unwrap()["follows"].clone(), agent(&cx, &a)["follows"].clone());
    assert_eq!(follows(), (json!([{"conversation_id": "pc", "title": "Fix", "state": "following"}]), json!(1)));
    db.write(|tx| crate::localdb::sql(tx.execute("INSERT INTO agent_follows(agent_id, conversation_id, state, updated_at) VALUES(?1, 'pc', 'active', 1)", [&a]))).unwrap();
    assert_eq!(follows(), (json!([{"conversation_id": "pc", "title": "Fix", "state": "active"}]), json!(1)));

    // A chat the agent opened is followed only while its work runs.
    s.edit_tree(UID, |tree| {
        let mut own = chat("own", Some(&a));
        own.origin = Some("agent".into());
        tree.projects[0].conversations.push(own);
        Ok(())
    }).unwrap();
    let task = db.write(|tx| super::tasks::create(tx, &a, "own", &json!({}), "Rinomina le dispense", None)).unwrap();
    assert_eq!(follows().0[0], json!({"conversation_id": "own", "title": "Fix", "state": "running"}));
    db.write(|tx| crate::localdb::sql(tx.execute("UPDATE agent_tasks SET state='done' WHERE id=?1", [&task]))).unwrap();
    assert_eq!(follows(), (json!([{"conversation_id": "pc", "title": "Fix", "state": "active"}]), json!(1)));
}

#[test]
fn tags_and_known_projects_make_the_colleague_directory() {
    assert_eq!(validate::tags(&json!([" Backend ", "#pagamenti", "backend", ""])).unwrap(), ["Backend", "pagamenti"]);
    assert_eq!(validate::tags(&json!("ux, copy ,")).unwrap(), ["ux", "copy"]);
    assert!(validate::tags(&Value::Null).unwrap().is_empty());
    let many: Vec<String> = (0..13).map(|i| format!("t{i}")).collect();
    for bad in [json!(3), json!([1]), json!(["x".repeat(41)]), json!(many)] { assert_eq!(validate::tags(&bad).unwrap_err(), "invalid_tags", "{bad}"); }

    let s = store();
    let cx = Ctx::new(&s, UID);
    let cto = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "Kiba", "role": "CTO"}), None, None).unwrap()["id"].as_str().unwrap().to_string();
    let ada = agents::create(&cx, &Actor::User, &Grant::User, &json!({"name": "Ada", "role": "Sviluppo", "tags": ["backend", "pagamenti"], "reports_to": cto}), None, None).unwrap();
    assert_eq!(ada["tags"], json!(["backend", "pagamenti"]));
    let ada = ada["id"].as_str().unwrap().to_string();
    create(&cx, "Bea", Some(&cto));
    s.edit_tree(UID, |tree| { tree.projects.push(project("p", "Centro cinofilo", vec![chat("pc", Some(&ada))])); Ok(()) }).unwrap();
    assert_eq!(agent(&cx, &ada)["projects"][0]["name"], "Centro cinofilo");
    assert_eq!(agent(&cx, &cto)["projects"], json!([]));

    let db = cx.db().unwrap();
    let boss = db.read(|c| runtime::system_for(c, &cto)).unwrap().unwrap();
    assert!(boss.contains(&format!("- report: Ada ({ada}), active, role: Sviluppo; areas: backend, pagamenti; has worked on \"Centro cinofilo\"")), "{boss}");
    assert!(boss.contains("- report: Bea (") && boss.contains("do not ask every colleague"));
    let own = db.read(|c| runtime::system_for(c, &ada)).unwrap().unwrap();
    assert!(own.contains("Your know-how: areas: backend, pagamenti; has worked on \"Centro cinofilo\".") && own.contains("- boss: Kiba (") && own.contains("- sibling: Bea ("));

    assert_eq!(agents::update(&cx, &Actor::User, &Grant::User, &ada, &json!({"tags": "ops"}), None).unwrap()["tags"], json!(["ops"]));
    assert_eq!(agents::update(&cx, &Actor::User, &Grant::User, &ada, &json!({"tags": [7]}), None).unwrap_err(), "invalid_tags");
    assert_eq!(agents::update(&cx, &Actor::User, &Grant::User, &ada, &json!({"tags": null}), None).unwrap()["tags"], json!([]));
}
// `#` projects and the client registry.

#[test]
fn tagged_projects_reach_the_agent_context() {
    let s = store();
    let cx = Ctx::new(&s, UID);
    let a = create(&cx, "Rodrigo", None);
    s.edit_tree(UID, |tree| {
        tree.projects.push(project("p", "Centro cinofilo", vec![chat("pc", None)]));
        tree.projects.push(project("q", "SP Tempio", vec![]));
        Ok(())
    }).unwrap();
    let mut old = message("user", "#Centro cinofilo", None);
    old.mentions = vec![crate::llm::Mention::project("p")];
    let mut new = message("user", "#SP Tempio e #Centro cinofilo", None);
    new.mentions = vec![crate::llm::Mention::project("q"), crate::llm::Mention::agent("x"), crate::llm::Mention::project("p")];
    let tagged = runtime::tagged_projects(&[old, message("assistant", "ok", None), new]);
    assert_eq!(tagged, ["q", "p"]);
    let db = cx.db().unwrap();
    let system = db.read(|c| Ok(runtime::context_for(c, &direct_id(&a), "", None, &tagged).unwrap().unwrap().system)).unwrap();
    assert!(system.contains("- SP Tempio (id q)\n- Centro cinofilo (id p), latest chats: \"Fix\"") && system.contains("open_project_chat"));
    let unknown = db.read(|c| Ok(runtime::context_for(c, &direct_id(&a), "", None, &["gone".into()]).unwrap().unwrap().system)).unwrap();
    assert!(!unknown.contains("tagged with #"));
}

#[test]
fn the_client_registry_records_behaviour_within_limits() {
    use super::clients::{apply, context_text, create, delete, delete_trait, list, parse, unlink};
    let s = store();
    let cx = Ctx::new(&s, UID);
    s.edit_tree(UID, |tree| { tree.projects.push(project("p", "Centro cinofilo", vec![chat("pc", None)])); Ok(()) }).unwrap();
    let db = cx.db().unwrap();
    let run = |output: Value| db.write(|tx| apply(tx, &output, "a_1", "pc")).unwrap();
    let all = || db.read(list).unwrap();

    // No trait, no client; unknown projects and aspects are ignored.
    assert!(run(json!({"clients": [{"name": "Arianna", "projects": ["p"]}]})).is_empty());
    let made = run(parse("Ecco: {\"clients\": [{\"name\": \" Arianna \", \"role\": \"titolare\", \"projects\": [\"p\", \"nope\"], \"traits\": [
        {\"aspect\": \"decisions\", \"body\": \"Decide solo dopo aver visto tre alternative.\", \"example\": \"ha chiesto altre due proposte\"},
        {\"aspect\": \"mood\", \"body\": \"x\"}, {\"aspect\": \"irritates\", \"body\": \"  \"}]}]} fine"));
    assert_eq!(made.len(), 1);
    let id = made[0].clone();
    let client = &all()[0];
    assert_eq!((client["name"].as_str(), client["role"].as_str(), client["projects"].clone()), (Some("Arianna"), Some("titolare"), json!(["p"])));
    assert_eq!(client["traits"].as_array().unwrap().len(), 1);
    let first = client["traits"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(client["traits"][0]["source_ref"], json!({"conversation_id": "pc"}));

    // Same name, same trait: nothing changes; a correction replaces the old trait.
    assert!(run(json!({"clients": [{"name": "arianna", "traits": [{"aspect": "decisions", "body": "decide solo dopo aver visto tre alternative"}]}]})).is_empty());
    run(json!({"clients": [{"id": id, "traits": [{"aspect": "decisions", "body": "Vuole sempre due alternative.", "replaces": first}]}]}));
    let traits = all()[0]["traits"].clone();
    assert_eq!((traits.as_array().unwrap().len(), traits[0]["body"].as_str()), (1, Some("Vuole sempre due alternative.")));

    // At most 6 traits per run and per aspect.
    let many: Vec<Value> = (0..9).map(|i| json!({"aspect": "communication", "body": format!("Tratto {i}")})).collect();
    run(json!({"clients": [{"id": id, "traits": many}]}));
    let count = |aspect: &str| all()[0]["traits"].as_array().unwrap().iter().filter(|t| t["aspect"] == aspect).count();
    assert_eq!(count("communication"), 6);
    run(json!({"clients": [{"id": id, "traits": [{"aspect": "communication", "body": "Tratto nuovo"}]}]}));
    assert_eq!(count("communication"), 6);

    // The agent's context: by project in scope, or by name in the request.
    let by_project = db.read(|c| context_text(c, &["p".into()], "")).unwrap().unwrap();
    assert!(by_project.contains("- Arianna, titolare") && by_project.contains("decisions: Vuole sempre due alternative."));
    assert!(db.read(|c| context_text(c, &[], "Cosa pensa ARIANNA del logo?")).unwrap().is_some());
    assert!(db.read(|c| context_text(c, &[], "nessuno")).unwrap().is_none());

    // What the user removes stays removed.
    let current = all()[0]["traits"][0]["id"].as_str().unwrap().to_string();
    let body = all()[0]["traits"][0]["body"].as_str().unwrap().to_string();
    db.write(|tx| delete_trait(tx, &current)).unwrap();
    run(json!({"clients": [{"id": id, "traits": [{"aspect": "communication", "body": body}]}]}));
    assert!(all()[0]["traits"].as_array().unwrap().iter().all(|t| t["id"] != current.as_str() && t["body"] != body.as_str()));
    db.write(|tx| unlink(tx, &id, "p")).unwrap();
    run(json!({"clients": [{"id": id, "projects": ["p"]}]}));
    assert_eq!(all()[0]["projects"], json!([]));
    db.write(|tx| delete(tx, &id)).unwrap();
    assert!(run(json!({"clients": [{"name": "Arianna", "traits": [{"aspect": "convinces", "body": "Le demo dal vivo"}]}]})).is_empty());
    assert!(all().is_empty());

    // By hand: a valid, free name (a deleted client's name is free again); the observer then finds it by name and fills it in.
    assert_eq!(db.write(|tx| create(tx, "  ", "")).unwrap_err(), "invalid_name");
    let manual = db.write(|tx| create(tx, " arianna ", "CEO")).unwrap();
    assert_eq!(db.write(|tx| create(tx, "ARIANNA", "")).unwrap_err(), "client_exists");
    assert_eq!(run(json!({"clients": [{"name": "Arianna", "role": "titolare", "projects": ["p"], "traits": [{"aspect": "convinces", "body": "Le demo dal vivo"}]}]})), vec![manual.clone()]);
    let client = &all()[0];
    assert_eq!((client["id"].as_str(), client["name"].as_str(), client["role"].as_str(), &client["created_by"], &client["projects"], client["traits"].as_array().unwrap().len()),
        (Some(manual.as_str()), Some("arianna"), Some("CEO"), &Value::Null, &json!(["p"]), 1));
    assert_eq!(parse("niente"), Value::Null);
}