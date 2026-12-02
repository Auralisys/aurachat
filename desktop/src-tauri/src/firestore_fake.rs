//! In-memory Firestore for tests, with the REST semantics the sync engine depends on: atomic
//! commits, `updateTime`/`exists` preconditions, update masks (absent fields are removed),
//! REQUEST_TIME transforms, unchanged writes keeping their update time, and the structured
//! queries sync sends. A hook runs before each commit so a test can let another device write
//! between two batches, or interrupt a batch.
use serde_json::{json, Map, Value};
use std::{cmp::Ordering, collections::BTreeMap, future::Future, pin::Pin, sync::Mutex};

pub type HookFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;
/// Receives the commit number (from 1) and its writes; an error aborts that commit unapplied.
pub type Hook = Box<dyn FnMut(usize, &[Value]) -> HookFuture + Send>;

#[derive(Default)]
pub struct Fake {
    docs: Mutex<BTreeMap<String, Value>>,
    clock: Mutex<u64>,
    commits: Mutex<usize>,
    hook: Mutex<Option<Hook>>,
}

impl Fake {
    pub fn set_hook(&self, hook: Hook) { *self.hook.lock().unwrap() = Some(hook); }
    pub fn clear_hook(&self) { *self.hook.lock().unwrap() = None; }
    pub fn commits(&self) -> usize { *self.commits.lock().unwrap() }

    /// The stored document (REST shape) at a full resource name.
    pub fn document(&self, name: &str) -> Option<Value> { self.docs.lock().unwrap().get(name).cloned() }

    pub fn names_under(&self, prefix: &str) -> Vec<String> {
        self.docs.lock().unwrap().keys().filter(|n| n.starts_with(prefix)).cloned().collect()
    }

    fn now(&self) -> String {
        let mut clock = self.clock.lock().unwrap();
        *clock += 1;
        format!("2030-01-01T00:00:00.{:09}Z", *clock)
    }

    pub async fn commit(&self, writes: Vec<Value>) -> Result<Value, String> {
        let number = { let mut n = self.commits.lock().unwrap(); *n += 1; *n };
        // Taken out while it runs, so the other device it drives commits without re-entering it.
        let hook = self.hook.lock().unwrap().take();
        if let Some(mut hook) = hook {
            let outcome = hook(number, &writes).await;
            let mut slot = self.hook.lock().unwrap();
            if slot.is_none() { *slot = Some(hook); }
            outcome?;
        }
        self.apply(writes)
    }

    /// Applies a commit atomically: every precondition is checked before anything is written.
    pub fn apply(&self, writes: Vec<Value>) -> Result<Value, String> {
        let mut docs = self.docs.lock().unwrap();
        for write in &writes {
            let name = write_name(write)?;
            let Some(pre) = write.get("currentDocument") else { continue };
            let current = docs.get(name);
            if let Some(exists) = pre.get("exists").and_then(Value::as_bool) {
                if exists != current.is_some() { return Err("conversation_conflict".into()); }
            }
            if let Some(time) = pre.get("updateTime").and_then(Value::as_str) {
                if current.and_then(|d| d["updateTime"].as_str()) != Some(time) { return Err("conversation_conflict".into()); }
            }
        }
        let time = self.now();
        let mut results = Vec::new();
        for write in writes {
            if let Some(name) = write.get("delete").and_then(Value::as_str) {
                docs.remove(name);
                results.push(json!({}));
                continue;
            }
            let update = &write["update"];
            let name = update["name"].as_str().ok_or("invalid_write")?.to_string();
            let previous = docs.get(&name).cloned();
            let incoming = update["fields"].as_object().cloned().unwrap_or_default();
            let mut fields = match write.get("updateMask").and_then(|m| m["fieldPaths"].as_array()) {
                Some(paths) => {
                    let mut fields = previous.as_ref().and_then(|d| d["fields"].as_object().cloned()).unwrap_or_default();
                    for path in paths {
                        let segments = split_path(path.as_str().ok_or("invalid_mask")?);
                        set_path(&mut fields, &segments, lookup(&incoming, &segments).cloned());
                    }
                    fields
                }
                None => incoming,
            };
            for transform in write["updateTransforms"].as_array().into_iter().flatten() {
                if transform["setToServerValue"] == "REQUEST_TIME" {
                    let segments = split_path(transform["fieldPath"].as_str().ok_or("invalid_transform")?);
                    set_path(&mut fields, &segments, Some(json!({"timestampValue":time})));
                }
            }
            let fields = Value::Object(fields);
            let unchanged = previous.as_ref().is_some_and(|d| d["fields"] == fields);
            let update_time = if unchanged { previous.as_ref().unwrap()["updateTime"].as_str().unwrap().to_string() } else { time.clone() };
            let create_time = previous.as_ref().and_then(|d| d["createTime"].as_str().map(str::to_string)).unwrap_or_else(|| time.clone());
            docs.insert(name.clone(), json!({"name":name,"fields":fields,"createTime":create_time,"updateTime":update_time}));
            results.push(json!({"updateTime":update_time}));
        }
        Ok(json!({"writeResults":results,"commitTime":time}))
    }

