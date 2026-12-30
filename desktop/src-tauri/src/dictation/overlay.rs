//! The listening pill: a native layered window (no webview), click-through and never activated, so
//! the field the user is typing in keeps the focus. It is drawn in software with anti-aliased
//! signed distances and pushed with UpdateLayeredWindow.
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, GetCursorPos, RegisterClassW, SetWindowPos, ShowWindow, UpdateLayeredWindow, HWND_TOPMOST, SWP_NOACTIVATE,
    SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP};

const WIDTH: f32 = 148.0;
const HEIGHT: f32 = 40.0;
const MARGIN: f32 = 64.0;
const BARS: usize = 14;

#[derive(Clone, Copy, PartialEq)]
pub enum Phase { Hidden, Recording, Transcribing, Done, Error }

pub struct Overlay {
    hwnd: HWND,
    phase: Phase,
    since: Instant,
    level: f32,
    scale: f32,
    origin: (i32, i32),
    shown: bool,
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: windows::Win32::Foundation::WPARAM, lparam: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

impl Overlay {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: w!("AuraChatDictationOverlay"), ..Default::default() };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("AuraChatDictationOverlay"), w!("AuraChat dettatura"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None)
                .map_err(|e| e.to_string())?;
            Ok(Self { hwnd, phase: Phase::Hidden, since: Instant::now(), level: 0.0, scale: 1.0, origin: (0, 0), shown: false })
        }
    }

    pub fn phase(&self) -> Phase { self.phase }
    pub fn elapsed_ms(&self) -> u128 { self.since.elapsed().as_millis() }

    /// Places the pill at the bottom centre of the monitor where the user is working.
    fn place(&mut self) {
        unsafe {
            let foreground = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
            let monitor = if foreground.is_invalid() {
                let mut cursor = POINT::default();
                let _ = GetCursorPos(&mut cursor);
                MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY)
            } else { MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST) };
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            self.scale = dpi_x as f32 / 96.0;
            let area: RECT = info.rcWork;
            let (w, h) = self.size();
            self.origin = ((area.left + area.right - w) / 2, area.bottom - h - (MARGIN * self.scale) as i32);
        }
    }

    fn size(&self) -> (i32, i32) { ((WIDTH * self.scale).round() as i32, (HEIGHT * self.scale).round() as i32) }

    pub fn set(&mut self, phase: Phase) {
        if phase == self.phase { return; }
        if self.phase == Phase::Hidden { self.place(); self.level = 0.0; }
        self.phase = phase;
        self.since = Instant::now();
        if phase == Phase::Hidden {
            unsafe { let _ = ShowWindow(self.hwnd, SW_HIDE); }
            self.shown = false;
        } else { self.render(); }
    }

    pub fn push_level(&mut self, level: f32) {
        // Speech peaks sit well below full scale: a square root lifts quiet voices. Rising faster than
        // falling keeps the bars responsive without flicker.
        let target = (level.sqrt() * 1.6).min(1.0);
        let current = self.level;
        let rate = if target > current { 0.55 } else { 0.18 };
        self.level = current + (target - current) * rate;
    }

    pub fn render(&mut self) {
        if self.phase == Phase::Hidden { return; }
        let (w, h) = self.size();
        let mut canvas = Canvas::new(w as usize, h as usize);
        let s = self.scale;
        let t = self.since.elapsed().as_secs_f32();
        let fade = (t / 0.12).min(1.0);
        let (wf, hf) = (w as f32, h as f32);
        let radius = hf / 2.0 - 0.5;
        canvas.fill(|x, y| rounded_rect(x, y, wf / 2.0, hf / 2.0, wf / 2.0 - 0.5, hf / 2.0 - 0.5, radius), [22, 20, 28], 0.94);
        canvas.fill(|x, y| (rounded_rect(x, y, wf / 2.0, hf / 2.0, wf / 2.0 - 0.5, hf / 2.0 - 0.5, radius)).abs() - 0.5 * s, [255, 255, 255], 0.14);
        match self.phase {
            Phase::Recording => {
                let pulse = 0.7 + 0.3 * (0.5 + 0.5 * (t * 2.4).sin());
                let cx = hf / 2.0 + 2.0 * s;
                canvas.fill(|x, y| circle(x, y, cx, hf / 2.0, 5.0 * s), [239, 68, 68], pulse);
                let (bar, gap) = (3.0 * s, 3.4 * s);
                let start = cx + 13.0 * s;
                let level = self.level;
                for i in 0..BARS {
                    // Centred shape; each bar moves on its own slow rhythm so the voice reads as lively
                    // without the bars racing across the pill.
                    let n = i as f32;
                    let centre = 1.0 - ((n - (BARS as f32 - 1.0) / 2.0) / (BARS as f32 / 2.0)).powi(2) * 0.4;
                    let motion = 0.5 + 0.3 * (t * (4.1 + n * 0.37) + n * 1.9).sin() + 0.2 * (t * (6.3 - n * 0.21) + n * 0.7).sin();
                    let half = (2.0 * s).max(level * centre * (0.35 + 0.65 * motion) * (hf / 2.0 - 5.0 * s));
                    let bx = start + i as f32 * (bar + gap) + bar / 2.0;
                    canvas.fill(|x, y| rounded_rect(x, y, bx, hf / 2.0, bar / 2.0, half, bar / 2.0), [240, 238, 245], 0.92);
                }
            }
            Phase::Transcribing => {
                for i in 0..3 {
                    let phase = t * 3.2 - i as f32 * 0.7;
                    let lift = phase.sin().max(0.0) * 4.0 * s;
                    let cx = wf / 2.0 + (i as f32 - 1.0) * 14.0 * s;
                    canvas.fill(|x, y| circle(x, y, cx, hf / 2.0 - lift, 3.6 * s), [185, 138, 240], 0.55 + 0.45 * phase.sin().max(0.0));
                }
            }
            Phase::Done => {
                let (cx, cy) = (wf / 2.0, hf / 2.0);
                canvas.fill(|x, y| segment(x, y, cx - 7.0 * s, cy, cx - 2.0 * s, cy + 5.0 * s) .min(segment(x, y, cx - 2.0 * s, cy + 5.0 * s, cx + 8.0 * s, cy - 6.0 * s)) - 1.6 * s, [74, 222, 128], 1.0);
            }
            Phase::Error => {
                let (cx, cy) = (wf / 2.0, hf / 2.0);
                canvas.fill(|x, y| segment(x, y, cx, cy - 8.0 * s, cx, cy + 2.0 * s) - 1.7 * s, [251, 191, 36], 1.0);
                canvas.fill(|x, y| circle(x, y, cx, cy + 7.5 * s, 2.0 * s), [251, 191, 36], 1.0);
            }
            Phase::Hidden => {}
        }
        self.present(&canvas, (fade * 255.0) as u8);
    }

    fn present(&mut self, canvas: &Canvas, alpha: u8) {
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: canvas.width as i32, biHeight: -(canvas.height as i32),
                biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bitmap: Result<HBITMAP, _> = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            if let Ok(bitmap) = bitmap {
                std::ptr::copy_nonoverlapping(canvas.pixels.as_ptr(), bits as *mut u32, canvas.pixels.len());
                let previous = SelectObject(memory, bitmap.into());
                let size = SIZE { cx: canvas.width as i32, cy: canvas.height as i32 };
                let source = POINT::default();
                let position = POINT { x: self.origin.0, y: self.origin.1 };
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
                let _ = UpdateLayeredWindow(self.hwnd, Some(screen), Some(&position), Some(&size), Some(memory), Some(&source), COLORREF(0), Some(&blend), ULW_ALPHA);
                SelectObject(memory, previous);
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            if !self.shown {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE);
                self.shown = true;
            }
        }
    }
}

