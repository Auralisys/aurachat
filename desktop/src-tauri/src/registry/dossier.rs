//! Handoff dossier of an external session: what was asked, decided and done, what failed, which
//! files were touched and what the folder looks like now, so the work can continue elsewhere.
//! Built on demand from the tool's own files, which are only read.
use super::sources::{at_of, synthetic, text_of, CLAUDE, CODEX, COPILOT};
use super::util::{civil_from_days, clip, git_output, local_offset_ms, mtime_ms, oneline, DAY_MS};
use super::{entry, ExtSession, Roots, BLOCKED, DONE, INTERRUPTED, RUNNING};
use crate::localdb::LocalDb;
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Transcripts up to this size are read whole; larger ones only by head and tail.
const WHOLE: u64 = 7 << 20;
const HEAD: u64 = 1 << 20;
const TAIL: u64 = 6 << 20;
const KEEP_TURNS: usize = 40;
const SHOW_TURNS: usize = 8;
const MAX_FILES: usize = 60;
const MAX_FAILURES: usize = 12;
const MAX_ATTACHMENTS: usize = crate::llm::MAX_LINKED_FILES;

#[derive(Debug, Clone)]
pub struct Dossier {
    pub markdown: String,
    /// Absolute paths of files the session had attached or produced.
    pub attachments: Vec<String>,
    /// What was read to build the dossier.
    pub sources: Vec<Value>,
    pub session: ExtSession,
}

#[derive(Debug, Default)]
struct Digest {
    turns: Vec<(&'static str, String, i64)>,
    first_user: Option<String>,
    summaries: Vec<String>,
    files: Vec<String>,
    failures: Vec<String>,
    requests: usize,
    answers: usize,
    tools: usize,
}

/// Keeps the end of a long text, where the latest state is.
pub(crate) fn tail_clip(text: &str, max: usize) -> String {
    if text.len() <= max { return text.to_string(); }
    let mut start = text.len() - max + 3;
    while !text.is_char_boundary(start) { start += 1; }
    format!("…{}", &text[start..])
}

impl Digest {
    fn turn(&mut self, role: &'static str, text: &str, at: i64) {
        let text = text.trim();
        if text.is_empty() || (role == "user" && synthetic(text)) { return; }
        if role == "user" && self.first_user.is_none() { self.first_user = Some(clip(text, 1500)); }
        // Codex writes each message twice (response item and event): count it once.
        if let Some(last) = self.turns.last_mut().filter(|(r, _, _)| *r == role) {
            if last.1 == text || last.1.ends_with(text) { return; }
            if role == "user" { self.requests += 1; }
            last.1 = tail_clip(&format!("{}\n\n{text}", last.1), 4000);
            last.2 = at.max(last.2);
            return;
        }
        if role == "user" { self.requests += 1; } else { self.answers += 1; }
        self.turns.push((role, tail_clip(text, 4000), at));
        if self.turns.len() > KEEP_TURNS { self.turns.remove(0); }
    }

    fn file(&mut self, path: &str) {
        let path = path.trim().trim_matches('"');
        if path.is_empty() || path.len() > 1024 || self.files.iter().any(|f| f == path) { return; }
        if self.files.len() < MAX_FILES { self.files.push(path.to_string()); }
    }

    fn failure(&mut self, text: &str) {
        let text = oneline(text, 300);
        if text.is_empty() || self.failures.last() == Some(&text) { return; }
        self.failures.push(text);
        if self.failures.len() > MAX_FAILURES { self.failures.remove(0); }
    }

    fn summary(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() { return; }
        self.summaries.push(tail_clip(text, 4000));
        if self.summaries.len() > 3 { self.summaries.remove(0); }
    }

    /// Files named by an `apply_patch` body, also when it is still JSON-escaped.
    fn patch_files(&mut self, text: &str) {
        if !text.contains("*** ") { return; }
        let text = text.replace("\\n", "\n");
        for line in text.lines() {
            for marker in ["*** Update File: ", "*** Add File: ", "*** Delete File: ", "*** Move to: "] {
                if let Some(path) = line.trim_start().strip_prefix(marker) { self.file(path.trim_end_matches(['"', '\\', ','])); }
            }
        }
    }

