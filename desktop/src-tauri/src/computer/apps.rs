use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
pub(super) struct App { #[serde(rename="Name")] name: String, #[serde(rename="AppID")] id: String }

pub(super) fn search(apps: &[App], query: &str) -> Value {
    let query = query.to_lowercase();
    let matches: Vec<_> = apps.iter().filter(|app| app.name.to_lowercase().contains(&query)).collect();
    json!({"total":matches.len(), "apps":matches.into_iter().take(80).map(|app|json!({"name":app.name,"id":app.id})).collect::<Vec<_>>()})
}

#[cfg(windows)]
pub(super) fn catalog() -> Result<Vec<App>, String> {
    use std::{os::windows::process::CommandExt, process::Command};
    let root = std::env::var_os("SystemRoot").ok_or("Missing Windows system directory")?;
    let ps = std::path::Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let output = Command::new(ps).creation_flags(0x08000000).args(["-NonInteractive","-NoProfile","-Command",
        "$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);ConvertTo-Json -Compress -InputObject @(Get-StartApps | Sort-Object Name | Select-Object Name,AppID)"])
        .output().map_err(|e| e.to_string())?;
    if !output.status.success() { return Err(format!("Windows could not list Start apps ({})",output.status)); }
    serde_json::from_slice(&output.stdout).map_err(|e|format!("Invalid Windows Start catalog: {e}"))
}

#[cfg(windows)]
pub(super) fn open(apps: &[App], id: &str) -> Result<Value, String> {
    let app = apps.iter().find(|app| !id.is_empty() && app.id == id).ok_or("Unknown app_id. Use list_computer_apps.")?;
    let root = std::env::var_os("SystemRoot").ok_or("Missing Windows system directory")?;
    std::process::Command::new(std::path::Path::new(&root).join("explorer.exe"))
        .arg(format!(r"shell:AppsFolder\{}", app.id)).spawn().map_err(|e|e.to_string())?;
    super::idle::effect();
    Ok(json!({"launch_requested":app.name,"next":"list_windows, then focus_window with the new window id; locate the intended field before typing, then verify its content with read_text"}))
}

#[cfg(not(windows))]
pub(super) fn catalog() -> Result<Vec<App>, String> { Err("computer_unsupported".into()) }
#[cfg(not(windows))]
pub(super) fn open(_: &[App], _: &str) -> Result<Value, String> { Err("computer_unsupported".into()) }
