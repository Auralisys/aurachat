//! Desktop notices of Super agents: the avatar image (the `agentGradient` of agent-kit.js with the
//! monogram) and the Windows toast shaped like a message from a person: round avatar, bold name, body,
//! "Rispondi a <nome>" with a send button, and "Apri".

use image::ImageEncoder as _;

const WHITE: f64 = 255.0;
const DEFAULT_COLOR: [u8; 3] = [0x8B, 0x3F, 0xE0];
/// The avatar of a 48 px toast (`.avatar.lg`) drawn at 4x for high DPI screens.
pub const AVATAR_PX: u32 = 192;
const CSS_AVATAR_PX: f64 = 48.0;
/// First Windows 11 build: its toasts draw `appLogoOverride` in a 60 px box instead of 48 px.
pub const WINDOWS_11_BUILD: u32 = 22000;

/// Side of the transparent canvas around the `AVATAR_PX` disc, so the disc keeps the 48 px of the
/// prototype inside the 60 px logo box of Windows 11; Windows 10 (or an unknown build) shows it as is.
pub fn avatar_canvas(windows_build: Option<u32>) -> u32 {
    if windows_build.is_some_and(|build| build >= WINDOWS_11_BUILD) { AVATAR_PX * 60 / 48 } else { AVATAR_PX }
}

/// `parseAgentColor`: `#abc`, `abc`, `#aabbcc` or `aabbcc`; anything else is the default violet.
pub fn parse_color(text: &str) -> [u8; 3] {
    let hex = text.trim().trim_start_matches('#');
    let full: String = match hex.len() { 3 => hex.chars().flat_map(|c| [c, c]).collect(), 6 => hex.into(), _ => return DEFAULT_COLOR };
    let channel = |i: usize| u8::from_str_radix(&full[i..i + 2], 16).ok();
    match (channel(0), channel(2), channel(4)) { (Some(r), Some(g), Some(b)) => [r, g, b], _ => DEFAULT_COLOR }
}

/// `mixAgentColor`: each channel moves `amount` of the way toward `to` (0 or 255), rounded.
pub fn mix(color: [u8; 3], to: f64, amount: f64) -> [u8; 3] {
    color.map(|c| (c as f64 + (to - c as f64) * amount).round().clamp(0.0, 255.0) as u8)
}

/// Up to two characters of `avatar_text`, otherwise the first letter of the name in capitals.
pub fn monogram(avatar_text: &str, name: &str) -> String {
    let text: String = avatar_text.trim().chars().take(2).collect();
    if !text.is_empty() { return text; }
    name.trim().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default()
}

fn lerp(a: [u8; 3], b: [u8; 3], t: f64) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i] as f64 + (b[i] as f64 - a[i] as f64) * t)
}

