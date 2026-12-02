//! Readers of the records written by Codex, Claude Code and the Copilot CLI. Transcripts are read
//! incrementally (only the bytes appended since the last scan) and folded into a `Track`, the small
//! state machine from which the registry derives status, error and last request of a session.
use super::util::*;
use super::{ExtError, Quota};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::{HashMap, HashSet, VecDeque}, io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}};

pub const CODEX: &str = "codex";
pub const CLAUDE: &str = "claude";
pub const COPILOT: &str = "copilot";

/// What one source (a transcript or a database) says about a session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub title: Option<String>,
    /// Title chosen by the user, which wins over generated ones.
    pub title_custom: bool,
    pub first_user: Option<String>,
    pub cwd: Option<String>,
    pub origin: Option<String>,
    pub started_at: i64,
    pub updated_at: i64,
    pub last_user_text: Option<String>,
    /// A turn started and did not finish yet.
    pub open: bool,
    pub aborted: bool,
    pub error: Option<ExtError>,
    pub limit: bool,
    /// Last moment the session was asked to work: identifies one blocking event.
    pub blocked_at: i64,
    /// Only the head and the tail of a very large transcript were read.
    pub partial: bool,
    /// Codex: latest reset of a rate-limit window observed at 100%.
    pub full_reset: Option<i64>,
    /// The transcript was read from its start by a version that indexes its text; rows without it
    /// are read once more so that their conversation becomes searchable.
    pub indexed: bool,
    /// Requests and answers read in this pass, newest last, for the search index (never stored here).
    #[serde(skip)]
    pub said: VecDeque<String>,
    #[serde(skip)]
    pub said_bytes: usize,
    /// Hash of the last text said: the tools often write the same message twice in a row, sometimes
    /// across two scans, so it is stored with the track.
    pub said_last: u64,
    /// This pass read the transcript from its start: its indexed text is replaced, not extended.
    #[serde(skip)]
    pub reread: bool,
}

/// Bytes of the most recent conversation text kept searchable for one session.
pub const TEXT_KEEP: usize = 256 << 10;
/// Longest piece of text indexed as one row (longer messages are split).
const PIECE: usize = 4000;

impl Track {
    /// Records a request or an answer for the search index, keeping only the newest `TEXT_KEEP` bytes.
    pub fn say(&mut self, text: &str) {
        let mut rest = text.trim();
        if rest.is_empty() || fnv(rest.as_bytes()) == self.said_last { return; }
        self.said_last = fnv(rest.as_bytes());
        while !rest.is_empty() {
            let mut end = rest.len().min(PIECE);
            while !rest.is_char_boundary(end) { end -= 1; }
            if end < rest.len() {
                if let Some(space) = rest[..end].rfind(char::is_whitespace).filter(|s| *s > PIECE / 2) { end = space; }
            }
            let piece = rest[..end].trim();
            if !piece.is_empty() {
                self.said_bytes += piece.len();
                self.said.push_back(piece.to_string());
            }
            rest = rest[end..].trim_start();
        }
        while self.said_bytes > TEXT_KEEP && self.said.len() > 1 {
            if let Some(old) = self.said.pop_front() { self.said_bytes -= old.len(); }
        }
    }

    pub fn touch(&mut self, at: i64) {
        if at <= 0 { return; }
        if self.started_at == 0 || at < self.started_at { self.started_at = at; }
        if at > self.updated_at { self.updated_at = at; }
    }

    pub fn user(&mut self, text: &str, at: i64) {
        let text = text.trim();
        if text.is_empty() { return; }
        self.touch(at);
        if self.first_user.is_none() { self.first_user = Some(oneline(text, 300)); }
        self.last_user_text = Some(clip(text, 2000));
        self.open = true;
        self.aborted = false;
        if !self.limit { self.error = None; }
        self.blocked_at = at.max(self.blocked_at);
    }

    /// A turn started (no output yet).
    pub fn start(&mut self, at: i64) {
        self.touch(at);
        self.open = true;
        self.aborted = false;
        self.blocked_at = at.max(self.blocked_at);
    }

    /// The model produced output or a tool ran: whatever blocked the session is over.
    pub fn working(&mut self, at: i64) {
        self.touch(at);
        self.open = true;
        self.aborted = false;
        self.limit = false;
        self.error = None;
        self.blocked_at = at.max(self.blocked_at);
    }

    pub fn answer(&mut self, at: i64) {
        self.touch(at);
        self.open = false;
        self.aborted = false;
        self.limit = false;
        self.error = None;
    }

