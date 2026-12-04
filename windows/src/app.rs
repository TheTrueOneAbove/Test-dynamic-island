//! Island state machine, layout, drawing and input handling.
use crate::ai::{self, Turn};
use crate::anim::Spring;
use crate::config::{theme_for, Config, Rgb, Shape, Theme};
use crate::media::{MediaCmd, Snapshot};
use crate::sys::{self, Tts, VolumeWatch};
use crate::ui::Renderer;
use crate::voice::VoiceCmd;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT, RECT};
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
pub const T_TICK: usize = 1;
pub const T_SLOW: usize = 2;
pub const T_HOVER: usize = 3;
pub const T_EXPIRE: usize = 4;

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
pub const ID_QUIT: usize = 199;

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
    Listen,
    Think,
    Reply,
}

pub struct App {
    pub cfg: Config,
    pub theme: Theme,
    pub hwnd: HWND,
    pub r: Renderer,
    pub scale: f32,
    pub mon: RECT,
    w: Spring,
    h: Spring,
    rad: Spring,
    ca: f32,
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
    t0: Instant,
    pub suppressed: bool,
    ac_prev: Option<bool>,
    low_sent: bool,
    shift: (f32, f32),
    slow_n: u32,
    tick_on: bool,
    last_kind: Kind,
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

impl App {
    pub fn new(hwnd: HWND, cfg: Config, media_tx: Sender<MediaCmd>, voice_tx: Sender<VoiceCmd>, icon: HICON) -> Option<App> {
        let (mon, dpi_scale) = monitor_info(None);
        let scale = dpi_scale * cfg.scale.clamp(0.6, 2.0);
        let r = Renderer::new(WIN_W, WIN_H, scale).ok()?;
        let theme = theme_for(&cfg);
        let mut a = App {
            cfg, theme, hwnd, r, scale, mon,
            w: Spring::new(0.0), h: Spring::new(0.0), rad: Spring::new(14.0),
            ca: 0.0, hover: false, toast: None, cl: Cl::Off, cl_until: None, media: None,
            media_tx, voice_tx, history: Vec::new(), tts: Tts::new(), vol: None,
            prompt: HWND::default(), edit: HWND::default(),
            animating: true, dirty: true, last: crate::clock::now(), t0: crate::clock::now(),
            suppressed: false, ac_prev: None, low_sent: false, shift: (0.0, 0.0), slow_n: 0,
            tick_on: false, last_kind: Kind::Idle, from_voice: false, icon,
        };
        a.retarget();
        Some(a)
    }

    // ---------- geometry / state ----------
    fn notch(&self) -> bool {
        self.cfg.shape == Shape::Notch
    }

    fn top(&self) -> f32 {
        if self.notch() { 0.0 } else { 10.0 }
    }