/// `radial-gradient(circle at 30% 25%, light 0, base 50%, dark 100%)` at (x, y) in a square of `size`:
/// the circle reaches the farthest corner, as in CSS.
pub fn gradient_at(color: [u8; 3], size: f64, x: f64, y: f64) -> [f64; 3] {
    let (cx, cy) = (0.30 * size, 0.25 * size);
    let radius = ((size - cx).powi(2) + (size - cy).powi(2)).sqrt();
    let t = (((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / radius).min(1.0);
    if t <= 0.5 { lerp(mix(color, WHITE, 0.45), color, t / 0.5) } else { lerp(color, mix(color, 0.0, 0.45), (t - 0.5) / 0.5) }
}

fn erf(x: f64) -> f64 {
    // Abramowitz-Stegun 7.1.26, enough for a soft shadow.
    let t = 1.0 / (1.0 + 0.3275911 * x.abs());
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * (-x * x).exp();
    if x >= 0.0 { y } else { -y }
}

fn blend(pixel: &mut [f64; 3], over: f64, alpha: f64) {
    for channel in pixel.iter_mut() { *channel += (over - *channel) * alpha; }
}

/// RGB of the avatar square before the monogram, plus the alpha of the disc: the gradient, then
/// `inset 0 0 0 1px rgba(255,255,255,.14)` and `inset 0 -8px 14px rgba(0,0,0,.18)` scaled from 48 px.
pub fn avatar_layers(color: [u8; 3], size: u32) -> (Vec<[f64; 3]>, Vec<f64>) {
    let s = size as f64;
    let px = s / CSS_AVATAR_PX;
    let (center, radius) = (s / 2.0, s / 2.0);
    let sigma = 7.0 * px;
    let mut rgb = Vec::with_capacity((size * size) as usize);
    let mut alpha = Vec::with_capacity((size * size) as usize);
    for row in 0..size {
        for column in 0..size {
            let (x, y) = (column as f64 + 0.5, row as f64 + 0.5);
            let mut pixel = gradient_at(color, s, x, y);
            let distance = ((x - center).powi(2) + (y - center).powi(2)).sqrt();
            // The inset shadow is the outside of the disc moved up by 8 px and blurred.
            let shifted = ((x - center).powi(2) + (y - (center - 8.0 * px)).powi(2)).sqrt();
            let covered = 0.5 * (1.0 + erf((radius - shifted) / (sigma * std::f64::consts::SQRT_2)));
            blend(&mut pixel, 0.0, 0.18 * (1.0 - covered));
            let ring = (px - (radius - distance)).clamp(0.0, 1.0).min(1.0);
            blend(&mut pixel, WHITE, 0.14 * ring);
            rgb.push(pixel);
            alpha.push((radius - distance + 0.5).clamp(0.0, 1.0));
        }
    }
    (rgb, alpha)
}

fn rgba(rgb: &[[f64; 3]], alpha: &[f64]) -> Vec<u8> {
    rgb.iter().zip(alpha).flat_map(|(p, a)| [p[0], p[1], p[2], a * WHITE].map(|v| v.round().clamp(0.0, 255.0) as u8)).collect()
}

/// The avatar as PNG: the disc with the monogram in white (weight 600, 19/48 of the disc), centred
/// on a transparent `canvas` (≥ `disc`) so a host that shows the image larger keeps the disc size.
pub fn avatar_png(avatar_text: &str, name: &str, color: &str, disc: u32, canvas: u32) -> Result<Vec<u8>, String> {
    let (mut rgb, alpha) = avatar_layers(parse_color(color), disc);
    let text = monogram(avatar_text, name);
    #[cfg(windows)]
    if !text.is_empty() { draw_text(&mut rgb, disc, &text, (disc as f64 * 19.0 / CSS_AVATAR_PX).round() as i32, 600, "Segoe UI")?; }
    #[cfg(not(windows))]
    let _ = (&mut rgb, text);
    let disc_rgba = rgba(&rgb, &alpha);
    let canvas = canvas.max(disc);
    let offset = ((canvas - disc) / 2) as usize;
    let mut out = vec![0u8; (canvas * canvas * 4) as usize];
    for row in 0..disc as usize {
        let from = row * disc as usize * 4;
        let to = ((row + offset) * canvas as usize + offset) * 4;
        out[to..to + disc as usize * 4].copy_from_slice(&disc_rgba[from..from + disc as usize * 4]);
    }
    png(&out, canvas)
}

/// The picture of `avatar_url` as the toast avatar: the centred square, scaled to `disc` and cut round
/// on the transparent `canvas`, like `avatar_png`. Only the formats of the `image` features (no SVG).
pub fn photo_avatar_png(bytes: &[u8], disc: u32, canvas: u32) -> Result<Vec<u8>, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| e.to_string())?;
    let side = picture.width().min(picture.height());
    if side == 0 { return Err("avatar_image_empty".into()); }
    let square = picture.crop_imm((picture.width() - side) / 2, (picture.height() - side) / 2, side, side)
        .resize_exact(disc, disc, image::imageops::FilterType::Lanczos3).to_rgba8();
    let canvas = canvas.max(disc);
    let offset = (canvas - disc) / 2;
    let radius = disc as f64 / 2.0;
    let mut out = image::RgbaImage::new(canvas, canvas);
    for (x, y, pixel) in square.enumerate_pixels() {
        let distance = ((x as f64 + 0.5 - radius).powi(2) + (y as f64 + 0.5 - radius).powi(2)).sqrt();
        let mut pixel = *pixel;
        pixel[3] = (pixel[3] as f64 * (radius - distance + 0.5).clamp(0.0, 1.0)).round() as u8;
        out.put_pixel(x + offset, y + offset, pixel);
    }
    png(out.as_raw(), canvas)
}

