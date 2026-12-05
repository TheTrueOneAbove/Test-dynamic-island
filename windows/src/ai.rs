//! "Claude the Second" — the built-in assistant. Talks to the Anthropic Messages API, or to
//! any of several OpenAI-compatible providers, over WinHTTP (part of Windows, so no TLS/HTTP
//! crates and no async runtime). Keys are user-supplied and stored encrypted (see secret.rs).
use serde_json::{json, Value};
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const NAME: &str = "Claude the Second";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Api {
    Anthropic,
    /// OpenAI Chat Completions shape: `{prefix}/models`, `{prefix}/chat/completions`, Bearer auth.
    OpenAi,
}

pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    pub host: &'static str,
    pub prefix: &'static str,
    pub api: Api,
    /// Empty = pick one with "Test key" in the app.
    pub default_model: &'static str,
    pub env: &'static str,
    pub key_url: &'static str,
}

pub const PROVIDERS: &[Provider] = &[
    Provider { id: "anthropic", name: "Anthropic (Claude)", host: "api.anthropic.com", prefix: "/v1", api: Api::Anthropic, default_model: "claude-opus-5-5", env: "ANTHROPIC_API_KEY", key_url: "console.anthropic.com" },
    Provider { id: "openai", name: "OpenAI", host: "api.openai.com", prefix: "/v1", api: Api::OpenAi, default_model: "", env: "OPENAI_API_KEY", key_url: "platform.openai.com/api-keys" },
    Provider { id: "openrouter", name: "OpenRouter", host: "openrouter.ai", prefix: "/api/v1", api: Api::OpenAi, default_model: "", env: "OPENROUTER_API_KEY", key_url: "openrouter.ai/keys" },
    Provider { id: "gemini", name: "Google Gemini", host: "generativelanguage.googleapis.com", prefix: "/v1beta/openai", api: Api::OpenAi, default_model: "", env: "GEMINI_API_KEY", key_url: "aistudio.google.com/apikey" },
    Provider { id: "groq", name: "Groq", host: "api.groq.com", prefix: "/openai/v1", api: Api::OpenAi, default_model: "", env: "GROQ_API_KEY", key_url: "console.groq.com/keys" },
    Provider { id: "mistral", name: "Mistral", host: "api.mistral.ai", prefix: "/v1", api: Api::OpenAi, default_model: "", env: "MISTRAL_API_KEY", key_url: "console.mistral.ai/api-keys" },
    Provider { id: "xai", name: "xAI (Grok)", host: "api.x.ai", prefix: "/v1", api: Api::OpenAi, default_model: "", env: "XAI_API_KEY", key_url: "console.x.ai" },
    Provider { id: "deepseek", name: "DeepSeek", host: "api.deepseek.com", prefix: "", api: Api::OpenAi, default_model: "", env: "DEEPSEEK_API_KEY", key_url: "platform.deepseek.com/api_keys" },
];

pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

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
         When a screenshot of the user's screen is attached, use it to answer: refer to what is visible concretely, and don't describe the whole screen unless asked. \
         Local time: {:04}-{:02}-{:02} {:02}:{:02}.",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
    )
}

fn post_back<T: Send + 'static>(hwnd: usize, msg: u32, wp: usize, v: T) {
    let p = Box::into_raw(Box::new(v));
    unsafe {
        if PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(wp), LPARAM(p as isize)).is_err() {
            drop(Box::from_raw(p));
        }
    }
}

/// Fire-and-forget: runs on its own thread, posts `Box<Result<String,String>>` to `hwnd`.
/// With `screen`, that monitor is captured first and sent with the latest question only.
pub fn ask(hwnd: usize, msg: u32, provider_id: String, key: String, model: String, history: Vec<Turn>, screen: Option<windows::Win32::Foundation::RECT>) {
    let _ = std::thread::Builder::new().name("assistant".into()).stack_size(1024 * 1024).spawn(move || {
        let img = screen.and_then(crate::screen::snapshot_b64);
        let call = |img: Option<&str>| match provider(&provider_id) {
            Some(p) if p.api == Api::Anthropic => call_anthropic(&key, &model, &history, img),
            Some(p) => call_openai(p, &key, &model, &history, img),
            None => Err("Unknown AI provider — pick one in the app.".into()),
        };
        let mut res = call(img.as_deref());
        if img.is_some() && res.as_ref().is_err_and(|e| e.starts_with(NO_IMAGE)) {
            // This model can't read images: answer without the screenshot, and say so.
            res = call(None).map(|t| format!("{t}\n\n(This model can't see images, so I answered without your screen. Pick a vision model in the app.)"));
        }
        let res = res.map_err(|e| e.trim_start_matches(NO_IMAGE).to_string());
        post_back(hwnd, msg, 0, res);
    });
}

