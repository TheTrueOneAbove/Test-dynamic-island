//! Plan usage for Claude Code and Codex, read from what those apps already keep on this PC.
//!
//! Read-only and opt-in. We never refresh tokens or write to either app's files.
//! * Claude Code: the OAuth access token in `%USERPROFILE%\.claude\.credentials.json` (or
//!   `CLAUDE_CONFIG_DIR`) is sent only to api.anthropic.com's usage endpoint, the same one
//!   Claude Code's /usage screen reads. If the token has expired we say so and stop.
//! * Codex: no network at all; the latest `rate_limits` snapshot Codex wrote into its session
//!   logs (`%USERPROFILE%\.codex\sessions\YYYY\MM\DD\rollout-*.jsonl`, or `CODEX_HOME`). This is
//!   only as fresh as your last Codex request, so it's labelled "as of".
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub label: String,
    /// 0..=100
    pub used: f32,
    /// Unix seconds.
    pub resets_at: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct Source {
    pub installed: bool,
    pub windows: Vec<Window>,
    /// Shown instead of / under the bars ("Not signed in", "Login expired", …).
    pub note: String,
    /// Unix seconds the data describes (Codex: time of the log entry).
    pub as_of: Option<i64>,
    pub plan: String,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub claude: Source,
    pub codex: Source,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

/// Fetch both on a background thread; posts `Box<Report>` to `hwnd`.
pub fn fetch(hwnd: usize, msg: u32) {
    let _ = std::thread::Builder::new().name("usage".into()).stack_size(512 * 1024).spawn(move || {
        let r = Report { claude: claude(), codex: codex() };
        let p = Box::into_raw(Box::new(r));
        unsafe {
            use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
            if windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(p as isize)).is_err() {
                drop(Box::from_raw(p));
            }
        }
    });
}

// ---------- Claude Code ----------
fn claude_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| home().join(".claude"))
}

pub fn claude() -> Source {
    let dir = claude_dir();
    let mut s = Source { installed: dir.exists(), ..Default::default() };
    if !s.installed {
        s.note = "Claude Code isn't set up on this PC.".into();
        return s;
    }
    let creds = std::fs::read_to_string(dir.join(".credentials.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    let Some(o) = creds.as_ref().map(|c| &c["claudeAiOauth"]).filter(|o| o["accessToken"].is_string()) else {
        s.note = "Not signed in with a Claude plan (API-key logins have no plan limits).".into();
        return s;
    };
    s.plan = o["subscriptionType"].as_str().map(title_case).unwrap_or_default();
    if let Some(exp) = o["expiresAt"].as_i64() {
        if exp / 1000 <= now() {
            s.note = "Claude Code's sign-in has expired. Open Claude Code once to refresh it.".into();
            return s;
        }
    }
    let token = o["accessToken"].as_str().unwrap_or_default();
    let headers = format!("Authorization: Bearer {token}\r\nanthropic-beta: oauth-2025-04-20\r\ncontent-type: application/json\r\n");
    match crate::ai::request("GET", "api.anthropic.com", "/api/oauth/usage", &headers, &[]) {
        Ok((200, raw)) => match serde_json::from_slice::<Value>(&raw) {
            Ok(v) => {
                s.windows = parse_claude(&v);
                s.as_of = Some(now());
                if s.windows.is_empty() {
                    s.note = "No plan limits reported for this account.".into();
                }
            }
            Err(_) => s.note = "Unexpected reply from Anthropic.".into(),
        },
        Ok((401, _)) | Ok((403, _)) => s.note = "Claude Code's sign-in was rejected. Open Claude Code to sign in again.".into(),
        Ok((code, _)) => s.note = format!("Couldn't read usage (HTTP {code})."),
        Err(e) => s.note = e,
    }
    s
}

fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// `{"five_hour":{"utilization":12.0,"resets_at":"2026-…Z"},"seven_day":{…},…}`
pub fn parse_claude(v: &Value) -> Vec<Window> {
    const NAMES: [(&str, &str); 5] = [
        ("five_hour", "5-hour limit"),
        ("seven_day", "Weekly limit"),
        ("seven_day_opus", "Weekly · Opus"),
        ("seven_day_sonnet", "Weekly · Sonnet"),
        ("seven_day_oauth_apps", "Weekly · apps"),
    ];
    let mut out = Vec::new();
    for (k, label) in NAMES {
        let w = &v[k];
        let Some(u) = w["utilization"].as_f64() else { continue };
        out.push(Window { label: label.into(), used: (u as f32).clamp(0.0, 100.0), resets_at: time_value(&w["resets_at"]) });
    }
    out
}

/// ISO-8601 string or Unix seconds/ms.
fn time_value(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(if n > 100_000_000_000 { n / 1000 } else { n });
    }
    parse_iso(v.as_str()?)
}

