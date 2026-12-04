//! Device-local, request-time accounting. Never derive dates from conversation totals.
use chrono::{Days, Local, NaiveDate};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::sync::Arc;
use tauri::{Emitter, Manager};
use crate::{config::UserConfig, llm::Usage, localdb::{LocalDb, sql}};

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS daily_usage(
 day TEXT NOT NULL, endpoint TEXT NOT NULL, model TEXT NOT NULL,
 project_id TEXT NOT NULL DEFAULT '', agent_id TEXT NOT NULL DEFAULT '',
 requests INTEGER NOT NULL, tokens INTEGER NOT NULL, unpriced_tokens INTEGER NOT NULL,
 unpriced_requests INTEGER NOT NULL, cost_usd REAL,
 PRIMARY KEY(day,endpoint,model,project_id,agent_id)
) WITHOUT ROWID;
INSERT OR IGNORE INTO meta(key,value) VALUES('usage_started_on',date('now','localtime'));
"#;

#[derive(Clone)]
pub(crate) struct Recorder {
    db: Arc<LocalDb>,
    app: tauri::AppHandle,
    email: String,
    user: UserConfig,
    project: String,
    agent: String,
}

impl Recorder {
    pub(crate) fn new(app: &tauri::AppHandle, owner: &str, conversation: Option<&str>, agent: Option<&str>) -> Result<Self, String> {
        let state = app.state::<crate::AppState>();
        if state.firestore.uid().as_deref() != Some(owner) { return Err("login_required".into()); }
        let db = state.store.db(owner)?;
        let user = state.user.lock().unwrap().clone().ok_or("login_required")?;
        let scope = db.read(|c| c.query_row(
            "SELECT coalesce(project_id,''),coalesce(agent_id,'') FROM conversations WHERE id=?1",
            [conversation.unwrap_or("")], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional())?;
        let (project, inferred_agent) = scope.unwrap_or_default();
        let email = state.config.lock().unwrap().firebase_email.clone();
        Ok(Self {db, app:app.clone(), email, user, project, agent:agent.unwrap_or(&inferred_agent).into()})
    }

    pub(crate) fn in_chat(mut self, conversation: &str) -> Result<Self, String> {
        self.project = self.db.read(|c| c.query_row("SELECT coalesce(project_id,'') FROM conversations WHERE id=?1",
            [conversation], |r| r.get(0)).optional())?.unwrap_or_default();
        Ok(self)
    }

    pub(crate) fn in_project(mut self, project: String) -> Self {
        self.project = project;
        self
    }

    pub(crate) fn record(&self, base: &str, model: &str, raw: &serde_json::Value) {
        let now = Local::now();
        let mut usage = Usage::default();
        usage.record(model, crate::config::deepseek_off_peak(base, now.timestamp() as u64), raw);
        if usage.is_empty() { return; }
        self.user.price_usage(base, &mut usage);
        // A total without input/output categories cannot be priced, even for a known model.
        let categorized = usage.prompt_tokens + usage.completion_tokens;
        if usage.total_tokens != categorized {
            usage.cost_usd = None;
            usage.unpriced_tokens = usage.total_tokens;
        }
        match record_in(&self.db, now.date_naive(), base, model, &self.project, &self.agent, &usage) {
            Ok(()) => { let _ = self.app.emit("usage-changed", ()); }
            Err(error) => {
                eprintln!("Daily usage persistence failed: {error}");
                let _ = self.app.emit("usage-ledger-error", serde_json::json!({"email":self.email}));
            }
        }
    }
}

fn cutoff(today: NaiveDate, days: u64) -> String {
    (today - Days::new(days - 1)).format("%Y-%m-%d").to_string()
}

fn record_in(db: &LocalDb, day: NaiveDate, endpoint: &str, model: &str, project: &str, agent: &str, usage: &Usage) -> Result<(), String> {
    if usage.is_empty() { return Ok(()); }
    db.write(|tx| {
        sql(tx.execute("DELETE FROM daily_usage WHERE day < ?1", [cutoff(day, 90)]))?;
        sql(tx.execute("INSERT INTO daily_usage(day,endpoint,model,project_id,agent_id,requests,tokens,unpriced_tokens,unpriced_requests,cost_usd)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
            ON CONFLICT(day,endpoint,model,project_id,agent_id) DO UPDATE SET
            requests=requests+excluded.requests,tokens=tokens+excluded.tokens,
            unpriced_tokens=unpriced_tokens+excluded.unpriced_tokens,
            unpriced_requests=unpriced_requests+excluded.unpriced_requests,
            cost_usd=CASE WHEN cost_usd IS NULL AND excluded.cost_usd IS NULL THEN NULL
                ELSE coalesce(cost_usd,0)+coalesce(excluded.cost_usd,0) END",
            params![day.to_string(),endpoint,model,project,agent,usage.requests,usage.total_tokens,
                usage.unpriced_tokens,if usage.cost_usd.is_none() {usage.requests} else {0},usage.cost_usd]))?;
        Ok(())
    })
}

#[derive(Serialize)]
pub struct Row {
    day: String, model: String, project_id: String, agent_id: String,
    requests: u64, tokens: u64, unpriced_tokens: u64, unpriced_requests: u64, cost_usd: Option<f64>,
}

fn rows(db: &LocalDb, today: NaiveDate) -> Result<Vec<Row>, String> {
    db.write(|tx| {sql(tx.execute("DELETE FROM daily_usage WHERE day < ?1", [cutoff(today, 90)]))?; Ok(())})?;
    db.read(|c| {
        let mut statement = c.prepare("SELECT day,model,project_id,agent_id,sum(requests),sum(tokens),
            sum(unpriced_tokens),sum(unpriced_requests),sum(cost_usd) FROM daily_usage WHERE day<=?1
            GROUP BY day,model,project_id,agent_id ORDER BY day")?;
        let result = statement.query_map([today.to_string()], |r| Ok(Row {day:r.get(0)?,model:r.get(1)?,project_id:r.get(2)?,agent_id:r.get(3)?,
            requests:r.get(4)?,tokens:r.get(5)?,unpriced_tokens:r.get(6)?,unpriced_requests:r.get(7)?,cost_usd:r.get(8)?}))?.collect();
        result
    })
}

/// What the Dashboard reads, on the PC and from the phone's `dashboard` request.
pub(crate) fn dashboard(state: &crate::AppState, owner: &str) -> Result<serde_json::Value, String> {
    let db = crate::account_db(state, owner)?;
    let today = Local::now().date_naive();
    let running: Vec<String> = state.running_chats.lock().unwrap().iter().cloned().collect();
    let data = rows(&db, today)?;
    Ok(serde_json::json!({"today":today.to_string(),"started_on":db.meta("usage_started_on")?,
        "rows":data,"running_chats":running}))
}

#[tauri::command]
pub async fn dashboard_usage(state: tauri::State<'_, crate::AppState>) -> Result<serde_json::Value, String> {
    let owner = state.firestore.uid().ok_or("login_required")?;
    dashboard(&state, &owner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(cost: Option<f64>) -> Usage {
        let mut usage = Usage::default();
        usage.record("fixture-model", false, &json!({"prompt_tokens":80,"completion_tokens":20}));
        usage.cost_usd = cost;
        usage.unpriced_tokens = if cost.is_none() {100} else {0};
        usage
    }

    #[test]
    fn request_days_scopes_unknown_zero_and_retention() {
        let db = LocalDb::memory().unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        for (date, project, agent, cost) in [
            (day - Days::new(90), "", "", Some(7.0)), (day - Days::new(89), "", "", Some(0.0)),
            (day - Days::new(1), "p", "a", Some(0.02)), (day, "p", "a", Some(0.03)),
            (day, "", "", None), (day, "", "", Some(0.0)),
        ] {record_in(&db, date, "fixture", "fixture-model", project, agent, &sample(cost)).unwrap();}
        let rows = rows(&db, day).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows.iter().map(|r| r.tokens).sum::<u64>(), 500);
        let free = rows.iter().find(|r| r.day == day.to_string() && r.project_id.is_empty()).unwrap();
        assert_eq!((free.requests,free.unpriced_requests,free.unpriced_tokens,free.cost_usd), (2,1,100,Some(0.0)));
        assert_eq!(rows.iter().filter(|r| r.agent_id == "a").count(), 2, "midnight does not backdate the second request");
        record_in(&db, day, "other-endpoint", "unknown", "", "", &sample(None)).unwrap();
        assert!(super::rows(&db, day).unwrap().iter().find(|r|r.model=="unknown").unwrap().cost_usd.is_none());
        assert_eq!(super::rows(&db, day + Days::new(90)).unwrap().len(), 0);
    }

    #[test]
    fn parallel_requests_add_once_without_importing_conversation_totals() {
        let db = Arc::new(LocalDb::memory().unwrap());
        db.write(|tx| {sql(tx.execute("INSERT INTO conversations(id,usage) VALUES('old','{\"total_tokens\":999999}')", []))?;Ok(())}).unwrap();
        let day = Local::now().date_naive();
        assert!(rows(&db, day).unwrap().is_empty());
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let db = db.clone();
                scope.spawn(move || record_in(&db, day, "fixture", "fixture-model", "p", "a", &sample(Some(0.1))).unwrap());
            }
        });
        let result = rows(&db, day).unwrap();
        assert_eq!((result.len(),result[0].requests,result[0].tokens), (1,8,800));
        assert!((result[0].cost_usd.unwrap() - 0.8).abs() < 1e-10);
    }
}