    fn codex(&mut self, v: &Value) {
        let at = at_of(v);
        let p = &v["payload"];
        match v["type"].as_str().unwrap_or("") {
            "response_item" => match p["type"].as_str().unwrap_or("") {
                "message" => match p["role"].as_str() {
                    Some("user") => self.turn("user", &text_of(&p["content"]), at),
                    Some("assistant") => self.turn("assistant", &text_of(&p["content"]), at),
                    _ => {}
                },
                "function_call" | "custom_tool_call" | "local_shell_call" => {
                    self.tools += 1;
                    for field in ["input", "arguments"] {
                        match &p[field] { Value::String(text) => self.patch_files(text), other if !other.is_null() => self.patch_files(&other.to_string()), _ => {} }
                    }
                }
                _ => {}
            },
            "event_msg" => match p["type"].as_str().unwrap_or("") {
                "user_message" => self.turn("user", p["message"].as_str().unwrap_or(""), at),
                "agent_message" => self.turn("assistant", p["message"].as_str().unwrap_or(""), at),
                "patch_apply_begin" => if let Some(changes) = p["changes"].as_object() { for path in changes.keys() { self.file(path); } },
                "exec_command_end" => if let Some(code) = p["exit_code"].as_i64().filter(|c| *c != 0) {
                    let command = match &p["command"] { Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "), Value::String(c) => c.clone(), _ => String::new() };
                    self.failure(&format!("Comando fallito (uscita {code}): {}", oneline(&command, 160)));
                },
                "error" => self.failure(&format!("Errore: {}", p["message"].as_str().unwrap_or("sconosciuto"))),
                "turn_aborted" => self.failure("Turno interrotto prima della fine"),
                _ => {}
            },
            "compacted" => if let Some(message) = p["message"].as_str() { self.summary(message); },
            _ => {}
        }
    }

    fn prompt(&mut self, text: &str, at: i64) {
        if text.trim_start().starts_with("[Request interrupted") { self.failure("Richiesta interrotta dall'utente") } else { self.turn("user", text, at) }
    }

    fn claude(&mut self, v: &Value) {
        if v["isSidechain"].as_bool() == Some(true) { return; }
        let at = at_of(v);
        let message = &v["message"];
        match v["type"].as_str().unwrap_or("") {
            "user" => {
                if v["isCompactSummary"].as_bool() == Some(true) { self.summary(&text_of(&message["content"])); return; }
                if v["isMeta"].as_bool() == Some(true) { return; }
                match &message["content"] {
                    Value::String(text) => self.prompt(text, at),
                    Value::Array(items) => for item in items {
                        match item["type"].as_str() {
                            Some("text") => self.prompt(item["text"].as_str().unwrap_or(""), at),
                            Some("tool_result") if item["is_error"].as_bool() == Some(true) => {
                                let text = match &item["content"] { Value::String(t) => t.clone(), other => text_of(other) };
                                self.failure(&format!("Strumento fallito: {text}"));
                            }
                            _ => {}
                        }
                    },
                    _ => {}
                }
            }
            "assistant" => {
                if v["isApiErrorMessage"].as_bool() == Some(true) || v["error"].is_string() {
                    self.failure(&format!("Errore: {}", text_of(&message["content"])));
                    return;
                }
                for item in message["content"].as_array().into_iter().flatten() {
                    match item["type"].as_str() {
                        Some("text") => self.turn("assistant", item["text"].as_str().unwrap_or(""), at),
                        Some("tool_use") => {
                            self.tools += 1;
                            if matches!(item["name"].as_str(), Some("Edit" | "Write" | "MultiEdit" | "NotebookEdit")) {
                                if let Some(path) = item["input"]["file_path"].as_str().or(item["input"]["notebook_path"].as_str()) { self.file(path); }
                            }
                        }
                        _ => {}
                    }
                }
            }
            "summary" => if let Some(text) = v["summary"].as_str() { self.summary(text); },
            _ => {}
        }
    }

    fn copilot(&mut self, v: &Value) {
        let at = at_of(v);
        let d = &v["data"];
        let kind = v["type"].as_str().unwrap_or("");
        match kind {
            "user.message" => self.turn("user", &text_of(&d["content"]), at),
            "assistant.message" => {
                self.turn("assistant", &text_of(&d["content"]), at);
                for request in d["toolRequests"].as_array().into_iter().flatten() {
                    self.tools += 1;
                    let name = request["name"].as_str().unwrap_or("").to_lowercase();
                    if !["edit", "create", "write", "replace", "patch"].iter().any(|k| name.contains(k)) { continue; }
                    let arguments = match &request["arguments"] { Value::String(text) => serde_json::from_str(text).unwrap_or(Value::Null), other => other.clone() };
                    if let Some(path) = ["path", "file_path", "filePath"].iter().find_map(|k| arguments[*k].as_str()) { self.file(path); }
                }
            }
            "tool.execution_complete" if d["success"].as_bool() == Some(false) => {
                let text = d["error"]["message"].as_str().or(d["error"].as_str()).or(d["result"]["content"].as_str()).unwrap_or("errore");
                self.failure(&format!("Strumento fallito: {text}"));
            }
            "model.model_call_failure" | "session.error" => {
                let call = if d["modelCall"].is_object() { &d["modelCall"] } else { d };
                let text = call["errorMessage"].as_str().or(call["message"].as_str()).or(d["message"].as_str()).unwrap_or("errore del modello");
                self.failure(&format!("Errore: {text}"));
            }
            "abort" => self.failure("Turno interrotto prima della fine"),
            _ if kind.contains("compaction") => if let Some(text) = d["summary"].as_str() { self.summary(text); },
            _ => {}
        }
    }
}

/// Parsed lines of a transcript: whole when small, otherwise its head and its tail.
fn read_lines(path: &Path) -> std::io::Result<(Vec<Value>, bool)> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let mut chunks = Vec::new();
    let partial = size > WHOLE;
    if partial {
        let mut head = vec![0; HEAD as usize];
        file.read_exact(&mut head)?;
        if let Some(end) = head.iter().rposition(|b| *b == b'\n') { head.truncate(end + 1); }
        let mut tail = Vec::new();
        file.seek(SeekFrom::Start(size - TAIL))?;
        file.take(TAIL).read_to_end(&mut tail)?;
        let start = tail.iter().position(|b| *b == b'\n').map_or(tail.len(), |i| i + 1);
        chunks.push(head);
        chunks.push(tail[start..].to_vec());
    } else {
        let mut all = Vec::new();
        file.take(WHOLE).read_to_end(&mut all)?;
        chunks.push(all);
    }
    let values = chunks.iter().flat_map(|chunk| chunk.split(|b| *b == b'\n'))
        .filter_map(|line| serde_json::from_slice::<Value>(line.strip_suffix(b"\r").unwrap_or(line)).ok()).collect();
    Ok((values, partial))
}

pub fn tool_name(source: &str) -> &'static str {
    match source { CODEX => "Codex", CLAUDE => "Claude Code", COPILOT => "Copilot CLI", _ => "strumento esterno" }
}