    pub fn end(&mut self, at: i64) {
        self.touch(at);
        self.open = false;
    }

    pub fn abort(&mut self, at: i64) {
        self.touch(at);
        self.open = false;
        self.aborted = true;
    }

    pub fn fail(&mut self, at: i64, code: &str, message: &str, limit: bool, resets_at: Option<i64>) {
        self.touch(at);
        self.open = false;
        self.limit = limit;
        self.error = Some(ExtError { code: code.to_string(), message: clip(message.trim(), 600), resets_at });
    }
}

pub fn at_of(v: &Value) -> i64 { v["timestamp"].as_str().and_then(parse_iso_ms).unwrap_or(0) }

pub fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(items) => items.iter().filter_map(|item| match item {
            Value::String(text) => Some(text.as_str()),
            _ if matches!(item["type"].as_str(), Some("text" | "input_text" | "output_text")) => item["text"].as_str(),
            _ => None,
        }).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Texts injected by the tools themselves (environment, instructions, command wrappers).
pub fn synthetic(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with('<') || text.starts_with("# AGENTS.md instructions") || text.starts_with("Caveat:")
}

fn limit_text(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("usage limit") || lower.contains("rate limit") || lower.contains("session limit") || lower.contains("weekly limit")
        || (lower.contains("limit") && (lower.contains("resets") || lower.contains("hit your") || lower.contains("try again at")))
        || lower.contains("quota")
}

pub type Handler = fn(&mut Track, &Value, &mut Vec<Quota>);

pub fn handler(source: &str) -> Handler {
    match source { CODEX => codex_line, CLAUDE => claude_line, _ => copilot_line }
}

// ---------------------------------------------------------------- Codex

fn window_of(minutes: i64) -> Option<&'static str> {
    match minutes { 300 => Some("5h"), 10_080 => Some("7d"), _ => None }
}

/// Quotas from a Codex `token_count` event: the only values Codex itself reports.
pub fn codex_quotas(limits: &Value, at: i64) -> (Vec<Quota>, Option<i64>) {
    let plan = limits["plan_type"].as_str().map(str::to_string);
    let mut quotas = Vec::new();
    let mut full = None;
    for key in ["primary", "secondary"] {
        let window = &limits[key];
        let Some(minutes) = window["window_minutes"].as_i64() else { continue };
        let Some(name) = window_of(minutes) else { continue };
        let used = window["used_percent"].as_f64();
        let resets = window["resets_at"].as_i64().map(|s| if s < 100_000_000_000 { s * 1000 } else { s })
            .or_else(|| window["resets_in_seconds"].as_i64().map(|s| at + s * 1000));
        if used.is_some_and(|u| u >= 99.5) { full = full.max(resets); }
        quotas.push(Quota { source: CODEX.into(), window: name.into(), used_percent: used, resets_at: resets, credits: None,
            plan: plan.clone(), observed_at: at, verified: true });
    }
    let credits = &limits["credits"];
    if credits.is_object() {
        let balance = credits["balance"].as_str().and_then(|b| b.trim().parse::<f64>().ok()).or_else(|| credits["balance"].as_f64());
        if balance.is_some() || credits["has_credits"].is_boolean() {
            quotas.push(Quota { source: CODEX.into(), window: "credits".into(), used_percent: None, resets_at: None, credits: balance,
                plan: plan.clone(), observed_at: at, verified: true });
        }
    }
    (quotas, full)
}

fn codex_fail(track: &mut Track, error: &Value, at: i64) {
    let message = error["message"].as_str().map(str::to_string).unwrap_or_else(|| error.as_str().unwrap_or("").to_string());
    let info = &error["codex_error_info"];
    let code = info.as_str().map(str::to_string)
        .or_else(|| info.as_object().and_then(|o| o.keys().next().cloned()))
        .unwrap_or_else(|| "error".into());
    let limit = code.contains("usage_limit") || code.contains("rate_limit") || limit_text(&message);
    let resets = if limit { track.full_reset.filter(|r| *r > at - DAY_MS).or_else(|| parse_reset(&message, at, &local_offset_ms)) } else { None };
    track.fail(at, &code, &message, limit, resets);
}