/// Result of "Test key": the provider's model ids, or an error message.
pub struct ModelList {
    pub provider: String,
    pub result: Result<Vec<String>, String>,
}

/// Validates a key by listing models (no tokens are spent). Posts `Box<ModelList>`.
pub fn list_models(hwnd: usize, msg: u32, provider_id: String, key: String) {
    let _ = std::thread::Builder::new().name("models".into()).stack_size(512 * 1024).spawn(move || {
        let result = match provider(&provider_id) {
            Some(p) => models(p, &key),
            None => Err("Unknown provider".into()),
        };
        post_back(hwnd, msg, 0, ModelList { provider: provider_id, result });
    });
}

fn auth_headers(p: &Provider, key: &str) -> String {
    match p.api {
        Api::Anthropic => format!("anthropic-version: 2023-06-01\r\nx-api-key: {key}\r\n"),
        Api::OpenAi => {
            let mut h = format!("Authorization: Bearer {key}\r\n");
            if p.id == "openrouter" {
                h.push_str("X-Title: Dynamic Island\r\n");
            }
            h
        }
    }
}

/// Marks a request rejected with an image attached, so it can be retried without one.
const NO_IMAGE: &str = "\u{1}noimg:";

fn http_error_img(status: u32, v: &Value, p: &Provider, img: bool) -> String {
    let e = http_error(status, v, p);
    if img && matches!(status, 400 | 404 | 413 | 415 | 422) {
        format!("{NO_IMAGE}{e}")
    } else {
        e
    }
}

fn http_error(status: u32, v: &Value, p: &Provider) -> String {
    let m = v["error"]["message"].as_str().or_else(|| v["message"].as_str()).or_else(|| v[0]["error"]["message"].as_str());
    match status {
        401 | 403 => format!("{} rejected the key (HTTP {status}). Check it in the app.", p.name),
        429 => "Rate limited — try again in a moment.".to_string(),
        _ => format!("{} (HTTP {status})", m.unwrap_or("Request failed")),
    }
}

fn models(p: &Provider, key: &str) -> Result<Vec<String>, String> {
    let path = format!("{}/models", p.prefix);
    let (status, raw) = request("GET", p.host, &path, &auth_headers(p, key), &[])?;
    let v: Value = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    if status != 200 {
        return Err(http_error(status, &v, p));
    }
    Ok(parse_models(&v))
}

/// `{"data":[{"id":"…"}]}` (Anthropic, OpenAI and compatibles). Gemini prefixes ids with "models/".
pub fn parse_models(v: &Value) -> Vec<String> {
    let mut ids: Vec<String> = v["data"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m["id"].as_str()).map(|s| s.trim_start_matches("models/").to_string()).collect())
        .unwrap_or_default();
    ids.sort();
    ids.dedup();
    ids
}

/// Text of a turn, plus the screenshot on the latest user turn.
fn content(t: &Turn, last: bool, img: Option<&str>, anthropic: bool) -> Value {
    match img {
        Some(b) if last && t.user => {
            let image = if anthropic {
                json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": b}})
            } else {
                json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{b}")}})
            };
            json!([image, {"type": "text", "text": format!("(Attached: a screenshot of my screen right now.)\n{}", t.text)}])
        }
        _ => json!(t.text),
    }
}

fn to_messages(history: &[Turn], img: Option<&str>, anthropic: bool) -> Vec<Value> {
    let n = history.len();
    history
        .iter()
        .enumerate()
        .map(|(i, t)| json!({"role": if t.user {"user"} else {"assistant"}, "content": content(t, i + 1 == n, img, anthropic)}))
        .collect()
}

fn call_openai(p: &Provider, key: &str, model: &str, history: &[Turn], img: Option<&str>) -> Result<String, String> {
    if model.trim().is_empty() {
        return Err(format!("Pick a {} model in the app (AI → Test key).", p.name));
    }
    let mut messages = vec![json!({"role": "system", "content": system_prompt()})];
    messages.extend(to_messages(history, img, false));
    let body = json!({"model": model, "messages": messages});
    let headers = format!("content-type: application/json\r\n{}", auth_headers(p, key));
    let (status, raw) = request("POST", p.host, &format!("{}/chat/completions", p.prefix), &headers, body.to_string().as_bytes())?;
    let v: Value = serde_json::from_slice(&raw).map_err(|_| format!("Unexpected response (HTTP {status})"))?;
    if status != 200 {
        return Err(http_error_img(status, &v, p, img.is_some()));
    }
    let text = parse_openai_reply(&v);
    if text.is_empty() {
        Err("(no reply)".into())
    } else {
        Ok(text)
    }
}