/// "2026-12-04T18:00:00.123+00:00" / "…Z" → Unix seconds.
pub fn parse_iso(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    // days from civil (Howard Hinnant)
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut t = days * 86400 + h * 3600 + mi * 60 + se;
    // offset
    let rest = &s[19..];
    let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = rest.chars().next().filter(|c| *c == '+' || *c == '-') {
        let oh = rest.get(1..3).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let om = rest.get(4..6).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let off = oh * 3600 + om * 60;
        t -= if sign == '+' { off } else { -off };
    }
    Some(t)
}

// ---------- Codex ----------
fn codex_dir() -> PathBuf {
    std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex"))
}

pub fn codex() -> Source {
    let dir = codex_dir();
    let mut s = Source { installed: dir.exists(), ..Default::default() };
    if !s.installed {
        s.note = "Codex isn't set up on this PC.".into();
        return s;
    }
    let mut files = Vec::new();
    newest_logs(&dir.join("sessions"), 0, &mut files);
    files.sort_by(|a, b| b.1.cmp(&a.1));
    for (f, _) in files.iter().take(8) {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        if let Some((w, at, plan)) = parse_codex_log(&text) {
            s.windows = w;
            s.as_of = at;
            s.plan = plan;
            return s;
        }
    }
    s.note = "No usage recorded yet. Codex logs its limits after each request.".into();
    s
}

/// Collects rollout-*.jsonl files from the newest YYYY/MM/DD folders.
fn newest_logs(dir: &Path, depth: u32, out: &mut Vec<(PathBuf, std::time::SystemTime)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.file_name()));
    for e in entries.into_iter().take(if depth < 3 { 3 } else { 400 }) {
        let p = e.path();
        if p.is_dir() && depth < 3 {
            newest_logs(&p, depth + 1, out);
        } else if p.extension().map_or(false, |x| x == "jsonl") {
            if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                out.push((p, m));
            }
        }
    }
}

/// Last non-null `rate_limits` in a rollout log. Lines look like
/// `{"timestamp":"…","type":"event_msg","payload":{"type":"token_count","info":…,"rate_limits":{"primary":{"used_percent":12.0,"window_minutes":300,"resets_at":1765000000},"secondary":{…}}}}`.
pub fn parse_codex_log(text: &str) -> Option<(Vec<Window>, Option<i64>, String)> {
    for line in text.lines().rev() {
        if !line.contains("rate_limits") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let Some(rl) = find_key(&v, "rate_limits") else { continue };
        if !rl.is_object() {
            continue;
        }
        let at = v["timestamp"].as_str().and_then(parse_iso);
        let mut w = Vec::new();
        for k in ["primary", "secondary"] {
            let x = &rl[k];
            let Some(u) = x["used_percent"].as_f64() else { continue };
            let mins = x["window_minutes"].as_i64();
            let label = match mins {
                Some(m) if (280..=320).contains(&m) => "5-hour limit".to_string(),
                Some(m) if (10000..=10200).contains(&m) => "Weekly limit".to_string(),
                Some(m) if m % 1440 == 0 => format!("{}-day limit", m / 1440),
                Some(m) if m % 60 == 0 => format!("{}-hour limit", m / 60),
                _ => if k == "primary" { "Short-term limit".into() } else { "Long-term limit".into() },
            };
            // Older logs had resets_in_seconds relative to the entry's timestamp.
            let reset = x["resets_at"].as_i64().or_else(|| Some(at? + x["resets_in_seconds"].as_i64()?));
            w.push(Window { label, used: (u as f32).clamp(0.0, 100.0), resets_at: reset });
        }
        if w.is_empty() {
            continue;
        }
        let plan = rl["plan_type"].as_str().map(title_case).unwrap_or_default();
        return Some((w, at, plan));
    }
    None
}

