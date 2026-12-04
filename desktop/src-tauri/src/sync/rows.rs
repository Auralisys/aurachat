//! Super agents and client registry across computers. TEMP triggers enqueue `row:{table}:{pk}` for every
//! local change of the tables below; push writes `users/{uid}/rows/{doc}` (a tombstone once the row is
//! gone) and pull applies the rows with the triggers muted. Board, timers, messages, journal and budget
//! stay on each computer, so nothing scheduled runs twice.
use super::{batches, cursor, pending, query_changed, set_state, synced, Pass, BATCH, MAX_BACKOFF_MS};
use crate::firestore;
use crate::localdb::sql;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// (table, primary key, columns that stay on this computer).
const TABLES: &[(&str, &[&str], &[&str])] = &[
    ("agents", &["id"], &["activity", "unread", "last_used_at", "remote_update_time"]),
    ("agent_profile_versions", &["id"], &[]),
    ("agent_examples", &["id"], &[]),
    ("agent_memory", &["id"], &["fts_rowid"]),
    ("agent_mandates", &["id"], &[]),
    ("agent_follows", &["agent_id", "conversation_id"], &[]),
    ("agent_packages", &["id"], &[]),
    ("grill_nodes", &["id"], &[]),
    ("clients", &["id"], &[]),
    ("client_projects", &["client_id", "project_id"], &[]),
    ("client_traits", &["id"], &[]),
    ("client_watch", &["conversation_id"], &[]),
];
const CLIENT_TABLES: [&str; 4] = ["clients", "client_projects", "client_traits", "client_watch"];
const FIELDS: [&str; 4] = ["table", "pk", "row", "deleted"];
/// Firestore refuses documents over 1 MiB.
const MAX_ROW_BYTES: usize = 900_000;
const NOW_MS: &str = "CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)";