    /// `fields` keeps only those top-level fields, like a REST field mask.
    pub fn get(&self, name: &str, fields: &[&str]) -> Option<Value> {
        let mut doc = self.document(name)?;
        if !fields.is_empty() {
            if let Some(object) = doc["fields"].as_object_mut() {
                object.retain(|key, _| fields.iter().any(|f| f.split('.').next() == Some(key.as_str())));
            }
        }
        Some(doc)
    }

    /// Direct children of `collection` (a full resource name), in name order.
    pub fn list(&self, collection: &str) -> Vec<Value> {
        let prefix = format!("{collection}/");
        self.docs.lock().unwrap().iter()
            .filter(|(name, _)| name.strip_prefix(&prefix).is_some_and(|rest| !rest.contains('/')))
            .map(|(_, doc)| doc.clone()).collect()
    }

    /// What `list_documents` asks for: the children of the collection at a REST URL (the host is
    /// ignored), keeping only the masked top-level fields.
    pub fn list_url(&self, url: &str, fields: &[&str]) -> Result<Vec<Value>, String> {
        let url = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
        let name = url.path().strip_prefix("/v1/").ok_or("invalid_collection_url")?.trim_end_matches('/').to_string();
        let mut documents = self.list(&name);
        if !fields.is_empty() {
            for doc in &mut documents {
                if let Some(object) = doc["fields"].as_object_mut() { object.retain(|key, _| fields.contains(&key.as_str())); }
            }
        }
        Ok(documents)
    }

    /// A structured query over the direct children of `parent` (a full resource name).
    pub fn query(&self, parent: &str, query: &Value) -> Result<Vec<Value>, String> {
        let collection = query["from"][0]["collectionId"].as_str().ok_or("invalid_query")?;
        let mut found = self.list(&format!("{}/{collection}", parent.trim_end_matches('/')));
        if let Some(filter) = query.get("where") {
            let filter = filter.get("fieldFilter").ok_or("unsupported_filter")?;
            let path = filter["field"]["fieldPath"].as_str().ok_or("invalid_filter")?;
            let op = filter["op"].as_str().ok_or("invalid_filter")?;
            let target = key(&filter["value"]);
            found.retain(|doc| field(doc, path).is_some_and(|value| {
                let value = key(value);
                // Firestore filters only match values of the filter's type: `null < 5` is not a match.
                if std::mem::discriminant(&value) != std::mem::discriminant(&target) { return false; }
                let ordering = value.cmp(&target);
                match op {
                    "GREATER_THAN" => ordering == Ordering::Greater,
                    "GREATER_THAN_OR_EQUAL" => ordering != Ordering::Less,
                    "LESS_THAN" => ordering == Ordering::Less,
                    "LESS_THAN_OR_EQUAL" => ordering != Ordering::Greater,
                    "EQUAL" => ordering == Ordering::Equal,
                    _ => false,
                }
            }));
        }
        let order: Vec<(String, bool)> = query["orderBy"].as_array().into_iter().flatten()
            .filter_map(|o| Some((o["field"]["fieldPath"].as_str()?.to_string(), o["direction"] == "DESCENDING"))).collect();
        // Documents without an ordered field are not returned, as in Firestore.
        found.retain(|doc| order.iter().all(|(path, _)| path == "__name__" || field(doc, path).is_some()));
        let compare = |a: &Value, b: &Value| {
            for (path, descending) in &order {
                let ordering = sort_key(a, path).cmp(&sort_key(b, path));
                let ordering = if *descending { ordering.reverse() } else { ordering };
                if ordering != Ordering::Equal { return ordering; }
            }
            a["name"].as_str().cmp(&b["name"].as_str())
        };
        found.sort_by(compare);
        if let Some(start) = query.get("startAt") {
            let values = start["values"].as_array().cloned().unwrap_or_default();
            let before = start["before"].as_bool().unwrap_or(false);
            found.retain(|doc| {
                let mut ordering = Ordering::Equal;
                for ((path, descending), value) in order.iter().zip(&values) {
                    let o = sort_key(doc, path).cmp(&key(value));
                    let o = if *descending { o.reverse() } else { o };
                    if o != Ordering::Equal { ordering = o; break; }
                }
                if before { ordering != Ordering::Less } else { ordering == Ordering::Greater }
            });
        }
        if let Some(limit) = query["limit"].as_u64() { found.truncate(limit as usize); }
        Ok(found)
    }
}