pub fn codex_line(track: &mut Track, v: &Value, quotas: &mut Vec<Quota>) {
    let at = at_of(v);
    let p = &v["payload"];
    match v["type"].as_str().unwrap_or("") {
        "session_meta" => {
            if let Some(cwd) = p["cwd"].as_str() { track.cwd = Some(cwd.into()); }
            if let Some(origin) = p["git"]["repository_url"].as_str() { track.origin = Some(origin.into()); }
            track.touch(p["timestamp"].as_str().and_then(parse_iso_ms).unwrap_or(at));
        }
        "turn_context" => if let Some(cwd) = p["cwd"].as_str() { track.cwd = Some(cwd.into()); },
        "event_msg" => match p["type"].as_str().unwrap_or("") {
            "task_started" | "turn_started" => track.start(at),
            "user_message" => { let text = p["message"].as_str().unwrap_or(""); if !synthetic(text) { track.user(text, at); track.say(text); } }
            "agent_message" => { track.say(p["message"].as_str().unwrap_or("")); track.working(at) }
            "agent_reasoning" | "exec_command_begin" | "patch_apply_begin" => track.working(at),
            "task_complete" | "turn_complete" => {
                if p["error"].is_object() || p["error"].is_string() { codex_fail(track, &p["error"], at) } else { track.answer(at) }
            }
            "turn_aborted" => track.abort(at),
            "error" => codex_fail(track, p, at),
            "token_count" => if p["rate_limits"].is_object() {
                let (found, full) = codex_quotas(&p["rate_limits"], at);
                quotas.extend(found);
                track.full_reset = full;
                track.touch(at);
            },
            "thread_name_updated" | "thread_renamed" => if let Some(name) = p["name"].as_str().or(p["thread_name"].as_str()) {
                track.title = Some(oneline(name, 200));
                track.title_custom = true;
            },
            _ => track.touch(at),
        },
        "response_item" => match p["type"].as_str().unwrap_or("") {
            "message" if p["role"] == "user" => { let text = text_of(&p["content"]); if !synthetic(&text) { track.user(&text, at); track.say(&text); } }
            "message" if p["role"] == "assistant" => { track.say(&text_of(&p["content"])); track.working(at) }
            "message" | "function_call" | "custom_tool_call" | "local_shell_call" | "web_search_call" | "reasoning"
                | "function_call_output" | "custom_tool_call_output" => track.working(at),
            _ => track.touch(at),
        },
        "compacted" => track.touch(at),
        _ => {}
    }
}

// ---------------------------------------------------------------- Claude Code

fn claude_window(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    if lower.contains("weekly") { "7d" } else if lower.contains("session limit") || lower.contains("5-hour") || lower.contains("5 hour") { "5h" } else { "unknown" }
}

fn claude_prompt(track: &mut Track, text: &str, at: i64) {
    let trimmed = text.trim_start();
    if trimmed.starts_with("[Request interrupted") { track.abort(at) }
    else if !synthetic(trimmed) { track.user(text, at); track.say(text) }
}

pub fn claude_line(track: &mut Track, v: &Value, quotas: &mut Vec<Quota>) {
    if v["isSidechain"].as_bool() == Some(true) { return; }
    let at = at_of(v);
    if let Some(cwd) = v["cwd"].as_str() { track.cwd = Some(cwd.into()); }
    match v["type"].as_str().unwrap_or("") {
        "user" => {
            if v["isMeta"].as_bool() == Some(true) || v["isCompactSummary"].as_bool() == Some(true) { track.touch(at); return; }
            match &v["message"]["content"] {
                Value::String(text) => claude_prompt(track, text, at),
                Value::Array(items) => for item in items {
                    match item["type"].as_str() {
                        Some("text") => claude_prompt(track, item["text"].as_str().unwrap_or(""), at),
                        Some("tool_result") => track.working(at),
                        _ => {}
                    }
                },
                _ => {}
            }
        }
        "assistant" => {
            let message = &v["message"];
            if v["isApiErrorMessage"].as_bool() == Some(true) || v["error"].is_string() {
                let text = text_of(&message["content"]);
                let code = v["error"].as_str().unwrap_or("api_error");
                let limit = code.contains("rate_limit") || limit_text(&text);
                let resets = if limit { parse_reset(&text, at, &local_offset_ms) } else { None };
                track.fail(at, code, &text, limit, resets);
                if limit {
                    quotas.push(Quota { source: CLAUDE.into(), window: claude_window(&text).into(), used_percent: None, resets_at: resets,
                        credits: None, plan: None, observed_at: at, verified: resets.is_some() });
                }
                return;
            }
            let items = message["content"].as_array().cloned().unwrap_or_default();
            let tool = items.iter().any(|i| i["type"] == "tool_use") || message["stop_reason"] == "tool_use";
            let said: Vec<&str> = items.iter().filter(|i| i["type"] == "text").filter_map(|i| i["text"].as_str()).collect();
            track.say(&said.join("\n"));
            let text = said.iter().any(|t| !t.trim().is_empty());
            if tool || !text { track.working(at) } else { track.answer(at) }
        }
        "system" => track.touch(at),
        "summary" => if !track.title_custom { if let Some(text) = v["summary"].as_str() { track.title = Some(oneline(text, 200)); } },
        "custom-title" => if let Some(text) = v["customTitle"].as_str() { track.title = Some(oneline(text, 200)); track.title_custom = true; },
        "ai-title" => if !track.title_custom { if let Some(text) = v["aiTitle"].as_str() { track.title = Some(oneline(text, 200)); } },
        _ => {}
    }
}

