use super::{only_main, plain_page, run_script};
use serde_json::Value;
use tauri::{AppHandle, Webview};

const PICKER: &str = include_str!("annotate.js");

#[cfg(all(test, windows))]
#[path = "picker_fixture.rs"]
mod native_test;

fn picker_script(session: &str, action: &str, arg: &Value) -> Result<String, String> {
    let id = |s: &str| !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
    let valid = match action {
        "start" => arg.as_str().is_some_and(|s| s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|c| c.is_ascii_hexdigit())),
        "mode" | "pins" => arg.is_boolean(),
        "mark" => arg.as_str().is_some_and(id),
        "labels" => arg.as_array().is_some_and(|ids| ids.len() <= 20 && ids.iter().all(|v| v.as_str().is_some_and(id))),
        "kin" => matches!(arg.as_str(), Some("up" | "down" | "prev" | "next")),
        "poll" | "stop" | "clear" | "hide" | "show" => arg.is_null(),
        _ => false,
    };
    if !valid || !id(session) { return Err("browser_invalid_action".into()); }
    let key = format!("__auraPicker_{session}");
    Ok(if action == "start" { format!("({PICKER}\n)('{key}',{arg})") }
        else { format!("window['{key}']?.('{action}',{arg}) ?? null") })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn browser_picker(app: AppHandle, webview: Webview, tab_id: String, session: String, action: String, arg: Option<Value>) -> Result<Value, String> {
    only_main(&webview)?;
    let page = plain_page(&app, &tab_id)?;
    if action == "focus-editor" || action == "focus-page" {
        (if action == "focus-editor" { &webview } else { &page }).set_focus().map_err(|e| e.to_string())?;
        return Ok(Value::Null);
    }
    let result = run_script(&page, picker_script(&session, &action, &arg.unwrap_or(Value::Null))?).await?;
    if result.to_string().len() > 8192 { return Err("browser_script_failed".into()); }
    Ok(result)
}

// The native child paints above the app DOM. Only the trusted toolbar, editor and tooltip
// get cutouts: the HWND below receives their input and the rest of the site stays live.
#[cfg(windows)]
pub(super) async fn clip_controls(page: &Webview, holes: Vec<[f64; 5]>) -> Result<(), String> {
    use windows::Win32::{Foundation::{HWND, RECT}, Graphics::Gdi::*, UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::GetClientRect}};
    if holes.len() > 3 || holes.iter().flatten().any(|v| !v.is_finite() || v.abs() > 100_000.0) {
        return Err("browser_invalid_bounds".into());
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    page.with_webview(move |platform| {
        let apply = || -> Result<(), String> { unsafe {
            let mut hwnd = HWND::default();
            platform.controller().ParentWindow(&mut hwnd).map_err(|e| e.to_string())?;
            if holes.is_empty() {
                if SetWindowRgn(hwnd, None, true) == 0 { return Err("browser_invalid_bounds".into()); }
                return Ok(());
            }
            let mut bounds = RECT::default();
            GetClientRect(hwnd, &mut bounds).map_err(|e| e.to_string())?;
            let scale = f64::from(GetDpiForWindow(hwnd)) / 96.0;
            let region = CreateRectRgn(0, 0, bounds.right, bounds.bottom);
            if region.is_invalid() { return Err("browser_invalid_bounds".into()); }
            let mut valid = true;
            for [x,y,w,h,r] in holes {
                let px = |v: f64| (v * scale).round() as i32;
                let hole = CreateRoundRectRgn(px(x), px(y), px(x+w)+1, px(y+h)+1, px(2.0*r), px(2.0*r));
                if hole.is_invalid() { valid = false; break; }
                let ok = CombineRgn(Some(region), Some(region), Some(hole), RGN_DIFF).0 != 0;
                let _ = DeleteObject(hole.into());
                if !ok { valid = false; break; }
            }
            if !valid || SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
                return Err("browser_invalid_bounds".into());
            }
            Ok(()) // On success the window owns the region.
        }};
        let _ = tx.send(apply());
    }).map_err(|e| e.to_string())?;
    rx.await.map_err(|_| "browser_closed".to_string())?
}

#[cfg(not(windows))]
pub(super) async fn clip_controls(_: &Webview, _: Vec<[f64; 5]>) -> Result<(), String> { Err("browser_unsupported".into()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_accepts_only_its_fixed_operations_and_arguments() {
        assert!(picker_script("session-1","start",&Value::from("#ab12ef")).is_ok());
        assert!(picker_script("session-1","mark",&Value::from("c-123")).is_ok());
        for (session,action,arg) in [("bad'key","poll",Value::Null),("s","send",Value::Null),
            ("s","kin",Value::from("arbitrary")),("s","labels",serde_json::json!(["bad id"])),
            ("s","start",Value::from("url(remote)"))] { assert!(picker_script(session,action,&arg).is_err()); }
    }
}