fn write_name(write: &Value) -> Result<&str, String> {
    write.get("delete").and_then(Value::as_str).or_else(|| write["update"]["name"].as_str()).ok_or_else(|| "invalid_write".into())
}

fn split_path(path: &str) -> Vec<String> {
    let (mut out, mut current, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = path.chars();
    while let Some(c) = chars.next() {
        match c {
            '`' => quoted = !quoted,
            '\\' if quoted => { if let Some(next) = chars.next() { current.push(next); } }
            '.' if !quoted => out.push(std::mem::take(&mut current)),
            c => current.push(c),
        }
    }
    out.push(current);
    out
}

fn lookup<'a>(fields: &'a Map<String, Value>, path: &[String]) -> Option<&'a Value> {
    let value = fields.get(&path[0])?;
    if path.len() == 1 { return Some(value); }
    lookup(value["mapValue"]["fields"].as_object()?, &path[1..])
}

fn set_path(fields: &mut Map<String, Value>, path: &[String], value: Option<Value>) {
    if path.len() == 1 {
        match value { Some(v) => { fields.insert(path[0].clone(), v); } None => { fields.remove(&path[0]); } }
        return;
    }
    let entry = fields.entry(path[0].clone()).or_insert_with(|| json!({"mapValue":{"fields":{}}}));
    if !entry["mapValue"]["fields"].is_object() { *entry = json!({"mapValue":{"fields":{}}}); }
    set_path(entry["mapValue"]["fields"].as_object_mut().unwrap(), &path[1..], value);
}

fn field<'a>(doc: &'a Value, path: &str) -> Option<&'a Value> { lookup(doc["fields"].as_object()?, &split_path(path)) }

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key { Null, Int(i64), Text(String) }

fn key(value: &Value) -> Key {
    if let Some(n) = value["integerValue"].as_str().and_then(|n| n.parse().ok()) { return Key::Int(n); }
    for kind in ["timestampValue", "stringValue", "referenceValue"] {
        if let Some(text) = value[kind].as_str() { return Key::Text(text.into()); }
    }
    Key::Null
}

fn sort_key(doc: &Value, path: &str) -> Key {
    if path == "__name__" { return Key::Text(doc["name"].as_str().unwrap_or_default().into()); }
    field(doc, path).map(key).unwrap_or(Key::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, fields: Value) -> Value { json!({"update":{"name":name,"fields":fields}}) }

    #[test]
    fn commits_are_atomic_and_masks_remove_absent_fields() {
        let fake = Fake::default();
        let first = fake.apply(vec![write("d/a", json!({"x":{"integerValue":"1"},"lock":{"stringValue":"me"}}))]).unwrap();
        let time = first["writeResults"][0]["updateTime"].as_str().unwrap().to_string();
        // A stale precondition rejects the whole commit, including the valid write before it.
        let stale = json!({"update":{"name":"d/a","fields":{}},"currentDocument":{"updateTime":"old"}});
        assert_eq!(fake.apply(vec![write("d/b", json!({})), stale]).unwrap_err(), "conversation_conflict");
        assert!(fake.document("d/b").is_none());
        // Masked write: listed but absent fields are deleted, unlisted ones kept, transforms applied.
        let mut masked = write("d/a", json!({"y":{"integerValue":"2"}}));
        masked["updateMask"] = json!({"fieldPaths":["y","lock"]});
        masked["updateTransforms"] = json!([{"fieldPath":"at","setToServerValue":"REQUEST_TIME"}]);
        masked["currentDocument"] = json!({"updateTime":time});
        fake.apply(vec![masked]).unwrap();
        let doc = fake.document("d/a").unwrap();
        assert!(doc["fields"].get("lock").is_none());
        assert_eq!(doc["fields"]["x"]["integerValue"], "1");
        assert!(doc["fields"]["at"]["timestampValue"].is_string());
        // Writing identical content keeps the update time.
        let same = doc["fields"].clone();
        let result = fake.apply(vec![write("d/a", same)]).unwrap();
        assert_eq!(result["writeResults"][0]["updateTime"], doc["updateTime"]);
        assert_eq!(split_path("a.`b.c`.d"), ["a", "b.c", "d"]);
    }
}