// ---------------------------------------------------------------- Copilot CLI

fn copilot_fail(track: &mut Track, d: &Value, at: i64) {
    let call = if d["modelCall"].is_object() { &d["modelCall"] } else { d };
    let status = call["status"].as_i64().or_else(|| call["statusCode"].as_i64());
    let code = call["errorCode"].as_str().or(d["errorType"].as_str()).map(str::to_string)
        .or_else(|| status.map(|s| s.to_string())).unwrap_or_else(|| "error".into());
    let message = call["errorMessage"].as_str().or(call["message"].as_str()).or(d["message"].as_str()).or(d["error"].as_str())
        .map(str::to_string).unwrap_or_else(|| format!("errore {code}"));
    let lower = code.to_lowercase();
    let limit = status == Some(429) || lower.contains("rate") || lower.contains("quota") || lower.contains("limit") || limit_text(&message);
    let resets = if limit { parse_reset(&message, at, &local_offset_ms) } else { None };
    track.fail(at, &code, &message, limit, resets);
}

pub fn copilot_line(track: &mut Track, v: &Value, _quotas: &mut Vec<Quota>) {
    let at = at_of(v);
    let d = &v["data"];
    match v["type"].as_str().unwrap_or("") {
        "session.start" => {
            if let Some(cwd) = d["context"]["cwd"].as_str().or(d["cwd"].as_str()) { track.cwd = Some(cwd.into()); }
            track.touch(d["startTime"].as_str().and_then(parse_iso_ms).unwrap_or(at));
        }
        "user.message" => { let text = text_of(&d["content"]); if !synthetic(&text) { track.user(&text, at); track.say(&text); } }
        "assistant.turn_start" => track.start(at),
        "assistant.message" => {
            let text = text_of(&d["content"]);
            track.say(&text);
            let tools = d["toolRequests"].as_array().is_some_and(|t| !t.is_empty());
            if tools || text.trim().is_empty() { track.working(at) } else { track.answer(at) }
        }
        "tool.execution_start" | "tool.execution_complete" | "assistant.reasoning" => track.working(at),
        "abort" => track.abort(at),
        "model.model_call_failure" | "session.error" => copilot_fail(track, d, at),
        "session.shutdown" => if track.open { track.abort(at) } else { track.end(at) },
        "session.title_changed" | "session.rename" => if let Some(title) = d["title"].as_str().or(d["name"].as_str()) {
            track.title = Some(oneline(title, 200));
            track.title_custom = true;
        },
        _ => track.touch(at),
    }
}

// ---------------------------------------------------------------- incremental reading

/// Where the previous scan stopped in a transcript.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileMark { pub offset: u64, pub size: u64, pub mtime: i64, pub head: String }

/// Above this many unread bytes only the head and the tail of a transcript are read.
pub const BIG: u64 = 8 << 20;
const HEAD_KEEP: u64 = 1 << 20;
const TAIL_KEEP: u64 = 4 << 20;
const HEAD_HASH: u64 = 4096;

