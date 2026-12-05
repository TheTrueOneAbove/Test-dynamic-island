//! Island state machine, layout, drawing and input handling.
use crate::ai::{self, Turn};
use crate::anim::{self, Spring};
use crate::config::{theme_for, Config, Rgb, Shape, Theme};
use crate::media::{MediaCmd, Snapshot};
use crate::sys::{self, VolumeWatch};
use crate::tts::Tts;
use crate::ui::{Renderer, LAYER_H};
use crate::voice::VoiceCmd;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetDpiForMonitor;
use windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WIN_W: f32 = 540.0;
pub const WIN_H: f32 = 270.0;
pub const WM_TRAY: u32 = WM_APP + 1;
pub const WM_MEDIA: u32 = WM_APP + 2;
pub const WM_VOL: u32 = WM_APP + 3;
pub const WM_CLAUDE: u32 = WM_APP + 4;
pub const WM_VOICE: u32 = WM_APP + 5;
pub const WM_OPEN_APP: u32 = WM_APP + 6;
pub const T_TICK: usize = 1;
pub const T_SLOW: usize = 2;
pub const T_HOVER: usize = 3;
pub const T_EXPIRE: usize = 4;
pub const T_MEDIA_GONE: usize = 5;

pub const ID_SHAPE_PILL: usize = 100;
pub const ID_SHAPE_NOTCH: usize = 101;
pub const ID_OLED: usize = 110;
pub const ID_THEME0: usize = 120; // + index into THEMES, then "custom"
pub const ID_DYNACCENT: usize = 140;
pub const ID_GAMES: usize = 141;
pub const ID_IDLE: usize = 142;
pub const ID_VOICE: usize = 150;
pub const ID_SPEAK: usize = 151;
pub const ID_AUTOSTART: usize = 152;
pub const ID_ASK: usize = 160;
pub const ID_OPEN_CFG: usize = 161;
pub const ID_RELOAD: usize = 162;
pub const ID_TEST: usize = 163;
pub const ID_MAT_SOLID: usize = 170;
pub const ID_MAT_GLASS: usize = 171;
pub const ID_REDUCE: usize = 172;
pub const ID_MAT_LIQUID: usize = 173;
pub const ID_SIZE0: usize = 180; // + index into SIZES
pub const SIZES: [(f32, &str); 4] = [(0.85, "Small"), (1.0, "Medium"), (1.18, "Large"), (1.36, "Extra large")];
pub const ID_QUIT: usize = 199;
pub const ID_OPEN_APP: usize = 198;

/// A countdown shown on the island.
pub struct Timer {
    pub end: std::time::Instant,
    pub total: f32,
    pub label: String,
}

pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    pub pos: f64,
    pub dur: f64,
    pub at: Instant,
    pub key: String,
    pub art_px: Vec<u8>,
    pub art: Option<ID2D1Bitmap>,
    pub accent: Option<Rgb>,
}

pub enum Toast {
    Volume { level: f32, muted: bool },
    Battery { pct: u8, charging: bool, low: bool },
    Notify { title: String, body: String },
}

pub enum Cl {
    Off,
    Listening(String),
    /// Typing a question straight into the island.
    Typing(String),
    Thinking,
    Reply(String, f32),
    Error(String, f32),
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Idle,
    MediaC,
    MediaX,
    Vol,
    Bat,
    Note,
    Timer,
    Listen,
    Type,
    Think,
    Reply,
}

struct Outgoing {
    layer: usize,
    tw: f32,
    th: f32,
}

/// Pull-down: how far (DIPs, after rubber-banding) opens the prompt, and the most it stretches.
const PULL_OPEN: f32 = 44.0;
const PULL_MAX: f32 = 90.0;

pub struct App {
    pub cfg: Config,
    pub theme: Theme,
    pub hwnd: HWND,
    pub r: Renderer,
    pub scale: f32,
    pub mon: RECT,
    // geometry
    w: Spring,
    h: Spring,
    rad: Spring,
    press: Spring,
    // content cross-fade
    cin: Spring,
    /// 0 = idle (plain black pill), 1 = something is happening (theme colours).
    act: Spring,
    /// Whole-island opacity: 0 while hidden ("hide until something happens").
    vis: Spring,
    /// Play/pause icon morph: 0 = pause bars (playing), 1 = play triangle (paused).
    pp: Spring,
    /// Equaliser amplitude: settles flat when paused.
    eq: Spring,
    /// Volume bar level (animated instead of jumping).
    vol_s: Spring,
    /// Pressed transport button and its press amount.
    btn: Option<usize>,
    btn_s: Spring,
    /// Apple Intelligence rim + halo while the assistant is active (0..1).
    aiv: Spring,
    /// Pull-down gesture: how far the island has been dragged down (DIPs, rubber-banded).
    pull: Spring,
    pub pull_from: Option<f32>,
    /// The current question is being answered with a screenshot.
    pub looking: bool,
    force_swap: bool,
    cout: Spring,
    in_delay: f32,
    layer: usize,
    out: Option<Outgoing>,
    cur_tw: f32,
    cur_th: f32,
    pub hover: bool,
    pub toast: Option<(Toast, Instant)>,
    pub cl: Cl,
    cl_until: Option<Instant>,
    pub media: Option<MediaState>,
    pub media_tx: Sender<MediaCmd>,
    pub voice_tx: Sender<VoiceCmd>,
    pub history: Vec<Turn>,
    pub tts: Tts,
    pub vol: Option<VolumeWatch>,
    pub prompt: HWND,
    pub edit: HWND,
    pub animating: bool,
    pub dirty: bool,
    last: Instant,
    pub last_frame: Instant,
    rest: bool,
    t0: Instant,
    pub suppressed: bool,
    pub timer: Option<Timer>,
    ac_prev: Option<bool>,
    low_sent: bool,
    shift: (f32, f32),
    slow_n: u32,
    last_kind: Kind,
    prev_box: RECT,
    pub from_voice: bool,
    pub icon: HICON,
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

pub fn monitor_info(hwnd: Option<HWND>) -> (RECT, f32) {
    unsafe {
        let hm = match hwnd {
            Some(h) => MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY),
            None => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        };
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(hm, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (mi.rcMonitor, dx as f32 / 96.0)
    }
}

fn union(a: RECT, b: RECT) -> RECT {
    if a.right <= a.left || a.bottom <= a.top {
        return b;
    }
    if b.right <= b.left || b.bottom <= b.top {
        return a;
    }
    RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }
}

impl App {
    pub fn new(hwnd: HWND, cfg: Config, media_tx: Sender<MediaCmd>, voice_tx: Sender<VoiceCmd>, icon: HICON) -> Option<App> {
        let (mon, dpi_scale) = monitor_info(None);
        let scale = dpi_scale * cfg.scale.clamp(0.6, 2.0);
        let r = Renderer::new(WIN_W, WIN_H, scale, cfg.material == "liquid").ok()?;
        let theme = theme_for(&cfg);
        let now = crate::clock::now();
        let full = RECT { left: 0, top: 0, right: r.wpx, bottom: r.hpx };
        let mut a = App {
            cfg, theme, hwnd, r, scale, mon,
            w: Spring::new(34.0), h: Spring::new(34.0), rad: Spring::new(17.0), press: Spring::with(1.0, anim::PRESS),
            cin: Spring::with(0.0, anim::CONTENT), act: Spring::with(0.0, anim::Preset::new(0.45, 1.0)), vis: Spring::with(0.0, anim::Preset::new(0.32, 1.0)), pp: Spring::with(0.0, anim::Preset::new(0.28, 1.0)), eq: Spring::with(0.0, anim::Preset::new(0.5, 1.0)), vol_s: Spring::with(0.0, anim::Preset::new(0.22, 1.0)), btn: None, btn_s: Spring::with(0.0, anim::Preset::new(0.16, 1.0)), aiv: Spring::with(0.0, anim::Preset::new(0.5, 1.0)), pull: Spring::with(0.0, anim::Preset::new(0.34, 0.68)), pull_from: None, looking: false, force_swap: false, cout: Spring::with(0.0, anim::Preset::new(0.20, 1.0)),
            in_delay: 0.0, layer: 0, out: None, cur_tw: 0.0, cur_th: 0.0,
            hover: false, toast: None, cl: Cl::Off, cl_until: None, media: None,
            media_tx, voice_tx, history: Vec::new(), tts: Tts::new(), vol: None,
            prompt: HWND::default(), edit: HWND::default(),
            animating: true, dirty: true, last: now, last_frame: now, rest: true, t0: now,
            suppressed: false, timer: None, ac_prev: None, low_sent: false, shift: (0.0, 0.0), slow_n: 0,
            last_kind: Kind::Idle, prev_box: full, from_voice: false, icon,
        };
        a.retarget();
        Some(a)
    }

