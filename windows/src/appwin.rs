//! The Dynamic Island app: a real window (opened from the Start menu / exe, the tray icon or
//! the island's menu) with iOS-style grouped settings, AI provider keys and plan usage.
//!
//! Everything is drawn with the same Direct2D renderer as the island, so it shares fonts,
//! colours and springs. Controls animate with critically damped springs (toggle knobs,
//! segmented selections, the sidebar highlight, page cross-fades, smooth scrolling). The only
//! native control is a borderless EDIT that appears over a text field while you type in it.
//! The window and its renderer are created on open and dropped on close, so the app costs
//! nothing while it's closed.
use crate::anim::{Preset, Spring};
use crate::config::{Rgb, Shape, THEMES};
use crate::ui::Renderer;
use crate::{ai, sys, usage};
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const PAGE_HOME: usize = 0;
pub const PAGE_ISLAND: usize = 1;
pub const PAGE_FEATURES: usize = 2;
pub const PAGE_LOOK: usize = 3;
pub const PAGE_TIMER: usize = 4;
pub const PAGE_AI: usize = 5;
pub const PAGE_USAGE: usize = 6;
pub const PAGE_KEYS: usize = 7;
pub const PAGE_ABOUT: usize = 8;
const PAGES: [(&str, char); 9] = [
    ("Home", '\u{E80F}'),
    ("Island", '\u{E7F4}'),
    ("Features", '\u{E71D}'),
    ("Appearance", '\u{E790}'),
    ("Timer", '\u{E916}'),
    ("AI assistant", '\u{E8BD}'),
    ("Usage", '\u{E9D2}'),
    ("Shortcuts", '\u{E765}'),
    ("About", '\u{E946}'),
];

/// Everything you can find with search: title, where it lives, extra keywords, page, and the
/// switch it controls (so results can be toggled right in the list).
struct Entry {
    title: &'static str,
    sub: &'static str,
    keys: &'static str,
    page: usize,
    tog: Option<Tog>,
}

const CATALOG: &[Entry] = &[
    Entry { title: "Turn Dynamic Island on or off", sub: "Home", keys: "enable disable start stop power master activate show", page: PAGE_HOME, tog: Some(Tog::Enabled) },
    Entry { title: "Shape: pill or notch", sub: "Island", keys: "pill notch shape flush top camera cutout", page: PAGE_ISLAND, tog: None },
    Entry { title: "Material: solid, glass or liquid glass", sub: "Island", keys: "liquid glass frosted blur translucent transparent material solid refraction", page: PAGE_ISLAND, tog: None },
    Entry { title: "Size", sub: "Island", keys: "size bigger smaller small medium large extra scale", page: PAGE_ISLAND, tog: None },
    Entry { title: "Hide until something plays or happens", sub: "Island › Behaviour", keys: "hide idle hidden auto appear invisible", page: PAGE_ISLAND, tog: Some(Tog::Idle) },
    Entry { title: "Hide in fullscreen games", sub: "Island › Behaviour", keys: "game fullscreen hide", page: PAGE_ISLAND, tog: Some(Tog::Games) },
    Entry { title: "Reduce motion", sub: "Island › Behaviour", keys: "animation motion accessibility bounce", page: PAGE_ISLAND, tog: Some(Tog::Reduce) },
    Entry { title: "Media controls", sub: "Features", keys: "music spotify youtube video play pause skip next previous now playing song", page: PAGE_FEATURES, tog: Some(Tog::FMedia) },
    Entry { title: "Notifications", sub: "Features", keys: "notify toast message alert script", page: PAGE_FEATURES, tog: Some(Tog::FNotify) },
    Entry { title: "Volume indicator", sub: "Features", keys: "volume sound mute speaker audio hud", page: PAGE_FEATURES, tog: Some(Tog::FVolume) },
    Entry { title: "Battery alerts", sub: "Features", keys: "battery charging power low laptop", page: PAGE_FEATURES, tog: Some(Tog::FBattery) },
    Entry { title: "Assistant on the island", sub: "Features", keys: "ai claude ask chat hotkey ctrl alt space", page: PAGE_FEATURES, tog: Some(Tog::FAssistant) },
    Entry { title: "Timer on the island", sub: "Features", keys: "timer countdown clock focus pomodoro", page: PAGE_FEATURES, tog: Some(Tog::FTimer) },
    Entry { title: "Colour themes", sub: "Appearance", keys: "theme colour color aurora sunset ocean mint rose graphite classic custom accent", page: PAGE_LOOK, tog: None },
    Entry { title: "Tint with album art / video thumbnail", sub: "Appearance › Display", keys: "tint album art dynamic accent colour", page: PAGE_LOOK, tog: Some(Tog::Tint) },
    Entry { title: "OLED mode", sub: "Appearance › Display", keys: "oled black burn-in amoled dark", page: PAGE_LOOK, tog: Some(Tog::Oled) },
    Entry { title: "Start a timer", sub: "Timer", keys: "timer countdown minutes focus pomodoro alarm", page: PAGE_TIMER, tog: None },
    Entry { title: "AI provider", sub: "AI assistant", keys: "provider anthropic claude openai gpt openrouter gemini google groq mistral xai grok deepseek", page: PAGE_AI, tog: None },
    Entry { title: "API key", sub: "AI assistant", keys: "api key token secret sk- add paste", page: PAGE_AI, tog: None },
    Entry { title: "Model", sub: "AI assistant", keys: "model opus sonnet haiku gpt gemini llama", page: PAGE_AI, tog: None },
    Entry { title: "Listen for “Hey Claude”", sub: "AI assistant › Voice", keys: "voice wake word hey claude microphone speech", page: PAGE_AI, tog: Some(Tog::Voice) },
    Entry { title: "Speak replies aloud", sub: "AI assistant › Voice", keys: "speak tts read aloud voice", page: PAGE_AI, tog: Some(Tog::Speak) },
    Entry { title: "Claude Code & Codex usage limits", sub: "Usage", keys: "usage limit rate claude code codex plan weekly 5-hour quota", page: PAGE_USAGE, tog: Some(Tog::Usage) },
    Entry { title: "Keyboard shortcuts", sub: "Shortcuts", keys: "shortcut hotkey keyboard ctrl alt space command line notify", page: PAGE_KEYS, tog: None },
    Entry { title: "Start with Windows", sub: "About", keys: "startup autostart boot login windows", page: PAGE_ABOUT, tog: Some(Tog::Autostart) },
    Entry { title: "Open this window when the app starts", sub: "About", keys: "launch open window app", page: PAGE_ABOUT, tog: Some(Tog::OpenOnLaunch) },
    Entry { title: "Open settings file", sub: "About", keys: "config json file advanced custom", page: PAGE_ABOUT, tog: None },
    Entry { title: "Quit Dynamic Island", sub: "About", keys: "quit exit close", page: PAGE_ABOUT, tog: None },
];

/// Home screen tiles: name, blurb, icon, colour, page, and the switch shown on the tile.
struct Tile {
    name: &'static str,
    blurb: &'static str,
    icon: char,
    color: Rgb,
    page: usize,
    tog: Option<Tog>,
}

const TILES: &[Tile] = &[
    Tile { name: "Media controls", blurb: "Now playing, play, pause and skip, right at the top.", icon: '\u{E768}', color: [1.0, 0.24, 0.62], page: PAGE_FEATURES, tog: Some(Tog::FMedia) },
    Tile { name: "Notifications", blurb: "Messages from apps and scripts glide in.", icon: '\u{EA8F}', color: [1.0, 0.80, 0.35], page: PAGE_FEATURES, tog: Some(Tog::FNotify) },
    Tile { name: "Volume", blurb: "A smooth volume bar whenever you change it.", icon: '\u{E767}', color: [0.20, 0.86, 1.0], page: PAGE_FEATURES, tog: Some(Tog::FVolume) },
    Tile { name: "Battery", blurb: "Charging and low-battery alerts.", icon: '\u{E83F}', color: [0.55, 1.0, 0.45], page: PAGE_FEATURES, tog: Some(Tog::FBattery) },
    Tile { name: "AI assistant", blurb: "Ask Claude, GPT, Gemini and more from the island.", icon: '\u{E8BD}', color: [0.56, 0.32, 1.0], page: PAGE_AI, tog: Some(Tog::FAssistant) },
    Tile { name: "Timer", blurb: "Countdowns and focus sessions with a live ring.", icon: '\u{E916}', color: [1.0, 0.62, 0.2], page: PAGE_TIMER, tog: Some(Tog::FTimer) },
    Tile { name: "Liquid glass", blurb: "Real refraction of whatever is behind the island.", icon: '\u{E771}', color: [0.6, 0.9, 1.0], page: PAGE_ISLAND, tog: None },
    Tile { name: "Themes", blurb: "Seven colour themes, OLED black and album tint.", icon: '\u{E790}', color: [1.0, 0.45, 0.8], page: PAGE_LOOK, tog: None },
    Tile { name: "Usage limits", blurb: "Claude Code and Codex limits at a glance.", icon: '\u{E9D2}', color: [0.3, 0.7, 1.0], page: PAGE_USAGE, tog: Some(Tog::Usage) },
];

const TIMER_PRESETS: [u32; 8] = [1, 3, 5, 10, 15, 25, 45, 60];