fn head_of(file: &mut std::fs::File, len: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = vec![0; len as usize];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn same_head(file: &mut std::fs::File, size: u64, head: &str) -> bool {
    let Some((len, hash)) = head.split_once(':') else { return false };
    let Ok(len) = len.parse::<u64>() else { return false };
    len <= size && head_of(file, len).is_ok_and(|bytes| format!("{:x}", fnv(&bytes)) == hash)
}

/// Feeds the complete lines of `[from, to)`; returns the offset after the last consumed line.
/// The final fragment without a newline is consumed only when `last` and it is already valid JSON.
fn feed(file: &mut std::fs::File, from: u64, to: u64, skip_first: bool, last: bool, on_line: &mut dyn FnMut(&Value)) -> std::io::Result<u64> {
    let mut bytes = vec![0; (to - from) as usize];
    file.seek(SeekFrom::Start(from))?;
    file.read_exact(&mut bytes)?;
    let mut start = 0;
    if skip_first {
        match bytes.iter().position(|b| *b == b'\n') { Some(i) => start = i + 1, None => return Ok(from) }
    }
    let mut consumed = start;
    while start < bytes.len() {
        let (end, complete) = match bytes[start..].iter().position(|b| *b == b'\n') { Some(i) => (start + i, true), None => (bytes.len(), false) };
        let line = bytes[start..end].strip_suffix(b"\r").unwrap_or(&bytes[start..end]);
        let parsed = if line.iter().all(u8::is_ascii_whitespace) { None } else { serde_json::from_slice::<Value>(line).ok() };
        if !complete && !(last && parsed.is_some()) { break; }
        if let Some(value) = parsed { on_line(&value); }
        start = if complete { end + 1 } else { end };
        consumed = start;
    }
    Ok(from + consumed as u64)
}

/// Reads what was appended to `path` since `prev`. A shrunk or replaced file is read again from the
/// start with a fresh track. `None` when the file did not change since the previous scan.
pub fn read_appended(path: &Path, prev: Option<&FileMark>, track: &mut Track, quotas: &mut Vec<Quota>, handler: Handler) -> std::io::Result<Option<FileMark>> {
    let meta = std::fs::metadata(path)?;
    let (size, mtime) = (meta.len(), mtime_ms(&meta));
    if prev.is_some_and(|p| p.size == size && p.mtime == mtime) { return Ok(None); }
    // std opens with read/write/delete sharing on Windows: the tool keeps writing undisturbed.
    let mut file = std::fs::File::open(path)?;
    let mut offset = 0;
    if let Some(prev) = prev { if size >= prev.offset && same_head(&mut file, size, &prev.head) { offset = prev.offset; } }
    if offset == 0 { *track = Track { indexed: true, reread: true, ..Track::default() }; }
    let head = head_of(&mut file, size.min(HEAD_HASH))?;
    let head = format!("{}:{:x}", head.len(), fnv(&head));
    let mut on_line = |value: &Value| handler(track, value, quotas);
    let end = if size - offset > BIG {
        if offset == 0 { feed(&mut file, 0, HEAD_KEEP, false, false, &mut on_line)?; }
        let tail = size - TAIL_KEEP;
        let end = feed(&mut file, tail, size, true, true, &mut on_line)?;
        track.partial = true;
        end
    } else {
        feed(&mut file, offset, size, false, true, &mut on_line)?
    };
    Ok(Some(FileMark { offset: end, size, mtime, head }))
}

// ---------------------------------------------------------------- listings

/// A session as listed by its source, before its transcript is read.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub id: String,
    pub source: &'static str,
    pub native_id: String,
    pub transcript: Option<PathBuf>,
    /// Metadata kept by the tool's own database (title, folder, times, sometimes the last request).
    pub meta: Track,
    /// Status rebuilt from the tool's database, used when the transcript is gone.
    pub history: Option<Track>,
    /// `history` was looked up in this listing (even when nothing was found); otherwise the stored one is kept.
    pub history_checked: bool,
    /// Codex: a writer lock exists. Copilot: a live process holds the session.
    pub lock: bool,
}

pub struct Listing { pub found: Vec<Found>, pub complete: bool }

fn secs_or_ms(value: Option<i64>) -> i64 {
    match value { Some(v) if v > 0 && v < 100_000_000_000 => v * 1000, Some(v) if v > 0 => v, _ => 0 }
}

fn uuid_tail(stem: &str) -> Option<&str> {
    let tail = stem.get(stem.len().checked_sub(36)?..)?;
    (tail.len() == 36 && tail.chars().all(|c| c.is_ascii_hexdigit() || c == '-') && tail.matches('-').count() == 4).then_some(tail)
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, keep: &dyn Fn(&Path) -> bool) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() { if depth > 0 { walk(&path, depth - 1, out, keep); } }
        else if kind.is_file() && keep(&path) { out.push(path); }
    }
}