type Spec = (&'static str, &'static [&'static str], &'static [&'static str]);

fn spec(table: &str) -> Option<&'static Spec> { TABLES.iter().find(|t| t.0 == table) }

fn columns(c: &Connection, table: &str, local: &[&str]) -> rusqlite::Result<Vec<String>> {
    let mut s = c.prepare(&format!("SELECT name FROM pragma_table_info('{table}') ORDER BY cid"))?;
    let names = s.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names.into_iter().filter(|n| !local.contains(&n.as_str())).collect())
}

fn key_sql(table: &str, keys: &[&str], row: &str) -> String {
    format!("'row:{table}:' || json_array({})", keys.iter().map(|k| format!("{row}.{k}")).collect::<Vec<_>>().join(","))
}

/// `WHERE` matching the JSON primary key bound as ?1.
fn by_pk(keys: &[&str]) -> String {
    keys.iter().enumerate().map(|(i, k)| format!("{k}=json_extract(?1,'$[{i}]')")).collect::<Vec<_>>().join(" AND ")
}

/// Per connection, at every start: the triggers live in `temp`, so the file schema never changes.
pub(crate) fn install(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("CREATE TEMP TABLE IF NOT EXISTS sync_applying(x)")?;
    for (table, keys, local) in TABLES {
        let cols = columns(c, table, local)?;
        let changed = cols.iter().map(|col| format!("OLD.{col} IS NOT NEW.{col}")).collect::<Vec<_>>().join(" OR ");
        let events = [("ins", "INSERT".to_string(), "NEW", String::new()),
            ("upd", format!("UPDATE OF {}", cols.join(",")), "NEW", format!(" AND ({changed})")),
            ("del", "DELETE".into(), "OLD", String::new())];
        for (name, event, row, extra) in events {
            c.execute_batch(&format!("CREATE TEMP TRIGGER IF NOT EXISTS sync_row_{table}_{name} AFTER {event} ON main.{table}
                WHEN NOT EXISTS (SELECT 1 FROM sync_applying){extra} BEGIN
                INSERT INTO outbox(key,enqueued_at,attempts,next_attempt_at,version) VALUES({}, {NOW_MS}, 0, 0, 1)
                ON CONFLICT(key) DO UPDATE SET enqueued_at=excluded.enqueued_at, attempts=0, next_attempt_at=0, last_error=NULL, version=version+1;
                END;", key_sql(table, keys, row)))?;
        }
    }
    Ok(())
}

/// Once per database: rows written before this version are sent too.
pub(crate) fn backfill(c: &Connection) -> rusqlite::Result<()> {
    for (table, keys, _) in TABLES {
        c.execute(&format!("INSERT INTO outbox(key,enqueued_at,attempts,next_attempt_at,version)
            SELECT {}, {NOW_MS}, 0, 0, 1 FROM {table} WHERE true ON CONFLICT(key) DO NOTHING", key_sql(table, keys, table)), [])?;
    }
    Ok(())
}

/// The synced columns of a row as a JSON object, `None` once deleted.
fn row_json(c: &Connection, table: &str, keys: &[&str], local: &[&str], pk: &str) -> rusqlite::Result<Option<String>> {
    let pairs = columns(c, table, local)?.iter().map(|col| format!("'{col}',{col}")).collect::<Vec<_>>().join(",");
    c.query_row(&format!("SELECT json_object({pairs}) FROM {table} WHERE {}", by_pk(keys)), [pk], |r| r.get(0)).optional()
}

/// Primary keys may hold any character: the document id is a hash of them.
fn doc_id(table: &str, pk: &str) -> String {
    format!("{table}-{}", &format!("{:x}", Sha256::digest(pk.as_bytes()))[..32])
}

/// What one due outbox row becomes: a document, nothing to send, or an error to retry later.
fn document(c: &Connection, key: &str) -> rusqlite::Result<Result<Option<Value>, String>> {
    let Some((&(table, keys, local), pk)) = key.strip_prefix("row:").and_then(|k| k.split_once(':')).and_then(|(t, pk)| Some((spec(t)?, pk)))
        else { return Ok(Ok(None)) };
    let row = row_json(c, table, keys, local, pk)?;
    // shortcut: an oversized row (a huge memory or package) stays local; split big fields if one ever gets there.
    if row.as_ref().is_some_and(|row| row.len() > MAX_ROW_BYTES) { return Ok(Err("row_too_large".into())); }
    Ok(Ok(Some(json!({"table":table,"pk":pk,"deleted":row.is_none(),"row":row}))))
}

/// Sends the due rows in batched commits; returns how many were written.
pub(super) async fn push(p: &Pass<'_>) -> Result<usize, String> {
    let now = crate::data::now_millis() as i64;
    let due: Vec<(String, i64, i64, Result<Option<Value>, String>)> = p.db.read(|c| {
        let mut s = c.prepare("SELECT key, version, attempts FROM outbox WHERE key LIKE 'row:%' AND next_attempt_at<=?1 ORDER BY enqueued_at LIMIT ?2")?;
        let due = s.query_map(params![now, BATCH as i64], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        due.into_iter().map(|(key, version, attempts)| { let doc = document(c, &key)?; Ok((key, version, attempts, doc)) }).collect()
    })?;
    if due.is_empty() { return Ok(0); }
    let mask: Vec<String> = FIELDS.iter().map(|f| f.to_string()).collect();
    let (mut writes, mut sent, mut outcomes) = (Vec::new(), Vec::new(), Vec::new());
    for (key, version, attempts, doc) in due {
        match doc {
            Ok(Some(doc)) => {
                let path = format!("users/{}/rows/{}", p.uid, doc_id(doc["table"].as_str().unwrap_or_default(), doc["pk"].as_str().unwrap_or_default()));
                writes.push(synced(firestore::update_write(p.auth, &path, &doc, None)?, &mask));
                sent.push((key, version, attempts));
            }
            other => outcomes.push((key, version, attempts, other.map(|_| ()))),
        }
    }
    let mut sent = sent.into_iter();
    for group in batches(writes, BATCH)? {
        let keys: Vec<_> = sent.by_ref().take(group.len()).collect();
        let result = p.fs.commit(p.auth, group).await.map(|_| ());
        if let Err(error) = &result { if error == "login_required" || error == "session_changed" { return Err(error.clone()); } }
        outcomes.extend(keys.into_iter().map(|(key, version, attempts)| (key, version, attempts, result.clone())));
    }
    let written = outcomes.iter().filter(|o| o.3.is_ok()).count();
    p.db.write(|tx| {
        for (key, version, attempts, result) in &outcomes {
            match result {
                Ok(()) => sql(tx.execute("DELETE FROM outbox WHERE key=?1 AND version=?2", params![key, version]))?,
                Err(error) => sql(tx.execute("UPDATE outbox SET attempts=attempts+1, next_attempt_at=?2, last_error=?3 WHERE key=?1",
                    params![key, now + (5_000i64 << (*attempts).min(7)).min(MAX_BACKOFF_MS), error]))?,
            };
        }
        Ok(())
    })?;
    Ok(written)
}

/// Applies the rows changed elsewhere and tells the open pages.
pub(super) async fn pull(p: &Pass<'_>, full: bool) -> Result<(), String> {
    let since = if full { None } else { cursor(p.db, "cursor:rows")? };
    let docs = query_changed(p, "rows", since.as_deref()).await?;
    if docs.is_empty() { return Ok(()); }
    let touched = p.db.write(|tx| {
        sql(tx.execute("INSERT INTO sync_applying VALUES(1)", []))?;
        let mut touched: Vec<&str> = Vec::new();
        for doc in &docs {
            sql(tx.execute_batch("SAVEPOINT sync_row"))?;
            match apply(tx, doc) {
                Ok(table) => {
                    if let Some(table) = table.filter(|t| !touched.contains(t)) { touched.push(table); }
                    sql(tx.execute_batch("RELEASE sync_row"))?;
                }
                // One row this version cannot store (e.g. a profile version taken on both computers) does not stop the others.
                Err(error) => { eprintln!("sync row {}: {error}", doc["name"]); sql(tx.execute_batch("ROLLBACK TO sync_row; RELEASE sync_row"))?; }
            }
            if let Some(time) = doc["fields"]["synced_at"]["timestampValue"].as_str() { set_state(tx, "cursor:rows", time)?; }
        }
        sql(tx.execute("DELETE FROM sync_applying", []))?;
        Ok(touched)
    })?;
    if touched.iter().any(|t| !CLIENT_TABLES.contains(t)) { p.emit("agents-changed", json!({})); }
    if touched.iter().any(|t| CLIENT_TABLES.contains(t)) { p.emit("clients-changed", json!({})); }
    Ok(())
}

/// Stores one remote row unless this computer has an unsent change to it; returns its table if it changed.
fn apply(tx: &Connection, doc: &Value) -> Result<Option<&'static str>, String> {
    let f = firestore::document_fields(doc)?;
    let Some(&(table, keys, local)) = f.get("table").and_then(Value::as_str).and_then(spec) else { return Ok(None) };
    let pk = f.get("pk").and_then(Value::as_str).ok_or("invalid_row")?;
    if sql(pending(tx, &format!("row:{table}:{pk}")))? { return Ok(None); }
    let remote = if f.get("deleted").and_then(Value::as_bool) == Some(true) { None }
        else { Some(f.get("row").and_then(Value::as_str).ok_or("invalid_row")?) };
    if sql(row_json(tx, table, keys, local, pk))?.as_deref() == remote { return Ok(None); }
    let found = by_pk(keys);
    if table == "agent_memory" {
        sql(tx.execute(&format!("DELETE FROM agent_memory_fts WHERE rowid=(SELECT fts_rowid FROM agent_memory WHERE {found})"), [pk]))?;
    }
    let Some(remote) = remote else {
        sql(tx.execute(&format!("DELETE FROM {table} WHERE {found}"), [pk]))?;
        return Ok(Some(table));
    };
    let values: serde_json::Map<String, Value> = serde_json::from_str(remote).map_err(|e| e.to_string())?;
    // Columns a newer or older version on the other computer does not have are left as they are.
    let cols: Vec<String> = sql(columns(tx, table, local))?.into_iter().filter(|col| values.contains_key(col)).collect();
    let set: Vec<String> = cols.iter().filter(|col| !keys.contains(&col.as_str())).map(|col| format!("{col}=excluded.{col}")).collect();
    let upsert = if set.is_empty() { "NOTHING".to_string() } else { format!("UPDATE SET {}", set.join(",")) };
    let select = cols.iter().map(|col| format!("json_extract(?1,'$.{col}')")).collect::<Vec<_>>().join(",");
    sql(tx.execute(&format!("INSERT INTO {table}({}) SELECT {select} WHERE true ON CONFLICT({}) DO {upsert}", cols.join(","), keys.join(",")), [remote]))?;
    if table == "agent_memory" {
        // The search index follows the row, as `memory::add` keeps it: only live memories are searchable.
        let (id, agent, body, live): (String, String, String, bool) = sql(tx.query_row(
            &format!("SELECT id, agent_id, body, superseded_by IS NULL FROM agent_memory WHERE {found}"), [pk],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))))?;
        let rowid = if live {
            sql(tx.execute("INSERT INTO agent_memory_fts(body,agent_id,memory_id) VALUES(?1,?2,?3)", params![body, agent, id]))?;
            Some(tx.last_insert_rowid())
        } else { None };
        sql(tx.execute("UPDATE agent_memory SET fts_rowid=?2 WHERE id=?1", params![id, rowid]))?;
    }
    Ok(Some(table))
}
