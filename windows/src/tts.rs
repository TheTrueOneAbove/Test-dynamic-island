//! Reading replies aloud. "Natural" sends the reply text to OpenAI's speech endpoint (with the
//! user's own OpenAI key) and plays the returned WAV; otherwise, or if that fails, the built-in
//! Windows voice (SAPI) speaks it offline.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::*;

/// Natural voices offered in the app: (id, label).
pub const VOICES: &[(&str, &str)] = &[("nova", "Nova"), ("shimmer", "Shimmer"), ("coral", "Coral"), ("sage", "Sage")];

const STYLE: &str = "Speak like a polished phone assistant: warm, calm, friendly and clear, with natural pacing and \
                     gentle intonation. Conversational, never robotic or overly excited.";

/// Kept alive while PlaySound reads it asynchronously.
static PLAYING: Mutex<Option<Vec<u8>>> = Mutex::new(None);

pub struct Tts {
    sapi: Option<ISpVoice>,
    gen: Arc<AtomicU64>,
}

impl Tts {
    pub fn new() -> Tts {
        unsafe { Tts { sapi: CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok(), gen: Arc::new(AtomicU64::new(0)) } }
    }

    /// `natural`: (OpenAI key, voice id). Falls back to the Windows voice if the request fails.
    pub fn speak(&self, text: &str, natural: Option<(String, String)>) {
        self.stop();
        let Some((key, voice)) = natural else {
            self.sapi_speak(text);
            return;
        };
        let id = self.gen.load(Ordering::SeqCst);
        let gen = self.gen.clone();
        let text = text.to_string();
        let _ = std::thread::Builder::new().name("tts".into()).stack_size(512 * 1024).spawn(move || {
            let wav = fetch(&key, &voice, &text);
            if gen.load(Ordering::SeqCst) != id {
                return; // a newer reply (or stop) superseded this one
            }
            match wav {
                Some(w) => play(w),
                None => unsafe {
                    // Offline fallback on this thread; stops early if superseded.
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let Ok(v) = CoCreateInstance::<_, ISpVoice>(&SpVoice, None, CLSCTX_ALL) else { return };
                    let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
                    let _ = v.Speak(PCWSTR(w.as_ptr()), SPF_ASYNC.0 as u32, None);
                    while v.WaitUntilDone(100).is_ok_and(|_| true) {
                        if gen.load(Ordering::SeqCst) != id {
                            let _ = v.Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None);
                            break;
                        }
                        let mut st = SPVOICESTATUS::default();
                        if v.GetStatus(&mut st, std::ptr::null_mut()).is_err() || st.dwRunningState == SPRS_DONE.0 as u32 {
                            break;
                        }
                    }
                },
            }
        });
    }

    fn sapi_speak(&self, text: &str) {
        if let Some(v) = &self.sapi {
            let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
            unsafe {
                let _ = v.Speak(PCWSTR(w.as_ptr()), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None);
            }
        }
    }

    pub fn stop(&self) {
        self.gen.fetch_add(1, Ordering::SeqCst);
        self.sapi_speak("");
        stop_wav();
    }
}

fn stop_wav() {
    let mut g = PLAYING.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_some() {
        unsafe {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_PURGE);
        }
        *g = None;
    }
}

fn play(wav: Vec<u8>) {
    stop_wav();
    let mut g = PLAYING.lock().unwrap_or_else(|e| e.into_inner());
    let p = g.insert(wav);
    unsafe {
        let _ = PlaySoundW(PCWSTR(p.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

pub fn body(voice: &str, text: &str) -> serde_json::Value {
    serde_json::json!({
        "model": "gpt-4o-mini-tts",
        "voice": voice,
        "input": text,
        "instructions": STYLE,
        "response_format": "wav",
    })
}

fn fetch(key: &str, voice: &str, text: &str) -> Option<Vec<u8>> {
    let headers = format!("content-type: application/json\r\nAuthorization: Bearer {key}\r\n");
    let (status, raw) = crate::ai::request("POST", "api.openai.com", "/v1/audio/speech", &headers, body(voice, text).to_string().as_bytes()).ok()?;
    (status == 200 && raw.starts_with(b"RIFF")).then_some(raw)
}
