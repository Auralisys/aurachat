//! Small helpers of the registry: times, paths, git origins, read-only SQLite and processes.
//! Nothing here ever writes to the files of Codex, Claude Code or Copilot.
use std::{io::Read, path::{Path, PathBuf}, time::Duration};

pub fn now_ms() -> i64 { crate::data::now_millis() as i64 }

pub const DAY_MS: i64 = 86_400_000;

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `2026-11-27T10:15:30.123Z` (also `+01:00` offsets and a space instead of `T`) in ms since the epoch.
pub fn parse_iso_ms(text: &str) -> Option<i64> {
    let s = text.trim();
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !(b[10] == b'T' || b[10] == b' ') || b[13] != b':' || b[16] != b':' { return None; }
    let num = |from: usize, to: usize| s.get(from..to).and_then(|x| x.parse::<i64>().ok());
    let (y, mo, d, h, mi, se) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 { return None; }
    let mut i = 19;
    let mut ms = 0;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() { i += 1; }
        let digits: String = s[start..i].chars().chain("000".chars()).take(3).collect();
        ms = digits.parse().ok()?;
    }
    let offset_min = match b.get(i) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let rest = s.get(i + 1..)?.replace(':', "");
            let minutes = rest.get(0..2)?.parse::<i64>().ok()? * 60 + rest.get(2..4).and_then(|m| m.parse::<i64>().ok()).unwrap_or(0);
            if *sign == b'-' { -minutes } else { minutes }
        }
        _ => return None,
    };
    Some((days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + se - offset_min * 60) * 1000 + ms)
}

/// Offset of this computer's time zone at the UTC instant `utc_ms`, in ms (UTC+1 gives 3_600_000).
pub fn local_offset_ms(utc_ms: i64) -> i64 { local_offset(utc_ms).unwrap_or(0) }

#[cfg(windows)]
fn local_offset(utc_ms: i64) -> Option<i64> {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct SystemTime { year: u16, month: u16, weekday: u16, day: u16, hour: u16, minute: u16, second: u16, millis: u16 }
    #[link(name = "kernel32")]
    extern "system" {
        fn SystemTimeToTzSpecificLocalTime(zone: *const std::ffi::c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
    }
    let secs = utc_ms.div_euclid(1000);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    if !(1601..=30_827).contains(&y) { return None; }
    let rem = secs.rem_euclid(86_400);
    let utc = SystemTime { year: y as u16, month: m as u16, weekday: 0, day: d as u16, hour: (rem / 3600) as u16,
        minute: (rem % 3600 / 60) as u16, second: (rem % 60) as u16, millis: 0 };
    let mut local = SystemTime::default();
    // A null zone means the zone of the computer, with the daylight rule of that date.
    if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) } == 0 { return None; }
    let local_secs = days_from_civil(local.year.into(), local.month.into(), local.day.into()) * 86_400
        + i64::from(local.hour) * 3600 + i64::from(local.minute) * 60 + i64::from(local.second);
    Some((local_secs - secs) * 1000)
}