/// Premultiplied BGRA pixels, top-down.
struct Canvas { width: usize, height: usize, pixels: Vec<u32> }

impl Canvas {
    fn new(width: usize, height: usize) -> Self { Self { width, height, pixels: vec![0; width * height] } }
    /// Paints `color` where the signed distance is negative, with a one-pixel anti-aliased edge.
    fn fill(&mut self, distance: impl Fn(f32, f32) -> f32, [r, g, b]: [u8; 3], opacity: f32) {
        for y in 0..self.height {
            for x in 0..self.width {
                let coverage = (0.5 - distance(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0) * opacity.clamp(0.0, 1.0);
                if coverage <= 0.0 { continue; }
                let pixel = &mut self.pixels[y * self.width + x];
                let channel = |shift: u32| ((*pixel >> shift) & 0xff) as f32;
                let over = |src: u8, dst: f32| (src as f32 * coverage + dst * (1.0 - coverage)).round() as u32;
                let a = (255.0 * coverage + channel(24) * (1.0 - coverage)).round() as u32;
                *pixel = (a << 24) | (over(r, channel(16)) << 16) | (over(g, channel(8)) << 8) | over(b, channel(0));
            }
        }
    }
}

fn rounded_rect(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let r = r.min(hw).min(hh);
    let (qx, qy) = ((x - cx).abs() - (hw - r), (y - cy).abs() - (hh - r));
    (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - r
}

fn circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> f32 { (x - cx).hypot(y - cy) - r }

fn segment(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (px, py, dx, dy) = (x - ax, y - ay, bx - ax, by - ay);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - dx * t).hypot(py - dy * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn canvas_is_premultiplied_and_antialiased() {
        let mut canvas = Canvas::new(20, 10);
        canvas.fill(|x, y| rounded_rect(x, y, 10.0, 5.0, 9.5, 4.5, 4.5), [200, 100, 50], 0.5);
        let centre = canvas.pixels[5 * 20 + 10];
        assert_eq!(centre >> 24, 128);
        // Premultiplied: no channel exceeds alpha.
        assert!(canvas.pixels.iter().all(|p| [16, 8, 0].iter().all(|s| (p >> s) & 0xff <= p >> 24)));
        assert_eq!(canvas.pixels[0], 0, "rounded corner stays transparent");
        assert!(canvas.pixels.iter().any(|p| (1..128).contains(&(p >> 24))), "edges are partially covered");
    }
}