/// Codex: threads of `state_5.sqlite` (archived and subagent threads excluded) with their rollouts,
/// plus rollouts the database does not know. `history_needed(id, updated_at)` asks whether a thread
/// without rollout must be rebuilt from `thread_history_1.sqlite`.
pub fn list_codex(root: &Path, history_needed: &dyn Fn(&str, i64) -> bool) -> Listing {
    let mut listing = Listing { found: vec![], complete: true };
    if !root.is_dir() { return listing; }
    let mut known = HashSet::new();
    let state = root.join("state_5.sqlite");
    if state.is_file() {
        match open_ro(&state) {
            Some(conn) => codex_threads(&conn, root, &mut listing.found, &mut known),
            None => listing.complete = false,
        }
    }
    let missing: Vec<usize> = listing.found.iter().enumerate()
        .filter(|(_, f)| f.transcript.is_none() && history_needed(&f.id, f.meta.updated_at)).map(|(i, _)| i).collect();
    if !missing.is_empty() {
        if let Some(conn) = open_ro(&root.join("thread_history_1.sqlite")) {
            for i in missing {
                let found = &mut listing.found[i];
                found.history = codex_history(&conn, &found.native_id);
                found.history_checked = true;
            }
        }
    }
    let mut rollouts = Vec::new();
    walk(&root.join("sessions"), 4, &mut rollouts, &|p| p.extension().is_some_and(|e| e == "jsonl")
        && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rollout-")));
    for path in rollouts {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let Some(uuid) = uuid_tail(&stem) else { continue };
        if known.contains(uuid) { continue; }
        known.insert(uuid.to_string());
        listing.found.push(Found { id: format!("codex:{uuid}"), source: CODEX, native_id: uuid.into(), transcript: Some(path), ..Default::default() });
    }
    for found in &mut listing.found {
        found.lock = root.join("thread-writer-locks").join(format!("{}.lock", found.native_id)).is_file();
    }
    listing
}

fn codex_threads(conn: &rusqlite::Connection, root: &Path, out: &mut Vec<Found>, known: &mut HashSet<String>) {
    let cols = columns(conn, "threads");
    if !cols.contains("id") { return; }
    let pick = |name: &str| if cols.contains(name) { name.to_string() } else { "NULL".to_string() };
    let created = if cols.contains("created_at_ms") { "created_at_ms".to_string() } else { pick("created_at") };
    let updated = if cols.contains("updated_at_ms") { "updated_at_ms".to_string() } else { pick("updated_at") };
    let sql = format!("SELECT id, {}, {created}, {updated}, {}, {}, {}, {}, {}, {} FROM threads",
        pick("rollout_path"), pick("cwd"), pick("title"), pick("first_user_message"), pick("archived"), pick("thread_source"), pick("git_origin_url"));
    let Ok(mut statement) = conn.prepare(&sql) else { return };
    let rows = statement.query_map([], |r| Ok((
        r.get::<_, String>(0)?, r.get::<_, Option<String>>(1).ok().flatten(), r.get::<_, Option<i64>>(2).ok().flatten(),
        r.get::<_, Option<i64>>(3).ok().flatten(), r.get::<_, Option<String>>(4).ok().flatten(), r.get::<_, Option<String>>(5).ok().flatten(),
        r.get::<_, Option<String>>(6).ok().flatten(), r.get::<_, Option<i64>>(7).ok().flatten(), r.get::<_, Option<String>>(8).ok().flatten(),
        r.get::<_, Option<String>>(9).ok().flatten())));
    let Ok(rows) = rows else { return };
    for (id, rollout, created, updated, cwd, title, first, archived, origin_source, origin) in rows.flatten() {
        known.insert(id.clone());
        if archived.unwrap_or(0) != 0 || origin_source.as_deref() == Some("subagent") { continue; }
        let transcript = rollout.as_deref().filter(|p| !p.is_empty()).map(PathBuf::from).and_then(|path| {
            if path.is_file() { return Some(path); }
            let archived = root.join("archived_sessions").join(path.file_name()?);
            archived.is_file().then_some(archived)
        });
        let first = first.filter(|t| !t.trim().is_empty() && !synthetic(t));
        let meta = Track {
            title: title.filter(|t| !t.trim().is_empty()).map(|t| oneline(&t, 200)),
            first_user: first.as_deref().map(|t| oneline(t, 300)),
            cwd: cwd.filter(|c| !c.is_empty()), origin: origin.filter(|o| !o.is_empty()),
            started_at: secs_or_ms(created), updated_at: secs_or_ms(updated).max(secs_or_ms(created)),
            ..Default::default()
        };
        out.push(Found { id: format!("codex:{id}"), source: CODEX, native_id: id, transcript, meta, ..Default::default() });
    }
}

pub fn item_text(item: &Value) -> String {
    if let Some(text) = item["text"].as_str() { return text.to_string(); }
    text_of(&item["content"])
}

/// Last turn of a thread from Codex's own history database.
pub fn codex_history(conn: &rusqlite::Connection, thread: &str) -> Option<Track> {
    use rusqlite::OptionalExtension;
    let turn: Option<(String, Option<String>, Option<i64>, Option<i64>)> = conn.query_row(
        "SELECT status, error_json, started_at, completed_at FROM thread_turns WHERE thread_id=?1 ORDER BY rollout_ordinal DESC LIMIT 1",
        [thread], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional().ok().flatten();
    let user: Option<(String, i64)> = conn.query_row(
        "SELECT item_json, created_at_ms FROM thread_items WHERE thread_id=?1 AND item_type='userMessage' ORDER BY rollout_ordinal DESC LIMIT 1",
        [thread], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
    let first: Option<String> = conn.query_row(
        "SELECT item_json FROM thread_items WHERE thread_id=?1 AND item_type='userMessage' ORDER BY rollout_ordinal ASC LIMIT 1",
        [thread], |r| r.get(0)).optional().ok().flatten();
    if turn.is_none() && user.is_none() { return None; }
    let mut track = Track::default();
    if let Some(text) = first.and_then(|j| serde_json::from_str::<Value>(&j).ok()).map(|v| item_text(&v)).filter(|t| !synthetic(t)) {
        track.first_user = Some(oneline(&text, 300));
    }
    if let Some((json, at)) = user {
        let text = serde_json::from_str::<Value>(&json).map(|v| item_text(&v)).unwrap_or_default();
        if !synthetic(&text) { track.user(&text, at); }
    }
    if let Some((status, error, started, completed)) = turn {
        let started = secs_or_ms(started);
        let at = secs_or_ms(completed).max(started);
        track.start(started);
        match status.as_str() {
            "completed" => track.answer(at),
            "interrupted" | "aborted" => track.abort(at),
            "failed" => {
                let error = error.and_then(|e| serde_json::from_str::<Value>(&e).ok()).unwrap_or(Value::Null);
                let info = &error["codexErrorInfo"];
                let code = info.as_str().map(str::to_string).or_else(|| info.as_object().and_then(|o| o.keys().next().cloned())).unwrap_or_else(|| "error".into());
                let message = error["message"].as_str().unwrap_or("").to_string();
                let limit = code.to_lowercase().contains("usagelimit") || code.contains("usage_limit") || limit_text(&message);
                let resets = if limit { parse_reset(&message, at, &local_offset_ms) } else { None };
                track.fail(at, &code, &message, limit, resets);
            }
            _ => {}
        }
    }
    Some(track)
}

/// Claude Code: one transcript per session in `projects/<folder>/<uuid>.jsonl`.
pub fn list_claude(root: &Path) -> Listing {
    let mut listing = Listing { found: vec![], complete: true };
    let Ok(projects) = std::fs::read_dir(root.join("projects")) else { return listing };
    for project in projects.flatten() {
        if !project.file_type().is_ok_and(|t| t.is_dir()) { continue; }
        let Ok(files) = std::fs::read_dir(project.path()) else { listing.complete = false; continue };
        for file in files.flatten() {
            let path = file.path();
            if !file.file_type().is_ok_and(|t| t.is_file()) || path.extension().is_none_or(|e| e != "jsonl") { continue; }
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
            if stem.starts_with("agent-") || stem.is_empty() { continue; }
            listing.found.push(Found { id: format!("claude:{stem}"), source: CLAUDE, native_id: stem, transcript: Some(path), ..Default::default() });
        }
    }
    listing
}

/// Minimal reader of the flat `key: value` lines of Copilot's `workspace.yaml`.
pub fn yaml_fields(text: &str) -> HashMap<String, String> {
    text.lines().filter(|l| !l.starts_with(' ') && !l.starts_with('\t')).filter_map(|line| {
        let (key, value) = line.split_once(':')?;
        let value = value.trim();
        let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\''))).unwrap_or(value);
        (!value.is_empty() && value != "|" && value != ">").then(|| (key.trim().to_string(), value.replace("\\\\", "\\")))
    }).collect()
}