#[cfg(unix)]
fn local_offset(utc_ms: i64) -> Option<i64> {
    let time = (utc_ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() { return None; }
    Some(tm.tm_gmtoff as i64 * 1000)
}

#[cfg(not(any(windows, unix)))]
fn local_offset(_: i64) -> Option<i64> { None }

fn month(token: &str) -> Option<i64> {
    const NAMES: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let token = token.trim_end_matches('.');
    if token.len() < 3 { return None; }
    NAMES.iter().position(|name| token.starts_with(name)).map(|i| i as i64 + 1)
}

/// Reset time written in an error, as wall-clock time of the computer's zone: Claude Code's
/// "resets 9:20pm (Europe/Rome)" or "resets Dec 2, 5pm", Codex's "try again at Dec 2nd, 2026 5:47 PM".
/// Without a date it is the first such time after `at`. `offset` maps a UTC instant to its zone offset.
pub fn parse_reset(text: &str, at: i64, offset: &dyn Fn(i64) -> i64) -> Option<i64> {
    let lower = text.to_lowercase();
    let start = ["resets at ", "resets ", "try again at ", "reset at "].iter()
        .filter_map(|key| lower.find(key).map(|i| (i, i + key.len())))
        .min_by_key(|(i, end)| (*i, std::cmp::Reverse(*end)))?.1;
    let tokens: Vec<&str> = lower[start..].split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).take(8).collect();
    let mut i = 0;
    let mut date = None;
    if let Some(m) = tokens.first().and_then(|t| month(t)) {
        let day = tokens.get(1)?.trim_end_matches(|c: char| c.is_alphabetic()).parse::<i64>().ok().filter(|d| (1..=31).contains(d))?;
        i = 2;
        let mut year = None;
        if let Some(y) = tokens.get(2).and_then(|t| t.parse::<i64>().ok()).filter(|y| *y > 1970) { year = Some(y); i = 3; }
        if tokens.get(i) == Some(&"at") { i += 1; }
        date = Some((year, m, day));
    }
    let token = *tokens.get(i)?;
    let split = token.find(|c: char| c.is_alphabetic()).unwrap_or(token.len());
    let (clock, mut suffix) = (&token[..split], &token[split..]);
    if suffix.is_empty() {
        suffix = tokens.get(i + 1).copied().filter(|t| t.starts_with("am") || t.starts_with("pm") || t.starts_with("a.m") || t.starts_with("p.m")).unwrap_or("");
    }
    let (h, m) = match clock.split_once(':') {
        Some((h, m)) => (h.parse::<i64>().ok()?, m.get(0..2)?.parse::<i64>().ok()?),
        None => (clock.parse::<i64>().ok()?, 0),
    };
    let h = match suffix.chars().next() {
        Some('p') if h < 12 => h + 12,
        Some('a') if h == 12 => 0,
        Some('a' | 'p') | None => h,
        _ => return None,
    };
    if h > 23 || m > 59 { return None; }
    let local_at = at + offset(at);
    let (y0, m0, d0) = civil_from_days(local_at.div_euclid(DAY_MS));
    let clock_ms = h * 3_600_000 + m * 60_000;
    let local = match date {
        Some((year, month, day)) => {
            let value = days_from_civil(year.unwrap_or(y0), month, day) * DAY_MS + clock_ms;
            if year.is_none() && value < local_at - DAY_MS { days_from_civil(y0 + 1, month, day) * DAY_MS + clock_ms } else { value }
        }
        None => {
            let value = days_from_civil(y0, m0, d0) * DAY_MS + clock_ms;
            if value <= local_at { value + DAY_MS } else { value }
        }
    };
    Some(local - offset(local - offset(local)))
}

/// Path key: without the `\\?\` prefix, forward slashes, no trailing slash, lower case.
pub fn normalize_path(path: &str) -> String {
    let mut text = path.trim().to_string();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") { text = format!(r"\\{rest}"); }
    else if let Some(rest) = text.strip_prefix(r"\\?\") { text = rest.to_string(); }
    let mut text = text.replace('\\', "/").to_lowercase();
    while text.len() > 1 && text.ends_with('/') && !text.ends_with(":/") { text.pop(); }
    text
}

/// Origin key: `host/owner/repo` for https, ssh and scp-like URLs, lower case, without `.git`.
pub fn normalize_origin(url: &str) -> String {
    let mut text = url.trim().to_lowercase();
    if let Some((_, rest)) = text.split_once("://") { text = rest.to_string(); }
    if let Some((_, rest)) = text.split_once('@').filter(|(user, _)| !user.contains('/')) { text = rest.to_string(); }
    if let Some((host, path)) = text.split_once(':').filter(|(host, path)| !host.contains('/') && !path.starts_with(|c: char| c.is_ascii_digit())) {
        text = format!("{host}/{path}");
    } else if let Some((host, rest)) = text.split_once(':') {
        // ssh://host:22/owner/repo: drop the port.
        let path = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        text = format!("{host}{path}");
    }
    let text = text.trim_end_matches('/').trim_end_matches(".git").trim_end_matches('/');
    text.to_string()
}

fn origin_in(gitdir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(gitdir.join("config")).ok()?;
    let mut in_origin = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') { in_origin = line.replace(char::is_whitespace, "") == "[remote\"origin\"]"; continue; }
        if in_origin {
            if let Some((key, value)) = line.split_once('=') { if key.trim() == "url" { return Some(value.trim().to_string()); } }
        }
    }
    None
}

/// Origin URL of the repository containing `dir`, read from its git config without running git
/// (worktrees and submodules point to their git dir through a `.git` file).
pub fn git_origin(dir: &Path) -> Option<String> {
    let mut current = Some(dir);
    for _ in 0..48 {
        let Some(folder) = current else { break };
        let dotgit = folder.join(".git");
        if dotgit.is_dir() { return origin_in(&dotgit); }
        if dotgit.is_file() {
            let text = std::fs::read_to_string(&dotgit).ok()?;
            let gitdir = text.lines().find_map(|l| l.trim().strip_prefix("gitdir:")).map(str::trim)?;
            let mut gitdir = PathBuf::from(gitdir);
            if gitdir.is_relative() { gitdir = folder.join(gitdir); }
            if let Ok(common) = std::fs::read_to_string(gitdir.join("commondir")) {
                let mut common = PathBuf::from(common.trim());
                if common.is_relative() { common = gitdir.join(common); }
                if let Some(origin) = origin_in(&common) { return Some(origin); }
            }
            return origin_in(&gitdir);
        }
        current = folder.parent();
    }
    None
}

