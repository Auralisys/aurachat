//! Identity rules shared by the UI commands and the model tools (same rules as `agent-kit.js`).
use unicode_segmentation::UnicodeSegmentation;

pub const MONOGRAM_MAX: usize = 2;
pub const DEFAULT_COLOR: &str = "#8B3FE0";
pub const CADENCES: [&str; 2] = ["on_task", "on_decision"];

/// Trimmed, required name.
pub fn name(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() { return Err("name_required".into()); }
    Ok(value.into())
}

/// Monogram of at most two visible characters (an emoji or an accented letter counts as one).
pub fn monogram(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.graphemes(true).count() > MONOGRAM_MAX { return Err("invalid_monogram".into()); }
    Ok(value.into())
}

/// `#abc`, `abc`, `#AABBCC` or `aabbcc` -> `#AABBCC`, like `parseAgentColor`.
pub fn color(value: &str) -> Result<String, String> {
    let hex = value.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) { return Err("invalid_color".into()); }
    let full: String = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 => hex.into(),
        _ => return Err("invalid_color".into()),
    };
    Ok(format!("#{}", full.to_ascii_uppercase()))
}

/// Image shown instead of the monogram: an `http(s)` URL of at most 2048 characters; empty clears it.
pub fn avatar_url(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() { return Ok(String::new()); }
    let lower = value.to_ascii_lowercase();
    let ok = value.len() <= 2048 && (lower.starts_with("https://") || lower.starts_with("http://"))
        && value.len() > lower.find("://").unwrap_or(0) + 3 && !value.chars().any(|c| c.is_whitespace() || c.is_control());
    if ok { Ok(value.into()) } else { Err("invalid_avatar_url".into()) }
}

/// `on_task`, `on_decision` or `daily@HH:MM` (24h).
pub fn cadence(value: &str) -> Result<String, String> {
    let value = value.trim();
    if CADENCES.contains(&value) || daily_minutes(value).is_some() { Ok(value.into()) } else { Err("invalid_cadence".into()) }
}

/// Minutes after local midnight of a `daily@HH:MM` spec.
pub fn daily_minutes(spec: &str) -> Option<i64> {
    let (h, m) = spec.strip_prefix("daily@")?.split_once(':')?;
    if h.len() != 2 || m.len() != 2 { return None; }
    let (h, m) = (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Budget object: `daily_tokens` (int > 0) and/or `monthly_cost` (number > 0); null fields are removed.
pub fn budget(value: &serde_json::Value) -> Result<serde_json::Value, String> {
    let mut out = serde_json::Map::new();
    let Some(object) = value.as_object() else {
        return if value.is_null() { Ok(serde_json::json!({})) } else { Err("invalid_budget".into()) };
    };
    for (key, v) in object {
        match key.as_str() {
            "daily_tokens" | "monthly_cost" if v.is_null() => {}
            "daily_tokens" => { let n = v.as_i64().filter(|n| *n > 0).ok_or("invalid_budget")?; out.insert(key.clone(), n.into()); }
            "monthly_cost" => { let n = v.as_f64().filter(|n| *n > 0.0).ok_or("invalid_budget")?; out.insert(key.clone(), n.into()); }
            _ => return Err("invalid_budget".into()),
        }
    }
    Ok(serde_json::Value::Object(out))
}