    // ---------- geometry / state ----------
    fn notch(&self) -> bool {
        self.cfg.shape == Shape::Notch
    }

    fn glass(&self) -> bool {
        self.cfg.material == "glass" && !self.cfg.oled
    }

    fn liquid(&self) -> bool {
        self.cfg.material == "liquid" && !self.cfg.oled && self.r.can_glass()
    }

    fn top(&self) -> f32 {
        if self.notch() { 0.0 } else { 10.0 }
    }

    fn kind(&self) -> Kind {
        match &self.cl {
            Cl::Listening(_) => return Kind::Listen,
            Cl::Typing(_) => return Kind::Type,
            Cl::Thinking => return Kind::Think,
            Cl::Reply(..) | Cl::Error(..) => return Kind::Reply,
            Cl::Off => {}
        }
        if let Some((t, _)) = &self.toast {
            return match t {
                Toast::Volume { .. } => Kind::Vol,
                Toast::Battery { .. } => Kind::Bat,
                Toast::Notify { .. } => Kind::Note,
            };
        }
        if self.timer.is_some() && self.cfg.feat_timer && !(self.media.is_some() && self.hover) {
            return Kind::Timer;
        }
        if self.media.is_some() {
            return if self.hover { Kind::MediaX } else { Kind::MediaC };
        }
        Kind::Idle
    }

    /// Seconds left on the timer (0 when done).
    pub fn timer_left(&self) -> Option<f32> {
        self.timer.as_ref().map(|t| t.end.saturating_duration_since(crate::clock::now()).as_secs_f32())
    }

    pub fn start_timer(&mut self, secs: f32, label: &str) {
        self.timer = Some(Timer { end: crate::clock::now() + Duration::from_secs_f32(secs), total: secs, label: label.into() });
        self.retarget();
        self.dirty = true;
    }

    pub fn cancel_timer(&mut self) {
        self.timer = None;
        self.retarget();
        self.dirty = true;
    }