fn matches(e: &Entry, q: &str) -> bool {
    let hay = format!("{} {} {}", e.title, e.sub, e.keys).to_lowercase();
    q.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

const WM_USAGE: u32 = WM_APP + 40;
const WM_MODELS: u32 = WM_APP + 41;
const T_AMBIENT: usize = 7;

// Neon night palette
const BG: Rgb = [0.025, 0.018, 0.05];
const CARD: Rgb = [0.075, 0.06, 0.13];
const FIELD: Rgb = [0.13, 0.10, 0.21];
const SEP: Rgb = [0.3, 0.26, 0.4];
const TEXT: Rgb = [0.98, 0.96, 1.0];
const SUB: Rgb = [0.70, 0.66, 0.80];
const PINK: Rgb = [1.0, 0.24, 0.62];
const VIOLET: Rgb = [0.56, 0.32, 1.0];
const CYAN: Rgb = [0.20, 0.86, 1.0];
const LIME: Rgb = [0.55, 1.0, 0.45];
const BLUE: Rgb = VIOLET;
const GREEN: Rgb = LIME;
const RED: Rgb = [1.0, 0.32, 0.38];
const ORANGE: Rgb = [1.0, 0.62, 0.2];

const SIDEBAR: f32 = 236.0;
const ROW: f32 = 54.0;
/// iOS-like, critically damped UI motion.
const UI: Preset = Preset::new(0.30, 1.0);
const QUICK: Preset = Preset::new(0.20, 1.0);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tog {
    Enabled,
    FMedia,
    FNotify,
    FVolume,
    FBattery,
    FAssistant,
    FTimer,
    Idle,
    Oled,
    Reduce,
    Games,
    Tint,
    Voice,
    Speak,
    Usage,
    Autostart,
    OpenOnLaunch,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hit {
    Nav(usize),
    Tog(Tog),
    Seg(u8, u8),
    Theme(u8),
    Provider(u8),
    KeyField,
    ModelField,
    TestKey,
    RemoveKey,
    Model(u16),
    Refresh,
    OpenCfg,
    Quit,
    Search,
    ClearSearch,
    Result(u16),
    Tile(u8),
    Quick(u8),
    TimerPreset(u8),
    TimerField,
    TimerCancel,
    TurnOn,
}

/// Times New Roman throughout (with Georgia as a fallback if it's missing).
struct Fonts {
    hero: IDWriteTextFormat,
    large: IDWriteTextFormat,
    big: IDWriteTextFormat,
    h2: IDWriteTextFormat,
    title: IDWriteTextFormat,
    sub: IDWriteTextFormat,
    head: IDWriteTextFormat,
    small: IDWriteTextFormat,
    wrap: IDWriteTextFormat,
    num: IDWriteTextFormat,
}

impl Fonts {
    fn new(dw: &IDWriteFactory) -> Option<Fonts> {
        let fam = {
            let mut coll = None;
            unsafe {
                let _ = dw.GetSystemFontCollection(&mut coll, false);
            }
            let mut found = false;
            if let Some(c) = coll {
                let mut idx = 0u32;
                let mut ex = windows::core::BOOL(0);
                unsafe {
                    let _ = c.FindFamilyName(w!("Times New Roman"), &mut idx, &mut ex);
                }
                found = ex.as_bool();
            }
            if found { w!("Times New Roman") } else { w!("Georgia") }
        };
        let mk = |size: f32, weight: DWRITE_FONT_WEIGHT, style: DWRITE_FONT_STYLE, wrap: bool| -> Option<IDWriteTextFormat> {
            unsafe {
                let f = dw.CreateTextFormat(fam, None, weight, style, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us")).ok()?;
                let _ = f.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
                if !wrap {
                    if let Ok(sign) = dw.CreateEllipsisTrimmingSign(&f) {
                        let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                        let _ = f.SetTrimming(&t, Some(&sign));
                    }
                }
                Some(f)
            }
        };
        let n = DWRITE_FONT_STYLE_NORMAL;
        let it = DWRITE_FONT_STYLE_ITALIC;
        Some(Fonts {
            hero: mk(46.0, DWRITE_FONT_WEIGHT_BOLD, it, false)?,
            large: mk(40.0, DWRITE_FONT_WEIGHT_BOLD, it, false)?,
            big: mk(22.0, DWRITE_FONT_WEIGHT_BOLD, it, false)?,
            h2: mk(24.0, DWRITE_FONT_WEIGHT_BOLD, n, false)?,
            title: mk(17.5, DWRITE_FONT_WEIGHT_NORMAL, n, false)?,
            sub: mk(15.0, DWRITE_FONT_WEIGHT_NORMAL, n, false)?,
            head: mk(14.0, DWRITE_FONT_WEIGHT_BOLD, it, false)?,
            small: mk(13.0, DWRITE_FONT_WEIGHT_NORMAL, n, false)?,
            wrap: mk(14.5, DWRITE_FONT_WEIGHT_NORMAL, n, true)?,
            num: mk(84.0, DWRITE_FONT_WEIGHT_BOLD, n, false)?,
        })
    }
}

pub struct AppWin {
    pub hwnd: HWND,
    r: Renderer,
    scale: f32,
    w: f32,
    h: f32,
    page: usize,
    page_s: Spring,
    nav_s: Spring,
    hits: Vec<([f32; 4], Hit)>,
    hover: Option<Hit>,
    hovers: HashMap<Hit, Spring>,
    t0: std::time::Instant,
    f: Fonts,
    pressed: Option<Hit>,
    togs: HashMap<Tog, Spring>,
    segs: HashMap<u8, Spring>,
    scroll: Spring,
    content_h: f32,
    edit: HWND,
    edit_field: Option<Hit>,
    edit_font: HFONT,
    edit_brush: HBRUSH,
    status: Option<(String, bool)>,
    models: Vec<String>,
    testing: bool,
    usage: Option<usage::Report>,
    usage_at: Option<std::time::Instant>,
    usage_loading: bool,
    pub animating: bool,
    last: std::time::Instant,
    /// --capture: no window, render offscreen.
    offscreen: bool,
    query: String,
}

static mut WIN: *mut AppWin = std::ptr::null_mut();

pub fn get() -> Option<&'static mut AppWin> {
    unsafe { WIN.as_mut() }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Show the app (creating it if needed) and optionally jump to a page.
pub fn open(page: Option<usize>) {
    unsafe {
        if let Some(a) = get() {
            if let Some(p) = page {
                a.go(p);
            }
            if IsIconic(a.hwnd).as_bool() {
                let _ = ShowWindow(a.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(a.hwnd);
            return;
        }
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: hinst.into(),
            lpszClassName: w!("DynamicIslandApp"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::app().map(|a| a.icon).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let (mon, dpi) = crate::app::monitor_info(None);
        let (w, h) = ((900.0 * dpi) as i32, (640.0 * dpi) as i32);
        let x = mon.left + ((mon.right - mon.left) - w) / 2;
        let y = mon.top + ((mon.bottom - mon.top) - h) / 2;
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("DynamicIslandApp"),
            w!("Dynamic Island"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            x, y, w, h,
            None, None, Some(hinst.into()), None,
        ) else {
            return;
        };
        // Dark title bar that matches the window, rounded corners (Windows 11).
        let on: i32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(20), &on as *const _ as *const c_void, 4);
        let cap: u32 = 0x0000_0000;
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(35), &cap as *const _ as *const c_void, 4);
        let round: i32 = 2;
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(33), &round as *const _ as *const c_void, 4);
        let Some(mut aw) = AppWin::new(hwnd, false) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        if let Some(p) = page {
            aw.page = p;
        }
        WIN = Box::into_raw(Box::new(aw));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if let Some(a) = get() {
            a.on_page_shown();
            a.paint();
        }
    }
}

/// Called from the main loop while something in the app is moving.
pub fn tick() {
    if let Some(a) = get() {
        if a.animating {
            a.paint();
        }
    }
}

/// Enter/Escape in the text field.
pub fn pretranslate(m: &MSG) -> bool {
    let Some(a) = get() else { return false };
    if a.edit.is_invalid() || m.hwnd != a.edit || m.message != WM_KEYDOWN {
        return false;
    }
    if m.wParam.0 == VK_RETURN.0 as usize {
        a.end_edit(true);
        return true;
    }
    if m.wParam.0 == VK_ESCAPE.0 as usize {
        if a.edit_field == Some(Hit::Search) {
            a.query.clear();
        }
        a.end_edit(false);
        a.paint();
        return true;
    }
    false
}

impl AppWin {
    fn new(hwnd: HWND, offscreen: bool) -> Option<AppWin> {
        let (scale, w, h) = if offscreen {
            (1.0, 900.0, 640.0)
        } else {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rc);
            }
            (dpi, (rc.right as f32 / dpi).max(200.0), (rc.bottom as f32 / dpi).max(200.0))
        };
        let r = Renderer::new(w, h, scale, false).ok()?;
        let f = Fonts::new(&r.dw)?;
        let page = 0;
        Some(AppWin {
            hwnd,
            r,
            scale,
            w,
            h,
            page,
            page_s: Spring::with(1.0, UI),
            nav_s: Spring::with(page as f32, UI),
            hits: Vec::new(),
            hover: None,
            hovers: HashMap::new(),
            t0: std::time::Instant::now(),
            f,
            pressed: None,
            togs: HashMap::new(),
            segs: HashMap::new(),
            scroll: Spring::with(0.0, Preset::new(0.24, 1.0)),
            content_h: 0.0,
            edit: HWND::default(),
            edit_field: None,
            edit_font: HFONT::default(),
            edit_brush: HBRUSH::default(),
            status: None,
            models: Vec::new(),
            testing: false,
            usage: None,
            usage_at: None,
            usage_loading: false,
            animating: true,
            last: std::time::Instant::now(),
            offscreen,
            query: String::new(),
        })
    }

    fn go(&mut self, p: usize) {
        if !self.query.is_empty() {
            self.end_edit(false);
            self.query.clear();
            self.page = usize::MAX;
        }
        if p == self.page {
            return;
        }
        self.end_edit(true);
        self.page = p;
        self.page_s.snap(0.0);
        self.page_s.set(1.0);
        self.nav_s.set(p as f32);
        self.scroll.snap(0.0);
        self.status = None;
        self.on_page_shown();
        self.animating = true;
    }

    fn on_page_shown(&mut self) {
        if self.page == PAGE_USAGE && !self.offscreen {
            self.refresh_usage(false);
        }
    }

    fn refresh_usage(&mut self, force: bool) {
        let Some(a) = crate::app() else { return };
        if !a.cfg.usage || self.usage_loading {
            return;
        }
        if !force && self.usage_at.map_or(false, |t| t.elapsed().as_secs() < 60) {
            return;
        }
        self.usage_loading = true;
        usage::fetch(self.hwnd.0 as usize, WM_USAGE);
    }

    fn resize(&mut self) {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0;
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        if rc.right <= 0 || rc.bottom <= 0 {
            return;
        }
        let (w, h) = (rc.right as f32 / dpi, rc.bottom as f32 / dpi);
        if (w - self.w).abs() < 0.5 && (h - self.h).abs() < 0.5 && (dpi - self.scale).abs() < 0.01 {
            return;
        }
        if let Ok(r) = Renderer::new(w, h, dpi, false) {
            self.r = r;
            self.scale = dpi;
            self.w = w;
            self.h = h;
            self.end_edit(true);
            self.paint();
        }
    }

    // ---------- springs ----------
    fn tog_spring(&mut self, t: Tog, on: bool) -> f32 {
        let v = if on { 1.0 } else { 0.0 };
        let s = self.togs.entry(t).or_insert_with(|| Spring::with(v, Preset::new(0.26, 1.0)));
        if s.target != v {
            s.set(v);
        }
        s.x
    }

    fn seg_spring(&mut self, id: u8, sel: usize) -> f32 {
        let v = sel as f32;
        let s = self.segs.entry(id).or_insert_with(|| Spring::with(v, Preset::new(0.30, 1.0)));
        if s.target != v {
            s.set(v);
        }
        s.x
    }

    fn step(&mut self) -> bool {
        let now = std::time::Instant::now();
        let dt = if self.offscreen { 1.0 } else { now.duration_since(self.last).as_secs_f32().clamp(0.0, 1.0 / 30.0) };
        self.last = now;
        let mut moving = false;
        // Hover glows fade in and out on their own springs.
        for (id, s) in self.hovers.iter_mut() {
            let want = if self.hover == Some(*id) { 1.0 } else { 0.0 };
            if s.target != want {
                s.set(want);
            }
        }
        self.hovers.retain(|id, s| self.hover == Some(*id) || !s.settled_eps(0.002) || s.x > 0.002);
        for s in self.hovers.values_mut() {
            if self.offscreen {
                s.finish();
            } else {
                s.step(dt);
            }
            moving |= !s.settled_eps(0.002);
        }
        for s in [&mut self.page_s, &mut self.nav_s, &mut self.scroll] {
            if self.offscreen {
                s.finish();
            } else {
                s.step(dt);
            }
            moving |= !s.settled_eps(0.002);
        }
        for s in self.togs.values_mut().chain(self.segs.values_mut()) {
            if self.offscreen {
                s.finish();
            } else {
                s.step(dt);
            }
            moving |= !s.settled_eps(0.002);
        }
        moving || self.testing || self.usage_loading
    }

    // ---------- drawing ----------
    pub fn paint(&mut self) {
        let moving = self.step();
        self.hits.clear();
        let full = RECT { left: 0, top: 0, right: self.r.wpx, bottom: self.r.hpx };
        self.r.begin(full);
        self.draw();
        self.r.end();
        self.animating = moving || !self.step_settled();
        if !self.offscreen {
            unsafe {
                let dc = GetDC(Some(self.hwnd));
                self.r.blit(dc);
                ReleaseDC(Some(self.hwnd), dc);
            }
        }
    }

    fn step_settled(&self) -> bool {
        self.togs.values().chain(self.segs.values()).chain(self.hovers.values()).all(|s| s.settled_eps(0.002))
            && [&self.page_s, &self.nav_s, &self.scroll].iter().all(|s| s.settled_eps(0.002))
    }

    fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, id: Hit) {
        self.hits.push(([x, y, w, h], id));
    }

    /// 0..1 hover glow for an element (fades in and out), a little more while pressed.
    fn hover_amt(&self, id: Hit) -> f32 {
        let v = self.hovers.get(&id).map_or(0.0, |s| s.x.clamp(0.0, 1.0));
        if self.pressed == Some(id) {
            v * 1.4
        } else {
            v
        }
    }

    /// Seconds since the window opened (drives the ambient colour drift).
    fn t(&self) -> f32 {
        if self.offscreen {
            2.0
        } else {
            self.t0.elapsed().as_secs_f32()
        }
    }

    /// The neon gradient, slowly cycling.
    fn neon(&self) -> [(f32, Rgb, f32); 3] {
        let k = (self.t() * 0.35).sin() * 0.5 + 0.5;
        [(0.0, lerp(PINK, VIOLET, k * 0.5), 1.0), (0.5, VIOLET, 1.0), (1.0, lerp(CYAN, PINK, k * 0.35), 1.0)]
    }

    fn draw(&mut self) {
        let (w, h) = (self.w, self.h);
        let t = self.t();
        // Ambient: three big colour fields drifting slowly behind everything.
        let blobs = [
            (w * (0.22 + 0.07 * (t * 0.13).sin()), h * (0.18 + 0.08 * (t * 0.17).cos()), w * 0.55, PINK, 0.42),
            (w * (0.86 + 0.06 * (t * 0.11).cos()), h * (0.88 + 0.07 * (t * 0.15).sin()), w * 0.60, CYAN, 0.36),
            (w * (0.58 + 0.10 * (t * 0.09).sin()), h * (0.45 + 0.10 * (t * 0.12).sin()), w * 0.45, VIOLET, 0.38),
        ];
        self.r.ambient(w, h, BG, &blobs);
        self.draw_sidebar();
        // Page: cross-fade with a short slide in from the right.
        let p = self.page_s.x.clamp(0.0, 1.0);
        let x0 = SIDEBAR + 44.0 + (1.0 - p) * 28.0;
        let cw = (w - SIDEBAR - 88.0).clamp(300.0, 760.0);
        self.r.clip(SIDEBAR, 0.0, w - SIDEBAR, h);
        let faded = p < 0.999;
        if faded {
            self.r.push_opacity(p * p);
        }
        let y0 = 36.0 - self.scroll.x;
        let end = if !self.query.trim().is_empty() {
            self.page_results(x0, y0, cw)
        } else {
            match self.page {
                PAGE_HOME => self.page_home(x0, y0, cw),
                PAGE_ISLAND => self.page_island(x0, y0, cw),
                PAGE_FEATURES => self.page_features(x0, y0, cw),
                PAGE_LOOK => self.page_look(x0, y0, cw),
                PAGE_TIMER => self.page_timer(x0, y0, cw),
                PAGE_AI => self.page_ai(x0, y0, cw),
                PAGE_USAGE => self.page_usage(x0, y0, cw),
                PAGE_KEYS => self.page_keys(x0, y0, cw),
                _ => self.page_about(x0, y0, cw),
            }
        };
        self.content_h = end - y0 + 48.0;
        if faded {
            self.r.pop_opacity();
        }
        let over = self.content_h - h;
        if over > 1.0 {
            let th = (h * h / self.content_h).max(40.0);
            let ty = (self.scroll.x / over).clamp(0.0, 1.0) * (h - th - 12.0) + 6.0;
            let g = self.neon();
            self.r.fill_rrect_grad(w - 7.0, ty, 3.5, th, 1.75, &g, (0.0, ty), (0.0, ty + th));
        }
        self.r.unclip();
    }

    fn draw_sidebar(&mut self) {
        let h = self.h;
        let g = self.neon();
        let r = &self.r;
        r.fill_rrect(0.0, 0.0, SIDEBAR, h, 0.0, [0.02, 0.015, 0.045], 0.62);
        r.fill_rrect_grad(SIDEBAR - 1.0, 0.0, 1.0, h, 0.0, &[(0.0, PINK, 0.5), (0.5, VIOLET, 0.25), (1.0, CYAN, 0.5)], (0.0, 0.0), (0.0, h));
        // Brand.
        r.glow(40.0, 36.0, 34.0, 18.0, PINK, 0.35);
        r.fill_rrect(22.0, 30.0, 36.0, 13.0, 6.5, [0.0; 3], 1.0);
        r.stroke_rrect_grad(22.0, 30.0, 36.0, 13.0, 6.5, &g, (22.0, 0.0), (58.0, 0.0), 1.2);
        r.text_grad("Dynamic Island", &self.f.big, 68.0, 22.0, SIDEBAR - 72.0, 30.0, &g, 140.0);
        // Search.
        let (sx, sy, sw, sh) = (14.0, 66.0, SIDEBAR - 28.0, 36.0);
        let hv = self.hover_amt(Hit::Search).max(if self.edit_field == Some(Hit::Search) { 1.0 } else { 0.0 });
        r.fill_rrect(sx, sy, sw, sh, 18.0, FIELD, 0.85);
        r.stroke_rrect_grad(sx, sy, sw, sh, 18.0, &[(0.0, PINK, 0.25 + 0.6 * hv), (1.0, CYAN, 0.25 + 0.6 * hv)], (sx, 0.0), (sx + sw, 0.0), 1.0);
        r.glyph('\u{E721}', sx + 6.0, sy + 4.0, 28.0, 28.0, 13.0, lerp(SUB, TEXT, hv), 1.0);
        if self.edit_field != Some(Hit::Search) {
            let (txt, c) = if self.query.is_empty() { ("Search everything…", SUB) } else { (self.query.as_str(), TEXT) };
            r.text(txt, &self.f.sub, sx + 34.0, sy + 8.0, sw - 62.0, 20.0, c, 1.0);
        }
        self.hit(sx, sy, sw, sh, Hit::Search);
        if !self.query.is_empty() {
            self.r.glyph('\u{E711}', sx + sw - 32.0, sy + 4.0, 28.0, 28.0, 10.0, SUB, 1.0);
            self.hit(sx + sw - 32.0, sy, 32.0, sh, Hit::ClearSearch);
        }
        // Navigation with a glowing gradient indicator that glides between items.
        let top = 120.0;
        let step = 40.0;
        let searching = !self.query.trim().is_empty();
        if !searching {
            let sel_y = top + self.nav_s.x * step;
            let r = &self.r;
            r.glow(SIDEBAR / 2.0, sel_y + 18.0, SIDEBAR * 0.55, 30.0, VIOLET, 0.35);
            r.fill_rrect_grad(14.0, sel_y, SIDEBAR - 28.0, 36.0, 12.0, &[(0.0, PINK, 0.9), (1.0, VIOLET, 0.75)], (14.0, 0.0), (SIDEBAR - 14.0, 0.0));
            r.stroke_rrect(14.0, sel_y, SIDEBAR - 28.0, 36.0, 12.0, TEXT, 0.25, 1.0);
        }
        for (i, (name, icon)) in PAGES.iter().enumerate() {
            let y = top + i as f32 * step;
            let hv = self.hover_amt(Hit::Nav(i));
            let on = if searching { 0.0 } else { (1.0 - (self.nav_s.x - i as f32).abs()).clamp(0.0, 1.0) };
            let r = &self.r;
            if hv > 0.0 {
                r.fill_rrect(14.0, y, SIDEBAR - 28.0, 36.0, 12.0, TEXT, 0.07 * hv * (1.0 - on));
            }
            let c = lerp(lerp(SUB, TEXT, hv), TEXT, on);
            let dx = 3.0 * hv * (1.0 - on);
            r.glyph(*icon, 24.0 + dx, y + 4.0, 28.0, 28.0, 15.0, c, 1.0);
            r.text(name, &self.f.title, 58.0 + dx, y + 7.0, SIDEBAR - 72.0, 24.0, c, 1.0);
            self.hit(14.0, y, SIDEBAR - 28.0, 36.0, Hit::Nav(i));
        }
        let on = self.cfg().map_or(false, |c| c.enabled);
        let r = &self.r;
        let (dot, label) = if on { (LIME, "Island is on") } else { ([0.55, 0.5, 0.6], "Island is off") };
        r.glow(30.0, h - 30.0, 14.0, 14.0, dot, if on { 0.6 } else { 0.0 });
        r.fill_ellipse(30.0, h - 30.0, 4.0, dot, 1.0);
        r.text(label, &self.f.small, 42.0, h - 39.0, SIDEBAR - 60.0, 18.0, SUB, 1.0);
    }

    fn title(&self, s: &str, x: f32, y: f32) -> f32 {
        let g = self.neon();
        self.r.text_grad(s, &self.f.large, x, y, 700.0, 50.0, &g, self.r.text_width(s, &self.f.large).max(120.0));
        y + 62.0
    }

    fn header(&self, s: &str, x: f32, y: f32) -> f32 {
        self.r.text(s, &self.f.head, x + 4.0, y, 600.0, 22.0, lerp(SUB, TEXT, 0.35), 1.0);
        y + 28.0
    }

    fn footer(&self, s: &str, x: f32, y: f32, w: f32) -> f32 {
        let hgt = self.r.measure(s, &self.f.wrap, w - 12.0);
        self.r.text(s, &self.f.wrap, x + 6.0, y + 8.0, w - 12.0, hgt + 4.0, SUB, 1.0);
        y + hgt + 16.0
    }

    /// Frosted neon card: dark glass, a gradient hairline border, and a glow when hovered.
    fn card(&self, x: f32, y: f32, w: f32, h: f32) {
        self.card_hv(x, y, w, h, 0.0);
    }

    fn card_hv(&self, x: f32, y: f32, w: f32, h: f32, hv: f32) {
        let r = &self.r;
        if hv > 0.01 {
            r.glow(x + w / 2.0, y + h / 2.0, w * 0.62, h * 0.9 + 30.0, VIOLET, 0.22 * hv);
        }
        r.fill_rrect(x, y, w, h, 16.0, CARD, 0.70);
        r.fill_rrect_grad(x, y, w, h * 0.5, 16.0, &[(0.0, TEXT, 0.035 + 0.03 * hv), (1.0, TEXT, 0.0)], (0.0, y), (0.0, y + h * 0.5));
        let a = 0.22 + 0.55 * hv;
        r.stroke_rrect_grad(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 15.5, &[(0.0, PINK, a), (0.5, VIOLET, a * 0.6), (1.0, CYAN, a)], (x, y), (x + w, y + h), 1.0);
    }

    fn sep(&self, x: f32, y: f32, w: f32) {
        self.r.fill_rrect_grad(x + 18.0, y, w - 36.0, 0.7, 0.0, &[(0.0, TEXT, 0.0), (0.5, TEXT, 0.12), (1.0, TEXT, 0.0)], (x, 0.0), (x + w, 0.0));
    }

    fn toggle_row(&mut self, x: f32, y: f32, w: f32, label: &str, t: Tog, on: bool, last: bool) {
        let k = self.tog_spring(t, on);
        let hv = self.hover_amt(Hit::Tog(t));
        let r = &self.r;
        if hv > 0.0 {
            r.fill_rrect_grad(x + 4.0, y + 3.0, w - 8.0, ROW - 6.0, 12.0, &[(0.0, PINK, 0.10 * hv), (1.0, CYAN, 0.0)], (x, 0.0), (x + w, 0.0));
        }
        r.text(label, &self.f.title, x + 20.0 + 3.0 * hv, y + 14.0, w - 110.0, 24.0, TEXT, 1.0);
        self.switch(x + w - 70.0, y + (ROW - 30.0) / 2.0, k, hv);
        if !last {
            self.sep(x, y + ROW - 0.6, w);
        }
        self.hit(x, y, w, ROW, Hit::Tog(t));
    }

    /// Neon switch: the track fills with the gradient and glows; the knob glides and squashes.
    fn switch(&self, tx: f32, ty: f32, k: f32, hv: f32) {
        let r = &self.r;
        let (tw, th) = (52.0, 30.0);
        let kk = k.clamp(0.0, 1.0);
        if kk > 0.01 {
            r.glow(tx + tw / 2.0, ty + th / 2.0, tw * 0.9, th * 1.1, PINK, 0.45 * kk);
        }
        r.fill_rrect(tx, ty, tw, th, th / 2.0, FIELD, 1.0);
        r.stroke_rrect(tx, ty, tw, th, th / 2.0, TEXT, 0.12 + 0.1 * hv, 1.0);
        if kk > 0.01 {
            r.fill_rrect_grad(tx, ty, tw, th, th / 2.0, &[(0.0, PINK, kk), (1.0, VIOLET, kk)], (tx, 0.0), (tx + tw, 0.0));
        }
        let stretch = (1.0 - (2.0 * k - 1.0).abs()).clamp(0.0, 1.0) * 7.0;
        let kw = th - 6.0 + stretch;
        let kx = tx + 3.0 + (tw - 6.0 - kw) * kk;
        r.fill_rrect(kx, ty + 4.5, kw, th - 6.0, (th - 6.0) / 2.0, [0.0; 3], 0.3);
        r.fill_rrect(kx, ty + 3.0, kw, th - 6.0, (th - 6.0) / 2.0, TEXT, 1.0);
    }

    fn segmented(&mut self, x: f32, y: f32, w: f32, id: u8, labels: &[&str], sel: usize) {
        let s = self.seg_spring(id, sel);
        let n = labels.len() as f32;
        let h = 42.0;
        let sw = (w - 8.0) / n;
        let r = &self.r;
        r.fill_rrect(x, y, w, h, 21.0, CARD, 0.75);
        r.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 20.5, TEXT, 0.10, 1.0);
        let sx = x + 4.0 + s * sw;
        r.glow(sx + sw / 2.0, y + h / 2.0, sw * 0.7, h, PINK, 0.35);
        r.fill_rrect_grad(sx, y + 4.0, sw, h - 8.0, 17.0, &[(0.0, PINK, 1.0), (1.0, VIOLET, 1.0)], (sx, 0.0), (sx + sw, 0.0));
        r.fill_rrect_grad(sx, y + 4.0, sw, (h - 8.0) / 2.0, 17.0, &[(0.0, TEXT, 0.22), (1.0, TEXT, 0.0)], (0.0, y + 4.0), (0.0, y + h / 2.0));
        for (i, l) in labels.iter().enumerate() {
            let cx = x + 4.0 + i as f32 * sw;
            let hv = self.hover_amt(Hit::Seg(id, i as u8));
            let tw = r.text_width(l, &self.f.sub);
            let on = (1.0 - (s - i as f32).abs()).clamp(0.0, 1.0);
            r.text(l, &self.f.sub, cx + (sw - tw) / 2.0, y + 11.0, tw + 2.0, 20.0, lerp(lerp(SUB, TEXT, hv), TEXT, on), 1.0);
        }
        for i in 0..labels.len() {
            self.hit(x + 4.0 + i as f32 * sw, y, sw, h, Hit::Seg(id, i as u8));
        }
    }

    /// kind: 0 = primary (gradient), 1 = secondary (glass), 2 = danger.
    fn button(&mut self, x: f32, y: f32, label: &str, id: Hit, kind: u8) -> f32 {
        let r = &self.r;
        let tw = r.text_width(label, &self.f.title);
        let (w, h) = (tw + 36.0, 40.0);
        let hv = self.hover_amt(id);
        let lift = 2.0 * hv;
        let y = y - lift;
        match kind {
            0 => {
                r.glow(x + w / 2.0, y + h / 2.0 + 4.0, w * 0.75, h * 1.2, PINK, 0.30 + 0.35 * hv);
                r.fill_rrect_grad(x, y, w, h, 20.0, &[(0.0, PINK, 1.0), (1.0, VIOLET, 1.0)], (x, 0.0), (x + w, 0.0));
                r.fill_rrect_grad(x, y, w, h / 2.0, 20.0, &[(0.0, TEXT, 0.25 + 0.1 * hv), (1.0, TEXT, 0.0)], (0.0, y), (0.0, y + h / 2.0));
            }
            1 => {
                r.fill_rrect(x, y, w, h, 20.0, CARD, 0.85);
                r.stroke_rrect_grad(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 19.5, &[(0.0, PINK, 0.4 + 0.5 * hv), (1.0, CYAN, 0.4 + 0.5 * hv)], (x, 0.0), (x + w, 0.0), 1.2);
            }
            _ => {
                r.fill_rrect(x, y, w, h, 20.0, RED, 0.10 + 0.12 * hv);
                r.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 19.5, RED, 0.6, 1.2);
            }
        }
        if self.pressed == Some(id) {
            r.fill_rrect(x, y, w, h, 20.0, [0.0; 3], 0.22);
        }
        let fg = if kind == 2 { [1.0, 0.75, 0.78] } else { TEXT };
        r.text(label, &self.f.title, x + 18.0, y + 9.0, tw + 4.0, 24.0, fg, 1.0);
        self.hit(x, y, w, h, id);
        w
    }

    fn tog_value(&self, t: Tog) -> bool {
        let Some(c) = self.cfg() else { return false };
        match t {
            Tog::Enabled => c.enabled,
            Tog::FMedia => c.feat_media,
            Tog::FNotify => c.feat_notify,
            Tog::FVolume => c.feat_volume,
            Tog::FBattery => c.feat_battery,
            Tog::FAssistant => c.feat_assistant,
            Tog::FTimer => c.feat_timer,
            Tog::Idle => !c.idle_visible,
            Tog::Oled => c.oled,
            Tog::Reduce => c.reduce_motion,
            Tog::Games => c.hide_in_games,
            Tog::Tint => c.dynamic_accent,
            Tog::Voice => c.voice,
            Tog::Speak => c.speak,
            Tog::Usage => c.usage,
            Tog::Autostart => self.offscreen || sys::autostart_enabled(),
            Tog::OpenOnLaunch => c.open_app_on_launch,
        }
    }

    fn cfg(&self) -> Option<&'static mut crate::config::Config> {
        crate::app().map(|a| &mut a.cfg)
    }

    // ---------- pages ----------
    fn page_home(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let t = self.t();
        let g = self.neon();
        // Hero.
        let hh = 230.0;
        self.card_hv(x, y, w, hh, 0.35);
        let r = &self.r;
        r.glow(x + w * 0.78, y + hh * 0.5, w * 0.38, hh * 0.75, if c.enabled { CYAN } else { PINK }, 0.30 + 0.06 * (t * 1.6).sin());
        let hour = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() }.wHour;
        let greet = match hour { 5..=11 => "Good morning", 12..=17 => "Good afternoon", _ => "Good evening" };
        r.text(greet, &self.f.head, x + 30.0, y + 28.0, 400.0, 22.0, SUB, 1.0);
        r.text_grad("Dynamic Island", &self.f.hero, x + 28.0, y + 50.0, w * 0.6, 60.0, &g, 330.0);
        let status = if c.enabled { "Live at the top of your screen. Everything below is ready to go." } else { "It's off. Turn it on and it appears at the top of your screen." };
        let sh = r.measure(status, &self.f.wrap, w * 0.5);
        r.text(status, &self.f.wrap, x + 30.0, y + 116.0, w * 0.5, sh + 4.0, lerp(SUB, TEXT, 0.4), 1.0);
        if c.enabled {
            let k = self.tog_spring(Tog::Enabled, true);
            let hv = self.hover_amt(Hit::Tog(Tog::Enabled));
            self.switch(x + 30.0, y + 168.0, k, hv);
            self.r.text("On", &self.f.title, x + 92.0, y + 171.0, 60.0, 24.0, TEXT, 1.0);
            self.hit(x + 24.0, y + 160.0, 120.0, 46.0, Hit::Tog(Tog::Enabled));
        } else {
            let _ = self.tog_spring(Tog::Enabled, false);
            self.button(x + 30.0, y + 164.0, "Turn on Dynamic Island", Hit::TurnOn, 0);
        }
        // Island preview, breathing.
        let r = &self.r;
        let (pw, ph) = (190.0, 50.0);
        let (px, py) = (x + w * 0.78 - pw / 2.0, y + hh / 2.0 - ph / 2.0 + 3.0 * (t * 1.3).sin());
        r.glow(px + pw / 2.0, py + ph + 10.0, pw * 0.7, 26.0, if c.enabled { CYAN } else { VIOLET }, 0.5);
        r.fill_rrect(px, py, pw, ph, ph / 2.0, [0.0; 3], 1.0);
        r.stroke_rrect_grad(px, py, pw, ph, ph / 2.0, &g, (px, 0.0), (px + pw, 0.0), 1.3);
        if c.enabled {
            r.fill_rrect_grad(px + 14.0, py + 11.0, 28.0, 28.0, 8.0, &[(0.0, PINK, 1.0), (1.0, VIOLET, 1.0)], (px, py), (px + 40.0, py + 40.0));
            r.text("Now playing", &self.f.small, px + 52.0, py + 9.0, 100.0, 16.0, SUB, 1.0);
            r.text("Dynamic Island", &self.f.sub, px + 52.0, py + 24.0, 96.0, 18.0, TEXT, 1.0);
            for i in 0..4 {
                let f = i as f32;
                let bh = 6.0 + 14.0 * ((t * (3.0 + f * 0.7) + f * 1.3).sin() * 0.5 + 0.5);
                r.fill_rrect(px + pw - 44.0 + f * 7.0, py + ph / 2.0 - bh / 2.0, 3.5, bh, 1.75, lerp(PINK, CYAN, f / 3.0), 1.0);
            }
        }
        let mut y = y + hh + 34.0;

        // Features grid.
        y = self.header("Features", x, y);
        let cols = if w > 640.0 { 3 } else { 2 };
        let gap = 16.0;
        let tw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = 132.0;
        for (i, tile) in TILES.iter().enumerate() {
            let (tx, ty0) = (x + (i % cols) as f32 * (tw + gap), y + (i / cols) as f32 * (th + gap));
            let hv = self.hover_amt(Hit::Tile(i as u8));
            let ty = ty0 - 4.0 * hv;
            self.card_hv(tx, ty, tw, th, hv);
            let r = &self.r;
            r.glow(tx + 36.0, ty + 36.0, 34.0, 34.0, tile.color, 0.35 + 0.3 * hv);
            r.fill_ellipse(tx + 36.0, ty + 36.0, 19.0, tile.color, 0.22);
            r.glyph(tile.icon, tx + 22.0, ty + 22.0, 28.0, 28.0, 16.0, tile.color, 1.0);
            r.text(tile.name, &self.f.title, tx + 18.0, ty + 64.0, tw - 36.0, 24.0, TEXT, 1.0);
            let bh = r.measure(tile.blurb, &self.f.wrap, tw - 36.0).min(40.0);
            r.text(tile.blurb, &self.f.wrap, tx + 18.0, ty + 90.0, tw - 36.0, bh + 2.0, SUB, 1.0);
            if let Some(tg) = tile.tog {
                let on = self.tog_value(tg);
                let (label, col) = if on { ("ON", LIME) } else { ("OFF", [0.55, 0.5, 0.62]) };
                let r = &self.r;
                let lw = r.text_width(label, &self.f.small) + 18.0;
                r.fill_rrect(tx + tw - lw - 14.0, ty + 16.0, lw, 22.0, 11.0, col, 0.14);
                r.text(label, &self.f.small, tx + tw - lw - 5.0, ty + 19.0, lw, 16.0, col, 1.0);
            }
            self.hit(tx, ty0, tw, th, Hit::Tile(i as u8));
        }
        y += ((TILES.len() + cols - 1) / cols) as f32 * (th + gap) + 18.0;

        // Quick actions.
        y = self.header("Quick actions", x, y);
        let mut bx = x;
        let acts = ["Test notification", "5-minute timer", "Ask the assistant", "Check usage"];
        for (i, l) in acts.iter().enumerate() {
            let bw = self.r.text_width(l, &self.f.title) + 36.0;
            if bx + bw > x + w {
                bx = x;
                y += 52.0;
            }
            bx += self.button(bx, y, l, Hit::Quick(i as u8), if i == 0 { 0 } else { 1 }) + 12.0;
        }
        y += 60.0;

        // Now playing.
        let media = crate::app().and_then(|a| a.media.as_ref().map(|m| (m.title.clone(), m.artist.clone(), m.playing)));
        if let Some((title, artist, playing)) = media {
            y = self.header("Now playing", x, y);
            self.card(x, y, w, 76.0);
            let r = &self.r;
            r.fill_rrect_grad(x + 16.0, y + 14.0, 48.0, 48.0, 12.0, &[(0.0, PINK, 1.0), (1.0, CYAN, 1.0)], (x, y), (x + 64.0, y + 64.0));
            r.glyph(if playing { '\u{E769}' } else { '\u{E768}' }, x + 26.0, y + 24.0, 28.0, 28.0, 15.0, TEXT, 1.0);
            r.text(&title, &self.f.title, x + 80.0, y + 16.0, w - 100.0, 24.0, TEXT, 1.0);
            r.text(&artist, &self.f.sub, x + 80.0, y + 42.0, w - 100.0, 20.0, SUB, 1.0);
            y += 96.0;
        }
        y
    }

    fn page_features(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let mut y = self.title("Features", x, y);
        y = self.footer("Pick what the island shows. Everything here updates the island instantly.", x, y - 16.0, w);
        y += 8.0;
        let rows: [(&str, &str, Tog); 6] = [
            ("Media controls", "Shows what's playing in Spotify, YouTube, browsers and more. Hover to expand, click to play, pause or skip.", Tog::FMedia),
            ("Notifications", "Messages sent by apps and scripts (island.exe --notify \"Title\" \"Body\").", Tog::FNotify),
            ("Volume indicator", "A smooth bar whenever the system volume changes.", Tog::FVolume),
            ("Battery alerts", "Plugging in, unplugging, and a heads-up at 20%.", Tog::FBattery),
            ("Assistant", "Ctrl+Alt+Space opens the ask box on the island.", Tog::FAssistant),
            ("Timer", "Countdowns appear on the island with a draining ring.", Tog::FTimer),
        ];
        for (name, about, tg) in rows {
            let on = self.tog_value(tg);
            let ah = self.r.measure(about, &self.f.wrap, w - 130.0);
            let ch = ROW + ah + 8.0;
            let hv = self.hover_amt(Hit::Tog(tg));
            self.card_hv(x, y, w, ch, hv * 0.6);
            let k = self.tog_spring(tg, on);
            let r = &self.r;
            r.text(name, &self.f.h2, x + 22.0, y + 14.0, w - 130.0, 30.0, TEXT, 1.0);
            r.text(about, &self.f.wrap, x + 22.0, y + 46.0, w - 130.0, ah + 4.0, SUB, 1.0);
            self.switch(x + w - 76.0, y + (ch - 30.0) / 2.0, k, hv);
            self.hit(x, y, w, ch, Hit::Tog(tg));
            y += ch + 14.0;
        }
        y
    }

    fn page_timer(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let mut y = self.title("Timer", x, y);
        let (left, total, label) = crate::app()
            .and_then(|a| a.timer.as_ref().map(|t| (a.timer_left().unwrap_or(0.0), t.total, t.label.clone())))
            .unwrap_or((0.0, 0.0, String::new()));
        let running = total > 0.0;
        let hh = 190.0;
        self.card_hv(x, y, w, hh, 0.3);
        let g = self.neon();
        let r = &self.r;
        let secs = left.ceil() as u32;
        let big = if running {
            if secs >= 3600 { format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60) } else { format!("{}:{:02}", secs / 60, secs % 60) }
        } else {
            "0:00".to_string()
        };
        r.glow(x + w / 2.0, y + 86.0, w * 0.35, 70.0, if running { PINK } else { VIOLET }, 0.35);
        let bw = r.text_width(&big, &self.f.num);
        r.text_grad(&big, &self.f.num, x + (w - bw) / 2.0, y + 22.0, bw + 6.0, 100.0, &g, bw);
        let sub = if running { if label.is_empty() { "Timer".to_string() } else { label } } else { "Pick a length below. It shows on the island with a ring.".to_string() };
        let sw = r.text_width(&sub, &self.f.sub);
        r.text(&sub, &self.f.sub, x + (w - sw) / 2.0, y + 124.0, sw + 4.0, 20.0, SUB, 1.0);
        if running {
            let frac = (left / total.max(1.0)).clamp(0.0, 1.0);
            r.fill_rrect(x + 40.0, y + 158.0, w - 80.0, 6.0, 3.0, FIELD, 1.0);
            r.fill_rrect_grad(x + 40.0, y + 158.0, ((w - 80.0) * frac).max(6.0), 6.0, 3.0, &g, (x + 40.0, 0.0), (x + w - 40.0, 0.0));
        }
        y += hh + 20.0;
        if running {
            self.button(x, y, "Cancel timer", Hit::TimerCancel, 2);
            y += 60.0;
        }
        y = self.header("Start", x, y);
        let cols = 4;
        let gap = 12.0;
        let cw = (w - gap * 3.0) / cols as f32;
        for (i, m) in TIMER_PRESETS.iter().enumerate() {
            let (cx, cy0) = (x + (i % cols) as f32 * (cw + gap), y + (i / cols) as f32 * (64.0 + gap));
            let hv = self.hover_amt(Hit::TimerPreset(i as u8));
            let cy = cy0 - 3.0 * hv;
            self.card_hv(cx, cy, cw, 64.0, hv);
            let r = &self.r;
            let n = format!("{m}");
            let nw = r.text_width(&n, &self.f.h2);
            let unit = if *m == 25 { "min · focus" } else { "min" };
            let uw = r.text_width(unit, &self.f.small);
            let tot = nw + 6.0 + uw;
            r.text(&n, &self.f.h2, cx + (cw - tot) / 2.0, cy + 16.0, nw + 4.0, 30.0, TEXT, 1.0);
            r.text(unit, &self.f.small, cx + (cw - tot) / 2.0 + nw + 6.0, cy + 26.0, uw + 4.0, 18.0, SUB, 1.0);
            self.hit(cx, cy0, cw, 64.0, Hit::TimerPreset(i as u8));
        }
        y += 2.0 * (64.0 + gap) + 10.0;
        y = self.header("Custom", x, y);
        let r = &self.r;
        r.fill_rrect(x, y, w, 46.0, 23.0, FIELD, 0.85);
        let hv = self.hover_amt(Hit::TimerField);
        r.stroke_rrect_grad(x, y, w, 46.0, 23.0, &[(0.0, PINK, 0.3 + 0.5 * hv), (1.0, CYAN, 0.3 + 0.5 * hv)], (x, 0.0), (x + w, 0.0), 1.0);
        if self.edit_field != Some(Hit::TimerField) {
            let m = self.cfg().map_or(25, |c| c.timer_minutes);
            r.text(&format!("Type minutes and press Enter (last: {m})"), &self.f.title, x + 20.0, y + 11.0, w - 40.0, 24.0, SUB, 1.0);
        }
        self.hit(x, y, w, 46.0, Hit::TimerField);
        y + 60.0
    }

    fn page_keys(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let mut y = self.title("Shortcuts", x, y);
        let rows: [(&[&str], &str); 8] = [
            (&["Ctrl", "Alt", "Space"], "Ask the assistant"),
            (&["Hover"], "Expand the island"),
            (&["Click"], "Play, pause or skip (expanded media)"),
            (&["Right-click"], "Quick settings menu on the island"),
            (&["Enter"], "Send your question"),
            (&["Esc"], "Close the ask box or this window"),
            (&["island.exe", "--notify"], "Show a notification from any script"),
            (&["island.exe", "--background"], "Start without opening this window"),
        ];
        self.card(x, y, w, rows.len() as f32 * ROW);
        for (i, (keys, what)) in rows.iter().enumerate() {
            let ry = y + i as f32 * ROW;
            let r = &self.r;
            let mut kx = x + 20.0;
            for k in keys.iter() {
                let kw = r.text_width(k, &self.f.sub) + 20.0;
                r.fill_rrect(kx, ry + 13.0, kw, 28.0, 8.0, FIELD, 1.0);
                r.fill_rrect(kx, ry + 13.0, kw, 25.0, 8.0, [0.2, 0.16, 0.3], 1.0);
                r.stroke_rrect_grad(kx, ry + 13.0, kw, 28.0, 8.0, &[(0.0, PINK, 0.5), (1.0, CYAN, 0.5)], (kx, 0.0), (kx + kw, 0.0), 1.0);
                r.text(k, &self.f.sub, kx + 10.0, ry + 16.0, kw, 20.0, TEXT, 1.0);
                kx += kw + 8.0;
            }
            r.text(what, &self.f.title, x + w * 0.45, ry + 15.0, w * 0.55 - 20.0, 24.0, lerp(SUB, TEXT, 0.5), 1.0);
            if i + 1 < rows.len() {
                self.sep(x, ry + ROW - 0.6, w);
            }
        }
        y += rows.len() as f32 * ROW;
        self.footer("Everything is also in the tray icon's menu and the island's right-click menu.", x, y, w)
    }

    fn page_results(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let q = self.query.trim().to_string();
        let list: Vec<&'static Entry> = CATALOG.iter().filter(|e| matches(e, &q)).collect();
        let mut y = self.title(&format!("“{q}”"), x, y);
        y = self.footer(&format!("{} result{}", list.len(), if list.len() == 1 { "" } else { "s" }), x, y - 18.0, w);
        y += 6.0;
        if list.is_empty() {
            self.card(x, y, w, 90.0);
            self.r.text("Nothing matches. Try “glass”, “timer”, “key” or “music”.", &self.f.title, x + 24.0, y + 32.0, w - 48.0, 24.0, SUB, 1.0);
            return y + 100.0;
        }
        for (i, e) in list.iter().enumerate() {
            let hv = self.hover_amt(Hit::Result(i as u16));
            self.card_hv(x, y, w, 64.0, hv);
            let icon = PAGES.get(e.page).map_or('\u{E713}', |p| p.1);
            let r = &self.r;
            r.glow(x + 34.0, y + 32.0, 26.0, 26.0, VIOLET, 0.3 + 0.3 * hv);
            r.glyph(icon, x + 20.0, y + 18.0, 28.0, 28.0, 15.0, lerp(SUB, TEXT, 0.6 + 0.4 * hv), 1.0);
            r.text(e.title, &self.f.title, x + 62.0 + 3.0 * hv, y + 10.0, w - 150.0, 24.0, TEXT, 1.0);
            r.text(e.sub, &self.f.small, x + 62.0 + 3.0 * hv, y + 36.0, w - 150.0, 18.0, SUB, 1.0);
            if let Some(tg) = e.tog {
                let on = self.tog_value(tg);
                let k = self.tog_spring(tg, on);
                self.switch(x + w - 76.0, y + 17.0, k, hv);
            } else {
                self.r.glyph('\u{E76C}', x + w - 44.0, y + 18.0, 28.0, 28.0, 12.0, lerp(SUB, TEXT, hv), 1.0);
            }
            self.hit(x, y, w, 64.0, Hit::Result(i as u16));
            y += 74.0;
        }
        y
    }

    fn page_island(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("Island", x, y);
        // Live preview of the current look.
        self.card(x, y, w, 120.0);
        let s = c.scale;
        let (pw, ph) = (124.0 * s, 32.0 * s);
        let px = x + (w - pw) / 2.0;
        let py = y + (120.0 - ph) / 2.0;
        let r = &self.r;
        r.fill_rrect(x + 1.0, y + 1.0, w - 2.0, 118.0, 11.0, [0.16, 0.20, 0.32], 0.45);
        if c.shape == Shape::Notch {
            r.fill_rrect(px, y, pw, ph + (py - y) * 0.3, ph / 2.0, [0.0; 3], 1.0);
        } else {
            let a = if c.material == "solid" { 1.0 } else { 0.55 };
            r.fill_rrect(px, py, pw, ph, ph / 2.0, [0.0; 3], a);
            if c.material != "solid" {
                r.stroke_rrect(px, py, pw, ph, ph / 2.0, TEXT, 0.5, 1.0);
            }
        }
        y += 136.0;

        y = self.header("Shape", x, y);
        self.segmented(x, y, w, 0, &["Pill", "Notch"], (c.shape == Shape::Notch) as usize);
        y += 52.0;
        y = self.header("Material", x, y);
        let mat = match c.material.as_str() { "glass" => 1, "liquid" => 2, _ => 0 };
        self.segmented(x, y, w, 1, &["Solid", "Glass", "Liquid glass"], mat);
        y += 38.0;
        y = self.footer("Liquid glass refracts what's behind the island in real time: a clear centre, bent edges and a little colour fringing, like real glass.", x, y, w);
        y += 8.0;
        y = self.header("Size", x, y);
        let size = crate::app::SIZES.iter().position(|(v, _)| (v - c.scale).abs() < 0.01).unwrap_or(1);
        let names: Vec<&str> = crate::app::SIZES.iter().map(|(_, n)| *n).collect();
        self.segmented(x, y, w, 2, &names, size);
        y += 52.0;

        y = self.header("Behaviour", x, y);
        self.card(x, y, w, ROW * 3.0);
        self.toggle_row(x, y, w, "Hide until something plays or happens", Tog::Idle, !c.idle_visible, false);
        self.toggle_row(x, y + ROW, w, "Hide in fullscreen games", Tog::Games, c.hide_in_games, false);
        self.toggle_row(x, y + ROW * 2.0, w, "Reduce motion", Tog::Reduce, c.reduce_motion, true);
        y += ROW * 3.0;
        self.footer("Click the island to expand it, click the controls to play, pause or skip. Right-click it for quick settings.", x, y, w)
    }

    fn page_look(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("Appearance", x, y);
        y = self.header("Colour theme", x, y);
        let n = THEMES.len();
        let cols = 4usize;
        let gap = 12.0;
        let tw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = 78.0;
        for (i, t) in THEMES.iter().enumerate() {
            let (cx, cy) = (x + (i % cols) as f32 * (tw + gap), y + (i / cols) as f32 * (th + gap));
            let sel = c.theme == t.name;
            let hv = self.hover_amt(Hit::Theme(i as u8));
            let r = &self.r;
            r.fill_rrect(cx, cy, tw, th, 12.0, CARD, 1.0);
            r.fill_rrect(cx, cy, tw, th, 12.0, TEXT, 0.04 * hv);
            // Mini island in the theme's colours.
            r.fill_rrect(cx + tw / 2.0 - 34.0, cy + 14.0, 68.0, 22.0, 11.0, t.bg_bot, 1.0);
            r.fill_ellipse(cx + tw / 2.0 - 22.0, cy + 25.0, 5.0, t.accent, 1.0);
            r.fill_rrect(cx + tw / 2.0 - 12.0, cy + 22.0, 34.0, 6.0, 3.0, t.accent2, 0.8);
            let mut name = t.name.to_string();
            name[..1].make_ascii_uppercase();
            let nw = r.text_width(&name, &self.f.sub);
            r.text(&name, &self.f.sub, cx + (tw - nw) / 2.0, cy + 48.0, nw + 2.0, 18.0, if sel { TEXT } else { SUB }, 1.0);
            if sel {
                r.stroke_rrect(cx + 1.0, cy + 1.0, tw - 2.0, th - 2.0, 11.0, BLUE, 1.0, 2.0);
            }
            self.hit(cx, cy, tw, th, Hit::Theme(i as u8));
        }
        y += ((n + cols - 1) / cols) as f32 * (th + gap) + 10.0;
        y = self.header("Display", x, y);
        self.card(x, y, w, ROW * 2.0);
        self.toggle_row(x, y, w, "Tint with album art / video thumbnail", Tog::Tint, c.dynamic_accent, false);
        self.toggle_row(x, y + ROW, w, "OLED mode (true black, burn-in shift)", Tog::Oled, c.oled, true);
        y += ROW * 2.0;
        self.footer("Custom colours: set custom_bg and custom_accent in the settings file (About → Open settings file).", x, y, w)
    }

    fn page_ai(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("AI assistant", x, y);
        y = self.footer("Ask from the island with Ctrl+Alt+Space or say “Hey Claude”. Pick a provider and add its key. Keys are encrypted with your Windows account (DPAPI) and never leave this PC except to that provider.", x, y - 10.0, w);
        y += 6.0;
        y = self.header("Provider", x, y);
        let n = ai::PROVIDERS.len();
        self.card(x, y, w, ROW * n as f32);
        for (i, p) in ai::PROVIDERS.iter().enumerate() {
            let ry = y + i as f32 * ROW;
            let hv = self.hover_amt(Hit::Provider(i as u8));
            let active = c.provider == p.id;
            let has = c.keys.contains_key(p.id) || std::env::var(p.env).map_or(false, |v| !v.trim().is_empty());
            let r = &self.r;
            if hv > 0.0 {
                r.fill_rrect(x, ry, w, ROW, if i == 0 { 12.0 } else { 0.0 }, TEXT, 0.035 * hv);
            }
            r.text(p.name, &self.f.title, x + 16.0, ry + 13.0, w * 0.5, 22.0, TEXT, 1.0);
            let st = if has { "Key saved" } else { "No key" };
            let sw = r.text_width(st, &self.f.sub);
            r.text(st, &self.f.sub, x + w - 46.0 - sw, ry + 15.0, sw + 2.0, 18.0, if has { SUB } else { [0.4; 3] }, 1.0);
            if active {
                r.glyph('\u{E73E}', x + w - 40.0, ry + 9.0, 28.0, 28.0, 14.0, BLUE, 1.0);
            }
            if i + 1 < n {
                self.sep(x, ry + ROW - 0.6, w);
            }
            self.hit(x, ry, w, ROW, Hit::Provider(i as u8));
        }
        y += ROW * n as f32 + 24.0;

        let Some(p) = ai::provider(&c.provider) else { return y };
        y = self.header(&format!("{} key", p.name), x, y);
        let key = c.key_for(p.id);
        // Key field (masked). Click to type a new one.
        let fh = 40.0;
        let r = &self.r;
        r.fill_rrect(x, y, w, fh, 10.0, CARD, 1.0);
        let editing_key = self.edit_field == Some(Hit::KeyField);
        if !editing_key {
            let (t, col) = match &key {
                Some(k) => (crate::secret::mask(k), TEXT),
                None => (format!("Paste your API key (from {})", p.key_url), [0.4; 3]),
            };
            r.text(&t, &self.f.title, x + 16.0, y + 10.0, w - 32.0, 22.0, col, 1.0);
        }
        self.hit(x, y, w, fh, Hit::KeyField);
        y += fh + 10.0;
        let mut bx = x;
        bx += self.button(bx, y, if self.testing { "Testing…" } else { "Test key" }, Hit::TestKey, 1) + 10.0;
        if c.keys.contains_key(p.id) {
            self.button(bx, y, "Remove key", Hit::RemoveKey, 2);
        }
        y += 44.0;
        if let Some((m, err)) = &self.status {
            let r = &self.r;
            r.glyph(if *err { '\u{E783}' } else { '\u{E73E}' }, x + 4.0, y, 22.0, 22.0, 13.0, if *err { RED } else { GREEN }, 1.0);
            let hgt = r.measure(m, &self.f.wrap, w - 40.0);
            r.text(m, &self.f.wrap, x + 30.0, y + 3.0, w - 40.0, hgt + 4.0, SUB, 1.0);
            y += hgt + 12.0;
        }
        y += 8.0;

        y = self.header("Model", x, y);
        let model = c.model_for(p.id);
        let r = &self.r;
        r.fill_rrect(x, y, w, fh, 10.0, CARD, 1.0);
        if self.edit_field != Some(Hit::ModelField) {
            let (t, col) = if model.is_empty() { ("Type a model id, or Test key to list them".to_string(), [0.4; 3]) } else { (model.clone(), TEXT) };
            r.text(&t, &self.f.title, x + 16.0, y + 10.0, w - 32.0, 22.0, col, 1.0);
        }
        self.hit(x, y, w, fh, Hit::ModelField);
        y += fh + 10.0;
        if !self.models.is_empty() {
            // Chips, filtered to likely chat models first, wrapping.
            let mut cx = x;
            let mut shown = 0;
            let list: Vec<String> = self.models.clone();
            for (i, m) in list.iter().enumerate() {
                if shown >= 24 {
                    break;
                }
                let r = &self.r;
                let tw = r.text_width(m, &self.f.sub) + 22.0;
                if cx + tw > x + w {
                    cx = x;
                    y += 34.0;
                }
                let sel = *m == model;
                let hv = self.hover_amt(Hit::Model(i as u16));
                r.fill_rrect(cx, y, tw, 28.0, 14.0, if sel { BLUE } else { FIELD }, 1.0);
                if hv > 0.0 {
                    r.fill_rrect(cx, y, tw, 28.0, 14.0, TEXT, 0.08 * hv);
                }
                r.text(m, &self.f.sub, cx + 11.0, y + 5.5, tw, 18.0, TEXT, 1.0);
                self.hit(cx, y, tw, 28.0, Hit::Model(i as u16));
                cx += tw + 8.0;
                shown += 1;
            }
            y += 44.0;
        }
        y += 6.0;
        y = self.header("Voice", x, y);
        self.card(x, y, w, ROW * 2.0);
        self.toggle_row(x, y, w, "Listen for “Hey Claude”", Tog::Voice, c.voice, false);
        self.toggle_row(x, y + ROW, w, "Speak replies aloud", Tog::Speak, c.speak, true);
        y += ROW * 2.0;
        self.footer("Voice uses Windows speech recognition on this PC; nothing is recorded or uploaded until you finish a question.", x, y, w)
    }

    fn page_usage(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("Usage", x, y);
        self.card(x, y, w, ROW);
        self.toggle_row(x, y, w, "Show Claude Code & Codex plan usage", Tog::Usage, c.usage, true);
        y += ROW;
        y = self.footer("Reads the sign-in Claude Code and Codex already keep on this PC. Nothing is changed or refreshed. Claude's usage is fetched from Anthropic with Claude Code's own token; Codex's comes from its local logs (as fresh as your last Codex request). Usage in the Claude desktop or web app counts toward the same Claude plan limits.", x, y, w);
        y += 10.0;
        if !c.usage {
            return y;
        }
        let bw = self.button(x + w - 110.0, y - 4.0, if self.usage_loading { "Loading…" } else { "Refresh" }, Hit::Refresh, 1);
        let _ = bw;
        let rep = self.usage.clone();
        match rep {
            None => {
                let r = &self.r;
                r.text("Loading…", &self.f.title, x + 16.0, y + 4.0, 200.0, 22.0, SUB, 1.0);
                y += 40.0;
            }
            Some(rep) => {
                y = self.usage_card(x, y, w, "Claude Code", &rep.claude, false);
                y += 18.0;
                y = self.usage_card(x, y, w, "Codex", &rep.codex, true);
            }
        }
        y
    }

    fn usage_card(&mut self, x: f32, y: f32, w: f32, name: &str, s: &usage::Source, codex: bool) -> f32 {
        let r = &self.r;
        let mut title = name.to_string();
        if !s.plan.is_empty() {
            title = format!("{name} · {}", s.plan);
        }
        r.text(&title.to_uppercase(), &self.f.head, x + 16.0, y + 8.0, w - 140.0, 18.0, SUB, 1.0);
        let mut y = y + 32.0;
        let rows = s.windows.len().max(1) as f32;
        let rh = 64.0;
        let note_h = if s.note.is_empty() { 0.0 } else { r.measure(&s.note, &self.f.wrap, w - 32.0) + 24.0 };
        let ch = if s.windows.is_empty() { note_h.max(48.0) } else { rows * rh + note_h };
        r.fill_rrect(x, y, w, ch, 12.0, CARD, 1.0);
        for (i, win) in s.windows.iter().enumerate() {
            let ry = y + i as f32 * rh;
            r.text(&win.label, &self.f.title, x + 16.0, ry + 12.0, w * 0.5, 22.0, TEXT, 1.0);
            let pct = format!("{:.0}% used", win.used);
            let pw = r.text_width(&pct, &self.f.title);
            r.text(&pct, &self.f.title, x + w - 16.0 - pw, ry + 12.0, pw + 2.0, 22.0, TEXT, 1.0);
            let bar = w - 32.0;
            r.fill_rrect(x + 16.0, ry + 40.0, bar, 6.0, 3.0, FIELD, 1.0);
            let col = if win.used >= 90.0 { RED } else if win.used >= 70.0 { ORANGE } else { BLUE };
            r.fill_rrect(x + 16.0, ry + 40.0, (bar * win.used / 100.0).max(6.0), 6.0, 3.0, col, 1.0);
            if let Some(t) = win.resets_at {
                let l = usage::reset_label(t);
                let lw = r.text_width(&l, &self.f.small);
                r.text(&l, &self.f.small, x + w - 16.0 - lw, ry + 50.0, lw + 2.0, 14.0, SUB, 1.0);
            }
            if i + 1 < s.windows.len() {
                r.fill_rrect(x + 16.0, ry + rh - 0.6, w - 16.0, 0.6, 0.0, SEP, 1.0);
            }
        }
        let mut ny = y + rows * rh;
        if s.windows.is_empty() {
            ny = y;
        }
        if !s.note.is_empty() {
            let hgt = r.measure(&s.note, &self.f.wrap, w - 32.0);
            r.text(&s.note, &self.f.wrap, x + 16.0, ny + 12.0, w - 32.0, hgt + 4.0, SUB, 1.0);
        }
        y += ch;
        if let (true, Some(at)) = (codex, s.as_of) {
            y = self.footer(&format!("As of {} (Codex's last request).", usage::ago_label(at)), x, y, w);
        } else {
            y += 4.0;
        }
        y
    }

    fn page_about(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("About", x, y);
        self.card(x, y, w, ROW * 2.0);
        self.toggle_row(x, y, w, "Start with Windows", Tog::Autostart, if self.offscreen { true } else { sys::autostart_enabled() }, false);
        self.toggle_row(x, y + ROW, w, "Open this window when the app starts", Tog::OpenOnLaunch, c.open_app_on_launch, true);
        y += ROW * 2.0;
        y = self.footer("When it starts with Windows, only the island appears. Open this window any time from the tray icon or by launching Dynamic Island again.", x, y, w);
        y += 10.0;
        let mut bx = x;
        bx += self.button(bx, y, "Open settings file", Hit::OpenCfg, 1) + 10.0;
        self.button(bx, y, "Quit Dynamic Island", Hit::Quit, 2);
        y += 54.0;
        let r = &self.r;
        let lines = [
            format!("Dynamic Island {}", env!("CARGO_PKG_VERSION")),
            "A smooth, lightweight island for Windows. Media controls, volume and battery, notifications, and an AI assistant.".to_string(),
            "Shortcut: Ctrl+Alt+Space asks the assistant.  Notify from scripts: island.exe --notify \"Title\" \"Body\"".to_string(),
        ];
        for (i, l) in lines.iter().enumerate() {
            let f = if i == 0 { &self.f.title } else { &self.f.wrap };
            let hgt = r.measure(l, f, w - 32.0).max(18.0);
            r.text(l, f, x + 16.0, y, w - 32.0, hgt + 4.0, if i == 0 { TEXT } else { SUB }, 1.0);
            y += hgt + 8.0;
        }
        y
    }

    // ---------- input ----------
    fn hit_at(&self, px: i32, py: i32) -> Option<Hit> {
        let (x, y) = (px as f32 / self.scale, py as f32 / self.scale);
        self.hits.iter().rev().find(|(r, _)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]).map(|(_, h)| *h)
    }

    fn set_hover(&mut self, h: Option<Hit>) {
        if h != self.hover {
            self.hover = h;
            if let Some(id) = h {
                self.hovers.entry(id).or_insert_with(|| Spring::with(0.0, QUICK));
            }
            self.animating = true;
        }
    }

    fn click(&mut self, h: Hit) {
        let Some(a) = crate::app() else { return };
        match h {
            Hit::Nav(i) => return self.go(i),
            Hit::Tog(t) => {
                let c = &mut a.cfg;
                match t {
                    Tog::Enabled => c.enabled = !c.enabled,
                    Tog::FMedia => c.feat_media = !c.feat_media,
                    Tog::FNotify => c.feat_notify = !c.feat_notify,
                    Tog::FVolume => c.feat_volume = !c.feat_volume,
                    Tog::FBattery => c.feat_battery = !c.feat_battery,
                    Tog::FAssistant => c.feat_assistant = !c.feat_assistant,
                    Tog::FTimer => c.feat_timer = !c.feat_timer,
                    Tog::Idle => c.idle_visible = !c.idle_visible,
                    Tog::Oled => c.oled = !c.oled,
                    Tog::Reduce => c.reduce_motion = !c.reduce_motion,
                    Tog::Games => c.hide_in_games = !c.hide_in_games,
                    Tog::Tint => c.dynamic_accent = !c.dynamic_accent,
                    Tog::Voice => c.voice = !c.voice,
                    Tog::Speak => c.speak = !c.speak,
                    Tog::Usage => {
                        c.usage = !c.usage;
                        if c.usage {
                            a.apply_cfg();
                            self.refresh_usage(true);
                            self.animating = true;
                            return;
                        }
                        self.usage = None;
                    }
                    Tog::Autostart => sys::set_autostart(!sys::autostart_enabled()),
                    Tog::OpenOnLaunch => c.open_app_on_launch = !c.open_app_on_launch,
                }
                a.apply_cfg();
            }
            Hit::Seg(0, i) => {
                a.cfg.shape = if i == 1 { Shape::Notch } else { Shape::Pill };
                a.apply_cfg();
            }
            Hit::Seg(1, i) => {
                a.cfg.material = ["solid", "glass", "liquid"][i as usize].into();
                a.apply_cfg();
            }
            Hit::Seg(2, i) => {
                a.cfg.scale = crate::app::SIZES[i as usize].0;
                a.cfg.save();
                a.rebuild_display();
            }
            Hit::Seg(..) => {}
            Hit::Theme(i) => {
                a.cfg.theme = THEMES[i as usize].name.into();
                a.apply_cfg();
            }
            Hit::Provider(i) => {
                let id = ai::PROVIDERS[i as usize].id;
                if a.cfg.provider != id {
                    a.cfg.provider = id.into();
                    a.history.clear();
                    self.models.clear();
                    self.status = None;
                    a.cfg.save();
                }
            }
            Hit::KeyField => self.begin_edit(Hit::KeyField),
            Hit::ModelField => self.begin_edit(Hit::ModelField),
            Hit::TestKey => self.test_key(),
            Hit::RemoveKey => {
                let p = a.cfg.provider.clone();
                a.cfg.keys.remove(&p);
                a.cfg.save();
                self.status = Some(("Key removed.".into(), false));
            }
            Hit::Model(i) => {
                if let Some(m) = self.models.get(i as usize).cloned() {
                    let p = a.cfg.provider.clone();
                    a.cfg.set_model(&p, &m);
                    a.cfg.save();
                }
            }
            Hit::Refresh => self.refresh_usage(true),
            Hit::Search => self.begin_edit(Hit::Search),
            Hit::ClearSearch => {
                self.end_edit(false);
                self.query.clear();
                self.scroll.snap(0.0);
            }
            Hit::Result(i) => {
                let list: Vec<&Entry> = CATALOG.iter().filter(|e| matches(e, &self.query)).collect();
                if let Some(e) = list.get(i as usize) {
                    if let Some(t) = e.tog {
                        // Toggle right here in the results, iOS Settings-style.
                        return self.click(Hit::Tog(t));
                    }
                    let p = e.page;
                    self.end_edit(false);
                    self.query.clear();
                    self.page = usize::MAX;
                    self.go(p);
                }
            }
            Hit::Tile(i) => {
                let p = TILES[i as usize].page;
                return self.go(p);
            }
            Hit::Quick(i) => match i {
                0 => {
                    if !a.cfg.enabled {
                        self.status = None;
                    }
                    a.show_toast(crate::app::Toast::Notify { title: "Dynamic Island".into(), body: "Notifications look like this.".into() }, 4.0)
                }
                1 => a.start_timer(300.0, "5-minute timer"),
                2 => {
                    if a.cfg.enabled {
                        crate::open_prompt();
                    } else {
                        return self.go(PAGE_AI);
                    }
                }
                _ => {
                    a.cfg.usage = true;
                    a.cfg.save();
                    return self.go(PAGE_USAGE);
                }
            },
            Hit::TimerPreset(i) => {
                let m = TIMER_PRESETS[i as usize];
                a.start_timer(m as f32 * 60.0, if m == 25 { "Focus" } else { "Timer" });
            }
            Hit::TimerField => self.begin_edit(Hit::TimerField),
            Hit::TimerCancel => a.cancel_timer(),
            Hit::TurnOn => {
                a.cfg.enabled = true;
                a.apply_cfg();
            }
            Hit::OpenCfg => unsafe {
                a.cfg.save();
                let p = wide(&crate::config::path().to_string_lossy());
                ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            },
            Hit::Quit => unsafe {
                let _ = DestroyWindow(a.hwnd);
                return;
            },
        }
        self.animating = true;
    }

    fn test_key(&mut self) {
        let Some(a) = crate::app() else { return };
        let p = a.cfg.provider.clone();
        let Some(key) = a.cfg.key_for(&p) else {
            self.status = Some(("Add a key first.".into(), true));
            return;
        };
        if self.testing {
            return;
        }
        self.testing = true;
        self.status = None;
        ai::list_models(self.hwnd.0 as usize, WM_MODELS, p, key);
    }

    fn field_rect(&self, f: Hit) -> Option<[f32; 4]> {
        self.hits.iter().find(|(_, h)| *h == f).map(|(r, _)| *r)
    }

    fn begin_edit(&mut self, f: Hit) {
        self.end_edit(true);
        let Some(rc) = self.field_rect(f) else { return };
        let s = self.scale;
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x80 /* ES_AUTOHSCROLL */ | if f == Hit::KeyField { 0x20 /* ES_PASSWORD */ } else { 0 });
            let (fx, fy, fw, fh) = if f == Hit::Search {
                (((rc[0] + 32.0) * s) as i32, ((rc[1] + 7.0) * s) as i32, ((rc[2] - 62.0) * s) as i32, (20.0 * s) as i32)
            } else {
                (((rc[0] + 14.0) * s) as i32, ((rc[1] + 10.0) * s) as i32, ((rc[2] - 28.0) * s) as i32, (21.0 * s) as i32)
            };
            let Ok(e) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR::null(), style, fx, fy, fw, fh, Some(self.hwnd), None, Some(hinst.into()), None) else { return };
            if self.edit_font.is_invalid() {
                self.edit_font = CreateFontW(-((15.0 * s) as i32), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
                self.edit_brush = CreateSolidBrush(COLORREF(0x001E1C1C));
            }
            SendMessageW(e, WM_SETFONT, Some(WPARAM(self.edit_font.0 as usize)), Some(LPARAM(1)));
            if f == Hit::Search {
                let q = wide(&self.query);
                let _ = SetWindowTextW(e, PCWSTR(q.as_ptr()));
                SendMessageW(e, 0x00B1 /* EM_SETSEL */, Some(WPARAM(self.query.len())), Some(LPARAM(self.query.len() as isize)));
            }
            if f == Hit::ModelField {
                if let Some(a) = crate::app() {
                    let m = wide(&a.cfg.model_for(&a.cfg.provider));
                    let _ = SetWindowTextW(e, PCWSTR(m.as_ptr()));
                    SendMessageW(e, 0x00B1 /* EM_SETSEL */, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
            }
            let _ = SetFocus(Some(e));
            self.edit = e;
            self.edit_field = Some(f);
        }
        self.animating = true;
    }

    fn end_edit(&mut self, commit: bool) {
        if self.edit.is_invalid() {
            return;
        }
        let e = std::mem::take(&mut self.edit);
        let f = self.edit_field.take();
        let mut buf = vec![0u16; 4096];
        let n = unsafe { GetWindowTextW(e, &mut buf) };
        let text = String::from_utf16_lossy(&buf[..n.max(0) as usize]).trim().to_string();
        unsafe {
            let _ = DestroyWindow(e);
        }
        if f == Some(Hit::Search) && commit {
            self.query = text.clone();
        }
        if let (true, Some(a)) = (commit, crate::app()) {
            let p = a.cfg.provider.clone();
            match f {
                Some(Hit::KeyField) if !text.is_empty() => {
                    a.cfg.set_key(&p, &text);
                    a.cfg.save();
                    self.status = Some(("Key saved and encrypted. Checking it…".into(), false));
                    self.test_key();
                }
                Some(Hit::ModelField) if !text.is_empty() => {
                    a.cfg.set_model(&p, &text);
                    a.cfg.save();
                }
                Some(Hit::TimerField) => {
                    if let Ok(m) = text.trim_end_matches(|c: char| !c.is_ascii_digit()).trim().parse::<u32>() {
                        if (1..=600).contains(&m) {
                            a.cfg.timer_minutes = m;
                            a.cfg.save();
                            a.start_timer(m as f32 * 60.0, "Timer");
                        }
                    }
                }
                _ => {}
            }
        }
        self.animating = true;
    }

    fn on_models(&mut self, m: ai::ModelList) {
        self.testing = false;
        let Some(a) = crate::app() else { return };
        if m.provider != a.cfg.provider {
            return;
        }
        match m.result {
            Ok(mut list) => {
                // Chat-capable first: hide embeddings / audio / image-only ids.
                list.retain(|id| !["embed", "tts", "whisper", "dall-e", "moderation", "transcribe", "image", "audio", "realtime", "rerank", "search"].iter().any(|b| id.contains(b)));
                if a.cfg.model_for(&m.provider).is_empty() {
                    if let Some(first) = list.first() {
                        a.cfg.set_model(&m.provider, first);
                        a.cfg.save();
                    }
                }
                self.status = Some((format!("Key works. {} models available; pick one below.", list.len()), false));
                self.models = list;
            }
            Err(e) => self.status = Some((e, true)),
        }
        self.animating = true;
    }

    fn scroll_by(&mut self, dy: f32) {
        let max = (self.content_h - self.h).max(0.0);
        let t = (self.scroll.target + dy).clamp(0.0, max);
        self.scroll.set(t);
        self.end_edit(true);
        self.animating = true;
    }
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(a) = get().filter(|a| a.hwnd == hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
    let xy = || ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        // The background drifts at ~30 fps while the window is in front; frozen otherwise.
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) != 0 {
                SetTimer(Some(hwnd), T_AMBIENT, 33, None);
            } else {
                let _ = KillTimer(Some(hwnd), T_AMBIENT);
            }
        }
        WM_TIMER if wp.0 == T_AMBIENT => {
            if !a.animating && !IsIconic(hwnd).as_bool() {
                a.paint();
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            a.r.blit(dc);
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_SIZE => {
            if wp.0 as u32 != SIZE_MINIMIZED {
                a.resize();
            }
        }
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            a.resize();
            return LRESULT(0);
        }
        WM_GETMINMAXINFO => {
            let mm = &mut *(lp.0 as *mut MINMAXINFO);
            let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            mm.ptMinTrackSize = POINT { x: (720.0 * s) as i32, y: (480.0 * s) as i32 };
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            let (x, y) = xy();
            let h = a.hit_at(x, y);
            a.set_hover(h);
            let _ = SetCursor(LoadCursorW(None, if matches!(h, Some(Hit::KeyField | Hit::ModelField)) { IDC_IBEAM } else if h.is_some() { IDC_HAND } else { IDC_ARROW }).ok());
            if a.animating {
                a.paint();
            }
            return LRESULT(0);
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            a.set_hover(None);
            a.pressed = None;
            a.paint();
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => return LRESULT(1),
        WM_LBUTTONDOWN => {
            let (x, y) = xy();
            a.pressed = a.hit_at(x, y);
            if a.pressed.is_none() {
                a.end_edit(true);
            }
            let _ = SetCapture(hwnd);
            a.animating = true;
            a.paint();
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let (x, y) = xy();
            let h = a.hit_at(x, y);
            let p = a.pressed.take();
            if h.is_some() && h == p {
                a.click(h.unwrap());
            }
            a.animating = true;
            if get().is_some() {
                a.paint();
            }
        }
        WM_MOUSEWHEEL => {
            let d = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            a.scroll_by(-d / 120.0 * 64.0);
            a.paint();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            match VIRTUAL_KEY(wp.0 as u16) {
                VK_ESCAPE => {
                    let _ = DestroyWindow(hwnd); // frees `a`; don't touch it again
                    return LRESULT(0);
                }
                VK_DOWN | VK_NEXT => a.scroll_by(if wp.0 as u16 == VK_NEXT.0 { a.h * 0.8 } else { 48.0 }),
                VK_UP | VK_PRIOR => a.scroll_by(if wp.0 as u16 == VK_PRIOR.0 { -a.h * 0.8 } else { -48.0 }),
                _ => {}
            }
            a.paint();
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut c_void);
            SetTextColor(hdc, COLORREF(0x00FFFFFF));
            SetBkColor(hdc, COLORREF(0x001E1C1C));
            return LRESULT(a.edit_brush.0 as isize);
        }
        WM_COMMAND if ((wp.0 >> 16) & 0xFFFF) == 0x0300 /* EN_CHANGE */ => {
            if HWND(lp.0 as *mut c_void) == a.edit && a.edit_field == Some(Hit::Search) {
                let mut buf = vec![0u16; 512];
                let n = GetWindowTextW(a.edit, &mut buf);
                a.query = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
                a.scroll.snap(0.0);
                a.page_s.snap(0.6);
                a.page_s.set(1.0);
                a.animating = true;
                a.paint();
            }
        }
        WM_COMMAND if ((wp.0 >> 16) & 0xFFFF) == 0x0200 /* EN_KILLFOCUS */ => {
            if HWND(lp.0 as *mut c_void) == a.edit {
                a.end_edit(true);
                a.paint();
            }
        }
        WM_USAGE => {
            let r = Box::from_raw(lp.0 as *mut usage::Report);
            a.usage = Some(*r);
            a.usage_at = Some(std::time::Instant::now());
            a.usage_loading = false;
            a.animating = true;
            a.paint();
        }
        WM_MODELS => {
            let r = Box::from_raw(lp.0 as *mut ai::ModelList);
            a.on_models(*r);
            a.paint();
        }
        WM_DESTROY => {
            let p = WIN;
            WIN = std::ptr::null_mut();
            if !p.is_null() {
                let b = Box::from_raw(p);
                if !b.edit_font.is_invalid() {
                    let _ = DeleteObject(b.edit_font.into());
                    let _ = DeleteObject(b.edit_brush.into());
                }
                drop(b);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// --capture: render every page offscreen (for CI screenshots). Returns (label, w, h, pixels).
pub fn capture_pages(usage_demo: usage::Report) -> Vec<(String, i32, i32, Vec<u8>)> {
    let mut out = Vec::new();
    let Some(mut aw) = AppWin::new(HWND::default(), true) else { return out };
    aw.usage = Some(usage_demo);
    aw.models = vec!["claude-haiku-5-5".into(), "claude-opus-5-5".into(), "claude-sonnet-5-5".into()];
    aw.status = Some(("Key works. 3 models available; pick one below.".into(), false));
    for (i, (name, _)) in PAGES.iter().enumerate() {
        aw.page = i;
        aw.nav_s.snap(i as f32);
        aw.page_s.snap(1.0);
        for _ in 0..3 {
            aw.paint();
        }
        out.push((format!("{i}_{}", name.to_lowercase().replace(' ', "_")), aw.r.wpx, aw.r.hpx, aw.r.pixels().to_vec()));
    }
    aw.query = "glass".into();
    for _ in 0..3 {
        aw.paint();
    }
    out.push(("9_search".into(), aw.r.wpx, aw.r.hpx, aw.r.pixels().to_vec()));
    out
}