/// Local date and time, `dd/mm/yyyy HH:MM`.
pub fn when(ms: i64) -> String {
    if ms <= 0 { return "sconosciuta".into(); }
    let local = ms + local_offset_ms(ms);
    let (y, m, d) = civil_from_days(local.div_euclid(DAY_MS));
    let rest = local.rem_euclid(DAY_MS);
    format!("{d:02}/{m:02}/{y} {:02}:{:02}", rest / 3_600_000, rest / 60_000 % 60)
}

pub fn status_label(session: &ExtSession) -> String {
    match session.status.as_str() {
        BLOCKED => match session.error.as_ref().and_then(|e| e.resets_at) {
            Some(at) => format!("bloccata dal limite d'uso fino al {}", when(at)),
            None => "bloccata dal limite d'uso (ripristino non indicato)".into(),
        },
        INTERRUPTED => "interrotta".into(),
        RUNNING => "in corso".into(),
        DONE => "conclusa".into(),
        other => other.to_string(),
    }
}

const DECISION_WORDS: [&str; 16] = ["decis", "scelt", "useremo", "usiamo", "abbiamo optato", "approccio", "piano:", "soluzione",
    "decided", "we'll use", "we will use", "going with", "chose", "approach", "the plan", "instead of"];

pub(crate) fn decisions(turns: &[(&'static str, String, i64)]) -> Vec<String> {
    let mut found = Vec::new();
    for (_, text, _) in turns.iter().filter(|(role, _, _)| *role == "assistant") {
        for line in text.lines().map(str::trim).filter(|l| l.len() > 12) {
            let lower = line.to_lowercase();
            if DECISION_WORDS.iter().any(|w| lower.contains(w)) {
                let line = oneline(line.trim_start_matches(['-', '*', '#', ' ']), 240);
                if !found.contains(&line) { found.push(line); }
            }
        }
    }
    let skip = found.len().saturating_sub(8);
    found.into_iter().skip(skip).collect()
}

fn fence(text: &str) -> String { format!("```\n{}\n```", text.trim_end().replace("```", "ʼʼʼ")) }

pub(crate) fn quote(text: &str) -> String { text.trim().lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n") }

/// What the folder looks like now: git status and diff stat, or the modification times of the
/// touched files when it is not a repository.
pub(crate) fn real_state(cwd: &str, files: &[String]) -> (String, bool) {
    if cwd.trim().is_empty() { return ("Cartella di lavoro sconosciuta.".into(), false); }
    let dir = Path::new(cwd);
    if !dir.is_dir() { return (format!("Cartella non trovata su questo computer: `{cwd}`."), false); }
    let wait = Duration::from_secs(5);
    if let Some(status) = git_output(dir, &["status", "--porcelain=v1", "--branch"], wait, 64 << 10) {
        let mut out = format!("Stato git di `{cwd}`:\n\n{}", fence(if status.trim().is_empty() { "(nessuna modifica)" } else { &status }));
        if let Some(diff) = git_output(dir, &["diff", "--stat"], wait, 64 << 10).filter(|d| !d.trim().is_empty()) {
            out.push_str(&format!("\n\nModifiche non salvate in commit:\n\n{}", fence(&diff)));
        }
        return (out, true);
    }
    let mut lines = vec![format!("`{cwd}` non è un repository git (o git non risponde).")];
    for file in files.iter().take(20) {
        let path = if Path::new(file).is_absolute() { PathBuf::from(file) } else { dir.join(file) };
        lines.push(match std::fs::metadata(&path) {
            Ok(meta) => format!("- `{file}`: modificato il {}", when(mtime_ms(&meta))),
            Err(_) => format!("- `{file}`: non trovato"),
        });
    }
    (lines.join("\n"), false)
}

fn attachments_of(roots: &Roots, session: &ExtSession, native_id: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    match session.source.as_str() {
        CODEX => if let Some(root) = &roots.codex { dirs.push(root.join("codex-remote-attachments").join(native_id)); },
        COPILOT => if let Some(root) = &roots.copilot {
            let folder = root.join("session-state").join(native_id);
            dirs.push(folder.join("files"));
            let plan = folder.join("plan.md");
            if plan.is_file() { files.push(plan); }
        },
        _ => {}
    }
    for dir in dirs {
        let mut found = Vec::new();
        collect(&dir, 2, &mut found);
        found.sort();
        files.extend(found);
    }
    files.into_iter().filter_map(|p| p.to_str().map(str::to_string)).filter(|p| crate::llm::valid_link_path(p))
        .take(MAX_ATTACHMENTS).collect()
}

fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_file() { out.push(entry.path()); } else if kind.is_dir() && depth > 0 { collect(&entry.path(), depth - 1, out); }
    }
}

/// Builds the dossier of the stored session `id`.
pub fn build(db: &LocalDb, roots: &Roots, id: &str, now: i64) -> Result<Dossier, String> {
    let entry = entry(db, id)?.ok_or("session_not_found")?;
    let session = entry.session;
    let mut digest = Digest::default();
    let mut sources = Vec::new();
    let mut partial = false;
    if let Some(path) = entry.path.as_deref() {
        match read_lines(path) {
            Ok((lines, cut)) => {
                partial = cut;
                for line in &lines {
                    match session.source.as_str() { CODEX => digest.codex(line), CLAUDE => digest.claude(line), _ => digest.copilot(line) }
                }
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                sources.push(json!({"kind": "transcript", "path": path.to_string_lossy(), "size": size, "read": if cut { "partial" } else { "complete" }}));
            }
            Err(error) => sources.push(json!({"kind": "transcript", "path": path.to_string_lossy(), "error": error.to_string()})),
        }
    }
    if digest.turns.is_empty() {
        // No transcript (deleted or never written): fall back on what the tool's database kept.
        if let Some(first) = entry.track.first_user.as_deref() { digest.turn("user", first, session.started_at); }
        if let Some(last) = session.last_user_text.as_deref() { digest.turn("user", last, session.updated_at); }
        let database = match session.source.as_str() {
            CODEX => roots.codex.as_ref().map(|r| r.join("state_5.sqlite")),
            COPILOT => roots.copilot.as_ref().map(|r| r.join("session-store.db")),
            _ => None,
        };
        if let Some(database) = database.filter(|d| d.is_file()) { sources.push(json!({"kind": "database", "path": database.to_string_lossy()})); }
    }
    let projects = db.read(crate::store::read_tree)?.projects;
    let project = session.project_id.as_deref().and_then(|p| projects.iter().find(|x| x.id == p)).map(|p| p.name.clone());
    let attachments = attachments_of(roots, &session, &entry.native_id);
    let (state, git) = real_state(&session.cwd, &digest.files);
    if git { sources.push(json!({"kind": "git", "path": session.cwd})); }
    for path in &attachments { sources.push(json!({"kind": "attachment", "path": path})); }

    let tool = tool_name(&session.source);
    let mut md = format!("# Ripresa: {}\n\n", session.title);
    md.push_str(&format!("- **Origine:** {tool} · `imported_from: {}`\n", session.id));
    md.push_str(&format!("- **Stato:** {}\n", status_label(&session)));
    if !session.cwd.is_empty() { md.push_str(&format!("- **Cartella:** `{}`\n", session.cwd)); }
    match (&project, session.project_key.is_empty()) {
        (Some(name), _) => md.push_str(&format!("- **Progetto:** {name}\n")),
        (None, false) => md.push_str(&format!("- **Progetto:** `{}` (non collegato a un progetto AuraChat)\n", session.project_key)),
        _ => {}
    }
    md.push_str(&format!("- **Iniziata:** {} · **Ultima attività:** {}\n", when(session.started_at), when(session.updated_at)));
    if let Some(error) = &session.error { md.push_str(&format!("- **Errore:** `{}` — {}\n", error.code, oneline(&error.message, 400))); }
    md.push_str(&format!("- **Dossier creato:** {}\n", when(now)));
    if partial || entry.track.partial { md.push_str("\n> Trascrizione molto grande: sono stati letti solo l'inizio e la fine.\n"); }

    let goal = digest.first_user.clone().or_else(|| entry.track.first_user.clone());
    md.push_str("\n## Obiettivo\n\n");
    md.push_str(&goal.map(|g| quote(&g)).unwrap_or_else(|| "Non indicato nella trascrizione.".into()));
    md.push('\n');
    if !digest.summaries.is_empty() {
        md.push_str("\n## Riassunti dello strumento\n\n");
        for summary in &digest.summaries { md.push_str(&quote(summary)); md.push_str("\n\n"); }
    }
    md.push_str(&format!("\n## Riepilogo\n\n- {} richieste dell'utente, {} risposte, {} chiamate a strumenti.\n- {} file toccati, {} tentativi falliti.\n",
        digest.requests, digest.answers, digest.tools, digest.files.len(), digest.failures.len()));
    if !digest.turns.is_empty() {
        md.push_str("\n## Ultimi scambi\n\n");
        let skip = digest.turns.len().saturating_sub(SHOW_TURNS);
        for (role, text, at) in digest.turns.iter().skip(skip) {
            let who = if *role == "user" { "Utente" } else { "Assistente" };
            md.push_str(&format!("**{who}** ({}):\n\n{}\n\n", when(*at), quote(&tail_clip(text, 1200))));
        }
    }
    let last_answer = digest.turns.iter().rev().find(|(role, _, _)| *role == "assistant").map(|(_, t, _)| t.clone());
    let decided = decisions(&digest.turns);
    if !decided.is_empty() || last_answer.is_some() {
        md.push_str("\n## Decisioni e ultimo stato\n\n");
        for line in &decided { md.push_str(&format!("- {line}\n")); }
        if let Some(answer) = &last_answer { md.push_str(&format!("\n**Ultimo stato riferito dall'assistente:**\n\n{}\n", quote(&tail_clip(answer, 1500)))); }
    }
    if !digest.failures.is_empty() {
        md.push_str("\n## Tentativi falliti\n\n");
        for failure in &digest.failures { md.push_str(&format!("- {failure}\n")); }
    }
    if !digest.files.is_empty() {
        md.push_str("\n## File toccati\n\n");
        for file in &digest.files { md.push_str(&format!("- `{file}`\n")); }
    }
    md.push_str(&format!("\n## Verifica dello stato reale\n\n{state}\n"));
    let pending = session.status != DONE;
    if let Some(last) = session.last_user_text.as_deref().filter(|_| pending) {
        md.push_str(&format!("\n## Richiesta in sospeso\n\n{}\n", quote(&clip(last, 2000))));
    }
    md.push_str("\n## Prossimi passi\n\n");
    md.push_str(match session.status.as_str() {
        BLOCKED => "- Controllare lo stato reale dei file (sopra): il lavoro può essere a metà.\n- Riprendere la richiesta in sospeso qui, in un altro strumento con quota disponibile, oppure aspettare il ripristino del limite.\n",
        INTERRUPTED => "- Controllare lo stato reale dei file (sopra) e ripetere o completare la richiesta in sospeso.\n",
        RUNNING => "- La sessione risulta ancora attiva: evitare modifiche concorrenti agli stessi file finché non si ferma.\n",
        _ => "- Il lavoro risulta concluso: verificare il risultato e proseguire con nuove richieste.\n",
    });
    if !attachments.is_empty() {
        md.push_str("\n## Allegati\n\n");
        for path in &attachments { md.push_str(&format!("- `{path}`\n")); }
    }
    md.push_str("\n## Fonti\n\n");
    if sources.is_empty() { md.push_str("- Solo i dati già presenti nel registro.\n"); }
    for source in &sources {
        let path = source["path"].as_str().unwrap_or("");
        let detail = match source["kind"].as_str().unwrap_or("") {
            "transcript" if source["error"].is_string() => format!("trascrizione non leggibile ({})", source["error"].as_str().unwrap_or("")),
            "transcript" => format!("trascrizione, {} byte, letta {}", source["size"], if source["read"] == "partial" { "in parte" } else { "per intero" }),
            "database" => "database dello strumento".into(),
            "git" => "stato git della cartella".into(),
            _ => "allegato".into(),
        };
        md.push_str(&format!("- `{path}`: {detail}\n"));
    }
    Ok(Dossier { markdown: md, attachments, sources, session })
}
