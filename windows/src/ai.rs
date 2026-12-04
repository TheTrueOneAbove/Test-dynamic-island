//! "Claude the Second" — the built-in assistant. Talks to the Anthropic Messages API over
//! WinHTTP (already part of Windows, so no TLS/HTTP crates and no async runtime).
//! The API key is user-supplied (config.json or ANTHROPIC_API_KEY); nothing is bundled.
use serde_json::{json, Value};
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const NAME: &str = "Claude the Second";

#[derive(Clone)]
pub struct Turn {
    pub user: bool,
    pub text: String,
}

fn system_prompt() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "You are {NAME}, a built-in voice and text assistant that lives in a Dynamic Island overlay at the top of the user's Windows screen. \
         Your replies appear in a small card (and may be read aloud), so be warm, direct and brief: 1-3 short sentences, under 60 words, \
         plain text only (no markdown, no lists, no emoji) unless the user explicitly asks for more. \
         You cannot control the PC beyond what the user can already see; if asked to do something you cannot do, say so in one sentence. \
         Local time: {:04}-{:02}-{:02} {:02}:{:02}.",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
    )
}

/// Fire-and-forget: runs on its own thread, posts `Box<Result<String,String>>` to `hwnd`.
pub fn ask(hwnd: usize, msg: u32, key: String, model: String, history: Vec<Turn>) {
    let _ = std::thread::Builder::new().name("claude".into()).stack_size(512 * 1024).spawn(move || {
        let res = call(&key, &model, &history);
        let p = Box::into_raw(Box::new(res));
        unsafe {
            if PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(p as isize)).is_err() {
                drop(Box::from_raw(p));
            }
        }
    });
}

fn call(key: &str, model: &str, history: &[Turn]) -> Result<String, String> {
    let messages: Vec<Value> = history
        .iter()
        .map(|t| json!({"role": if t.user {"user"} else {"assistant"}, "content": t.text}))
        .collect();
    let mut body = json!({
        "model": model,
        "max_tokens": 4096, // thinking counts against this on Opus; replies stay short via the system prompt
        "system": system_prompt(),
        "output_config": {"effort": "low"},
        "messages": messages,
    });
    // Opus refusals can be rerouted server-side; other models don't support this.
    let mut headers = format!("content-type: application/json\r\nanthropic-version: 2023-06-01\r\nx-api-key: {key}\r\n");
    if model == "claude-opus-5-5" {
        body["fallbacks"] = json!("default");
        headers.push_str("anthropic-beta: server-side-fallback-2026-07-01\r\n");
    }
    let (status, raw) = post("api.anthropic.com", "/v1/messages", &headers, body.to_string().as_bytes())?;
    let v: Value = serde_json::from_slice(&raw).map_err(|_| format!("Unexpected response (HTTP {status})"))?;
    if status != 200 {
        let m = v["error"]["message"].as_str().unwrap_or("request failed");
        return Err(match status {
            401 => "Invalid API key. Set it with /key sk-ant-… in the prompt box.".to_string(),
            429 => "Rate limited — try again in a moment.".to_string(),
            _ => format!("{m} (HTTP {status})"),
        });
    }
    if v["stop_reason"] == "refusal" {
        return Err("I can't help with that one.".into());
    }
    let text: String = v["content"]
        .as_array()
        .map(|a| a.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join(""))
        .unwrap_or_default();
    let text = text.trim().to_string();
    if text.is_empty() {
        Err(if v["stop_reason"] == "max_tokens" { "I ran out of room while thinking — try again or ask more simply.".into() } else { "(no reply)".into() })
    } else {
        Ok(text)
    }
}

fn post(host: &str, path: &str, headers: &str, body: &[u8]) -> Result<(u32, Vec<u8>), String> {
    unsafe {
        let session = WinHttpOpen(w!("DynamicIsland/0.1"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err("Network unavailable".into());
        }
        let _ = WinHttpSetTimeouts(session, 8000, 8000, 20000, 90000);
        let hostw: Vec<u16> = host.encode_utf16().chain([0]).collect();
        let connect = WinHttpConnect(session, PCWSTR(hostw.as_ptr()), 443, 0);
        let result = (|| -> Result<(u32, Vec<u8>), String> {
            if connect.is_null() {
                return Err("Can't reach the Anthropic API".into());
            }
            let pathw: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let req = WinHttpOpenRequest(connect, w!("POST"), PCWSTR(pathw.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
            if req.is_null() {
                return Err("Can't open request".into());
            }
            let r = (|| -> Result<(u32, Vec<u8>), String> {
                let hw: Vec<u16> = headers.encode_utf16().collect();
                WinHttpSendRequest(req, Some(&hw), Some(body.as_ptr() as *const c_void), body.len() as u32, body.len() as u32, 0)
                    .map_err(|_| "No internet connection".to_string())?;
                WinHttpReceiveResponse(req, std::ptr::null_mut()).map_err(|_| "No response from the Anthropic API".to_string())?;
                let mut status: u32 = 0;
                let mut len = 4u32;
                WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut u32 as *mut c_void), &mut len, std::ptr::null_mut())
                    .map_err(|_| "Bad response".to_string())?;
                let mut out = Vec::new();
                loop {
                    let mut avail = 0u32;
                    if WinHttpQueryDataAvailable(req, &mut avail).is_err() || avail == 0 {
                        break;
                    }
                    let mut buf = vec![0u8; avail.min(64 * 1024) as usize];
                    let mut got = 0u32;
                    if WinHttpReadData(req, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got).is_err() || got == 0 {
                        break;
                    }
                    out.extend_from_slice(&buf[..got as usize]);
                    if out.len() > 2 * 1024 * 1024 {
                        break;
                    }
                }
                Ok((status, out))
            })();
            let _ = WinHttpCloseHandle(req);
            r
        })();
        if !connect.is_null() {
            let _ = WinHttpCloseHandle(connect);
        }
        let _ = WinHttpCloseHandle(session);
        result
    }
}
