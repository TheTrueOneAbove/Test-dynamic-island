//! Reading replies aloud. "Natural" sends the reply text to OpenAI's speech endpoint (with the
//! user's own OpenAI key), wraps the returned raw PCM in a WAV header and plays it; otherwise, or if that fails, the built-in
//! Windows voice (SAPI) speaks it offline.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Speech::*;
use windows::Win32::System::Com::*;

/// Natural voices offered in the app: (id, label).
pub const VOICES: &[(&str, &str)] = &[("nova", "Nova"), ("shimmer", "Shimmer"), ("coral", "Coral"), ("sage", "Sage")];

/// The same four slots on Google's engine: (voice id, label).
pub const GOOGLE_VOICES: &[(&str, &str)] = &[("Kore", "Kore"), ("Aoede", "Aoede"), ("Zephyr", "Zephyr"), ("Charon", "Charon")];

const STYLE: &str = "Speak like a polished phone assistant: warm, calm, friendly and clear, with natural pacing and \
                     gentle intonation. Conversational, never robotic or overly excited.";

/// Why the last natural-voice request failed (shown in the app), if it did.
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

pub fn last_error() -> Option<String> {
    LAST_ERROR.lock().ok()?.clone()
}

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

    /// `natural`: (key, voice id, is Google). Falls back to the Windows voice if the request fails.
    pub fn speak(&self, text: &str, natural: Option<(String, String, bool)>) {
        self.stop();
        let Some((key, voice, google)) = natural else {
            self.sapi_speak(text);
            return;
        };
        let id = self.gen.load(Ordering::SeqCst);
        let gen = self.gen.clone();
        let text = text.to_string();
        let _ = std::thread::Builder::new().name("tts".into()).stack_size(512 * 1024).spawn(move || {
            let wav = if google { fetch_google(&key, &voice, &text) } else { fetch(&key, &voice, &text) };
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
        "response_format": "pcm",
    })
}

/// Gemini speech: returns base64 raw PCM (24 kHz, 16-bit, mono) in the first part's inlineData.
pub fn google_body(voice: &str, text: &str) -> serde_json::Value {
    serde_json::json!({
        "contents": [{"parts": [{"text": format!("Say in a warm, calm, friendly and clear voice: {text}")}]}],
        "generationConfig": {
            "responseModalities": ["AUDIO"],
            "speechConfig": {"voiceConfig": {"prebuiltVoiceConfig": {"voiceName": voice}}}
        }
    })
}

pub fn google_pcm(raw: &[u8]) -> Option<Vec<u8>> {
    let v: serde_json::Value = serde_json::from_slice(raw).ok()?;
    let parts = v.pointer("/candidates/0/content/parts")?.as_array()?;
    let b = parts.iter().find_map(|p| p.pointer("/inlineData/data").or_else(|| p.pointer("/inline_data/data")))?.as_str()?;
    crate::secret::b64_decode(b)
}

fn fetch_google(key: &str, voice: &str, text: &str) -> Option<Vec<u8>> {
    let headers = format!("content-type: application/json\r\nx-goog-api-key: {key}\r\n");
    let r = crate::ai::request(
        "POST",
        "generativelanguage.googleapis.com",
        "/v1beta/models/gemini-2.5-flash-preview-tts:generateContent",
        &headers,
        google_body(voice, text).to_string().as_bytes(),
    );
    let (res, err) = match r {
        Ok((200, raw)) => match google_pcm(&raw).filter(|p| p.len() > 44) {
            Some(p) => (Some(wav(&p)), None),
            None => (None, Some("no audio came back".to_string())),
        },
        Ok((400 | 401 | 403, _)) => (None, Some("Google rejected the key".to_string())),
        Ok((429, _)) => (None, Some("Google rate limit reached".to_string())),
        Ok((s, _)) => (None, Some(format!("HTTP {s}"))),
        Err(e) => (None, Some(e)),
    };
    if let Ok(mut g) = LAST_ERROR.lock() {
        *g = err;
    }
    res
}

fn fetch(key: &str, voice: &str, text: &str) -> Option<Vec<u8>> {
    let headers = format!("content-type: application/json\r\nAuthorization: Bearer {key}\r\n");
    let r = crate::ai::request("POST", "api.openai.com", "/v1/audio/speech", &headers, body(voice, text).to_string().as_bytes());
    let (res, err) = match r {
        Ok((200, raw)) if raw.len() > 44 => (Some(wav(&raw)), None),
        Ok((200, _)) => (None, Some("empty audio".to_string())),
        Ok((401 | 403, _)) => (None, Some("OpenAI rejected the key".to_string())),
        Ok((429, _)) => (None, Some("OpenAI rate limit or no credit".to_string())),
        Ok((s, _)) => (None, Some(format!("HTTP {s}"))),
        Err(e) => (None, Some(e)),
    };
    if let Ok(mut g) = LAST_ERROR.lock() {
        *g = err;
    }
    res
}

/// Raw 16-bit mono PCM at 24 kHz (OpenAI's "pcm" format) → a WAV PlaySound accepts.
pub fn wav(pcm: &[u8]) -> Vec<u8> {
    let n = (pcm.len() & !1) as u32;
    let mut w = Vec::with_capacity(44 + n as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + n).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&24_000u32.to_le_bytes());
    w.extend_from_slice(&48_000u32.to_le_bytes()); // byte rate
    w.extend_from_slice(&2u16.to_le_bytes()); // block align
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&n.to_le_bytes());
    w.extend_from_slice(&pcm[..n as usize]);
    w
}

#[cfg(test)]
mod tests {
    #[test]
    fn google_audio_extracted() {
        let raw = br#"{"candidates":[{"content":{"parts":[{"inlineData":{"mimeType":"audio/L16;rate=24000","data":"AQIDBA=="}}]}}]}"#;
        assert_eq!(super::google_pcm(raw), Some(vec![1, 2, 3, 4]));
        assert!(super::google_pcm(b"{}").is_none());
    }
    #[test]
    fn wav_header() {
        let w = super::wav(&[1, 2, 3, 4, 5]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 36 + 4);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 4);
        assert_eq!(w.len(), 48);
    }
}
