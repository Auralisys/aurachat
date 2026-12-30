//! Puts the transcript where the user is typing: clipboard, then Ctrl+V into the foreground window.
//! A window running as administrator ignores synthetic input from a normal process (UIPI), so its
//! text stays on the clipboard and the user is told to paste.
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HGLOBAL, HWND};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const CF_UNICODETEXT: u32 = 13;

pub enum Outcome { Pasted, Copied, Elevated }
impl Outcome {
    pub fn code(&self) -> &'static str { match self { Self::Pasted => "pasted", Self::Copied => "copied", Self::Elevated => "elevated" } }
}

struct Clipboard;
impl Clipboard {
    /// Another application may hold the clipboard for a moment.
    fn open() -> Result<Self, String> {
        for _ in 0..25 {
            if unsafe { OpenClipboard(None) }.is_ok() { return Ok(Self); }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err("dictation_clipboard".into())
    }
}
impl Drop for Clipboard { fn drop(&mut self) { let _ = unsafe { CloseClipboard() }; } }

pub fn read_clipboard() -> Option<String> {
    unsafe {
        IsClipboardFormatAvailable(CF_UNICODETEXT).ok()?;
        let _clipboard = Clipboard::open().ok()?;
        let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
        let memory = HGLOBAL(handle.0);
        let data = GlobalLock(memory) as *const u16;
        if data.is_null() { return None; }
        let units = GlobalSize(memory) / 2;
        let slice = std::slice::from_raw_parts(data, units);
        let end = slice.iter().position(|&c| c == 0).unwrap_or(units);
        let text = String::from_utf16_lossy(&slice[..end]);
        let _ = GlobalUnlock(memory);
        Some(text)
    }
}

pub fn write_clipboard(text: &str) -> Result<(), String> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _clipboard = Clipboard::open()?;
        EmptyClipboard().map_err(|e| format!("dictation_clipboard: {e}"))?;
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).map_err(|e| format!("dictation_clipboard: {e}"))?;
        let target = GlobalLock(memory) as *mut u16;
        if target.is_null() { return Err("dictation_clipboard".into()); }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
        let _ = GlobalUnlock(memory);
        // On success the clipboard owns the memory.
        SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))).map_err(|e| format!("dictation_clipboard: {e}"))?;
    }
    Ok(())
}

fn elevated_process(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0u32;
        let result = GetTokenInformation(token, TokenElevation, Some(&mut elevation as *mut _ as *mut _), size_of::<TOKEN_ELEVATION>() as u32, &mut size);
        let _ = CloseHandle(token);
        result.ok()?;
        Some(elevation.TokenIsElevated != 0)
    }
}

fn window_process(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// True when synthetic input from this process cannot reach `hwnd`.
fn blocked(hwnd: HWND) -> bool {
    if elevated_process(unsafe { GetCurrentProcess() }) == Some(true) { return false; }
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, window_process(hwnd)) }) else { return true };
    // A token that cannot even be queried belongs to a more privileged process.
    let elevated = elevated_process(process).unwrap_or(true);
    let _ = unsafe { CloseHandle(process) };
    elevated
}

/// Executable name of the window's process, for the history ("notepad.exe").
pub fn window_app(hwnd: HWND) -> String {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, window_process(hwnd)) else { return String::new() };
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buffer.as_mut_ptr()), &mut size).is_ok();
        let _ = CloseHandle(process);
        if !ok { return String::new(); }
        let path = String::from_utf16_lossy(&buffer[..size as usize]);
        path.rsplit(['\\', '/']).next().unwrap_or_default().to_string()
    }
}

pub fn foreground() -> HWND { unsafe { GetForegroundWindow() } }

fn down(key: VIRTUAL_KEY) -> bool { (unsafe { GetAsyncKeyState(i32::from(key.0)) } as u16 & 0x8000) != 0 }

/// The shortcut's modifiers would turn Ctrl+V into another command: wait until they are released.
fn wait_for_released_keys(extra: VIRTUAL_KEY) {
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline && [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, extra].into_iter().any(down) {
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) } as u16;
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } } }
}

fn paste() -> Result<(), String> {
    let inputs = [key(VK_CONTROL, false), key(VK_V, false), key(VK_V, true), key(VK_CONTROL, true)];
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() { return Err("dictation_paste".into()); }
    Ok(())
}

/// Copies `text`, then pastes it into the foreground window unless that is impossible or disabled.
pub fn deliver(text: &str, auto_paste: bool, keep_clipboard: bool, shortcut_key: VIRTUAL_KEY) -> Result<Outcome, String> {
    wait_for_released_keys(shortcut_key);
    let previous = if keep_clipboard { None } else { read_clipboard() };
    write_clipboard(text)?;
    let target = foreground();
    if !auto_paste || target.is_invalid() { return Ok(Outcome::Copied); }
    if blocked(target) { return Ok(Outcome::Elevated); }
    // Let clipboard listeners (history, cloud clipboard) settle before the target reads it.
    std::thread::sleep(Duration::from_millis(40));
    paste()?;
    if let Some(previous) = previous {
        std::thread::sleep(Duration::from_millis(600));
        write_clipboard(&previous)?;
    }
    Ok(Outcome::Pasted)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] #[ignore = "uses the real Windows clipboard"]
    fn clipboard_round_trip_keeps_unicode() {
        let before = read_clipboard();
        write_clipboard("Dettatura: perché sì ✓").unwrap();
        assert_eq!(read_clipboard().as_deref(), Some("Dettatura: perché sì ✓"));
        if let Some(before) = before { write_clipboard(&before).unwrap(); }
    }
}