fn segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

/// The `i-send` icon of the prototype (Lucide "send", stroke 1.65 on a 24 grid): Windows stretches an
/// action image to the button height, so the 24 grid takes the central half, like the 16 px icon of
/// the 32 px `.toast__reply button`.
pub fn send_icon_png(color: [u8; 3], size: u32) -> Result<Vec<u8>, String> {
    let plane = [(15.0, 21.75), (21.85, 2.15), (2.25, 8.95), (10.6, 12.95), (15.0, 21.75)];
    let fold = [((21.854, 2.147), (10.914, 13.086))];
    let scale = size as f64 / 48.0;
    let half = 1.65 / 2.0 * scale;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for row in 0..size {
        for column in 0..size {
            let p = ((column as f64 + 0.5) / scale - 12.0, (row as f64 + 0.5) / scale - 12.0);
            let distance = plane.windows(2).map(|w| (w[0], w[1])).chain(fold).map(|(a, b)| segment_distance(p, a, b)).fold(f64::MAX, f64::min) * scale;
            let coverage = (half + 0.5 - distance).clamp(0.0, 1.0);
            out.extend_from_slice(&[color[0], color[1], color[2], (coverage * WHITE).round() as u8]);
        }
    }
    png(&out, size)
}

pub fn png(rgba: &[u8], size: u32) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(rgba, size, size, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Draws `text` centred in white over `rgb` with GDI (grayscale antialiasing on the opaque disc).
#[cfg(windows)]
fn draw_text(rgb: &mut [[f64; 3]], size: u32, text: &str, font_px: i32, weight: i32, face: &str) -> Result<(), String> {
    use windows::{core::PCWSTR, Win32::{Foundation::{COLORREF, RECT}, Graphics::Gdi::*}};
    let side = size as i32;
    let face: Vec<u16> = face.encode_utf16().chain([0]).collect();
    let mut label: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() { return Err("avatar_text_failed".into()); }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(bitmap) if !bits.is_null() => bitmap,
            _ => { let _ = DeleteDC(dc); return Err("avatar_text_failed".into()); }
        };
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for (i, p) in rgb.iter().enumerate() {
            pixels[i * 4..i * 4 + 4].copy_from_slice(&[p[2].round() as u8, p[1].round() as u8, p[0].round() as u8, 255]);
        }
        let previous_bitmap = SelectObject(dc, bitmap.into());
        let font = CreateFontW(-font_px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_TT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, (DEFAULT_PITCH.0 | FF_SWISS.0) as u32, PCWSTR(face.as_ptr()));
        let previous_font = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        // letter-spacing: .01em; GDI adds it after every character, so the box moves by half of it.
        let extra = (font_px as f64 * 0.01).round() as i32;
        SetTextCharacterExtra(dc, extra);
        let mut rect = RECT { left: extra / 2, top: 0, right: side + extra / 2, bottom: side };
        DrawTextW(dc, &mut label, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        let _ = GdiFlush();
        for (i, p) in rgb.iter_mut().enumerate() {
            *p = [pixels[i * 4 + 2] as f64, pixels[i * 4 + 1] as f64, pixels[i * 4] as f64];
        }
        SelectObject(dc, previous_font);
        SelectObject(dc, previous_bitmap);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
    }
    Ok(())
}

