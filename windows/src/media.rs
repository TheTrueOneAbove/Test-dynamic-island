//! Universal media source: Windows' System Media Transport Controls. Anything that
//! publishes there shows up (Spotify, browser video such as YouTube, VLC, Netflix app...).
//! All WinRT calls run on one worker thread; the UI thread only receives snapshots.
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub enum MediaCmd {
    Refresh,
    PlayPause,
    Next,
    Prev,
}

pub struct Snapshot {
    pub active: bool,
    pub key: String,
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    pub pos: f64,
    pub dur: f64,
    /// Encoded image bytes (PNG/JPEG), only sent when the track changed.
    pub thumb: Option<Vec<u8>>,
}

pub fn start(hwnd: usize, msg: u32) -> Sender<MediaCmd> {
    let (tx, rx) = channel();
    let tx2 = tx.clone();
    std::thread::Builder::new()
        .name("media".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let _ = run(hwnd, msg, tx2, rx);
        })
        .ok();
    tx
}

struct Sub {
    session: Session,
    tokens: [i64; 3],
}

fn unsub(s: Sub) {
    let _ = s.session.RemoveMediaPropertiesChanged(s.tokens[0]);
    let _ = s.session.RemovePlaybackInfoChanged(s.tokens[1]);
    let _ = s.session.RemoveTimelinePropertiesChanged(s.tokens[2]);
}

fn run(hwnd: usize, msg: u32, tx: Sender<MediaCmd>, rx: Receiver<MediaCmd>) -> windows::core::Result<()> {
    let mgr = Manager::RequestAsync()?.join()?;
    let t1 = tx.clone();
    mgr.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = t1.send(MediaCmd::Refresh);
        Ok(())
    }))?;
    let t2 = tx.clone();
    mgr.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = t2.send(MediaCmd::Refresh);
        Ok(())
    }))?;

    let mut sub: Option<Sub> = None;
    let mut last_key = String::new();
    let _ = tx.send(MediaCmd::Refresh);

    while let Ok(cmd) = rx.recv() {
        let session = mgr.GetCurrentSession().ok();
        match cmd {
            MediaCmd::PlayPause => {
                if let Some(s) = &session {
                    let _ = s.TryTogglePlayPauseAsync().and_then(|o| o.join());
                }
            }
            MediaCmd::Next => {
                if let Some(s) = &session {
                    let _ = s.TrySkipNextAsync().and_then(|o| o.join());
                }
            }
            MediaCmd::Prev => {
                if let Some(s) = &session {
                    let _ = s.TrySkipPreviousAsync().and_then(|o| o.join());
                }
            }
            MediaCmd::Refresh => {}
        }
        // Coalesce bursts of events into a single snapshot.
        std::thread::sleep(std::time::Duration::from_millis(60));
        while rx.try_recv().is_ok() {}

        // (Re)subscribe to the current session's change events.
        let same = match (&sub, &session) {
            (Some(a), Some(b)) => a.session.SourceAppUserModelId().ok() == b.SourceAppUserModelId().ok(),
            (None, None) => true,
            _ => false,
        };
        if !same {
            if let Some(old) = sub.take() {
                unsub(old);
            }
            if let Some(s) = &session {
                let (a, b, c) = (tx.clone(), tx.clone(), tx.clone());
                let tk = [
                    s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = a.send(MediaCmd::Refresh);
                        Ok(())
                    })),
                    s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = b.send(MediaCmd::Refresh);
                        Ok(())
                    })),
                    s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                        let _ = c.send(MediaCmd::Refresh);
                        Ok(())
                    })),
                ];
                if let [Ok(x), Ok(y), Ok(z)] = tk {
                    sub = Some(Sub { session: s.clone(), tokens: [x, y, z] });
                }
            }
        }

        let snap = match &session {
            Some(s) => snapshot(s, &mut last_key).unwrap_or_else(|_| empty()),
            None => empty(),
        };
        let p = Box::into_raw(Box::new(snap));
        unsafe {
            if PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(p as isize)).is_err() {
                drop(Box::from_raw(p));
            }
        }
    }
    Ok(())
}

fn empty() -> Snapshot {
    Snapshot { active: false, key: String::new(), title: String::new(), artist: String::new(), app: String::new(), playing: false, pos: 0.0, dur: 0.0, thumb: None }
}

fn snapshot(s: &Session, last_key: &mut String) -> windows::core::Result<Snapshot> {
    let props = s.TryGetMediaPropertiesAsync()?.join()?;
    let title = props.Title()?.to_string_lossy();
    let artist = props.Artist().map(|a| a.to_string_lossy()).unwrap_or_default();
    let app = s.SourceAppUserModelId().map(|a| a.to_string_lossy()).unwrap_or_default();
    let playing = s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).map(|st| st == Status::Playing).unwrap_or(false);
    let (mut pos, mut dur) = (0.0, 0.0);
    if let Ok(tl) = s.GetTimelineProperties() {
        let g = |r: windows::core::Result<windows::Foundation::TimeSpan>| r.map(|t| t.duration as f64 / 1e7).unwrap_or(0.0);
        let start = g(tl.StartTime());
        dur = (g(tl.EndTime()) - start).max(0.0);
        pos = (g(tl.Position()) - start).clamp(0.0, if dur > 0.0 { dur } else { f64::MAX });
    }
    let key = format!("{app}|{title}|{artist}");
    let mut thumb = None;
    if key != *last_key {
        *last_key = key.clone();
        thumb = read_thumb(&props).ok();
    }
    Ok(Snapshot { active: !title.is_empty(), key, title, artist, app, playing, pos, dur, thumb })
}

fn read_thumb(props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties) -> windows::core::Result<Vec<u8>> {
    let r = props.Thumbnail()?;
    let stream = r.OpenReadAsync()?.join()?;
    let size = stream.Size()?.min(4 * 1024 * 1024) as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf)?;
    Ok(buf)
}