fn find_key<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => {
            if let Some(x) = m.get(k).filter(|x| !x.is_null()) {
                return Some(x);
            }
            m.values().find_map(|x| find_key(x, k))
        }
        Value::Array(a) => a.iter().find_map(|x| find_key(x, k)),
        _ => None,
    }
}

/// "in 2 h 14 min" / "Fri 09:00"-style relative label.
pub fn reset_label(at: i64) -> String {
    let d = at - now();
    if d <= 0 {
        return "resets now".into();
    }
    let (h, m) = (d / 3600, d % 3600 / 60);
    if h >= 48 {
        format!("resets in {} days", (h + 12) / 24)
    } else if h >= 1 {
        format!("resets in {h} h {m} min")
    } else {
        format!("resets in {} min", m.max(1))
    }
}

pub fn ago_label(at: i64) -> String {
    let d = (now() - at).max(0);
    if d < 90 {
        "just now".into()
    } else if d < 3600 {
        format!("{} min ago", d / 60)
    } else if d < 172800 {
        format!("{} h ago", d / 3600)
    } else {
        format!("{} days ago", d / 86400)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn iso() {
        assert_eq!(parse_iso("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso("2026-12-04T18:30:15.123456+00:00"), Some(1796409015));
        assert_eq!(parse_iso("2026-12-04T19:30:15+01:00"), Some(1796409015));
    }
    #[test]
    fn claude_fixture() {
        let v: Value = serde_json::from_str(r#"{"five_hour":{"utilization":37.0,"resets_at":"2026-12-04T18:30:15+00:00"},"seven_day":{"utilization":12,"resets_at":null},"seven_day_opus":null,"extra":{}}"#).unwrap();
        let w = parse_claude(&v);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0], Window { label: "5-hour limit".into(), used: 37.0, resets_at: Some(1796409015) });
        assert_eq!(w[1].resets_at, None);
    }
    #[test]
    fn codex_fixture() {
        let log = r#"{"timestamp":"2026-12-04T10:00:00Z","type":"session_meta","payload":{}}
{"timestamp":"2026-12-04T10:01:00Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":40.5,"window_minutes":300,"resets_at":1796400000},"secondary":{"used_percent":7.0,"window_minutes":10080,"resets_at":1796900000},"plan_type":"plus"}}}
{"timestamp":"2026-12-04T10:02:00Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":null}}"#;
        let (w, at, plan) = parse_codex_log(log).unwrap();
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].label, "5-hour limit");
        assert_eq!(w[1].label, "Weekly limit");
        assert_eq!(w[0].used, 40.5);
        assert_eq!(at, parse_iso("2026-12-04T10:01:00Z"));
        assert_eq!(plan, "Plus");
    }
    #[test]
    fn codex_old_relative() {
        let log = r#"{"timestamp":"1970-01-01T00:01:40Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":1.0,"window_minutes":300,"resets_in_seconds":50}}}}"#;
        let (w, _, _) = parse_codex_log(log).unwrap();
        assert_eq!(w[0].resets_at, Some(150));
    }
}