/// Strips the extended-length prefix, which SQLite URIs and git do not understand.
pub fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") { Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest), _ => path.to_path_buf() }
}

fn sqlite_uri(path: &Path, extra: &str) -> String {
    let mut encoded = String::new();
    for c in plain(path).to_string_lossy().replace('\\', "/").chars() {
        match c { '%' => encoded.push_str("%25"), '?' => encoded.push_str("%3f"), '#' => encoded.push_str("%23"), ' ' => encoded.push_str("%20"), c => encoded.push(c) }
    }
    let lead = if encoded.starts_with('/') { "" } else { "/" };
    format!("file://{lead}{encoded}?mode=ro{extra}")
}

/// Opens another tool's database strictly read-only. Without a live WAL (the tool is not writing)
/// it uses `immutable=1`, which takes no lock and creates no `-shm`/`-wal` beside the file; with a
/// live WAL it reads as an ordinary reader and falls back to `immutable=1` when that fails.
pub fn open_ro(path: &Path) -> Option<rusqlite::Connection> {
    use rusqlite::OpenFlags;
    if !path.is_file() { return None; }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let modes: &[&str] = if Path::new(&wal).is_file() { &["", "&immutable=1"] } else { &["&immutable=1"] };
    for extra in modes {
        let Ok(conn) = rusqlite::Connection::open_with_flags(sqlite_uri(path, extra), flags) else { continue };
        let _ = conn.busy_timeout(Duration::from_millis(200));
        if conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_ok() { return Some(conn); }
    }
    None
}

pub fn columns(conn: &rusqlite::Connection, table: &str) -> std::collections::HashSet<String> {
    let mut found = std::collections::HashSet::new();
    if let Ok(mut statement) = conn.prepare(&format!("PRAGMA table_info(\"{table}\")")) {
        if let Ok(rows) = statement.query_map([], |r| r.get::<_, String>(1)) { found.extend(rows.flatten()); }
    }
    found
}

#[cfg(windows)]
pub fn pid_alive(pid: u32) -> bool {
    use windows::Win32::{Foundation::CloseHandle, System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION}};
    if pid == 0 { return false; }
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return false };
    let mut code = 0u32;
    let ok = unsafe { GetExitCodeProcess(handle, &mut code) }.is_ok();
    let _ = unsafe { CloseHandle(handle) };
    ok && code == 259 // STILL_ACTIVE
}

#[cfg(unix)]
pub fn pid_alive(pid: u32) -> bool {
    pid != 0 && (unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

#[cfg(not(any(windows, unix)))]
pub fn pid_alive(_: u32) -> bool { false }

/// Runs a read-only git command in `dir` with a timeout; `None` when git is missing, fails or is slow.
pub fn git_output(dir: &Path, args: &[&str], timeout: Duration, max_bytes: usize) -> Option<String> {
    let mut command = std::process::Command::new("git");
    command.arg("-C").arg(plain(dir)).arg("--no-optional-locks").args(args)
        .env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; command.creation_flags(0x0800_0000); }
    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 8192];
        while let Ok(n) = stdout.read(&mut buffer) {
            if n == 0 { break; }
            if kept.len() < max_bytes { kept.extend_from_slice(&buffer[..n.min(max_bytes - kept.len())]); }
        }
        kept
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => { let _ = child.kill(); let _ = child.wait(); break None; }
        }
    };
    let output = reader.join().ok()?;
    status.filter(|s| s.success()).map(|_| String::from_utf8_lossy(&output).into_owned())
}

/// Cuts `text` to at most `max` bytes on a character boundary, marking the cut.
pub fn clip(text: &str, max: usize) -> String {
    if text.len() <= max { return text.to_string(); }
    let mut end = max.saturating_sub(3);
    while end > 0 && !text.is_char_boundary(end) { end -= 1; }
    format!("{}…", &text[..end])
}

/// One line of text, for titles and previews.
pub fn oneline(text: &str, max: usize) -> String { clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), max) }

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
}

pub fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// FNV-1a, to recognise a transcript replaced by another file with the same name.
pub fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, b| (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}