/// Copilot CLI: sessions of `session-store.db` and folders of `session-state/<id>/`; a session is
/// live while an `inuse.<pid>.lock` names a running process.
pub fn list_copilot(root: &Path, last_user_needed: &dyn Fn(&str, i64) -> bool) -> Listing {
    let mut listing = Listing { found: vec![], complete: true };
    if !root.is_dir() { return listing; }
    let mut by_id: HashMap<String, Found> = HashMap::new();
    let store_path = root.join("session-store.db");
    let store = if store_path.is_file() { let conn = open_ro(&store_path); if conn.is_none() { listing.complete = false; } conn } else { None };
    if let Some(conn) = &store {
        let cols = columns(conn, "sessions");
        let pick = |name: &str| if cols.contains(name) { name.to_string() } else { "NULL".to_string() };
        let sql = format!("SELECT id, {}, {}, {}, {} FROM sessions", pick("cwd"), pick("summary"), pick("created_at"), pick("updated_at"));
        if let Ok(mut statement) = conn.prepare(&sql) {
            if let Ok(rows) = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1).ok().flatten(),
                r.get::<_, Option<String>>(2).ok().flatten(), r.get::<_, Option<String>>(3).ok().flatten(), r.get::<_, Option<String>>(4).ok().flatten()))) {
                for (id, cwd, summary, created, updated) in rows.flatten() {
                    let started = created.as_deref().and_then(parse_iso_ms).unwrap_or(0);
                    let meta = Track { title: summary.filter(|s| !s.trim().is_empty()).map(|s| oneline(&s, 200)), cwd: cwd.filter(|c| !c.is_empty()),
                        started_at: started, updated_at: updated.as_deref().and_then(parse_iso_ms).unwrap_or(started), ..Default::default() };
                    by_id.insert(id.clone(), Found { id: format!("copilot:{id}"), source: COPILOT, native_id: id, meta, ..Default::default() });
                }
            }
        }
    }
    if let Ok(dirs) = std::fs::read_dir(root.join("session-state")) {
        for dir in dirs.flatten() {
            let path = dir.path();
            let name = dir.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || !dir.file_type().is_ok_and(|t| t.is_dir()) { continue; }
            let events = path.join("events.jsonl");
            let workspace = path.join("workspace.yaml");
            if !events.is_file() && !workspace.is_file() { continue; }
            let found = by_id.entry(name.clone()).or_insert_with(|| Found { id: format!("copilot:{name}"), source: COPILOT, native_id: name.clone(), ..Default::default() });
            if events.is_file() { found.transcript = Some(events); }
            if let Ok(text) = std::fs::read_to_string(&workspace) {
                let fields = yaml_fields(&text);
                if let Some(title) = fields.get("name").or(fields.get("summary")).filter(|t| !t.trim().is_empty()) { found.meta.title = Some(oneline(title, 200)); }
                if let Some(cwd) = fields.get("cwd") { found.meta.cwd = Some(cwd.clone()); }
                if let Some(at) = fields.get("created_at").and_then(|t| parse_iso_ms(t)) { found.meta.touch(at); }
                if let Some(at) = fields.get("updated_at").and_then(|t| parse_iso_ms(t)) { found.meta.touch(at); }
            }
            found.lock = std::fs::read_dir(&path).into_iter().flatten().flatten().any(|f| {
                let file = f.file_name().to_string_lossy().to_string();
                file.strip_prefix("inuse.").and_then(|r| r.strip_suffix(".lock")).and_then(|pid| pid.parse::<u32>().ok()).is_some_and(pid_alive)
            });
        }
    }
    if let Some(conn) = &store {
        for found in by_id.values_mut().filter(|f| f.transcript.is_none() && last_user_needed(&f.id, f.meta.updated_at)) {
            let last: Option<(String, Option<String>)> = rusqlite::OptionalExtension::optional(conn.query_row(
                "SELECT user_message, timestamp FROM turns WHERE session_id=?1 AND user_message IS NOT NULL ORDER BY turn_index DESC LIMIT 1",
                [&found.native_id], |r| Ok((r.get(0)?, r.get(1)?)))).ok().flatten();
            found.history_checked = true;
            if let Some((text, at)) = last {
                let mut track = Track::default();
                let at = at.as_deref().and_then(parse_iso_ms).unwrap_or(found.meta.updated_at);
                track.user(&text, at);
                track.answer(at);
                found.history = Some(track);
            }
        }
    }
    listing.found = by_id.into_values().collect();
    listing
}
