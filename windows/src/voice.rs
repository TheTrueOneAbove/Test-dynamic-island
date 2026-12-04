//! Optional wake-word listening ("Hey Claude"), OFF by default and only active while enabled.
//!
//! * Wake word: Windows' on-device speech recogniser with a tiny closed phrase list
//!   (offline, nothing is recorded or sent anywhere).
//! * After the wake word, one dictation request captures the command. Windows only offers
//!   dictation when "Online speech recognition" is enabled in Settings > Privacy; if it is
//!   not, we fall back to opening the text prompt instead.
use std::sync::mpsc::{channel, Sender};
use windows::core::HSTRING;
use windows::Foundation::TypedEventHandler;
use windows::Media::SpeechRecognition::*;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_collections::IIterable;

pub enum VoiceCmd {
    Enable,
    Disable,
    Wake,
}

pub struct VoiceMsgs {
    /// wParam 0: heard wake word, started listening. wParam 1: command text in lParam (Box<String>).
    /// wParam 2: dictation unavailable / nothing heard -> open the text prompt.
    pub msg: u32,
}

pub fn start(hwnd: usize, m: VoiceMsgs) -> Sender<VoiceCmd> {
    let (tx, rx) = channel::<VoiceCmd>();
    let tx2 = tx.clone();
    let _ = std::thread::Builder::new().name("voice".into()).stack_size(512 * 1024).spawn(move || {
        let post = |w: usize, text: Option<String>| unsafe {
            let l = text.map(|t| Box::into_raw(Box::new(t)) as isize).unwrap_or(0);
            if PostMessageW(Some(HWND(hwnd as *mut _)), m.msg, WPARAM(w), LPARAM(l)).is_err() && l != 0 {
                drop(Box::from_raw(l as *mut String));
            }
        };
        let mut wake: Option<SpeechRecognizer> = None;
        while let Ok(cmd) = rx.recv() {
            match cmd {
                VoiceCmd::Enable => {
                    if wake.is_none() {
                        wake = start_wake(tx2.clone()).ok();
                    }
                }
                VoiceCmd::Disable => {
                    if let Some(r) = wake.take() {
                        stop(&r);
                    }
                }
                VoiceCmd::Wake => {
                    let Some(r) = wake.take() else { continue };
                    stop(&r);
                    drop(r);
                    post(0, None);
                    match dictate() {
                        Some(t) if !t.trim().is_empty() => post(1, Some(t)),
                        _ => post(2, None),
                    }
                    wake = start_wake(tx2.clone()).ok();
                }
            }
        }
    });
    tx
}

fn stop(r: &SpeechRecognizer) {
    if let Ok(s) = r.ContinuousRecognitionSession() {
        let _ = s.StopAsync().and_then(|o| o.join());
    }
    let _ = r.Close();
}

fn start_wake(tx: Sender<VoiceCmd>) -> windows::core::Result<SpeechRecognizer> {
    let r = SpeechRecognizer::new()?;
    let phrases: Vec<HSTRING> = ["hey claude", "hey claude the second", "okay claude", "claude the second"].iter().map(|s| HSTRING::from(*s)).collect();
    let iter = IIterable::<HSTRING>::from(phrases);
    let c = SpeechRecognitionListConstraint::Create(&iter)?;
    r.Constraints()?.Append(&c)?;
    let res = r.CompileConstraintsAsync()?.join()?;
    if res.Status()? != SpeechRecognitionResultStatus::Success {
        return Err(windows::core::Error::from_hresult(windows::core::HRESULT(0x80004005u32 as i32)));
    }
    let session = r.ContinuousRecognitionSession()?;
    session.ResultGenerated(&TypedEventHandler::new(move |_, args: windows::core::Ref<SpeechContinuousRecognitionResultGeneratedEventArgs>| {
        if let Some(a) = args.as_ref() {
            if let Ok(res) = a.Result() {
                let conf = res.Confidence().unwrap_or(SpeechRecognitionConfidence::Rejected);
                if conf == SpeechRecognitionConfidence::High || conf == SpeechRecognitionConfidence::Medium {
                    let _ = tx.send(VoiceCmd::Wake);
                }
            }
        }
        Ok(())
    }))?;
    session.StartAsync()?.join()?;
    Ok(r)
}

fn dictate() -> Option<String> {
    let r = SpeechRecognizer::new().ok()?;
    let c = r.CompileConstraintsAsync().ok()?.join().ok()?;
    if c.Status().ok()? != SpeechRecognitionResultStatus::Success {
        return None;
    }
    let res = r.RecognizeAsync().ok()?.join().ok()?;
    let t = res.Text().ok()?.to_string_lossy();
    let _ = r.Close();
    Some(t)
}