fn xml(text: &str) -> String {
    text.chars().filter(|c| !c.is_control() || *c == '\n').fold(String::with_capacity(text.len()), |mut out, c| {
        match c { '&' => out.push_str("&amp;"), '<' => out.push_str("&lt;"), '>' => out.push_str("&gt;"), '"' => out.push_str("&quot;"), '\'' => out.push_str("&apos;"), c => out.push(c) }
        out
    })
}

fn file_uri(path: &std::path::Path) -> String {
    format!("file:///{}", path.display().to_string().replace('\\', "/").replace(' ', "%20"))
}

/// What a Super agent toast shows.
pub struct Toast<'a> {
    pub name: &'a str,
    pub body: &'a str,
    pub via: Option<&'a str>,
    pub conversation_id: &'a str,
    pub avatar: Option<&'a std::path::Path>,
    pub send_icon: Option<&'a std::path::Path>,
}

pub const OPEN: &str = "aurachat-agent:open:";
pub const REPLY: &str = "aurachat-agent:reply:";
pub const REPLY_INPUT: &str = "reply";

/// Toast XML: the first text is the bold title (the agent name), the avatar replaces the app logo
/// cropped to a circle, the reply box sits next to its send button and "Apri" opens the chat.
pub fn toast_xml(toast: &Toast) -> String {
    let name = xml(toast.name);
    let open = xml(&format!("{OPEN}{}", toast.conversation_id));
    let reply = xml(&format!("{REPLY}{}", toast.conversation_id));
    let avatar = toast.avatar.map(|path| format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#, xml(&file_uri(path)))).unwrap_or_default();
    let via = toast.via.filter(|via| !via.trim().is_empty()).map(|via| format!(r#"<text placement="attribution">tramite {}</text>"#, xml(via))).unwrap_or_default();
    let icon = toast.send_icon.map(|path| format!(r#" imageUri="{}""#, xml(&file_uri(path)))).unwrap_or_default();
    format!(concat!(
        r#"<toast launch="{open}" activationType="foreground">"#,
        r#"<visual><binding template="ToastGeneric"><text hint-maxLines="1">{name}</text><text>{body}</text>{via}{avatar}</binding></visual>"#,
        r#"<actions><input id="{input}" type="text" placeHolderContent="Rispondi a {name}"/>"#,
        r#"<action content="Invia" arguments="{reply}" activationType="foreground" hint-inputId="{input}"{icon}/>"#,
        r#"<action content="Apri" arguments="{open}" activationType="foreground"/></actions></toast>"#),
        open = open, name = name, body = xml(toast.body), via = via, avatar = avatar, input = REPLY_INPUT, reply = reply, icon = icon)
}

#[derive(Debug, PartialEq)]
pub enum Activation { Open(String), Reply(String, String) }

/// What a click on the toast asks: a reply with text sends it, an empty reply or a click opens the chat.
pub fn parse_activation(arguments: &str, reply: Option<String>) -> Option<Activation> {
    if let Some(id) = arguments.strip_prefix(REPLY).filter(|id| !id.is_empty()) {
        return Some(match reply.map(|text| text.trim().to_string()).filter(|text| !text.is_empty()) {
            Some(text) => Activation::Reply(id.into(), text),
            None => Activation::Open(id.into()),
        });
    }
    arguments.strip_prefix(OPEN).filter(|id| !id.is_empty()).map(|id| Activation::Open(id.into()))
}

/// Windows shows the toasts of the app installed with this identity; a development build borrows the
/// PowerShell identity like tauri-plugin-notification, so clicks still reach this process.
#[cfg(windows)]
fn app_id(app: &tauri::AppHandle) -> String {
    let dev = tauri::utils::platform::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
        .is_some_and(|dir| dir.ends_with("target\\debug") || dir.ends_with("target\\release"));
    if dev { r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe".into() } else { app.config().identifier.clone() }
}

/// Toasts follow the Windows (shell) theme: the send icon must be readable on it.
#[cfg(windows)]
pub fn light_shell() -> bool {
    use windows::{core::w, Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD}};
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut core::ffi::c_void), Some(&mut size)) };
    result.is_ok() && value != 0
}

/// `CurrentBuildNumber` of Windows (the version APIs lie without a manifest that lists the OS).
#[cfg(windows)]
pub fn windows_build() -> Option<u32> {
    use windows::{core::w, Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ}};
    let mut buffer = [0u16; 32];
    let mut size = (buffer.len() * 2) as u32;
    let result = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
        w!("CurrentBuildNumber"), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr() as *mut core::ffi::c_void), Some(&mut size)) };
    if result.is_err() { return None; }
    let length = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length]).trim().parse().ok()
}