/// `choices[0].message.content` as a string, or as a list of text parts.
pub fn parse_openai_reply(v: &Value) -> String {
    let c = &v["choices"][0]["message"]["content"];
    let s = match c {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(""),
        _ => String::new(),
    };
    s.trim().to_string()
}

fn call_anthropic(key: &str, model: &str, history: &[Turn], img: Option<&str>) -> Result<String, String> {
    let p = provider("anthropic").unwrap();
    let messages = to_messages(history, img, true);
    let mut body = json!({
        "model": model,
        "max_tokens": 4096, // thinking counts against this on Opus; replies stay short via the system prompt
        "system": system_prompt(),
        "output_config": {"effort": "low"},
        "messages": messages,
    });
    let mut headers = format!("content-type: application/json\r\n{}", auth_headers(p, key));
    // Refusals on these models can be rerouted server-side to a model that can answer.
    if matches!(model, "claude-opus-5-5" | "claude-opus-5" | "claude-fable-5-2" | "claude-fable-5-1" | "claude-sonnet-5-5") {
        body["fallbacks"] = json!("default");
        headers.push_str("anthropic-beta: server-side-fallback-2026-07-01\r\n");
    }
    let (status, raw) = request("POST", p.host, "/v1/messages", &headers, body.to_string().as_bytes())?;
    let v: Value = serde_json::from_slice(&raw).map_err(|_| format!("Unexpected response (HTTP {status})"))?;
    if status != 200 {
        return Err(http_error_img(status, &v, p, img.is_some()));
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

/// One HTTPS request. Returns (status, body).
pub fn request(method: &str, host: &str, path: &str, headers: &str, body: &[u8]) -> Result<(u32, Vec<u8>), String> {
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
                return Err(format!("Can't reach {host}"));
            }
            let pathw: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let mw: Vec<u16> = method.encode_utf16().chain([0]).collect();
            let req = WinHttpOpenRequest(connect, PCWSTR(mw.as_ptr()), PCWSTR(pathw.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
            if req.is_null() {
                return Err("Can't open request".into());
            }
            let r = (|| -> Result<(u32, Vec<u8>), String> {
                let hw: Vec<u16> = headers.encode_utf16().collect();
                let bp = if body.is_empty() { None } else { Some(body.as_ptr() as *const c_void) };
                WinHttpSendRequest(req, Some(&hw), bp, body.len() as u32, body.len() as u32, 0)
                    .map_err(|_| "No internet connection".to_string())?;
                WinHttpReceiveResponse(req, std::ptr::null_mut()).map_err(|_| "No response from the server".to_string())?;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn models_parse() {
        let v: Value = serde_json::from_str(r#"{"data":[{"id":"models/gemini-x"},{"id":"b"},{"id":"a"},{"id":"b"}]}"#).unwrap();
        assert_eq!(parse_models(&v), vec!["a", "b", "gemini-x"]);
    }
    #[test]
    fn image_only_on_latest_user_turn() {
        let h = vec![Turn { user: true, text: "a".into() }, Turn { user: false, text: "b".into() }, Turn { user: true, text: "c".into() }];
        let m = to_messages(&h, Some("QUJD"), true);
        assert!(m[0]["content"].is_string());
        assert_eq!(m[2]["content"][0]["source"]["data"], "QUJD");
        assert!(m[2]["content"][1]["text"].as_str().unwrap().ends_with("c"));
        let o = to_messages(&h, Some("QUJD"), false);
        assert_eq!(o[2]["content"][0]["image_url"]["url"], "data:image/jpeg;base64,QUJD");
        assert!(to_messages(&h, None, true)[2]["content"].is_string());
    }
    #[test]
    fn openai_reply_parse() {
        let v: Value = serde_json::from_str(r#"{"choices":[{"message":{"content":" hi "}}]}"#).unwrap();
        assert_eq!(parse_openai_reply(&v), "hi");
        let v: Value = serde_json::from_str(r#"{"choices":[{"message":{"content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]}}]}"#).unwrap();
        assert_eq!(parse_openai_reply(&v), "ab");
    }
}