    /// Show or hide the island window for the master switch / fullscreen games.
    pub fn sync_visibility(&mut self) {
        let sup = !self.cfg.enabled || (self.cfg.hide_in_games && sys::game_fullscreen());
        if sup != self.suppressed {
            self.suppressed = sup;
            unsafe {
                let _ = ShowWindow(self.hwnd, if sup { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
            self.prev_box = RECT { left: 0, top: 0, right: self.r.wpx, bottom: self.r.hpx };
            self.animating = true;
            self.dirty = true;
        }
    }

    /// (width, height, corner radius) in DIPs for each state.
    fn target(&self, k: Kind) -> (f32, f32, f32) {
        let notch = self.notch();
        match k {
            Kind::Idle => {
                if !self.cfg.idle_visible { (34.0, 34.0, 17.0) } else if notch { (184.0, 32.0, 14.0) } else { (124.0, 32.0, 16.0) }
            }
            Kind::MediaC => (if notch { 284.0 } else { 268.0 }, 36.0, 18.0),
            Kind::MediaX => (408.0, 134.0, if notch { 30.0 } else { 36.0 }),
            Kind::Vol | Kind::Bat => (264.0, 46.0, 23.0),
            Kind::Note => (372.0, 72.0, if notch { 26.0 } else { 32.0 }),
            Kind::Timer => (if notch { 252.0 } else { 236.0 }, 36.0, 18.0),
            Kind::Listen => (264.0, 56.0, 28.0),
            Kind::Think => (if self.looking { 300.0 } else { 220.0 }, 56.0, 28.0),
            Kind::Type => (400.0, 56.0, 28.0),
            Kind::Reply => {
                let th = match &self.cl {
                    Cl::Reply(_, h) | Cl::Error(_, h) => *h,
                    _ => 20.0,
                };
                (424.0, (th + 66.0).clamp(92.0, LAYER_H - 4.0), if notch { 28.0 } else { 34.0 })
            }
        }
    }

    /// Does this state animate continuously (equaliser, listening orb, thinking dots)?
    pub fn live(&self) -> bool {
        self.live_cap().is_some()
    }

    /// Why we need continuous frames, as a frame cap (0 = display rate), or None if not.
    pub fn live_cap(&self) -> Option<u32> {
        if self.suppressed {
            return None;
        }
        if self.content_moving() {
            // A blinking caret doesn't need 144 fps.
            if self.last_kind == Kind::Type && self.cfg.live_fps == 0 {
                return Some(if self.liquid() { self.cfg.glass_fps.clamp(5, 240).max(30) } else { 30 });
            }
            return Some(self.cfg.live_fps);
        }
        // Liquid glass keeps re-sampling the background so it never looks stale.
        if self.liquid() && self.vis.x > 0.004 {
            return Some(self.cfg.glass_fps.clamp(5, 240));
        }
        None
    }

    fn content_moving(&self) -> bool {
        let moving = match self.last_kind {
            Kind::Listen | Kind::Think | Kind::Type => true,
            Kind::MediaC | Kind::MediaX => self.media.as_ref().map(|m| m.playing).unwrap_or(false),
            _ => false,
        };
        moving
    }

    pub fn retarget(&mut self) {
        let k = self.kind();
        let (tw, th, tr) = self.target(k);
        let (ow, oh) = (self.w.target, self.h.target);
        let p = if self.cfg.reduce_motion {
            anim::CALM
        } else if tw * th > ow * oh + 1.0 {
            anim::EXPAND
        } else if tw * th < ow * oh - 1.0 {
            anim::COLLAPSE
        } else {
            anim::SWAP
        };
        if (tw, th, tr) != (ow, oh, self.rad.target) {
            self.w.set_with(tw, p);
            self.h.set_with(th, p);
            self.rad.set_with(tr, p);
        }
        self.act.set(if k == Kind::Idle { 0.0 } else { 1.0 });
        self.aiv.set(match k {
            Kind::Think | Kind::Listen => 1.0,
            Kind::Type => 0.55,
            _ => 0.0,
        });
        self.vis.set(if k == Kind::Idle && !self.cfg.idle_visible { 0.0 } else { 1.0 });
        let swap = k != self.last_kind || std::mem::take(&mut self.force_swap);
        if swap || (tw, th) != (self.cur_tw, self.cur_th) {
            if swap {
                // Freeze what's on screen now into the outgoing layer and fade it away.
                if self.cin.x > 0.02 && self.cur_tw > 0.0 {
                    self.out = Some(Outgoing { layer: self.layer, tw: self.cur_tw, th: self.cur_th });
                    self.cout.snap(self.cin.x.min(1.0));
                    self.cout.set(0.0);
                    self.layer ^= 1;
                }
                self.cin.snap(0.0);
                // New content waits a beat so the shape leads, like iOS.
                self.in_delay = if self.cfg.reduce_motion { 0.0 } else if p.response == anim::EXPAND.response { 0.045 } else { 0.02 };
                self.last_kind = k;
            }
            self.cur_tw = tw;
            self.cur_th = th;
        }
        self.animating = true;
    }

    fn arm_expiry(&self) {
        let now = crate::clock::now();
        let mut next: Option<Instant> = None;
        for t in [self.toast.as_ref().map(|t| t.1), self.cl_until].into_iter().flatten() {
            next = Some(next.map_or(t, |n: Instant| n.min(t)));
        }
        unsafe {
            match next {
                Some(t) => {
                    let ms = t.saturating_duration_since(now).as_millis().max(20) as u32;
                    SetTimer(Some(self.hwnd), T_EXPIRE, ms, None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), T_EXPIRE);
                }
            }
        }
    }

    pub fn expire(&mut self) {
        let now = crate::clock::now();
        if self.toast.as_ref().map_or(false, |t| t.1 <= now) {
            self.toast = None;
        }
        if self.cl_until.map_or(false, |t| t <= now) {
            self.cl_until = None;
            self.cl = Cl::Off;
        }
        self.arm_expiry();
        self.retarget();
    }

    /// Drop any toast / Claude bubble immediately (used by `--capture`).
    pub fn expire_now(&mut self) {
        self.toast = None;
        self.cl_until = None;
        self.cl = Cl::Off;
        self.arm_expiry();
        self.retarget();
    }

    pub fn show_toast(&mut self, t: Toast, secs: f32) {
        let allowed = match &t {
            Toast::Volume { .. } => self.cfg.feat_volume,
            Toast::Battery { .. } => self.cfg.feat_battery,
            Toast::Notify { .. } => self.cfg.feat_notify,
        };
        if !allowed {
            return;
        }
        let until = crate::clock::now() + Duration::from_secs_f32(secs);
        self.toast = Some((t, until));
        self.arm_expiry();
        self.retarget();
        self.dirty = true;
    }

    pub fn set_cl(&mut self, cl: Cl, secs: Option<f32>) {
        if !matches!(cl, Cl::Thinking) {
            self.looking = false;
            crate::glow::hide();
        }
        self.cl = cl;
        self.cl_until = secs.map(|s| crate::clock::now() + Duration::from_secs_f32(s));
        self.arm_expiry();
        self.retarget();
        self.dirty = true;
    }

    pub fn set_typing(&mut self, text: String) {
        if matches!(self.cl, Cl::Typing(_)) {
            self.cl = Cl::Typing(text);
            self.dirty = true;
        }
    }

    pub fn reply(&mut self, text: String, error: bool) {
        let h = self.r.measure(&text, &self.r.f_body, 424.0 - 44.0);
        let secs = (4.0 + text.chars().count() as f32 * 0.07).clamp(5.0, 25.0);
        self.set_cl(if error { Cl::Error(text, h) } else { Cl::Reply(text, h) }, Some(secs));
    }

    /// Re-apply visual settings without saving (used by `--capture`).
    pub fn restyle(&mut self) {
        self.ensure_material_buffers();
        self.theme = theme_for(&self.cfg);
        self.retarget();
        self.prev_box = RECT { left: 0, top: 0, right: self.r.wpx, bottom: self.r.hpx };
    }

    /// Liquid glass needs a backdrop bitmap + capture DIB; only keep them while it's on.
    fn ensure_material_buffers(&mut self) {
        let want = self.cfg.material == "liquid";
        if want != self.r.can_glass() {
            self.rebuild_display();
        }
    }

    pub fn apply_cfg(&mut self) {
        if !self.cfg.feat_media && self.media.is_some() {
            self.media = None;
        }
        if !self.cfg.feat_timer {
            self.timer = None;
        }
        self.sync_visibility();
        self.ensure_material_buffers();
        self.theme = theme_for(&self.cfg);
        self.retarget();
        self.prev_box = RECT { left: 0, top: 0, right: self.r.wpx, bottom: self.r.hpx };
        self.dirty = true;
        let _ = self.voice_tx.send(if self.cfg.voice { VoiceCmd::Enable } else { VoiceCmd::Disable });
        self.cfg.save();
    }

    pub fn rebuild_display(&mut self) {
        let (mon, dpi) = monitor_info(None);
        self.mon = mon;
        self.scale = dpi * self.cfg.scale.clamp(0.6, 2.0);
        if let Ok(r) = Renderer::new(WIN_W, WIN_H, self.scale, self.cfg.material == "liquid") {
            self.r = r;
            if let Some(m) = &mut self.media {
                m.art = None;
            }
            self.prev_box = RECT { left: 0, top: 0, right: self.r.wpx, bottom: self.r.hpx };
            self.animating = true;
        }
    }

    // ---------- inputs from other subsystems ----------
    pub fn on_media(&mut self, s: Snapshot) {
        if !self.cfg.feat_media {
            if self.media.is_some() {
                self.media_gone();
            }
            return;
        }
        if !s.active {
            // Players often report "no session" for a moment around play/pause or a track
            // change. Wait before collapsing so the island doesn't flicker shut and reopen.
            if self.media.is_some() {
                unsafe {
                    SetTimer(Some(self.hwnd), T_MEDIA_GONE, 1500, None);
                }
            }
            return;
        }
        unsafe {
            let _ = KillTimer(Some(self.hwnd), T_MEDIA_GONE);
        }
        if self.media.as_ref().map_or(false, |m| m.key != s.key) {
            // New track: cross-fade the content like a page turn.
            self.force_swap = true;
        }
        self.pp.set(if s.playing { 0.0 } else { 1.0 });
        self.eq.set(if s.playing { 1.0 } else { 0.0 });
        let (mut art_px, mut art, mut accent) = (Vec::new(), None, None);
        if let Some(old) = self.media.take() {
            if old.key == s.key {
                art_px = old.art_px;
                art = old.art;
                accent = old.accent;
            }
        }
        if let Some(bytes) = &s.thumb {
            match decode_art(bytes) {
                Some(px) => {
                    accent = art_accent(&px);
                    art_px = px;
                    art = None;
                }
                None => {
                    art_px.clear();
                    art = None;
                    accent = None;
                }
            }
        }
        self.media = Some(MediaState { title: s.title, artist: s.artist, app: s.app, playing: s.playing, pos: s.pos, dur: s.dur, at: crate::clock::now(), key: s.key, art_px, art, accent });
        self.retarget();
        self.dirty = true;
    }

    /// Debounced end of media (see `on_media`).
    pub fn media_gone(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), T_MEDIA_GONE);
        }
        self.media = None;
        self.hover = false;
        self.retarget();
        self.dirty = true;
    }

    pub fn on_volume(&mut self, level: f32, muted: bool) {
        self.vol_s.set(if muted { 0.0 } else { level.clamp(0.0, 1.0) });
        if !matches!(self.toast, Some((Toast::Volume { .. }, _))) {
            // First appearance: start the bar at the level instead of sweeping up from 0.
            self.vol_s.snap(if muted { 0.0 } else { level.clamp(0.0, 1.0) });
        }
        // Re-showing the same toast just updates it in place (no cross-fade).
        self.show_toast(Toast::Volume { level, muted }, 1.6);
    }

    pub fn slow_tick(&mut self) {
        self.slow_n += 1;
        unsafe {
            // Re-assert top-most (full-screen apps can steal it) – cheap, no activation.
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        self.sync_visibility();
        if let Some(left) = self.timer_left() {
            if left <= 0.0 {
                let label = self.timer.take().map(|t| t.label).unwrap_or_default();
                unsafe {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
                }
                self.show_toast(Toast::Notify { title: if label.is_empty() { "Timer".into() } else { label }, body: "Time's up.".into() }, 6.0);
            } else {
                self.dirty = true;
            }
        }
        if let Some(p) = sys::power() {
            if let Some(prev) = self.ac_prev {
                if prev != p.ac {
                    self.low_sent = false;
                    self.show_toast(Toast::Battery { pct: p.pct, charging: p.ac, low: false }, 3.2);
                }
            }
            self.ac_prev = Some(p.ac);
            if !p.ac && p.pct <= 20 && !self.low_sent {
                self.low_sent = true;
                self.show_toast(Toast::Battery { pct: p.pct, charging: false, low: true }, 4.0);
            }
            if p.pct > 25 {
                self.low_sent = false;
            }
        }
        // OLED burn-in protection: nudge the island by a pixel or two every minute.
        if self.cfg.oled && self.slow_n % 60 == 0 {
            let k = (self.slow_n / 60) % 5;
            let table = [(0.0, 0.0), (2.0, 1.0), (-2.0, 0.0), (1.0, 2.0), (-1.0, 1.0)];
            self.shift = table[k as usize];
            self.dirty = true;
        } else if !self.cfg.oled && self.shift != (0.0, 0.0) {
            self.shift = (0.0, 0.0);
            self.dirty = true;
        }
        // Expanded + paused: the progress text doesn't move, nothing to do.
    }

    pub fn press(&mut self, down: bool, px: i32, py: i32) {
        if down && self.last_kind == Kind::MediaX {
            // Pressing a control highlights just that button; the island itself stays put.
            self.btn = self.hit_button(px, py);
            self.btn_s.set(if self.btn.is_some() { 1.0 } else { 0.0 });
        } else if !down {
            self.btn_s.set(0.0);
            self.press.set(1.0);
        } else if !self.cfg.reduce_motion {
            self.press.set(0.965);
        }
        self.animating = true;
    }

    fn hit_button(&self, px: i32, py: i32) -> Option<usize> {
        let (x, y) = (px as f32 / self.scale, py as f32 / self.scale);
        let (ix, iy, w, h) = self.island_rect();
        let (lx, ly) = (x - (ix + w / 2.0 - self.cur_tw / 2.0), y - (iy + h / 2.0 - self.cur_th / 2.0));
        Self::ctrl_rects(self.cur_tw, self.cur_th)
            .iter()
            .position(|(rx, ry, rw, rh)| lx >= rx - 4.0 && lx <= rx + rw + 4.0 && ly >= ry - 4.0 && ly <= ry + rh + 4.0)
    }

    // ---------- frame ----------
    pub fn frame(&mut self) {
        let now = crate::clock::now();
        // Coming from rest, the wall-clock gap is meaningless: start with one nominal frame
        // instead of a jump. Otherwise integrate real elapsed time (refresh-rate independent).
        let dt = if self.rest { 1.0 / 60.0 } else { now.duration_since(self.last).as_secs_f32().min(0.05) };
        self.last = now;
        self.last_frame = now;
        self.rest = false;

        if self.in_delay > 0.0 {
            self.in_delay -= dt;
            if self.in_delay <= 0.0 {
                self.cin.set(1.0);
            }
        } else if self.cin.target != 1.0 {
            self.cin.set(1.0);
        }
        for s in [&mut self.w, &mut self.h, &mut self.rad, &mut self.press, &mut self.cin, &mut self.cout, &mut self.act, &mut self.vis, &mut self.pp, &mut self.eq, &mut self.vol_s, &mut self.btn_s, &mut self.aiv, &mut self.pull] {
            s.step(dt);
        }
        if self.out.is_some() && self.cout.x <= 0.01 && self.cout.v.abs() < 0.05 {
            self.out = None;
        }
        self.dirty = false;
        if !self.suppressed {
            self.render();
        }
        let done = self.w.settled_eps(0.2)
            && self.h.settled_eps(0.2)
            && self.rad.settled_eps(0.2)
            && self.press.settled_eps(0.002)
            && self.cin.settled_eps(0.003)
            && self.act.settled_eps(0.003)
            && self.vis.settled_eps(0.003)
            && self.pp.settled_eps(0.003)
            && self.eq.settled_eps(0.003)
            && self.vol_s.settled_eps(0.002)
            && self.btn_s.settled_eps(0.003)
            && self.aiv.settled_eps(0.003)
            && self.pull.settled_eps(0.2)
            && self.pull_from.is_none()
            && self.cin.target == 1.0
            && self.in_delay <= 0.0
            && self.out.is_none();
        if done {
            for s in [&mut self.w, &mut self.h, &mut self.rad, &mut self.press, &mut self.cin, &mut self.act, &mut self.vis, &mut self.pp, &mut self.eq, &mut self.vol_s, &mut self.btn_s, &mut self.aiv, &mut self.pull] {
                s.finish();
            }
            if !self.live() {
                // One last exact frame at the settled values.
                if !self.suppressed {
                    self.render();
                }
                self.rest = true;
            }
        }
        self.animating = !done;
    }

    fn render(&mut self) {
        if let Some(m) = &mut self.media {
            if m.art.is_none() && !m.art_px.is_empty() {
                m.art = self.r.make_bitmap(&m.art_px, 144, 144);
            }
        }
        let notch = self.notch();
        let oled = self.cfg.oled;
        let glass = self.glass();
        let liquid = self.liquid();
        let sc = self.scale;
        let p = self.press.x;
        let (pw, ph) = self.pull_extra();
        let (w, h) = ((self.w.x.max(0.0) + pw) * p, (self.h.x.max(0.0) + ph) * (1.0 - (1.0 - p) * 0.6));
        let ix = (WIN_W - w) / 2.0 + self.shift.0;
        let iy = self.top() + self.shift.1;
        let rad = self.rad.x.max(0.0).min(h / 2.0).min(w / 2.0);
        let vis = self.vis.x.clamp(0.0, 1.0);
        let visible = w >= 1.0 && h >= 1.0 && vis > 0.004;

        // Dirty rect = this frame's island (+ shadow) ∪ last frame's.
        let cur_box = if visible {
            let (ml, mt, mb) = (30.0, 8.0, 34.0);
            RECT {
                left: ((ix - ml) * sc).floor() as i32,
                top: ((iy - mt) * sc).floor().max(0.0) as i32,
                right: ((ix + w + ml) * sc).ceil() as i32,
                bottom: ((iy + h + mb) * sc).ceil() as i32,
            }
        } else {
            RECT::default()
        };
        let dirty = union(self.prev_box, cur_box);
        self.prev_box = cur_box;

        let th = self.theme;
        let art_accent = if self.cfg.dynamic_accent && !oled { self.media.as_ref().and_then(|m| m.accent) } else { None };
        let accent = art_accent.unwrap_or(th.accent);
        let accent2 = art_accent.map(|a| lerp(a, th.accent2, 0.5)).unwrap_or(th.accent2);
        let txt: Rgb = if oled { [0.82; 3] } else { [0.97; 3] };
        let sub: Rgb = if oled { [0.52; 3] } else if glass || liquid { [0.84; 3] } else { [0.66; 3] };
        let t = crate::clock::since(self.t0).as_secs_f32();

        // 1) Live content into the incoming layer, laid out at its final size.
        let kind = self.last_kind;
        let (tw, tht) = (self.cur_tw, self.cur_th);
        if visible && self.cin.x > 0.004 {
            self.r.begin_layer(self.layer);
            self.draw_content(kind, tw, tht, accent, accent2, txt, sub, t);
            self.r.end_layer(self.layer);
        }

        // Liquid glass: sample what's behind the island (the synthetic backdrop in --capture).
        if liquid && visible && !crate::clock::is_virtual() {
            let sx = self.mon.left + (self.mon.right - self.mon.left - self.r.wpx) / 2;
            self.r.grab_backdrop(sx, self.mon.top, RECT { left: cur_box.left, top: cur_box.top, right: cur_box.right, bottom: cur_box.bottom });
        }
        // Idle is a plain black pill; theme colours bloom in when something happens.
        let act = self.act.x.clamp(0.0, 1.0);
        let (bg_top, bg_bot) = (lerp([0.0; 3], th.bg_top, act), lerp([0.0; 3], th.bg_bot, act));

        // 2) Compose the frame.
        let r = &self.r;
        r.begin(dirty);
        if visible {
            let faded = vis < 0.999;
            if faded {
                r.push_opacity(vis * vis);
            }
            let aiv = self.aiv.x.clamp(0.0, 1.2);
            if aiv > 0.004 && !oled {
                // Siri-style halo: soft colour blooms that drift around beneath the island.
                for k in 0..4 {
                    let u = k as f32 / 4.0 + t * 0.06;
                    let c = crate::glow::palette(u);
                    let ox = (t * 0.8 + k as f32 * 1.7).sin() * w * 0.16;
                    let oy = (t * 1.1 + k as f32 * 2.3).cos() * 4.0;
                    r.glow(ix + w / 2.0 + ox, iy + h * 0.6 + oy, w * 0.32, h * 0.6 + 8.0, c, 0.22 * aiv.min(1.0));
                }
            }
            if let Ok(g) = r.shape(ix, iy, w, h, rad, if notch { 12.0 } else { 0.0 }) {
                if !notch && !oled && !glass && !liquid {
                    r.soft_shadow(ix, iy, w, h, rad, 1.0);
                }
                if oled {
                    r.fill_shape(&g, [0.0; 3], [0.0; 3], iy, iy + h, 1.0);
                } else if liquid {
                    // True liquid glass: the live background, blurred + saturated and magnified
                    // a little (lensing), then a thin tint, a sheen, and a specular rim.
                    // Real liquid glass: the live background seen through a clear slab. The
                    // centre stays sharp; the rim refracts (with a hint of dispersion). A very
                    // light frost and a little extra saturation, then a tint that deepens only
                    // as much as the background's brightness needs for legible content.
                    let bb = D2D_RECT_F { left: ix, top: iy, right: ix + w, bottom: iy + h };
                    let lum = r.refract(ix, iy, w, h, rad);
                    r.fill_backdrop(&g, ix + w / 2.0, iy + h / 2.0, 1.0, 1.1, 1.25, bb);
                    let need = (0.10 + 0.55 * anim::smooth(0.25, 0.85, lum)) * (0.55 + 0.45 * act);
                    r.fill_shape_grad(&g, &[(0.0, bg_top, need * 0.85), (1.0, bg_bot, need)], iy, iy + h);
                    // Specular: a bright top-edge highlight and a faint inner glow at the bottom.
                    r.fill_shape_grad(&g, &[(0.0, [1.0; 3], 0.16), (0.18, [1.0; 3], 0.03), (0.5, [1.0; 3], 0.0), (0.92, [1.0; 3], 0.0), (1.0, [1.0; 3], 0.07)], iy, iy + h);
                    r.stroke_shape_grad(&g, &[(0.0, [1.0; 3], 0.85), (0.3, [1.0; 3], 0.16), (0.7, [1.0; 3], 0.08), (1.0, [1.0; 3], 0.50)], iy, iy + h, 1.0);
                } else if glass {
                    // Glass: a translucent tinted body (the desktop shows through), a soft sheen
                    // across the top third, and a bright rim light that fades downwards.
                    r.fill_shape_grad(&g, &[(0.0, bg_top, 0.58), (1.0, bg_bot, 0.74)], iy, iy + h);
                    r.fill_shape_grad(&g, &[(0.0, [1.0; 3], 0.16), (0.38, [1.0; 3], 0.04), (0.6, [1.0; 3], 0.0)], iy, iy + h);
                    r.stroke_shape_grad(&g, &[(0.0, [1.0; 3], 0.55), (0.5, [1.0; 3], 0.14), (1.0, [1.0; 3], 0.28)], iy, iy + h, 1.2);
                } else {
                    r.fill_shape(&g, bg_top, bg_bot, iy, iy + h, 1.0);
                    if !notch {
                        r.stroke_shape_grad(&g, &[(0.0, [1.0; 3], 0.13 * act), (1.0, accent, 0.10 * act)], iy, iy + h, 1.0);
                    }
                }
                // Content: centred horizontally, vertically centred in the live shape. Scale and
                // blur follow the fade so text "focuses" in and "defocuses" out.
                let cx = ix + w / 2.0;
                let blur_k = if r.has_blur() && !self.cfg.reduce_motion { 7.0 } else { 0.0 };
                if let Some(o) = &self.out {
                    let a = self.cout.x.clamp(0.0, 1.0);
                    let s = (0.93 + 0.07 * a) * p;
                    r.composite(o.layer, &g, cx - o.tw * s / 2.0, iy + (h - o.th * s) / 2.0, s, a * a, (1.0 - a) * blur_k);
                }
                let a = self.cin.x.clamp(0.0, 1.0);
                if a > 0.004 {
                    let s = (0.9 + 0.1 * self.cin.x.min(1.04)) * p;
                    let fade = anim::smooth(0.0, 0.85, a);
                    r.composite(self.layer, &g, cx - tw * s / 2.0, iy + (h - tht * s) / 2.0, s, fade, (1.0 - a) * blur_k);
                }
                if aiv > 0.004 {
                    // Apple Intelligence rim: the palette sweeping around the edge.
                    let ang = t * 1.4;
                    let (dx, dy) = (ang.cos() * w * 0.55, ang.sin() * h * 0.9);
                    let (mx, my) = (ix + w / 2.0, iy + h / 2.0);
                    let k = aiv.min(1.0) * if oled { 0.7 } else { 1.0 };
                    let stops: Vec<(f32, Rgb, f32)> = (0..=6).map(|i| (i as f32 / 6.0, crate::glow::palette(i as f32 / 6.0 + t * 0.07), 0.95 * k)).collect();
                    r.stroke_shape_lgrad(&g, &stops, (mx - dx, my - dy), (mx + dx, my + dy), 1.8 + 0.6 * (t * 2.0).sin().abs());
                }
                let pull = self.pull.x;
                if pull > 6.0 && self.cfg.pull_down {
                    // Pulling the island down: an orb and a hint grow into the space.
                    let k = anim::smooth(6.0, 40.0, pull);
                    r.clip(ix, iy, w, h);
                    r.push_opacity(k);
                    let ready = pull >= PULL_OPEN;
                    let label = if ready { "Release to ask" } else { "Pull to ask" };
                    let tw0 = r.text_width(label, &r.f_title);
                    let orb_r = 8.0 + 3.0 * k;
                    let total = orb_r * 2.6 + 10.0 + tw0;
                    let x0 = ix + (w - total) / 2.0;
                    let cyy = iy + h - 26.0 * (0.6 + 0.4 * k);
                    self.draw_orb(x0 + orb_r * 1.3, cyy, orb_r, t, ready, 0.0);
                    r.text(label, &r.f_title, x0 + orb_r * 2.6 + 10.0, cyy - 10.5, tw0 + 4.0, 21.0, txt, if ready { 1.0 } else { 0.75 });
                    r.pop_opacity();
                    r.unclip();
                }
            }
            if faded {
                r.pop_opacity();
            }
        }
        r.end();
        let wpx = r.wpx;
        r.present(self.hwnd, self.mon.left + (self.mon.right - self.mon.left - wpx) / 2, self.mon.top);
    }

    /// Draws one state's content at (0,0) with its final size (w, h). Opacity, scale and
    /// clipping are applied when the layer is composited.
    fn draw_content(&self, kind: Kind, w: f32, h: f32, accent: Rgb, accent2: Rgb, txt: Rgb, sub: Rgb, t: f32) {
        let r = &self.r;
        let cy = h / 2.0;
        match kind {
            Kind::Idle => {} // plain pill
            Kind::Timer => {
                if let (Some(tm), Some(left)) = (&self.timer, self.timer_left()) {
                    let orange: Rgb = [1.0, 0.62, 0.04];
                    // Progress ring: a dim track and a bright arc that drains as time passes.
                    let (cx, rr) = (20.0, 9.0);
                    r.fill_ellipse(cx, cy, rr + 1.6, orange, 0.25);
                    r.fill_ellipse(cx, cy, rr - 1.6, [0.0; 3], 1.0);
                    let frac = (left / tm.total.max(1.0)).clamp(0.0, 1.0);
                    let n = (48.0 * frac).ceil() as usize;
                    if n > 0 {
                        let mut pts = vec![(cx, cy)];
                        for i in 0..=n {
                            let a = -std::f32::consts::FRAC_PI_2 + (i as f32 / 48.0) * std::f32::consts::TAU;
                            pts.push((cx + (rr + 1.6) * a.cos(), cy + (rr + 1.6) * a.sin()));
                        }
                        r.fill_poly(&pts, orange, 1.0);
                        r.fill_ellipse(cx, cy, rr - 1.6, [0.0; 3], 1.0);
                    }
                    let label = if tm.label.is_empty() { "Timer" } else { &tm.label };
                    r.text(label, &r.f_sub, 38.0, cy - 9.5, w - 120.0, 19.0, txt, 0.9);
                    let s = left.ceil() as u32;
                    let t = if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) };
                    let tw = r.text_width(&t, &r.f_title);
                    r.text(&t, &r.f_title, w - 16.0 - tw, cy - 10.5, tw + 2.0, 21.0, orange, 1.0);
                }
            }
            Kind::MediaC => self.draw_media_compact(w, h, accent, accent2, txt, t),
            Kind::MediaX => self.draw_media_expanded(w, h, accent, accent2, txt, sub, t),
            Kind::Vol => {
                if let Some((Toast::Volume { level, muted }, _)) = &self.toast {
                    let _ = (level, muted);
                    let lv = self.vol_s.x.clamp(0.0, 1.0);
                    let ch = if lv <= 0.001 { '\u{E74F}' } else if lv < 0.34 { '\u{E993}' } else if lv < 0.67 { '\u{E994}' } else { '\u{E995}' };
                    r.glyph(ch, 12.0, cy - 14.0, 28.0, 28.0, 17.0, txt, 1.0);
                    let (x0, x1) = (48.0, w - 52.0);
                    r.fill_rrect(x0, cy - 3.5, x1 - x0, 7.0, 3.5, [1.0; 3], 0.16);
                    if lv > 0.0 {
                        r.fill_rrect(x0, cy - 3.5, ((x1 - x0) * lv).max(7.0), 7.0, 3.5, accent, 1.0);
                    }
                    r.text(&format!("{}", (lv * 100.0).round() as i32), &r.f_title, x1 + 12.0, cy - 10.5, 36.0, 21.0, txt, 0.9);
                }
            }
            Kind::Bat => {
                if let Some((Toast::Battery { pct, charging, low }, _)) = &self.toast {
                    let col: Rgb = if *low { [1.0, 0.36, 0.36] } else if *charging { [0.30, 0.90, 0.48] } else { txt };
                    let (bx, bw, bh) = (w - 54.0, 30.0, 14.0);
                    r.stroke_rrect(bx, cy - bh / 2.0, bw, bh, 4.0, col, 0.55, 1.2);
                    r.fill_rrect(bx + bw + 1.5, cy - 3.0, 2.5, 6.0, 1.2, col, 0.55);
                    r.fill_rrect(bx + 2.0, cy - bh / 2.0 + 2.0, (bw - 4.0) * (*pct as f32 / 100.0).clamp(0.06, 1.0), bh - 4.0, 2.5, col, 1.0);
                    if *charging {
                        r.glyph('\u{E945}', 12.0, cy - 13.0, 26.0, 26.0, 15.0, col, 1.0);
                    }
                    let label = if *low { "Low battery".to_string() } else if *charging { "Charging".to_string() } else { "On battery".to_string() };
                    r.text(&label, &r.f_title, 42.0, cy - 10.5, w - 150.0, 21.0, txt, 1.0);
                    r.text(&format!("{pct}%"), &r.f_title, w - 104.0, cy - 10.5, 44.0, 21.0, col, 1.0);
                }
            }
            Kind::Note => {
                if let Some((Toast::Notify { title, body }, _)) = &self.toast {
                    // App "icon": gradient disc with the sender's initial.
                    let (icx, icy, ir) = (34.0, cy, 18.0);
                    r.fill_ellipse(icx, icy, ir, accent2, 0.35);
                    r.fill_ellipse(icx, icy, ir - 3.0, accent, 1.0);
                    let init: String = title.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                    let f = &r.f_big;
                    unsafe {
                        let _ = f.SetTextAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER);
                    }
                    r.text(&init, f, icx - ir, icy - 11.5, ir * 2.0, 24.0, [0.05; 3], 0.9);
                    unsafe {
                        let _ = f.SetTextAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    r.text(title, &r.f_title, 64.0, cy - 21.0, w - 84.0, 21.0, txt, 1.0);
                    r.text(body, &r.f_sub, 64.0, cy + 1.0, w - 84.0, 19.0, sub, 1.0);
                }
            }
            Kind::Listen | Kind::Think => {
                let listen = matches!(kind, Kind::Listen);
                self.draw_orb(32.0, cy, 13.0, t, listen, if listen { 1.0 } else { 0.0 });
                let label = match &self.cl {
                    Cl::Listening(s) => s.clone(),
                    _ if self.looking => "Looking at your screen".to_string(),
                    _ => "Thinking".to_string(),
                };
                let right = if listen { 62.0 } else { 18.0 };
                if !listen {
                    // iOS-style shimmer: the label sits dim and a bright band sweeps across it.
                    r.text(&label, &r.f_title, 60.0, cy - 10.5, w - 60.0 - right, 21.0, txt, 0.55);
                    let lw = r.text_width(&label, &r.f_title);
                    let sx = 60.0 + ((t * 0.55).fract() * 1.6 - 0.3) * lw;
                    for (dx, a) in [(-22.0, 0.25), (-12.0, 0.6), (0.0, 1.0)] {
                        r.clip(sx + dx, cy - 11.0, 44.0 - 2.0 * dx.abs(), 22.0);
                        r.text(&label, &r.f_title, 60.0, cy - 10.5, w - 60.0 - right, 21.0, txt, a);
                        r.unclip();
                    }
                } else {
                    r.text(&label, &r.f_title, 60.0, cy - 10.5, w - 60.0 - right, 21.0, txt, 1.0);
                    // Little live waveform.
                    for i in 0..5 {
                        let f = i as f32;
                        let a = (t * (5.0 + f * 1.3) + f * 1.9).sin() * 0.5 + 0.5;
                        let b = (t * (2.1 + f * 0.7) + f).sin() * 0.5 + 0.5;
                        let hh = 4.0 + 16.0 * (a * 0.7 + b * 0.3);
                        r.fill_rrect(w - 50.0 + f * 7.0, cy - hh / 2.0, 3.4, hh, 1.7, crate::glow::palette(f / 5.0 + t * 0.1), 1.0);
                    }
                }
            }
            Kind::Type => {
                let s = match &self.cl {
                    Cl::Typing(s) => s.clone(),
                    _ => String::new(),
                };
                self.draw_orb(28.0, cy, 9.0, t * 0.45, false, 0.0);
                let (x0, x1) = (50.0, w - 22.0);
                let avail = x1 - x0;
                let caret_a = 0.5 + 0.5 * (t * std::f32::consts::TAU * 0.9).cos();
                let caret = crate::glow::palette(t * 0.08);
                if s.is_empty() {
                    let hint = if self.cfg.ai_screen == "always" { "Ask about your screen…" } else { "Ask Claude the Second…" };
                    r.text(hint, &r.f_title, x0, cy - 10.5, avail, 21.0, sub, 1.0);
                    r.fill_rrect(x0 - 1.0, cy - 9.0, 2.0, 18.0, 1.0, caret, caret_a);
                } else {
                    let tw = r.text_width(&s, &r.f_title);
                    let off = (tw - avail + 4.0).max(0.0);
                    r.clip(x0, 0.0, avail, h);
                    r.text(&s, &r.f_title, x0 - off, cy - 10.5, tw + 8.0, 21.0, txt, 1.0);
                    r.unclip();
                    let cx = (x0 + tw - off).min(x1);
                    r.fill_rrect(cx + 1.0, cy - 9.0, 2.0, 18.0, 1.0, caret, caret_a);
                }
            }
            Kind::Reply => {
                let (text, err) = match &self.cl {
                    Cl::Reply(s, _) => (s.as_str(), false),
                    Cl::Error(s, _) => (s.as_str(), true),
                    _ => ("", false),
                };
                let oc: Rgb = if err { [1.0, 0.48, 0.44] } else { accent };
                r.fill_ellipse(28.0, 26.0, 9.0, oc, 0.30);
                r.fill_ellipse(28.0, 26.0, 5.5, oc, 1.0);
                r.text(ai::NAME, &r.f_small, 44.0, 18.0, w - 70.0, 16.0, oc, 1.0);
                r.text(text, &r.f_body, 22.0, 44.0, w - 44.0, h - 48.0, txt, 1.0);
            }
        }
    }

    /// Face ID-style orb: a cloud of points on a sphere turning in 3D (with perspective and
    /// depth-shaded size/opacity), wrapped by a tilted ring of ticks spinning the other way.
    /// `fast` spins it up (listening / ready); `energy` makes the sphere ripple.
    fn draw_orb(&self, cx: f32, cy: f32, rad: f32, t: f32, fast: bool, energy: f32) {
        let r = &self.r;
        let reduce = self.cfg.reduce_motion;
        let t = if reduce { t * 0.25 } else { t };
        let yaw = t * if fast { 2.4 } else { 1.5 };
        let pitch = 0.45 + 0.18 * (t * 0.7).sin();
        let (sy, cyw) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let proj = |x: f32, y: f32, z: f32| -> (f32, f32, f32) {
            let (x1, z1) = (x * cyw + z * sy, -x * sy + z * cyw);
            let (y2, z2) = (y * cp - z1 * sp, y * sp + z1 * cp);
            let s = 3.0 / (3.0 - z2);
            (cx + x1 * rad * s, cy + y2 * rad * s, z2)
        };
        // Soft core light.
        r.glow(cx, cy, rad * 1.25, rad * 1.25, crate::glow::palette(t * 0.05), 0.30);
        enum It {
            Dot(f32, f32, f32, f32),
            Tick(f32, f32, f32, f32, f32, f32),
        }
        let mut items: Vec<(f32, It)> = Vec::with_capacity(96);
        const N: usize = 58;
        for i in 0..N {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / N as f32;
            let rr = (1.0 - y * y).max(0.0).sqrt();
            let phi = i as f32 * 2.399_963;
            let ripple = 1.0 + energy * 0.13 * (phi * 3.0 + t * 6.0).sin() * (y * 4.0 - t * 3.0).cos();
            let (px, py, z) = proj(phi.cos() * rr * ripple, y * ripple, phi.sin() * rr * ripple);
            items.push((z, It::Dot(px, py, z, i as f32 / N as f32 * 0.5 + y * 0.25)));
        }
        // Tilted ring of 28 ticks (like the Face ID frame), turning the other way.
        let (rt, rz) = (1.05f32, 0.35f32);
        let (st, ct) = rt.sin_cos();
        let (sz, cz) = rz.sin_cos();
        const M: usize = 28;
        for k in 0..M {
            let a = k as f32 / M as f32 * std::f32::consts::TAU - t * if fast { 2.0 } else { 1.1 };
            let pt3 = |rad_k: f32| {
                let (x, y, z) = (a.cos() * rad_k, 0.0, a.sin() * rad_k);
                let (y, z) = (y * ct - z * st, y * st + z * ct);
                let (x, y) = (x * cz - y * sz, x * sz + y * cz);
                (x, y, z)
            };
            let (x0, y0, z0) = pt3(1.30);
            let (x1, y1, z1) = pt3(1.48);
            let (ax, ay, az) = proj(x0, y0, z0);
            let (bx, by, _) = proj(x1, y1, z1);
            items.push((az, It::Tick(ax, ay, bx, by, az, k as f32 / M as f32)));
        }
        items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let sc = rad / 13.0;
        for (_, it) in items {
            match it {
                It::Dot(x, y, z, u) => {
                    let d = (z + 1.0) * 0.5;
                    let c = crate::glow::palette(u + t * 0.06);
                    let c = lerp(c, [1.0; 3], 0.25 * d);
                    r.fill_ellipse(x, y, (0.55 + 1.05 * d) * sc, c, 0.15 + 0.85 * d.powf(1.6));
                }
                It::Tick(ax, ay, bx, by, z, u) => {
                    let d = (z + 1.3) / 2.6;
                    r.line(ax, ay, bx, by, crate::glow::palette(u - t * 0.08), 0.12 + 0.75 * d.clamp(0.0, 1.0), (0.8 + 0.8 * d) * sc);
                }
            }
        }
    }

    /// Extra (width, height) while the island is being pulled down.
    fn pull_extra(&self) -> (f32, f32) {
        let p = self.pull.x.max(0.0);
        (p * 2.4, p * 0.62)
    }

    /// Start a pull-down drag (only from a quiet island).
    pub fn pull_begin(&mut self, py: i32) -> bool {
        if !self.cfg.pull_down || !matches!(self.last_kind, Kind::Idle | Kind::MediaC | Kind::Timer) {
            return false;
        }
        self.pull_from = Some(py as f32 / self.scale);
        true
    }

    pub fn pull_move(&mut self, py: i32) {
        let Some(y0) = self.pull_from else { return };
        let dy = (py as f32 / self.scale - y0).max(0.0);
        // Rubber band: easy at first, then increasingly stiff.
        let v = PULL_MAX * (1.0 - (-dy / PULL_MAX).exp());
        if dy > 4.0 {
            self.press.set(1.0);
        }
        self.pull.snap(v);
        self.animating = true;
    }

    /// Ends the drag. True if it opened the prompt (so the release isn't also a click).
    pub fn pull_end(&mut self) -> bool {
        let Some(_) = self.pull_from.take() else { return false };
        self.animating = true;
        let pulled = self.pull.x;
        if pulled >= PULL_OPEN {
            // Hand the stretched shape over to the typing state without a jump.
            let (pw, ph) = self.pull_extra();
            self.w.x += pw;
            self.h.x += ph;
            self.pull.snap(0.0);
            crate::open_prompt();
            return true;
        }
        self.pull.set(0.0);
        pulled > 4.0
    }

    fn draw_media_compact(&self, w: f32, h: f32, accent: Rgb, accent2: Rgb, txt: Rgb, t: f32) {
        let Some(m) = &self.media else { return };
        let r = &self.r;
        let s = 24.0;
        self.draw_art(m, 8.0, (h - s) / 2.0, s, 7.0, accent, accent2, 1.0);
        r.text(&m.title, &r.f_sub, 40.0, h / 2.0 - 9.5, w - 40.0 - 46.0, 19.0, txt, 0.95);
        let bx = w - 34.0;
        for i in 0..4 {
            let f = i as f32;
            let a = (t * (3.1 + f * 0.9) + f * 1.7).sin() * 0.5 + 0.5;
            let b = (t * (1.3 + f * 0.37) + f * 2.3).sin() * 0.5 + 0.5;
            let hgt = 3.5 + 13.5 * (a * 0.65 + b * 0.35) * self.eq.x.clamp(0.0, 1.2);
            r.fill_rrect(bx + f * 6.0, h / 2.0 - hgt / 2.0, 3.2, hgt, 1.6, if i % 2 == 0 { accent } else { accent2 }, 1.0);
        }
    }

    fn draw_art(&self, m: &MediaState, x: f32, y: f32, s: f32, rad: f32, accent: Rgb, accent2: Rgb, a: f32) {
        let r = &self.r;
        match &m.art {
            Some(bmp) => r.art(bmp, x, y, s, rad, a),
            None => {
                r.fill_rrect(x, y, s, s, rad, lerp(accent, accent2, 0.5), 0.9 * a);
                r.glyph('\u{E8D6}', x, y, s, s, if s > 40.0 { 22.0 } else { 14.0 }, [0.05; 3], a);
            }
        }
    }

    /// Transport buttons, in island-local coordinates for the expanded size (w, h).
    pub fn ctrl_rects(w: f32, h: f32) -> [(f32, f32, f32, f32); 3] {
        let cx = w / 2.0 + 44.0;
        let cy = h - 26.0;
        [(cx - 74.0, cy - 18.0, 40.0, 36.0), (cx - 20.0, cy - 20.0, 40.0, 40.0), (cx + 34.0, cy - 18.0, 40.0, 36.0)]
    }

    fn draw_media_expanded(&self, w: f32, h: f32, accent: Rgb, accent2: Rgb, txt: Rgb, sub: Rgb, t: f32) {
        let Some(m) = &self.media else { return };
        let r = &self.r;
        self.draw_art(m, 18.0, 18.0, 70.0, 16.0, accent, accent2, 1.0);
        let tx = 102.0;
        let tw = w - tx - 18.0;
        r.text(&m.title, &r.f_title, tx, 20.0, tw - 30.0, 21.0, txt, 1.0);
        let who = if m.artist.is_empty() { friendly_app(&m.app) } else { m.artist.clone() };
        r.text(&who, &r.f_sub, tx, 42.0, tw - 30.0, 18.0, sub, 1.0);
        if self.eq.x > 0.01 {
            for i in 0..3 {
                let f = i as f32;
                let hgt = 3.0 + 10.0 * ((t * (3.0 + f) + f * 2.0).sin() * 0.5 + 0.5) * self.eq.x;
                r.fill_rrect(w - 34.0 + f * 5.5, 34.0 - hgt, 2.8, hgt, 1.4, accent, 1.0);
            }
        }
        // progress
        let pos = if m.playing { m.pos + crate::clock::since(m.at).as_secs_f64() } else { m.pos };
        let pos = if m.dur > 0.0 { pos.min(m.dur) } else { pos };
        let (px0, px1) = (tx, w - 18.0);
        let py = 70.0;
        r.fill_rrect(px0, py, px1 - px0, 4.0, 2.0, [1.0; 3], 0.16);
        if m.dur > 0.0 {
            let f = (pos / m.dur).clamp(0.0, 1.0) as f32;
            let fx = (px1 - px0) * f;
            r.fill_rrect(px0, py, fx.max(4.0), 4.0, 2.0, accent, 1.0);
            r.fill_ellipse(px0 + fx, py + 2.0, 4.5, [1.0; 3], 0.95);
            r.text(&fmt_time(pos), &r.f_small, px0, py + 8.0, 60.0, 14.0, sub, 1.0);
            r.text(&format!("-{}", fmt_time(m.dur - pos)), &r.f_small, px1 - 40.0, py + 8.0, 60.0, 14.0, sub, 1.0);
        }
        let rc = Self::ctrl_rects(w, h);
        for (i, (x, y, ww, hh)) in rc.iter().enumerate() {
            let (cx, cy) = (x + ww / 2.0, y + hh / 2.0);
            let pressed = if self.btn == Some(i) { self.btn_s.x.clamp(0.0, 1.0) } else { 0.0 };
            let k = 1.0 - 0.14 * pressed; // pressed buttons shrink a little and dim
            match i {
                1 => {
                    // Translucent halo while pressed, like iOS.
                    if pressed > 0.01 {
                        r.fill_ellipse(cx, cy, 22.0, [1.0; 3], 0.18 * pressed);
                    }
                    r.fill_ellipse(cx, cy, 18.0 * k, [1.0; 3], 0.96 - 0.2 * pressed);
                    let ink: Rgb = [0.04; 3];
                    let m = self.pp.x.clamp(0.0, 1.0);
                    let l = |a: (f32, f32), b: (f32, f32)| (cx + (a.0 + (b.0 - a.0) * m) * k, cy + (a.1 + (b.1 - a.1) * m) * k);
                    // Pause bars morph into the two halves of the play triangle.
                    r.fill_poly(&[l((-5.5, -6.5), (-3.5, -7.0)), l((-1.5, -6.5), (1.75, -3.5)), l((-1.5, 6.5), (1.75, 3.5)), l((-5.5, 6.5), (-3.5, 7.0))], ink, 1.0);
                    r.fill_poly(&[l((1.5, -6.5), (1.75, -3.5)), l((5.5, -6.5), (7.0, 0.0)), l((5.5, 6.5), (7.0, 0.0)), l((1.5, 6.5), (1.75, 3.5))], ink, 1.0);
                }
                _ => {
                    if pressed > 0.01 {
                        r.fill_ellipse(cx, cy, 19.0, [1.0; 3], 0.14 * pressed);
                    }
                    let d = if i == 0 { -1.0 } else { 1.0 };
                    let tri = |ox: f32| [(cx + d * (ox - 5.0) * k, cy - 6.0 * k), (cx + d * (ox + 3.0) * k, cy), (cx + d * (ox - 5.0) * k, cy + 6.0 * k)];
                    let al = 0.92 - 0.35 * pressed;
                    r.fill_poly(&tri(-3.0), txt, al);
                    r.fill_poly(&tri(5.0), txt, al);
                    let bx = if d > 0.0 { cx + 8.5 * k } else { cx - 10.5 * k };
                    r.fill_rrect(bx, cy - 6.0 * k, 2.0, 12.0 * k, 1.0, txt, al);
                }
            }
        }
    }

    // ---------- mouse ----------
    pub fn island_rect(&self) -> (f32, f32, f32, f32) {
        let (pw, ph) = self.pull_extra();
        ((WIN_W - self.w.x - pw) / 2.0, self.top(), self.w.x + pw, self.h.x + ph)
    }

    pub fn click(&mut self, px: i32, py: i32) {
        let (x, y) = (px as f32 / self.scale, py as f32 / self.scale);
        let (ix, iy, w, h) = self.island_rect();
        match self.last_kind {
            Kind::MediaX => {
                if let Some(i) = self.hit_button(px, py) {
                    let _ = self.media_tx.send(match i {
                        0 => MediaCmd::Prev,
                        1 => MediaCmd::PlayPause,
                        _ => MediaCmd::Next,
                    });
                    if i == 1 {
                        // Instant feedback; the player's next update confirms it.
                        self.pp.set(1.0 - self.pp.target);
                        self.eq.set(1.0 - self.pp.target);
                        self.animating = true;
                    }
                }
            }
            Kind::MediaC => {
                self.hover = true;
                self.retarget();
            }
            Kind::Reply | Kind::Listen => {
                self.tts.stop();
                self.set_cl(Cl::Off, None);
            }
            Kind::Type => crate::close_prompt(),
            Kind::Idle => {
                if x >= ix && x <= ix + w && y >= iy && y <= iy + h {
                    crate::open_prompt();
                }
            }
            _ => {}
        }
    }

    pub fn set_hover(&mut self, on: bool) {
        if self.hover != on {
            self.hover = on;
            self.retarget();
            self.dirty = true;
        }
    }
}