/// Writes `bytes` to `path` once (images are named after their content).
pub fn cached_file(path: &std::path::Path, bytes: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<(), String> {
    if path.exists() { return Ok(()); }
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, bytes()?).map_err(|e| e.to_string())?;
    std::fs::rename(&temporary, path).map_err(|e| e.to_string())
}

/// Shows the toast and hands clicks to `activate` while this process runs (the app lives in the tray).
#[cfg(windows)]
pub fn show(app: &tauri::AppHandle, xml_text: &str, group: &str, activate: impl Fn(Activation) + Send + Sync + 'static) -> Result<(), String> {
    use windows::{core::{IInspectable, Interface, HSTRING}, Data::Xml::Dom::XmlDocument, Foundation::{IReference, TypedEventHandler},
        UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager}};
    static SHOWN: std::sync::Mutex<Vec<ToastNotification>> = std::sync::Mutex::new(Vec::new());
    let run = || -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml_text))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.SetGroup(&HSTRING::from(group))?;
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
            let Some(args) = args.as_ref() else { return Ok(()) };
            let args: ToastActivatedEventArgs = args.cast()?;
            let reply = args.UserInput().ok().and_then(|input| input.Lookup(&HSTRING::from(REPLY_INPUT)).ok())
                .and_then(|value| value.cast::<IReference<HSTRING>>().ok()).and_then(|value| value.Value().ok())
                .map(|text| text.to_string_lossy());
            if let Some(activation) = parse_activation(&args.Arguments()?.to_string_lossy(), reply) { activate(activation); }
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id(app)))?.Show(&toast)?;
        // The click handler lives as long as the toast object: keep the recent ones.
        let mut shown = SHOWN.lock().unwrap();
        if shown.len() >= 32 { shown.remove(0); }
        shown.push(toast);
        Ok(())
    };
    run().map_err(|e| format!("Windows toast: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_and_monograms_follow_agent_kit() {
        assert_eq!(parse_color("#3f7be0"), [0x3F, 0x7B, 0xE0]);
        assert_eq!(parse_color("abc"), [0xAA, 0xBB, 0xCC]);
        assert_eq!(parse_color("#12345"), DEFAULT_COLOR);
        assert_eq!(parse_color("zzzzzz"), DEFAULT_COLOR);
        // mixAgentColor('#8B3FE0', 255, .45) === '#bf95ee', mixAgentColor('#8B3FE0', 0, .45) === '#4c237b'.
        assert_eq!(mix([0x8B, 0x3F, 0xE0], 255.0, 0.45), [0xBF, 0x95, 0xEE]);
        assert_eq!(mix([0x8B, 0x3F, 0xE0], 0.0, 0.45), [0x4C, 0x23, 0x7B]);
        assert_eq!(monogram("RoX", "Rodrigo"), "Ro");
        assert_eq!(monogram(" ", "élodie"), "É");
        assert_eq!(monogram("", ""), "");
    }

    #[test]
    fn avatar_is_the_css_gradient_inside_a_disc() {
        let color = [0x8B, 0x3F, 0xE0];
        let at = |x: f64, y: f64| gradient_at(color, 48.0, x, y).map(|v| v.round() as u8);
        assert_eq!(at(14.4, 12.0), mix(color, 255.0, 0.45));
        // Halfway to the farthest corner the colour is the base, at the corner the dark stop.
        let radius = (33.6f64.powi(2) + 36.0f64.powi(2)).sqrt();
        assert_eq!(at(14.4 + radius / 2.0 * 33.6 / radius, 12.0 + radius / 2.0 * 36.0 / radius), color);
        assert_eq!(at(48.0, 48.0), mix(color, 0.0, 0.45));
        let (rgb, alpha) = avatar_layers(color, 48);
        assert_eq!(alpha[0], 0.0);
        assert_eq!(alpha[24 * 48 + 24], 1.0);
        // The inset shadow darkens the bottom more than the top of the same gradient ring.
        let shade = |row: usize, column: usize| { let g = gradient_at(color, 48.0, column as f64 + 0.5, row as f64 + 0.5); g[0] - rgb[row * 48 + column][0] };
        assert!(shade(44, 24) > shade(4, 24) + 5.0);
        let png = avatar_png("R", "Rodrigo", "#8B3FE0", 64, 80).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (80, 80));
        assert_eq!((decoded.get_pixel(0, 0)[3], decoded.get_pixel(7, 40)[3], decoded.get_pixel(40, 40)[3]), (0, 0, 255));
        #[cfg(windows)]
        assert!(decoded.pixels().any(|p| p[0] > 240 && p[1] > 240 && p[2] > 240), "white monogram drawn");
    }

    #[test]
    fn photo_avatar_is_the_centred_square_cut_round() {
        // 120x80: red side bands, blue centre square; the crop keeps only the blue.
        let mut source = image::RgbaImage::from_pixel(120, 80, image::Rgba([255, 0, 0, 255]));
        for x in 20..100 { for y in 0..80 { source.put_pixel(x, y, image::Rgba([0, 0, 255, 255])); } }
        let png = photo_avatar_png(&png_of(&source), 64, 80).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (80, 80));
        assert_eq!((decoded.get_pixel(0, 0)[3], decoded.get_pixel(9, 9)[3], decoded.get_pixel(40, 40).0), (0, 0, [0, 0, 255, 255]));
        assert!(decoded.pixels().all(|p| p[3] == 0 || p[0] < 16), "no side band left");
        assert!(photo_avatar_png(b"<svg/>", 64, 80).is_err());
    }

    fn png_of(image: &image::RgbaImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes).write_image(image.as_raw(), image.width(), image.height(), image::ExtendedColorType::Rgba8).unwrap();
        bytes
    }

    #[test]
    fn windows_11_pads_the_avatar_to_keep_the_48_px_disc() {
        assert_eq!(avatar_canvas(Some(22000)), 240);
        assert_eq!(avatar_canvas(Some(26100)), 240);
        assert_eq!(avatar_canvas(Some(19045)), AVATAR_PX);
        assert_eq!(avatar_canvas(None), AVATAR_PX);
        // The disc fills 48 of the 60 px Windows 11 logo box.
        assert_eq!(AVATAR_PX * 60 / avatar_canvas(Some(22631)), 48);
        #[cfg(windows)]
        assert!(windows_build().is_some_and(|build| build >= 10240), "build number read from the registry");
    }

    #[test]
    fn toast_shows_the_agent_like_a_person_with_reply_and_open() {
        let avatar = std::path::Path::new(r"C:\Users\A B\toast\avatar.png");
        let toast = toast_xml(&Toast { name: "Rodrigo & co", body: "Ho finito «Spalletta e ganci» <ok>", via: Some("Lia"),
            conversation_id: "chat-1", avatar: Some(avatar), send_icon: None });
        assert!(toast.starts_with(r#"<toast launch="aurachat-agent:open:chat-1" activationType="foreground">"#));
        assert!(toast.contains(r#"<text hint-maxLines="1">Rodrigo &amp; co</text><text>Ho finito «Spalletta e ganci» &lt;ok&gt;</text>"#));
        assert!(toast.contains(r#"<text placement="attribution">tramite Lia</text>"#));
        assert!(toast.contains(r#"<image placement="appLogoOverride" hint-crop="circle" src="file:///C:/Users/A%20B/toast/avatar.png"/>"#));
        assert!(toast.contains(r#"<input id="reply" type="text" placeHolderContent="Rispondi a Rodrigo &amp; co"/>"#));
        assert!(toast.contains(r#"<action content="Invia" arguments="aurachat-agent:reply:chat-1" activationType="foreground" hint-inputId="reply"/>"#));
        assert!(toast.ends_with(r#"<action content="Apri" arguments="aurachat-agent:open:chat-1" activationType="foreground"/></actions></toast>"#));
        let plain = toast_xml(&Toast { name: "R", body: "b", via: None, conversation_id: "c", avatar: None, send_icon: Some(avatar) });
        assert!(!plain.contains("attribution") && !plain.contains("appLogoOverride"));
        assert!(plain.contains(r#"hint-inputId="reply" imageUri="file:///C:/Users/A%20B/toast/avatar.png"/>"#));
    }

    #[test]
    fn activation_replies_only_with_text_and_otherwise_opens() {
        assert_eq!(parse_activation("aurachat-agent:reply:c1", Some("  sì, vai ".into())), Some(Activation::Reply("c1".into(), "sì, vai".into())));
        assert_eq!(parse_activation("aurachat-agent:reply:c1", Some(" ".into())), Some(Activation::Open("c1".into())));
        assert_eq!(parse_activation("aurachat-agent:open:c:2", None), Some(Activation::Open("c:2".into())));
        assert_eq!(parse_activation("aurachat-agent:open:", None), None);
        assert_eq!(parse_activation("other", Some("x".into())), None);
    }

    #[test]
    fn send_icon_is_a_stroked_plane() {
        let png = send_icon_png([0xDD, 0xDD, 0xDD], 48).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.get_pixel(0, 47)[3], 0);
        // The 24 grid sits in the central half: the middle of the fold stroke is opaque, the margin empty.
        assert_eq!((decoded.get_pixel(28, 19)[3], decoded.get_pixel(2, 2)[3]), (255, 0));
    }

    /// Writes the toast images and XML to `AURACHAT_VISUAL_DIR` for the visual review.
    #[test]
    #[ignore]
    fn export_visual_samples() {
        let Ok(dir) = std::env::var("AURACHAT_VISUAL_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(windows)]
        let canvas = avatar_canvas(windows_build());
        #[cfg(not(windows))]
        let canvas = avatar_canvas(None);
        for (file, text, name, color) in [("avatar-rodrigo.png", "R", "Rodrigo", "#8B3FE0"), ("avatar-lia.png", "Li", "Lia", "#3F7BE0"), ("avatar-default.png", "", "élodie", "")] {
            std::fs::write(dir.join(file), avatar_png(text, name, color, AVATAR_PX, canvas).unwrap()).unwrap();
        }
        std::fs::write(dir.join("send-dark.png"), send_icon_png([0xDD, 0xDD, 0xDD], 64).unwrap()).unwrap();
        std::fs::write(dir.join("send-light.png"), send_icon_png([0x1F, 0x1F, 0x1F], 64).unwrap()).unwrap();
        let avatar = dir.join("avatar-rodrigo.png");
        let send = dir.join("send-dark.png");
        let toast = toast_xml(&Toast { name: "Rodrigo", body: "Ho finito «Spalletta e ganci». Il modello è pronto, vuoi che passi alla fase successiva?",
            via: None, conversation_id: "direct-rodrigo", avatar: Some(&avatar), send_icon: Some(&send) });
        std::fs::write(dir.join("toast.xml"), toast).unwrap();
    }
}