    fn kind(&self) -> Kind {
        match &self.cl {
            Cl::Listening(_) => return Kind::Listen,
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
        if self.media.is_some() {
            return if self.hover { Kind::MediaX } else { Kind::MediaC };
        }
        Kind::Idle
    }

    fn target(&self, k: Kind) -> (f32, f32, f32) {
        let notch = self.notch();
        match k {
            Kind::Idle => {
                if !self.cfg.idle_visible { (0.0, 0.0, 0.0) } else if notch { (176.0, 32.0, 16.0) } else { (104.0, 30.0, 15.0) }
            }
            Kind::MediaC => (if notch { 270.0 } else { 252.0 }, 38.0, if notch { 18.0 } else { 19.0 }),
            Kind::MediaX => (404.0, 128.0, 30.0),
            Kind::Vol | Kind::Bat => (252.0, 48.0, if notch { 20.0 } else { 24.0 }),
            Kind::Note => (368.0, 70.0, 28.0),
            Kind::Listen | Kind::Think => (232.0, 54.0, if notch { 22.0 } else { 27.0 }),
            Kind::Reply => {
                let th = match &self.cl {
                    Cl::Reply(_, h) | Cl::Error(_, h) => *h,
                    _ => 20.0,
                };
                (424.0, (th + 62.0).clamp(88.0, 232.0), 30.0)
            }
        }
    }

    pub fn retarget(&mut self) {
        let k = self.kind();
        if k != self.last_kind {
            self.ca = 0.0;
            self.last_kind = k;
        }
        let (w, h, r) = self.target(k);
        self.w.set(w);
        self.h.set(h);
        self.rad.set(r);
        self.animating = true;
        let need_tick = matches!(k, Kind::Listen | Kind::Think)
            || (matches!(k, Kind::MediaC | Kind::MediaX) && self.media.as_ref().map(|m| m.playing).unwrap_or(false));
        if need_tick != self.tick_on {
            self.tick_on = need_tick;
            unsafe {
                if need_tick {
                    SetTimer(Some(self.hwnd), T_TICK, 50, None);
                } else {
                    let _ = KillTimer(Some(self.hwnd), T_TICK);
                }
            }
        }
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
        let until = crate::clock::now() + Duration::from_secs_f32(secs);
        self.toast = Some((t, until));
        self.arm_expiry();
        self.retarget();
        self.dirty = true;
    }

    pub fn set_cl(&mut self, cl: Cl, secs: Option<f32>) {
        self.cl = cl;
        self.cl_until = secs.map(|s| crate::clock::now() + Duration::from_secs_f32(s));
        self.arm_expiry();
        self.retarget();
        self.dirty = true;
    }

    pub fn reply(&mut self, text: String, error: bool) {
        let h = self.r.measure(&text, &self.r.f_body, 424.0 - 40.0);
        let secs = (4.0 + text.chars().count() as f32 * 0.07).clamp(5.0, 25.0);
        self.set_cl(if error { Cl::Error(text, h) } else { Cl::Reply(text, h) }, Some(secs));
    }

    pub fn apply_cfg(&mut self) {
        self.theme = theme_for(&self.cfg);
        self.retarget();
        self.dirty = true;
        let _ = self.voice_tx.send(if self.cfg.voice { VoiceCmd::Enable } else { VoiceCmd::Disable });
        self.cfg.save();
    }

    pub fn rebuild_display(&mut self) {
        let (mon, dpi) = monitor_info(None);
        self.mon = mon;
        self.scale = dpi * self.cfg.scale.clamp(0.6, 2.0);
        if let Ok(r) = Renderer::new(WIN_W, WIN_H, self.scale) {
            self.r = r;
            if let Some(m) = &mut self.media {
                m.art = None;
            }
            self.animating = true;
        }
    }

    // ---------- inputs from other subsystems ----------
    pub fn on_media(&mut self, s: Snapshot) {
        if !s.active {
            self.media = None;
            self.hover = false;
            self.retarget();
            self.dirty = true;
            return;
        }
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

    pub fn on_volume(&mut self, level: f32, muted: bool) {
        self.show_toast(Toast::Volume { level, muted }, 1.6);
    }

    pub fn slow_tick(&mut self) {
        self.slow_n += 1;
        unsafe {
            // Re-assert top-most (full-screen apps can steal it) – cheap, no activation.
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        // Hide during exclusive-fullscreen games / presentations.
        let sup = self.cfg.hide_in_games && sys::game_fullscreen();
        if sup != self.suppressed {
            self.suppressed = sup;
            unsafe {
                let _ = ShowWindow(self.hwnd, if sup { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
            self.dirty = true;
        }
        // Battery / charger events.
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
        // Media progress while expanded & paused doesn't move; playing is covered by T_TICK.
    }

    // ---------- frame ----------
    pub fn frame(&mut self) {
        let now = crate::clock::now();
        let dt = now.duration_since(self.last).as_secs_f32().min(0.05);
        self.last = now;
        let (k, c) = (300.0, 26.0);
        self.w.step(dt, k, c);
        self.h.step(dt, k, c);
        self.rad.step(dt, k, c);
        self.ca = (self.ca + dt * 5.5).min(1.0);
        self.dirty = false;
        if !self.suppressed {
            self.render();
        }
        let done = self.w.settled() && self.h.settled() && self.rad.settled() && self.ca >= 1.0;
        if done {
            self.w.finish();
            self.h.finish();
            self.rad.finish();
        }
        self.animating = !done;
    }

    fn render(&mut self) {
        // Lazily (re)create the art bitmap for the current render target.
        if let Some(m) = &mut self.media {
            if m.art.is_none() && !m.art_px.is_empty() {
                m.art = self.r.make_bitmap(&m.art_px, 144, 144);
            }
        }
        let r = &self.r;
        let th = self.theme;
        let notch = self.notch();
        let oled = self.cfg.oled;
        let kind = self.last_kind;
        let (w, h) = (self.w.x.max(0.0), self.h.x.max(0.0));
        r.begin();
        if w >= 2.0 && h >= 2.0 {
            let ix = (WIN_W - w) / 2.0 + self.shift.0;
            let iy = self.top() + self.shift.1;
            let rad = self.rad.x.max(0.0);
            let t = crate::clock::since(self.t0).as_secs_f32();

            // Accent: album-art colour (if enabled) otherwise the theme's.
            let art_accent = if self.cfg.dynamic_accent && !oled { self.media.as_ref().and_then(|m| m.accent) } else { None };
            let accent = art_accent.unwrap_or(th.accent);
            let accent2 = art_accent.map(|a| lerp(a, th.accent2, 0.5)).unwrap_or(th.accent2);
            let txt: Rgb = if oled { [0.82; 3] } else { [0.97; 3] };
            let sub: Rgb = if oled { [0.52; 3] } else { [0.68; 3] };

            if !notch && !oled {
                for (i, grow) in [7.0f32, 4.5, 2.5].iter().enumerate() {
                    r.fill_rrect(ix - grow, iy - grow * 0.4, w + grow * 2.0, h + grow * 1.6, rad + grow, [0.0; 3], 0.05 + 0.02 * i as f32);
                }
            }
            if let Ok(g) = r.shape(ix, iy, w, h, rad, if notch { 12.0 } else { 0.0 }) {
                let _ = r.fill_shape(&g, th.bg_top, th.bg_bot, iy, iy + h, 1.0);
                if !oled && !notch {
                    r.stroke_shape(&g, accent, 0.20, 1.0);
                }
            }

            let a = self.ca * self.ca;
            r.clip(ix + 2.0, iy, w - 4.0, h);
            match kind {
                Kind::Idle => {
                    if !oled && !notch {
                        r.fill_ellipse(ix + w - 17.0, iy + h / 2.0, 3.0, accent2, 0.55 * a);
                    }
                }
                Kind::MediaC => self.draw_media_compact(ix, iy, w, h, accent, accent2, txt, a, t),
                Kind::MediaX => self.draw_media_expanded(ix, iy, w, h, accent, accent2, txt, sub, a, t),
                Kind::Vol => {
                    if let Some((Toast::Volume { level, muted }, _)) = &self.toast {
                        let cy = iy + h / 2.0;
                        let ch = if *muted || *level <= 0.001 { '\u{E74F}' } else { '\u{E767}' };
                        r.glyph(ch, ix + 14.0, cy - 14.0, 28.0, 28.0, 18.0, txt, a);
                        let (x0, x1) = (ix + 52.0, ix + w - 50.0);
                        r.fill_rrect(x0, cy - 3.0, x1 - x0, 6.0, 3.0, [1.0; 3], 0.14 * a);
                        let fw = (x1 - x0) * if *muted { 0.0 } else { level.clamp(0.0, 1.0) };
                        if fw > 1.0 {
                            r.fill_rrect(x0, cy - 3.0, fw.max(6.0), 6.0, 3.0, accent, a);
                        }
                        r.text(&format!("{}", (level * 100.0).round() as i32), &r.f_sub, x1 + 10.0, cy - 10.0, 34.0, 20.0, sub, a);
                    }
                }
                Kind::Bat => {
                    if let Some((Toast::Battery { pct, charging, low }, _)) = &self.toast {
                        let cy = iy + h / 2.0;
                        let col: Rgb = if *low { [1.0, 0.35, 0.35] } else if *charging { [0.35, 0.9, 0.5] } else { txt };
                        r.stroke_rrect(ix + 18.0, cy - 7.0, 28.0, 14.0, 4.0, col, a, 1.5);
                        r.fill_rrect(ix + 47.5, cy - 3.0, 2.5, 6.0, 1.0, col, a);
                        r.fill_rrect(ix + 20.5, cy - 4.5, 23.0 * (*pct as f32 / 100.0).clamp(0.04, 1.0), 9.0, 2.0, col, a);
                        let label = if *low { format!("Battery low · {pct}%") } else if *charging { format!("Charging · {pct}%") } else { format!("On battery · {pct}%") };
                        r.text(&label, &r.f_title, ix + 62.0, cy - 11.0, w - 74.0, 22.0, txt, a);
                    }
                }
                Kind::Note => {
                    if let Some((Toast::Notify { title, body }, _)) = &self.toast {
                        r.fill_ellipse(ix + 28.0, iy + h / 2.0, 11.0, accent2, 0.30 * a);
                        r.fill_ellipse(ix + 28.0, iy + h / 2.0, 6.5, accent, a);
                        r.text(title, &r.f_title, ix + 52.0, iy + 14.0, w - 68.0, 20.0, txt, a);
                        r.text(body, &r.f_sub, ix + 52.0, iy + 36.0, w - 68.0, 20.0, sub, a);
                    }
                }
                Kind::Listen | Kind::Think => {
                    let cy = iy + h / 2.0;
                    let pulse = if matches!(kind, Kind::Listen) { 1.0 + 0.18 * (t * 5.0).sin() } else { 1.0 + 0.10 * (t * 3.0).sin() };
                    r.fill_ellipse(ix + 32.0, cy, 17.0 * pulse, accent2, 0.28 * a);
                    r.fill_ellipse(ix + 32.0, cy, 11.0 * pulse, accent, a);
                    let label = match &self.cl {
                        Cl::Listening(s) => s.clone(),
                        _ => "Thinking".to_string(),
                    };
                    r.text(&label, &r.f_title, ix + 58.0, cy - 11.0, w - 100.0, 22.0, txt, a);
                    if matches!(kind, Kind::Think) {
                        for i in 0..3 {
                            let ph = (t * 4.0 - i as f32 * 0.7).sin() * 0.5 + 0.5;
                            r.fill_ellipse(ix + w - 52.0 + i as f32 * 12.0, cy + 2.0 - ph * 3.0, 2.8, accent, a * (0.4 + 0.6 * ph));
                        }
                    }
                }
                Kind::Reply => {
                    let (text, err) = match &self.cl {
                        Cl::Reply(s, _) => (s.as_str(), false),
                        Cl::Error(s, _) => (s.as_str(), true),
                        _ => ("", false),
                    };
                    let oc: Rgb = if err { [1.0, 0.5, 0.45] } else { accent };
                    r.fill_ellipse(ix + 26.0, iy + 22.0, 8.0, oc, 0.30 * a);
                    r.fill_ellipse(ix + 26.0, iy + 22.0, 4.5, oc, a);
                    r.text(ai::NAME, &r.f_small, ix + 40.0, iy + 14.0, w - 60.0, 16.0, oc, a);
                    r.text(text, &r.f_body, ix + 20.0, iy + 38.0, w - 40.0, h - 42.0, txt, a);
                }
            }
            r.unclip();
        }
        r.end();
        let wpx = r.wpx;
        r.present(self.hwnd, self.mon.left + (self.mon.right - self.mon.left - wpx) / 2, self.mon.top);
    }

    fn draw_media_compact(&self, ix: f32, iy: f32, w: f32, h: f32, accent: Rgb, accent2: Rgb, txt: Rgb, a: f32, t: f32) {
        let Some(m) = &self.media else { return };
        let r = &self.r;
        let s = 26.0;
        self.draw_art(m, ix + 8.0, iy + (h - s) / 2.0, s, 7.0, accent, accent2, a);
        r.text(&m.title, &r.f_sub, ix + 42.0, iy + h / 2.0 - 9.5, w - 42.0 - 46.0, 19.0, txt, a);
        // equaliser
        let bx = ix + w - 34.0;
        for i in 0..4 {
            let hgt = if m.playing { 4.0 + 12.0 * (((t * (3.1 + i as f32 * 0.9) + i as f32 * 1.7).sin() * 0.5 + 0.5) * (0.6 + 0.4 * (t * 1.3 + i as f32).sin().abs())) } else { 4.0 };
            r.fill_rrect(bx + i as f32 * 6.0, iy + h / 2.0 - hgt / 2.0, 3.0, hgt, 1.5, if i % 2 == 0 { accent } else { accent2 }, a);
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

    pub fn ctrl_rects(ix: f32, iy: f32, iw: f32, ih: f32) -> [(f32, f32, f32, f32); 3] {
        let (x0, x1) = (ix + 100.0, ix + iw - 16.0);
        let cx = (x0 + x1) / 2.0;
        let cy = iy + ih - 24.0;
        [(cx - 66.0, cy - 17.0, 36.0, 34.0), (cx - 18.0, cy - 17.0, 36.0, 34.0), (cx + 30.0, cy - 17.0, 36.0, 34.0)]
    }

    fn draw_media_expanded(&self, ix: f32, iy: f32, w: f32, h: f32, accent: Rgb, accent2: Rgb, txt: Rgb, sub: Rgb, a: f32, t: f32) {
        let Some(m) = &self.media else { return };
        let r = &self.r;
        self.draw_art(m, ix + 16.0, iy + 16.0, 72.0, 14.0, accent, accent2, a);
        let tx = ix + 100.0;
        let tw = w - 116.0;
        r.text(&m.title, &r.f_title, tx, iy + 14.0, tw - 30.0, 21.0, txt, a);
        let who = if m.artist.is_empty() { friendly_app(&m.app) } else { m.artist.clone() };
        r.text(&who, &r.f_sub, tx, iy + 35.0, tw, 18.0, sub, a);
        if m.playing {
            for i in 0..3 {
                let hgt = 3.0 + 9.0 * ((t * (3.0 + i as f32) + i as f32 * 2.0).sin() * 0.5 + 0.5);
                r.fill_rrect(ix + w - 30.0 + i as f32 * 5.0, iy + 25.0 - hgt, 2.5, hgt, 1.2, accent, a);
            }
        }
        // progress
        let pos = if m.playing { m.pos + crate::clock::since(m.at).as_secs_f64() } else { m.pos };
        let pos = if m.dur > 0.0 { pos.min(m.dur) } else { pos };
        let (px0, px1) = (tx, ix + w - 16.0);
        r.fill_rrect(px0, iy + 62.0, px1 - px0, 4.0, 2.0, [1.0; 3], 0.16 * a);
        if m.dur > 0.0 {
            let f = (pos / m.dur).clamp(0.0, 1.0) as f32;
            r.fill_rrect(px0, iy + 62.0, ((px1 - px0) * f).max(4.0), 4.0, 2.0, accent, a);
            r.text(&fmt_time(pos), &r.f_small, px0, iy + 68.0, 60.0, 14.0, sub, a);
            r.text(&format!("-{}", fmt_time(m.dur - pos)), &r.f_small, px1 - 60.0, iy + 68.0, 60.0, 14.0, sub, a);
        }
        // controls
        let rc = Self::ctrl_rects(ix, iy, w, h);
        let glyphs = ['\u{E892}', if m.playing { '\u{E769}' } else { '\u{E768}' }, '\u{E893}'];
        for (i, (x, y, ww, hh)) in rc.iter().enumerate() {
            if i == 1 {
                r.fill_ellipse(x + ww / 2.0, y + hh / 2.0, 16.0, [1.0; 3], 0.92 * a);
                r.glyph(glyphs[i], *x, *y, *ww, *hh, 16.0, [0.04; 3], a);
            } else {
                r.glyph(glyphs[i], *x, *y, *ww, *hh, 16.0, txt, a);
            }
        }
    }

    // ---------- mouse ----------
    pub fn island_rect(&self) -> (f32, f32, f32, f32) {
        ((WIN_W - self.w.x) / 2.0, self.top(), self.w.x, self.h.x)
    }

    pub fn click(&mut self, px: i32, py: i32) {
        let (x, y) = (px as f32 / self.scale, py as f32 / self.scale);
        let (ix, iy, w, h) = self.island_rect();
        match self.last_kind {
            Kind::MediaX => {
                for (i, (rx, ry, rw, rh)) in Self::ctrl_rects(ix, iy, w, h).iter().enumerate() {
                    if x >= *rx && x <= rx + rw && y >= *ry && y <= ry + rh {
                        let _ = self.media_tx.send(match i {
                            0 => MediaCmd::Prev,
                            1 => MediaCmd::PlayPause,
                            _ => MediaCmd::Next,
                        });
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