pub fn friendly_app(id: &str) -> String {
    let s = id.rsplit(['!', '\\', '/']).next().unwrap_or(id);
    let s = s.trim_end_matches(".exe");
    let s = s.rsplit('.').next().unwrap_or(s);
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn fmt_time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

// ---------- album art ----------
fn decode_art(bytes: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = f.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let dec = f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).ok()?;
        let side = w.min(h);
        if side == 0 {
            return None;
        }
        let clip = f.CreateBitmapClipper().ok()?;
        clip.Initialize(&frame, &WICRect { X: ((w - side) / 2) as i32, Y: ((h - side) / 2) as i32, Width: side as i32, Height: side as i32 }).ok()?;
        let scaler = f.CreateBitmapScaler().ok()?;
        scaler.Initialize(&clip, 144, 144, WICBitmapInterpolationModeFant).ok()?;
        let conv = f.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut buf = vec![0u8; 144 * 144 * 4];
        conv.CopyPixels(std::ptr::null(), 144 * 4, &mut buf).ok()?;
        Some(buf)
    }
}

/// Saturation-weighted average colour, lifted so it reads on a dark background.
fn art_accent(px: &[u8]) -> Option<Rgb> {
    let (mut sr, mut sg, mut sb, mut sw) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for p in px.chunks_exact(4).step_by(5) {
        let (b, g, r, a) = (p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32);
        if a < 200.0 {
            continue;
        }
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        let wgt = sat * sat * (mx / 255.0) + 0.001;
        sr += r * wgt;
        sg += g * wgt;
        sb += b * wgt;
        sw += wgt;
    }
    if sw <= 0.0 {
        return None;
    }
    let c = [sr / sw / 255.0, sg / sw / 255.0, sb / sw / 255.0];
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    if mx < 0.08 || (mx - mn) / mx < 0.18 {
        return None;
    }
    let k = (0.82 / mx).clamp(1.0, 3.0);
    Some([(c[0] * k).min(1.0), (c[1] * k).min(1.0), (c[2] * k).min(1.0)])
}
