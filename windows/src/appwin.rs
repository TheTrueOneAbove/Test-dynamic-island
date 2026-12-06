//! The Dynamic Island app window: settings, features, the timer, AI providers and plan usage.
//!
//! Drawn with the same Direct2D renderer as the island. Two looks: Frosted, where the
//! Windows 11 acrylic backdrop shows through translucent surfaces, and OLED, pure black.
//! Controls move on critically damped springs. Text fields are drawn here as well; a native
//! EDIT control parked outside the visible area does the typing, clipboard and IME work.
//! The window and its renderer exist only while it's open, so it costs nothing when closed.
use crate::anim::{Preset, Spring};
use crate::config::{Rgb, Shape, THEMES};
use crate::ui::Renderer;
use crate::{ai, sys, usage};
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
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
    ("Assistant", '\u{E8BD}'),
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
    Entry { title: "Dynamic Island", sub: "Home", keys: "enable disable turn on off start stop power master activate show", page: PAGE_HOME, tog: Some(Tog::Enabled) },
    Entry { title: "Shape", sub: "Island", keys: "pill notch shape flush top camera cutout", page: PAGE_ISLAND, tog: None },
    Entry { title: "Material", sub: "Island", keys: "liquid glass frosted blur translucent transparent material solid refraction", page: PAGE_ISLAND, tog: None },
    Entry { title: "Size", sub: "Island", keys: "size bigger smaller small medium large extra scale", page: PAGE_ISLAND, tog: None },
    Entry { title: "Hide when idle", sub: "Island › Behaviour", keys: "hide idle hidden auto appear invisible", page: PAGE_ISLAND, tog: Some(Tog::Idle) },
    Entry { title: "Hide in full-screen games", sub: "Island › Behaviour", keys: "game fullscreen full screen hide", page: PAGE_ISLAND, tog: Some(Tog::Games) },
    Entry { title: "Reduce motion", sub: "Island › Behaviour", keys: "animation motion accessibility bounce", page: PAGE_ISLAND, tog: Some(Tog::Reduce) },
    Entry { title: "Media controls", sub: "Features", keys: "music spotify youtube video play pause skip next previous now playing song", page: PAGE_FEATURES, tog: Some(Tog::FMedia) },
    Entry { title: "Notifications", sub: "Features", keys: "notify toast message alert script", page: PAGE_FEATURES, tog: Some(Tog::FNotify) },
    Entry { title: "Volume", sub: "Features", keys: "volume sound mute speaker audio hud", page: PAGE_FEATURES, tog: Some(Tog::FVolume) },
    Entry { title: "Battery", sub: "Features", keys: "battery charging power low laptop", page: PAGE_FEATURES, tog: Some(Tog::FBattery) },
    Entry { title: "Assistant", sub: "Features", keys: "ai claude ask chat hotkey ctrl alt space", page: PAGE_FEATURES, tog: Some(Tog::FAssistant) },
    Entry { title: "Timer", sub: "Features", keys: "timer countdown clock focus pomodoro", page: PAGE_FEATURES, tog: Some(Tog::FTimer) },
    Entry { title: "Window style", sub: "Appearance › Window", keys: "menu window frosted acrylic oled black dark style look transparent", page: PAGE_LOOK, tog: None },
    Entry { title: "Window font", sub: "Appearance › Window", keys: "font typeface segoe times new roman serif text", page: PAGE_LOOK, tog: None },
    Entry { title: "Island theme", sub: "Appearance", keys: "theme colour color aurora sunset ocean mint rose graphite classic custom accent", page: PAGE_LOOK, tog: None },
    Entry { title: "Tint from album art", sub: "Appearance › Island", keys: "tint album art thumbnail dynamic accent colour", page: PAGE_LOOK, tog: Some(Tog::Tint) },
    Entry { title: "OLED island", sub: "Appearance › Island", keys: "oled black burn-in amoled dark", page: PAGE_LOOK, tog: Some(Tog::Oled) },
    Entry { title: "Start a timer", sub: "Timer", keys: "timer countdown minutes focus pomodoro alarm", page: PAGE_TIMER, tog: None },
    Entry { title: "AI provider", sub: "Assistant", keys: "provider anthropic claude openai gpt openrouter gemini google groq mistral xai grok deepseek", page: PAGE_AI, tog: None },
    Entry { title: "API key", sub: "Assistant", keys: "api key token secret sk- add paste", page: PAGE_AI, tog: None },
    Entry { title: "Model", sub: "Assistant", keys: "model opus sonnet haiku gpt gemini llama", page: PAGE_AI, tog: None },
    Entry { title: "Wake word “Hey Claude”", sub: "Assistant › Voice", keys: "voice wake word hey claude microphone speech listen", page: PAGE_AI, tog: Some(Tog::Voice) },
    Entry { title: "Read replies aloud", sub: "Assistant › Voice", keys: "speak tts read aloud voice", page: PAGE_AI, tog: Some(Tog::Speak) },
    Entry { title: "Let the assistant see your screen", sub: "Assistant › Screen", keys: "screen screenshot vision see look capture share", page: PAGE_AI, tog: None },
    Entry { title: "Screen glow", sub: "Assistant › Screen", keys: "glow edge rainbow apple intelligence siri animation", page: PAGE_AI, tog: Some(Tog::ScreenGlow) },
    Entry { title: "Pull down to ask", sub: "Assistant › Screen", keys: "pull down drag gesture swipe open prompt type", page: PAGE_AI, tog: Some(Tog::PullDown) },
    Entry { title: "Natural voice", sub: "Assistant › Voice", keys: "voice natural siri tts speech sound nova shimmer coral sage", page: PAGE_AI, tog: None },
    Entry { title: "Claude Code and Codex usage", sub: "Usage", keys: "usage limit rate claude code codex plan weekly 5-hour quota", page: PAGE_USAGE, tog: Some(Tog::Usage) },
    Entry { title: "Keyboard shortcuts", sub: "Shortcuts", keys: "shortcut hotkey keyboard ctrl alt space command line notify", page: PAGE_KEYS, tog: None },
    Entry { title: "Start with Windows", sub: "About", keys: "startup autostart boot login windows", page: PAGE_ABOUT, tog: Some(Tog::Autostart) },
    Entry { title: "Open this window at launch", sub: "About", keys: "launch open window app", page: PAGE_ABOUT, tog: Some(Tog::OpenOnLaunch) },
    Entry { title: "Open settings file", sub: "About", keys: "config json file advanced custom", page: PAGE_ABOUT, tog: None },
    Entry { title: "Quit Dynamic Island", sub: "About", keys: "quit exit close", page: PAGE_ABOUT, tog: None },
];

/// Home screen tiles: name, one-line description, icon, page, and the switch it reports.
struct Tile {
    name: &'static str,
    blurb: &'static str,
    icon: char,
    page: usize,
    tog: Option<Tog>,
}

const TILES: &[Tile] = &[
    Tile { name: "Media controls", blurb: "Now playing, with play, pause and skip.", icon: '\u{E768}', page: PAGE_FEATURES, tog: Some(Tog::FMedia) },
    Tile { name: "Notifications", blurb: "Alerts from apps and scripts.", icon: '\u{EA8F}', page: PAGE_FEATURES, tog: Some(Tog::FNotify) },
    Tile { name: "Volume", blurb: "Shows the level when it changes.", icon: '\u{E767}', page: PAGE_FEATURES, tog: Some(Tog::FVolume) },
    Tile { name: "Battery", blurb: "Charging and low-battery alerts.", icon: '\u{E83F}', page: PAGE_FEATURES, tog: Some(Tog::FBattery) },
    Tile { name: "Assistant", blurb: "Ask Claude, GPT, Gemini and others.", icon: '\u{E8BD}', page: PAGE_AI, tog: Some(Tog::FAssistant) },
    Tile { name: "Timer", blurb: "Countdowns with progress on the island.", icon: '\u{E916}', page: PAGE_TIMER, tog: Some(Tog::FTimer) },
    Tile { name: "Material", blurb: "Solid, glass or liquid glass.", icon: '\u{E771}', page: PAGE_ISLAND, tog: None },
    Tile { name: "Themes", blurb: "Island colours, OLED and album tint.", icon: '\u{E790}', page: PAGE_LOOK, tog: None },
    Tile { name: "Usage limits", blurb: "Claude Code and Codex plan usage.", icon: '\u{E9D2}', page: PAGE_USAGE, tog: Some(Tog::Usage) },
];

const TIMER_PRESETS: [u32; 8] = [1, 3, 5, 10, 15, 25, 45, 60];

fn matches(e: &Entry, q: &str) -> bool {
    let hay = format!("{} {} {}", e.title, e.sub, e.keys).to_lowercase();
    q.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

const WM_USAGE: u32 = WM_APP + 40;
const WM_MODELS: u32 = WM_APP + 41;
const T_CARET: usize = 7;
const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;

// Neutral palette with a single accent.
const TEXT: Rgb = [0.95, 0.95, 0.96];
const SUB: Rgb = [0.64, 0.65, 0.68];
const FAINT: Rgb = [0.45, 0.46, 0.49];
const WHITE: Rgb = [1.0, 1.0, 1.0];
const BLACK: Rgb = [0.0, 0.0, 0.0];
const ACCENT: Rgb = [0.42, 0.63, 1.0];
const ON_ACCENT: Rgb = [0.02, 0.03, 0.06];
const RED: Rgb = [0.98, 0.42, 0.42];
const ORANGE: Rgb = [0.98, 0.65, 0.30];
const GREEN: Rgb = [0.36, 0.82, 0.54];

/// Surface tokens for one window style. White overlays keep everything neutral.
#[derive(Clone, Copy)]
struct Look {
    /// Painted over the whole window (translucent when the acrylic backdrop is live).
    base: Rgb,
    base_a: f32,
    side: Rgb,
    side_a: f32,
    card: Rgb,
    card_a: f32,
    /// White hairlines (card borders, separators).
    line_a: f32,
    /// White fill for neutral controls (tracks, secondary buttons, selected nav).
    fill_a: f32,
    field: Rgb,
    field_a: f32,
}

const FROSTED: Look = Look { base: [0.06, 0.06, 0.07], base_a: 0.28, side: BLACK, side_a: 0.12, card: WHITE, card_a: 0.05, line_a: 0.08, fill_a: 0.07, field: BLACK, field_a: 0.24 };
/// Frosted on a Windows version without the acrylic backdrop: the same surfaces on solid grey.
const SOLID: Look = Look { base: [0.105, 0.105, 0.115], base_a: 1.0, ..FROSTED };
const OLED: Look = Look { base: BLACK, base_a: 1.0, side: BLACK, side_a: 0.0, card: [0.055, 0.055, 0.06], card_a: 1.0, line_a: 0.07, fill_a: 0.08, field: [0.08, 0.08, 0.085], field_a: 1.0 };

const SIDEBAR: f32 = 248.0;
const ROW: f32 = 52.0;
/// Critically damped UI motion.
const UI: Preset = Preset::new(0.30, 1.0);
const QUICK: Preset = Preset::new(0.18, 1.0);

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
    ScreenGlow,
    PullDown,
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
    VoiceKeyField,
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

/// One type scale. Segoe UI Variable (Segoe UI on Windows 10), or Times New Roman.
struct Fonts {
    display: IDWriteTextFormat,
    h2: IDWriteTextFormat,
    brand: IDWriteTextFormat,
    strong: IDWriteTextFormat,
    title: IDWriteTextFormat,
    sub: IDWriteTextFormat,
    head: IDWriteTextFormat,
    small: IDWriteTextFormat,
    wrap: IDWriteTextFormat,
    num: IDWriteTextFormat,
}

fn find_family(dw: &IDWriteFactory, names: &[&str]) -> Vec<u16> {
    let mut coll = None;
    unsafe {
        let _ = dw.GetSystemFontCollection(&mut coll, false);
    }
    if let Some(c) = coll {
        for n in names {
            let wn = wide(n);
            let mut idx = 0u32;
            let mut ex = windows::core::BOOL(0);
            unsafe {
                let _ = c.FindFamilyName(PCWSTR(wn.as_ptr()), &mut idx, &mut ex);
            }
            if ex.as_bool() {
                return wn;
            }
        }
    }
    wide(names.last().copied().unwrap_or("Segoe UI"))
}

impl Fonts {
    fn new(dw: &IDWriteFactory, serif: bool) -> Option<Fonts> {
        let (disp, body, k) = if serif {
            let f = find_family(dw, &["Times New Roman", "Georgia"]);
            (f.clone(), f, 1.1)
        } else {
            (find_family(dw, &["Segoe UI Variable Display", "Segoe UI"]), find_family(dw, &["Segoe UI Variable Text", "Segoe UI"]), 1.0)
        };
        let mk = |fam: &Vec<u16>, size: f32, weight: DWRITE_FONT_WEIGHT, wrap: bool| -> Option<IDWriteTextFormat> {
            unsafe {
                let f = dw
                    .CreateTextFormat(PCWSTR(fam.as_ptr()), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size * k, w!("en-us"))
                    .ok()?;
                if wrap {
                    let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                } else {
                    let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                    // Single-line text is centred vertically in the box it's given.
                    let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    if let Ok(sign) = dw.CreateEllipsisTrimmingSign(&f) {
                        let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                        let _ = f.SetTrimming(&t, Some(&sign));
                    }
                }
                Some(f)
            }
        };
        let semi = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        let reg = DWRITE_FONT_WEIGHT_NORMAL;
        Some(Fonts {
            display: mk(&disp, 28.0, semi, false)?,
            h2: mk(&disp, 18.0, semi, false)?,
            brand: mk(&disp, 15.0, semi, false)?,
            strong: mk(&body, 14.0, semi, false)?,
            title: mk(&body, 14.0, reg, false)?,
            sub: mk(&body, 13.0, reg, false)?,
            head: mk(&body, 13.0, semi, false)?,
            small: mk(&body, 12.0, reg, false)?,
            wrap: mk(&body, 13.0, reg, true)?,
            num: mk(&disp, 60.0, if serif { reg } else { DWRITE_FONT_WEIGHT_LIGHT }, false)?,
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
    f: Fonts,
    serif: bool,
    look: Look,
    oled: bool,
    /// The acrylic backdrop is live behind the window.
    frosted_live: bool,
    pressed: Option<Hit>,
    togs: HashMap<Tog, Spring>,
    segs: HashMap<u8, Spring>,
    scroll: Spring,
    content_h: f32,
    edit: HWND,
    edit_field: Option<Hit>,
    caret_t: std::time::Instant,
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

fn dwm_set<T>(hwnd: HWND, attr: i32, v: &T) -> bool {
    unsafe { DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(attr), v as *const T as *const c_void, std::mem::size_of::<T>() as u32).is_ok() }
}

/// Window chrome for a style. Frosted asks DWM for the acrylic backdrop (Windows 11 22H2 and
/// later) and lets it show through the whole window; returns whether that worked. Otherwise the
/// window is opaque and the title bar matches it.
fn set_backdrop(hwnd: HWND, frosted: bool) -> bool {
    dwm_set(hwnd, 20, &1i32); // dark title bar
    dwm_set(hwnd, 33, &2i32); // rounded corners
    if frosted && dwm_set(hwnd, 38, &3i32) {
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
        }
        dwm_set(hwnd, 35, &0xFFFF_FFFFu32); // default caption: the backdrop runs through it
        return true;
    }
    dwm_set(hwnd, 38, &1i32);
    let m = MARGINS::default();
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
    }
    let cap: u32 = if frosted { 0x001D_1B1B } else { 0 };
    dwm_set(hwnd, 35, &cap);
    false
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
        let (w, h) = ((960.0 * dpi) as i32, (660.0 * dpi) as i32);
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
        let Some(mut aw) = AppWin::new(hwnd, false) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        if let Some(p) = page {
            aw.page = p;
            aw.nav_s.snap(p as f32);
        }
        aw.apply_style();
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

/// Keys typed into the text field: Enter commits, Escape cancels, Ctrl+A selects all.
/// Everything else goes to the EDIT control; the field is redrawn right after.
pub fn pretranslate(m: &MSG) -> bool {
    let Some(a) = get() else { return false };
    if a.edit.is_invalid() || m.hwnd != a.edit {
        return false;
    }
    if m.message == WM_KEYDOWN {
        if m.wParam.0 == VK_RETURN.0 as usize {
            a.end_edit(true);
            a.paint();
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
        if m.wParam.0 == 'A' as usize && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0 {
            unsafe {
                SendMessageW(a.edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            }
            a.caret_t = std::time::Instant::now();
            a.paint();
            return true;
        }
    }
    if matches!(m.message, WM_KEYDOWN | WM_KEYUP | WM_CHAR) {
        a.caret_t = std::time::Instant::now();
        a.animating = true;
    }
    false
}

impl AppWin {
    fn new(hwnd: HWND, offscreen: bool) -> Option<AppWin> {
        let (scale, w, h) = if offscreen {
            (1.0, 960.0, 660.0)
        } else {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
            let mut rc = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut rc);
            }
            (dpi, (rc.right as f32 / dpi).max(200.0), (rc.bottom as f32 / dpi).max(200.0))
        };
        let r = Renderer::new(w, h, scale, false).ok()?;
        let serif = crate::app().map_or(false, |a| a.cfg.menu_font == "serif");
        let f = Fonts::new(&r.dw, serif)?;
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
            f,
            serif,
            look: FROSTED,
            oled: false,
            frosted_live: false,
            pressed: None,
            togs: HashMap::new(),
            segs: HashMap::new(),
            scroll: Spring::with(0.0, Preset::new(0.24, 1.0)),
            content_h: 0.0,
            edit: HWND::default(),
            edit_field: None,
            caret_t: std::time::Instant::now(),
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

    /// Apply the configured window style and font.
    fn apply_style(&mut self) {
        let (oled, serif) = self.cfg().map_or((false, false), |c| (c.menu_style == "oled", c.menu_font == "serif"));
        self.oled = oled;
        if !self.offscreen {
            self.frosted_live = set_backdrop(self.hwnd, !oled);
        }
        self.look = if oled {
            OLED
        } else if self.frosted_live || self.offscreen {
            FROSTED
        } else {
            SOLID
        };
        if serif != self.serif {
            if let Some(f) = Fonts::new(&self.r.dw, serif) {
                self.f = f;
                self.serif = serif;
            }
        }
        self.animating = true;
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
            if let Some(f) = Fonts::new(&r.dw, self.serif) {
                self.f = f;
            }
            self.r = r;
            self.scale = dpi;
            self.w = w;
            self.h = h;
            let max = (self.content_h - self.h).max(0.0);
            self.scroll.snap(self.scroll.target.min(max));
            self.paint();
        }
    }

    // ---------- springs ----------
    fn tog_spring(&mut self, t: Tog, on: bool) -> f32 {
        let v = if on { 1.0 } else { 0.0 };
        let s = self.togs.entry(t).or_insert_with(|| Spring::with(v, Preset::new(0.24, 1.0)));
        if s.target != v {
            s.set(v);
        }
        s.x
    }

    fn seg_spring(&mut self, id: u8, sel: usize) -> f32 {
        let v = sel as f32;
        let s = self.segs.entry(id).or_insert_with(|| Spring::with(v, Preset::new(0.28, 1.0)));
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
        for (id, s) in self.hovers.iter_mut() {
            let want = if self.hover == Some(*id) { 1.0 } else { 0.0 };
            if s.target != want {
                s.set(want);
            }
        }
        self.hovers.retain(|id, s| self.hover == Some(*id) || !s.settled_eps(0.002) || s.x > 0.002);
        let off = self.offscreen;
        let springs = self
            .hovers
            .values_mut()
            .chain(self.togs.values_mut())
            .chain(self.segs.values_mut())
            .chain([&mut self.page_s, &mut self.nav_s, &mut self.scroll]);
        for s in springs {
            if off {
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

    /// 0..1 hover amount for an element (fades in and out).
    fn hover_amt(&self, id: Hit) -> f32 {
        self.hovers.get(&id).map_or(0.0, |s| s.x.clamp(0.0, 1.0))
    }

    fn pressed_amt(&self, id: Hit) -> f32 {
        if self.pressed == Some(id) && self.hover == Some(id) {
            1.0
        } else {
            0.0
        }
    }

    /// --capture has no desktop behind it: stand in a soft wallpaper so the frosted
    /// screenshots show roughly what acrylic looks like.
    fn demo_backdrop(&self) {
        let (w, h) = (self.w, self.h);
        let blobs = [
            (w * 0.18, h * 0.22, w * 0.50, [0.30, 0.45, 0.80], 0.85),
            (w * 0.88, h * 0.82, w * 0.55, [0.55, 0.40, 0.68], 0.70),
            (w * 0.62, h * 0.05, w * 0.42, [0.25, 0.60, 0.70], 0.55),
        ];
        self.r.ambient(w, h, [0.12, 0.14, 0.22], &blobs);
        // Acrylic's own dark luminosity layer.
        self.r.fill_rrect(0.0, 0.0, w, h, 0.0, [0.03, 0.03, 0.04], 0.55);
    }

    fn draw(&mut self) {
        let (w, h) = (self.w, self.h);
        let lk = self.look;
        if self.offscreen && !self.oled {
            self.demo_backdrop();
        }
        self.r.fill_rrect(0.0, 0.0, w, h, 0.0, lk.base, lk.base_a);
        self.draw_sidebar();
        // Page: fade in with a short rise.
        let p = self.page_s.x.clamp(0.0, 1.0);
        let x0 = SIDEBAR + 40.0;
        let cw = (w - SIDEBAR - 80.0).clamp(320.0, 760.0);
        self.r.clip(SIDEBAR, 0.0, w - SIDEBAR, h);
        let faded = p < 0.999;
        if faded {
            self.r.push_opacity(p);
        }
        let y0 = 30.0 + (1.0 - p) * 10.0 - self.scroll.x;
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
        self.content_h = end - y0 + 40.0;
        if faded {
            self.r.pop_opacity();
        }
        let over = self.content_h - h;
        if over > 1.0 {
            let th = (h * h / self.content_h).max(40.0);
            let ty = (self.scroll.x / over).clamp(0.0, 1.0) * (h - th - 12.0) + 6.0;
            self.r.fill_rrect(w - 7.0, ty, 3.0, th, 1.5, WHITE, 0.22);
        }
        self.r.unclip();
    }

    fn draw_sidebar(&mut self) {
        let (h, lk) = (self.h, self.look);
        {
            let r = &self.r;
            if lk.side_a > 0.0 {
                r.fill_rrect(0.0, 0.0, SIDEBAR, h, 0.0, lk.side, lk.side_a);
            }
            r.fill_rrect(SIDEBAR - 1.0, 0.0, 1.0, h, 0.0, WHITE, lk.line_a);
            // Brand: a small island and the name.
            r.fill_rrect(20.0, 28.0, 28.0, 10.0, 5.0, BLACK, 1.0);
            r.stroke_rrect(20.5, 28.5, 27.0, 9.0, 4.5, WHITE, 0.4, 1.0);
            r.text("Dynamic Island", &self.f.brand, 58.0, 21.0, SIDEBAR - 72.0, 24.0, TEXT, 1.0);
        }
        // Search.
        let (sx, sy, sw, sh) = (12.0, 60.0, SIDEBAR - 24.0, 34.0);
        let q = self.query.clone();
        self.field(sx, sy, sw, sh, Hit::Search, "Search settings", &q, false, Some('\u{E721}'));
        if !q.is_empty() {
            let hv = self.hover_amt(Hit::ClearSearch);
            self.r.fill_rrect(sx + sw - 30.0, sy + 5.0, 24.0, 24.0, 4.0, WHITE, 0.08 * hv);
            self.r.glyph('\u{E711}', sx + sw - 32.0, sy + 3.0, 28.0, 28.0, 10.0, lerp(SUB, TEXT, hv), 1.0);
            self.hit(sx + sw - 32.0, sy, 32.0, sh, Hit::ClearSearch);
        }
        // Navigation: the selection and its accent bar glide between items.
        let (top, step, ih) = (110.0, 38.0, 34.0);
        let searching = !self.query.trim().is_empty();
        if !searching {
            let y = top + self.nav_s.x * step;
            let v = (self.nav_s.target - self.nav_s.x).abs().min(1.0);
            let bh = 16.0 + 8.0 * v;
            self.r.fill_rrect(12.0, y, SIDEBAR - 24.0, ih, 6.0, WHITE, lk.fill_a);
            self.r.fill_rrect(12.0, y + (ih - bh) / 2.0, 3.0, bh, 1.5, ACCENT, 1.0);
        }
        for (i, (name, icon)) in PAGES.iter().enumerate() {
            let y = top + i as f32 * step;
            let hv = self.hover_amt(Hit::Nav(i));
            let on = if searching { 0.0 } else { (1.0 - (self.nav_s.x - i as f32).abs()).clamp(0.0, 1.0) };
            let r = &self.r;
            if hv > 0.0 {
                r.fill_rrect(12.0, y, SIDEBAR - 24.0, ih, 6.0, WHITE, lk.fill_a * 0.6 * hv * (1.0 - on));
            }
            let c = lerp(lerp(SUB, TEXT, hv * 0.7), TEXT, on);
            r.glyph(*icon, 22.0, y + 3.0, 28.0, 28.0, 14.0, c, 1.0);
            r.text(name, &self.f.title, 58.0, y, SIDEBAR - 72.0, ih, c, 1.0);
            self.hit(12.0, y, SIDEBAR - 24.0, ih, Hit::Nav(i));
        }
        // Status.
        let on = self.cfg().map_or(false, |c| c.enabled);
        let r = &self.r;
        r.fill_ellipse(27.0, h - 27.0, 3.5, if on { GREEN } else { FAINT }, 1.0);
        r.text(if on { "Island on" } else { "Island off" }, &self.f.small, 38.0, h - 37.0, 120.0, 20.0, SUB, 1.0);
        let v = format!("v{}", env!("CARGO_PKG_VERSION"));
        let vw = r.text_width(&v, &self.f.small);
        r.text(&v, &self.f.small, SIDEBAR - 18.0 - vw, h - 37.0, vw + 2.0, 20.0, FAINT, 1.0);
    }

    // ---------- components ----------
    fn title(&self, s: &str, x: f32, y: f32) -> f32 {
        self.r.text(s, &self.f.display, x, y, 700.0, 40.0, TEXT, 1.0);
        y + 58.0
    }

    fn header(&self, s: &str, x: f32, y: f32) -> f32 {
        self.r.text(s, &self.f.head, x + 2.0, y, 600.0, 20.0, SUB, 1.0);
        y + 28.0
    }

    /// Explanatory text under a group. Returns the y after it.
    fn footer(&self, s: &str, x: f32, y: f32, w: f32) -> f32 {
        let hgt = self.r.measure(s, &self.f.wrap, w - 4.0);
        self.r.text(s, &self.f.wrap, x + 2.0, y + 8.0, w - 4.0, hgt + 4.0, SUB, 1.0);
        y + hgt + 18.0
    }

    fn card(&self, x: f32, y: f32, w: f32, h: f32) {
        self.card_hv(x, y, w, h, 0.0);
    }

    fn card_hv(&self, x: f32, y: f32, w: f32, h: f32, hv: f32) {
        let lk = self.look;
        let r = &self.r;
        r.fill_rrect(x, y, w, h, 8.0, lk.card, lk.card_a);
        if hv > 0.0 {
            r.fill_rrect(x, y, w, h, 8.0, WHITE, 0.035 * hv);
        }
        r.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 7.5, WHITE, lk.line_a + 0.04 * hv, 1.0);
    }

    fn sep(&self, x: f32, y: f32, w: f32) {
        self.r.fill_rrect(x + 16.0, y, w - 32.0, 1.0, 0.0, WHITE, self.look.line_a);
    }

    /// Hover wash for one row of a grouped card.
    fn row_hover(&self, x: f32, y: f32, w: f32, h: f32, hv: f32) {
        if hv > 0.0 {
            self.r.fill_rrect(x + 4.0, y + 4.0, w - 8.0, h - 8.0, 5.0, WHITE, 0.04 * hv);
        }
    }

    fn toggle_row(&mut self, x: f32, y: f32, w: f32, label: &str, t: Tog, on: bool, last: bool) {
        let k = self.tog_spring(t, on);
        let hv = self.hover_amt(Hit::Tog(t));
        self.row_hover(x, y, w, ROW, hv);
        self.r.text(label, &self.f.title, x + 16.0, y, w - 100.0, ROW, TEXT, 1.0);
        self.switch(x + w - 56.0, y + (ROW - 20.0) / 2.0, k, hv);
        if !last {
            self.sep(x, y + ROW - 0.5, w);
        }
        self.hit(x, y, w, ROW, Hit::Tog(t));
    }

    /// Toggle switch: outlined when off, filled with the accent when on.
    fn switch(&self, tx: f32, ty: f32, k: f32, hv: f32) {
        let r = &self.r;
        let (tw, th) = (40.0, 20.0);
        let kk = k.clamp(0.0, 1.0);
        r.fill_rrect(tx, ty, tw, th, th / 2.0, WHITE, (0.04 + 0.04 * hv) * (1.0 - kk));
        r.stroke_rrect(tx + 0.5, ty + 0.5, tw - 1.0, th - 1.0, th / 2.0 - 0.5, SUB, 0.8 * (1.0 - kk), 1.0);
        if kk > 0.0 {
            r.fill_rrect(tx, ty, tw, th, th / 2.0, lerp(ACCENT, WHITE, 0.08 * hv), kk);
        }
        let rad = 6.0 + 1.0 * hv;
        let kx = tx + 10.0 + (tw - 20.0) * k;
        r.fill_ellipse(kx, ty + th / 2.0, rad, lerp(lerp(SUB, TEXT, 0.5 * hv), ON_ACCENT, kk), 1.0);
    }

    fn segmented(&mut self, x: f32, y: f32, w: f32, h: f32, id: u8, labels: &[&str], sel: usize) {
        let s = self.seg_spring(id, sel);
        let lk = self.look;
        let n = labels.len() as f32;
        let sw = (w - 6.0) / n;
        let r = &self.r;
        r.fill_rrect(x, y, w, h, 6.0, lk.field, lk.field_a);
        r.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 5.5, WHITE, lk.line_a, 1.0);
        let sx = x + 3.0 + s * sw;
        r.fill_rrect(sx, y + 3.0, sw, h - 6.0, 4.0, WHITE, 0.11);
        r.stroke_rrect(sx + 0.5, y + 3.5, sw - 1.0, h - 7.0, 3.5, WHITE, 0.08, 1.0);
        for (i, l) in labels.iter().enumerate() {
            let cx = x + 3.0 + i as f32 * sw;
            let hv = self.hover_amt(Hit::Seg(id, i as u8));
            let on = (1.0 - (s - i as f32).abs()).clamp(0.0, 1.0);
            let tw = r.text_width(l, &self.f.title).min(sw - 12.0);
            r.text(l, &self.f.title, cx + (sw - tw) / 2.0, y, tw + 2.0, h, lerp(lerp(SUB, TEXT, hv * 0.7), TEXT, on), 1.0);
        }
        for i in 0..labels.len() {
            self.hit(x + 3.0 + i as f32 * sw, y, sw, h, Hit::Seg(id, i as u8));
        }
    }

    /// A row in a grouped card with a label on the left and a segmented control on the right.
    fn seg_row(&mut self, x: f32, y: f32, w: f32, label: &str, id: u8, labels: &[&str], sel: usize, last: bool) {
        self.r.text(label, &self.f.title, x + 16.0, y, w * 0.4, ROW, TEXT, 1.0);
        let widest = labels.iter().map(|l| self.r.text_width(l, &self.f.title)).fold(0.0, f32::max);
        let sw = ((widest + 28.0) * labels.len() as f32 + 6.0).min(w * 0.6);
        self.segmented(x + w - 16.0 - sw, y + 10.0, sw, ROW - 20.0, id, labels, sel);
        if !last {
            self.sep(x, y + ROW - 0.5, w);
        }
    }

    /// kind: 0 = primary (accent), 1 = secondary, 2 = destructive. Returns the width.
    fn button(&mut self, x: f32, y: f32, label: &str, id: Hit, kind: u8) -> f32 {
        let lk = self.look;
        let r = &self.r;
        let tw = r.text_width(label, &self.f.title);
        let (w, h) = (tw + 32.0, 32.0);
        let hv = self.hover_amt(id);
        let pr = self.pressed_amt(id);
        if kind == 0 {
            r.fill_rrect(x, y, w, h, 6.0, lerp(ACCENT, WHITE, 0.10 * hv - 0.12 * pr), 1.0);
        } else {
            r.fill_rrect(x, y, w, h, 6.0, WHITE, lk.fill_a + 0.04 * hv - 0.03 * pr);
            r.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 5.5, WHITE, lk.line_a, 1.0);
        }
        let fg = match kind {
            0 => ON_ACCENT,
            2 => RED,
            _ => TEXT,
        };
        r.text(label, &self.f.title, x + 16.0, y, tw + 2.0, h, fg, 1.0);
        self.hit(x, y, w, h, id);
        w
    }

    /// The live contents of the text field being edited: text, selection (UTF-16 units).
    fn edit_state(&self) -> (Vec<u16>, usize, usize) {
        let mut buf = vec![0u16; 4096];
        let n = unsafe { GetWindowTextW(self.edit, &mut buf) }.max(0) as usize;
        buf.truncate(n);
        let (mut s, mut e) = (0u32, 0u32);
        unsafe {
            SendMessageW(self.edit, EM_GETSEL, Some(WPARAM(&mut s as *mut u32 as usize)), Some(LPARAM(&mut e as *mut u32 as isize)));
        }
        (buf, (s as usize).min(n), (e as usize).min(n))
    }

    /// Text field. While it's being edited it shows the live text, selection and caret.
    fn field(&mut self, x: f32, y: f32, w: f32, h: f32, id: Hit, placeholder: &str, value: &str, password: bool, icon: Option<char>) {
        let lk = self.look;
        let focused = self.edit_field == Some(id) && !self.edit.is_invalid();
        let hv = if focused { 0.0 } else { self.hover_amt(id) };
        {
            let r = &self.r;
            r.fill_rrect(x, y, w, h, 6.0, lk.field, lk.field_a);
            r.fill_rrect(x, y, w, h, 6.0, WHITE, 0.03 * hv);
            r.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 5.5, WHITE, lk.line_a + 0.05 * hv, 1.0);
            if focused {
                r.clip(x, y + h - 2.0, w, 2.0);
                r.fill_rrect(x, y, w, h, 6.0, ACCENT, 1.0);
                r.unclip();
            }
        }
        let mut tx = x + 12.0;
        if let Some(ic) = icon {
            self.r.glyph(ic, x + 4.0, y + (h - 28.0) / 2.0, 28.0, 28.0, 13.0, SUB, 1.0);
            tx = x + 32.0;
        }
        let right = if id == Hit::Search && !self.query.is_empty() { 30.0 } else { 12.0 };
        let tw = (x + w - right - tx).max(10.0);
        if focused {
            let (buf, s, e) = self.edit_state();
            let shown: Vec<u16> = if password { vec![0x2022; buf.len()] } else { buf };
            let width = |k: usize| self.r.text_width(&String::from_utf16_lossy(&shown[..k]), &self.f.title);
            let (ws, we) = (width(s), width(e));
            let off = (we - (tw - 2.0)).max(0.0);
            let r = &self.r;
            r.clip(tx - 1.0, y, tw + 2.0, h);
            if e > s {
                r.fill_rrect(tx - off + ws, y + (h - 20.0) / 2.0, we - ws, 20.0, 2.0, ACCENT, 0.45);
            }
            if shown.is_empty() {
                r.text(placeholder, &self.f.title, tx, y, tw, h, FAINT, 1.0);
            } else {
                r.text(&String::from_utf16_lossy(&shown), &self.f.title, tx - off, y, 4000.0, h, TEXT, 1.0);
            }
            let blink = (self.caret_t.elapsed().as_millis() / 530) % 2 == 0;
            if blink && e == s {
                r.fill_rrect(tx - off + we, y + (h - 18.0) / 2.0, 1.2, 18.0, 0.0, TEXT, 1.0);
            }
            r.unclip();
        } else if value.is_empty() {
            self.r.text(placeholder, &self.f.title, tx, y, tw, h, FAINT, 1.0);
        } else {
            self.r.text(value, &self.f.title, tx, y, tw, h, TEXT, 1.0);
        }
        self.hit(x, y, w, h, id);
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
            Tog::ScreenGlow => c.screen_glow,
            Tog::PullDown => c.pull_down,
            Tog::Usage => c.usage,
            Tog::Autostart => self.offscreen || sys::autostart_enabled(),
            Tog::OpenOnLaunch => c.open_app_on_launch,
        }
    }

    fn cfg(&self) -> Option<&'static mut crate::config::Config> {
        crate::app().map(|a| &mut a.cfg)
    }

    /// A small island drawn in the current shape and material, centred on (cx, top).
    fn mini_island(&self, cx: f32, top: f32, w: f32, h: f32, c: &crate::config::Config, live: bool) {
        let r = &self.r;
        let (x, y) = (cx - w / 2.0, top);
        let a = match c.material.as_str() {
            "glass" => 0.62,
            "liquid" => 0.35,
            _ => 1.0,
        };
        if c.shape == Shape::Notch {
            r.clip(x - 2.0, y, w + 4.0, h + 2.0);
            r.fill_rrect(x, y - h / 2.0, w, h * 1.5, h / 2.0, BLACK, a);
            r.unclip();
        } else {
            r.fill_rrect(x, y, w, h, h / 2.0, BLACK, a);
        }
        if c.material != "solid" {
            r.stroke_rrect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, h / 2.0 - 0.5, WHITE, 0.35, 1.0);
        }
        if live {
            // Skeleton of a now-playing layout.
            let s = h * 0.62;
            r.fill_rrect(x + (h - s) / 2.0 + 2.0, y + (h - s) / 2.0, s, s, s * 0.25, WHITE, 0.22);
            let tx = x + h + 4.0;
            r.fill_rrect(tx, y + h * 0.30, w * 0.34, h * 0.13, h * 0.06, WHITE, 0.75);
            r.fill_rrect(tx, y + h * 0.56, w * 0.22, h * 0.11, h * 0.05, WHITE, 0.35);
            for i in 0..3 {
                let f = i as f32;
                let bh = h * [0.30, 0.46, 0.22][i];
                r.fill_rrect(x + w - h * 0.95 + f * h * 0.17, y + (h - bh) / 2.0, h * 0.09, bh, h * 0.045, WHITE, 0.8);
            }
        }
    }

    // ---------- pages ----------
    fn page_home(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("Home", x, y);
        // Status.
        let hh = 112.0;
        self.card(x, y, w, hh);
        let (pw, ph) = (140.0, 38.0);
        {
            let r = &self.r;
            r.fill_rrect(x + 16.0, y + 16.0, pw + 40.0, hh - 32.0, 6.0, WHITE, 0.035);
        }
        self.mini_island(x + 16.0 + (pw + 40.0) / 2.0, y + (hh - ph) / 2.0, pw, ph, &c, c.enabled);
        let tx = x + pw + 80.0;
        let status = if c.enabled {
            let shape = if c.shape == Shape::Notch { "Notch" } else { "Pill" };
            let mat = match c.material.as_str() { "glass" => "Glass", "liquid" => "Liquid glass", _ => "Solid" };
            format!("Running  ·  {shape}  ·  {mat}")
        } else {
            "Off. Turn it on to show it on screen.".to_string()
        };
        let ctl_w = if c.enabled { 56.0 } else { self.r.text_width("Turn on", &self.f.title) + 48.0 };
        {
            let r = &self.r;
            r.text("Dynamic Island", &self.f.h2, tx, y + 28.0, w - (tx - x) - ctl_w - 8.0, 26.0, TEXT, 1.0);
            r.text(&status, &self.f.sub, tx, y + 58.0, w - (tx - x) - ctl_w - 8.0, 20.0, SUB, 1.0);
        }
        if c.enabled {
            let k = self.tog_spring(Tog::Enabled, true);
            let hv = self.hover_amt(Hit::Tog(Tog::Enabled));
            self.switch(x + w - 56.0, y + (hh - 20.0) / 2.0, k, hv);
            self.hit(x + w - 72.0, y + hh / 2.0 - 22.0, 72.0, 44.0, Hit::Tog(Tog::Enabled));
        } else {
            let _ = self.tog_spring(Tog::Enabled, false);
            self.button(x + w - ctl_w + 0.0, y + (hh - 32.0) / 2.0, "Turn on", Hit::TurnOn, 0);
        }
        y += hh + 28.0;

        // Features.
        y = self.header("Features", x, y);
        let cols = if w > 620.0 { 3 } else { 2 };
        let gap = 12.0;
        let tw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = 116.0;
        for (i, tile) in TILES.iter().enumerate() {
            let (tx, ty) = (x + (i % cols) as f32 * (tw + gap), y + (i / cols) as f32 * (th + gap));
            let hv = self.hover_amt(Hit::Tile(i as u8));
            self.card_hv(tx, ty, tw, th, hv);
            let lk = self.look;
            let r = &self.r;
            r.fill_rrect(tx + 16.0, ty + 16.0, 32.0, 32.0, 6.0, WHITE, lk.fill_a);
            r.glyph(tile.icon, tx + 18.0, ty + 18.0, 28.0, 28.0, 15.0, TEXT, 1.0);
            r.text(tile.name, &self.f.strong, tx + 16.0, ty + 56.0, tw - 32.0, 20.0, TEXT, 1.0);
            r.text(tile.blurb, &self.f.wrap, tx + 16.0, ty + 78.0, tw - 32.0, 34.0, SUB, 1.0);
            if let Some(tg) = tile.tog {
                let on = self.tog_value(tg);
                let r = &self.r;
                let label = if on { "On" } else { "Off" };
                let lw = r.text_width(label, &self.f.small);
                r.text(label, &self.f.small, tx + tw - 16.0 - lw, ty + 16.0, lw + 2.0, 18.0, if on { TEXT } else { FAINT }, 1.0);
                if on {
                    r.fill_ellipse(tx + tw - 24.0 - lw, ty + 25.0, 3.0, ACCENT, 1.0);
                }
            } else {
                self.r.glyph('\u{E76C}', tx + tw - 36.0, ty + 11.0, 28.0, 28.0, 10.0, lerp(FAINT, TEXT, hv), 1.0);
            }
            self.hit(tx, ty, tw, th, Hit::Tile(i as u8));
        }
        y += ((TILES.len() + cols - 1) / cols) as f32 * (th + gap) + 16.0;

        // Quick actions.
        y = self.header("Quick actions", x, y);
        let mut bx = x;
        let acts = ["Send a test notification", "Start a 5-minute timer", "Ask the assistant", "Check usage"];
        for (i, l) in acts.iter().enumerate() {
            let bw = self.r.text_width(l, &self.f.title) + 32.0;
            if bx + bw > x + w {
                bx = x;
                y += 42.0;
            }
            bx += self.button(bx, y, l, Hit::Quick(i as u8), 1) + 8.0;
        }
        y += 32.0 + 28.0;

        // Now playing.
        let media = crate::app().and_then(|a| a.media.as_ref().map(|m| (m.title.clone(), m.artist.clone(), m.playing)));
        if let Some((title, artist, playing)) = media {
            y = self.header("Now playing", x, y);
            self.card(x, y, w, 64.0);
            let lk = self.look;
            let r = &self.r;
            r.fill_rrect(x + 12.0, y + 12.0, 40.0, 40.0, 6.0, WHITE, lk.fill_a);
            r.glyph(if playing { '\u{E769}' } else { '\u{E768}' }, x + 18.0, y + 18.0, 28.0, 28.0, 14.0, TEXT, 1.0);
            r.text(&title, &self.f.strong, x + 66.0, y + 12.0, w - 84.0, 20.0, TEXT, 1.0);
            r.text(&artist, &self.f.sub, x + 66.0, y + 32.0, w - 84.0, 20.0, SUB, 1.0);
            y += 64.0;
        }
        y
    }

    fn page_features(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let mut y = self.title("Features", x, y);
        y = self.footer("Choose what the island shows. Changes apply immediately.", x, y - 22.0, w);
        y += 6.0;
        let rows: [(&str, &str, Tog); 6] = [
            ("Media controls", "Shows what's playing in Spotify, browsers and other media apps. Hover to expand; click to play, pause or skip.", Tog::FMedia),
            ("Notifications", "Messages from apps and scripts, for example island.exe --notify \"Title\" \"Body\".", Tog::FNotify),
            ("Volume", "Shows the level whenever the system volume changes.", Tog::FVolume),
            ("Battery", "Plugged in, unplugged, and a warning at 20%.", Tog::FBattery),
            ("Assistant", "Ctrl+Alt+Space opens a question box on the island.", Tog::FAssistant),
            ("Timer", "Running timers show on the island with their remaining time.", Tog::FTimer),
        ];
        let dw = w - 104.0;
        let heights: Vec<f32> = rows.iter().map(|(_, about, _)| 52.0 + self.r.measure(about, &self.f.wrap, dw)).collect();
        let total: f32 = heights.iter().sum();
        self.card(x, y, w, total);
        let mut ry = y;
        for (i, ((name, about, tg), rh)) in rows.iter().zip(heights).enumerate() {
            let on = self.tog_value(*tg);
            let hv = self.hover_amt(Hit::Tog(*tg));
            let k = self.tog_spring(*tg, on);
            self.row_hover(x, ry, w, rh, hv);
            let r = &self.r;
            r.text(name, &self.f.strong, x + 16.0, ry + 14.0, dw, 20.0, TEXT, 1.0);
            r.text(about, &self.f.wrap, x + 16.0, ry + 36.0, dw, rh - 36.0, SUB, 1.0);
            self.switch(x + w - 56.0, ry + (rh - 20.0) / 2.0, k, hv);
            if i + 1 < rows.len() {
                self.sep(x, ry + rh - 0.5, w);
            }
            self.hit(x, ry, w, rh, Hit::Tog(*tg));
            ry += rh;
        }
        ry
    }

    fn page_timer(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let mut y = self.title("Timer", x, y);
        let (left, total, label) = crate::app()
            .and_then(|a| a.timer.as_ref().map(|t| (a.timer_left().unwrap_or(0.0), t.total, t.label.clone())))
            .unwrap_or((0.0, 0.0, String::new()));
        let running = total > 0.0;
        let hh = 176.0;
        self.card(x, y, w, hh);
        let lk = self.look;
        let r = &self.r;
        let secs = left.ceil() as u32;
        let big = if running {
            if secs >= 3600 { format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60) } else { format!("{}:{:02}", secs / 60, secs % 60) }
        } else {
            "0:00".to_string()
        };
        let bw = r.text_width(&big, &self.f.num);
        r.text(&big, &self.f.num, x + (w - bw) / 2.0, y + 18.0, bw + 4.0, 80.0, if running { TEXT } else { FAINT }, 1.0);
        let sub = if running { if label.is_empty() { "Timer".to_string() } else { label } } else { "No timer running. Choose a length below.".to_string() };
        let sw = r.text_width(&sub, &self.f.sub);
        r.text(&sub, &self.f.sub, x + (w - sw) / 2.0, y + 100.0, sw + 4.0, 20.0, SUB, 1.0);
        let frac = if running { (left / total.max(1.0)).clamp(0.0, 1.0) } else { 0.0 };
        r.fill_rrect(x + 40.0, y + 140.0, w - 80.0, 4.0, 2.0, WHITE, lk.fill_a + 0.02);
        if running {
            r.fill_rrect(x + 40.0, y + 140.0, ((w - 80.0) * frac).max(4.0), 4.0, 2.0, ACCENT, 1.0);
        }
        y += hh + 16.0;
        if running {
            self.button(x, y, "Cancel timer", Hit::TimerCancel, 2);
            y += 32.0 + 24.0;
        } else {
            y += 8.0;
        }
        y = self.header("Presets", x, y);
        let cols = 4;
        let gap = 12.0;
        let cw = (w - gap * 3.0) / cols as f32;
        let ch = 56.0;
        for (i, m) in TIMER_PRESETS.iter().enumerate() {
            let (cx, cy) = (x + (i % cols) as f32 * (cw + gap), y + (i / cols) as f32 * (ch + gap));
            let hv = self.hover_amt(Hit::TimerPreset(i as u8));
            self.card_hv(cx, cy, cw, ch, hv);
            let r = &self.r;
            let n = format!("{m}");
            let nw = r.text_width(&n, &self.f.h2);
            let unit = if *m == 25 { "min focus" } else { "min" };
            let uw = r.text_width(unit, &self.f.sub);
            let tot = nw + 5.0 + uw;
            let lx = cx + (cw - tot) / 2.0;
            r.text(&n, &self.f.h2, lx, cy, nw + 4.0, ch, TEXT, 1.0);
            r.text(unit, &self.f.sub, lx + nw + 5.0, cy + 2.0, uw + 4.0, ch, SUB, 1.0);
            self.hit(cx, cy, cw, ch, Hit::TimerPreset(i as u8));
        }
        y += 2.0 * (ch + gap) + 16.0;
        y = self.header("Custom", x, y);
        let m = self.cfg().map_or(25, |c| c.timer_minutes);
        self.field(x, y, w, 36.0, Hit::TimerField, &format!("Minutes, then Enter (last used: {m})"), "", false, Some('\u{E916}'));
        y + 36.0
    }

    fn page_keys(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let y = self.title("Shortcuts", x, y);
        let rows: [(&[&str], &str); 9] = [
            (&["Ctrl", "Alt", "Space"], "Ask the assistant"),
            (&["Ctrl", "F"], "Search settings in this window"),
            (&["Hover"], "Expand the island"),
            (&["Click"], "Play, pause or skip (expanded media)"),
            (&["Right-click"], "Island quick settings"),
            (&["Enter"], "Send a question"),
            (&["Esc"], "Close the question box or this window"),
            (&["island.exe", "--notify"], "Show a notification from a script"),
            (&["island.exe", "--background"], "Start without opening this window"),
        ];
        self.card(x, y, w, rows.len() as f32 * ROW);
        let lk = self.look;
        for (i, (keys, what)) in rows.iter().enumerate() {
            let ry = y + i as f32 * ROW;
            let r = &self.r;
            let mut kx = x + 16.0;
            for k in keys.iter() {
                let kw = r.text_width(k, &self.f.small) + 16.0;
                r.fill_rrect(kx, ry + 14.0, kw, 24.0, 4.0, WHITE, lk.fill_a);
                r.stroke_rrect(kx + 0.5, ry + 14.5, kw - 1.0, 23.0, 3.5, WHITE, lk.line_a + 0.04, 1.0);
                r.text(k, &self.f.small, kx + 8.0, ry + 14.0, kw, 24.0, TEXT, 1.0);
                kx += kw + 6.0;
            }
            r.text(what, &self.f.title, x + w * 0.45, ry, w * 0.55 - 16.0, ROW, SUB, 1.0);
            if i + 1 < rows.len() {
                self.sep(x, ry + ROW - 0.5, w);
            }
        }
        let y = y + rows.len() as f32 * ROW;
        self.footer("These are also in the tray icon's menu and the island's right-click menu.", x, y, w)
    }

    fn page_results(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let q = self.query.trim().to_string();
        let list: Vec<&'static Entry> = CATALOG.iter().filter(|e| matches(e, &q)).collect();
        let mut y = self.title("Search", x, y);
        let n = list.len();
        y = self.footer(&format!("{n} result{} for “{q}”", if n == 1 { "" } else { "s" }), x, y - 22.0, w);
        y += 6.0;
        if list.is_empty() {
            self.card(x, y, w, 64.0);
            self.r.text("No matching settings. Try “glass”, “timer”, “key” or “music”.", &self.f.title, x + 16.0, y, w - 32.0, 64.0, SUB, 1.0);
            return y + 64.0;
        }
        let rh = 56.0;
        self.card(x, y, w, rh * n as f32);
        for (i, e) in list.iter().enumerate() {
            let ry = y + i as f32 * rh;
            let hv = self.hover_amt(Hit::Result(i as u16));
            self.row_hover(x, ry, w, rh, hv);
            let icon = PAGES.get(e.page).map_or('\u{E713}', |p| p.1);
            let r = &self.r;
            r.glyph(icon, x + 12.0, ry + (rh - 28.0) / 2.0, 28.0, 28.0, 14.0, SUB, 1.0);
            r.text(e.title, &self.f.title, x + 52.0, ry + 9.0, w - 140.0, 20.0, TEXT, 1.0);
            r.text(e.sub, &self.f.small, x + 52.0, ry + 29.0, w - 140.0, 18.0, SUB, 1.0);
            if let Some(tg) = e.tog {
                let on = self.tog_value(tg);
                let k = self.tog_spring(tg, on);
                self.switch(x + w - 56.0, ry + (rh - 20.0) / 2.0, k, hv);
            } else {
                self.r.glyph('\u{E76C}', x + w - 40.0, ry + (rh - 28.0) / 2.0, 28.0, 28.0, 10.0, lerp(FAINT, TEXT, hv), 1.0);
            }
            if i + 1 < n {
                self.sep(x, ry + rh - 0.5, w);
            }
            self.hit(x, ry, w, rh, Hit::Result(i as u16));
        }
        y + rh * n as f32
    }

    fn page_island(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("Island", x, y);
        // Preview: the top of a screen with the island in the current shape, material and size.
        let ph = 120.0;
        self.card(x, y, w, ph);
        {
            let r = &self.r;
            let (sx, sy, sw, sh) = (x + 12.0, y + 12.0, w - 24.0, ph - 24.0);
            r.fill_rrect_grad(sx, sy, sw, sh, 6.0, &[(0.0, [0.30, 0.36, 0.48], 1.0), (1.0, [0.16, 0.18, 0.24], 1.0)], (sx, sy), (sx + sw, sy + sh));
        }
        let s = c.scale;
        let (iw, ih) = (150.0 * s, 38.0 * s);
        let top = if c.shape == Shape::Notch { y + 12.0 } else { y + 22.0 };
        self.r.clip(x + 12.0, y + 12.0, w - 24.0, ph - 24.0);
        self.mini_island(x + w / 2.0, top, iw, ih, &c, true);
        self.r.unclip();
        y += ph + 28.0;

        y = self.header("Appearance", x, y);
        let mat = match c.material.as_str() { "glass" => 1, "liquid" => 2, _ => 0 };
        let size = crate::app::SIZES.iter().position(|(v, _)| (v - c.scale).abs() < 0.01).unwrap_or(1);
        let names: Vec<&str> = crate::app::SIZES.iter().map(|(_, n)| *n).collect();
        self.card(x, y, w, ROW * 3.0);
        self.seg_row(x, y, w, "Shape", 0, &["Pill", "Notch"], (c.shape == Shape::Notch) as usize, false);
        self.seg_row(x, y + ROW, w, "Material", 1, &["Solid", "Glass", "Liquid"], mat, false);
        self.seg_row(x, y + ROW * 2.0, w, "Size", 2, &names, size, true);
        y += ROW * 3.0;
        y = self.footer("Liquid glass refracts what's behind the island in real time, with a clear centre and bent edges.", x, y, w);
        y += 10.0;

        y = self.header("Behaviour", x, y);
        self.card(x, y, w, ROW * 3.0);
        self.toggle_row(x, y, w, "Hide when idle", Tog::Idle, !c.idle_visible, false);
        self.toggle_row(x, y + ROW, w, "Hide in full-screen games", Tog::Games, c.hide_in_games, false);
        self.toggle_row(x, y + ROW * 2.0, w, "Reduce motion", Tog::Reduce, c.reduce_motion, true);
        y += ROW * 3.0;
        self.footer("Click the island to expand it. Right-click it for quick settings.", x, y, w)
    }

    fn page_look(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("Appearance", x, y);
        y = self.header("Window", x, y);
        self.card(x, y, w, ROW * 2.0);
        self.seg_row(x, y, w, "Style", 3, &["Frosted", "OLED"], (c.menu_style == "oled") as usize, false);
        self.seg_row(x, y + ROW, w, "Font", 4, &["Segoe UI", "Times New Roman"], (c.menu_font == "serif") as usize, true);
        y += ROW * 2.0;
        let note = if !self.oled && !self.frosted_live && !self.offscreen {
            "Frosted needs Windows 11 version 22H2 or later; this PC shows a solid dark background instead."
        } else {
            "Frosted lets the desktop show through a blurred, tinted window. OLED is pure black."
        };
        y = self.footer(note, x, y, w);
        y += 10.0;

        y = self.header("Island theme", x, y);
        let n = THEMES.len();
        let cols = 4usize;
        let gap = 12.0;
        let tw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let th = 76.0;
        for (i, t) in THEMES.iter().enumerate() {
            let (cx, cy) = (x + (i % cols) as f32 * (tw + gap), y + (i / cols) as f32 * (th + gap));
            let sel = c.theme == t.name;
            let hv = self.hover_amt(Hit::Theme(i as u8));
            self.card_hv(cx, cy, tw, th, hv);
            let r = &self.r;
            r.fill_rrect(cx + tw / 2.0 - 34.0, cy + 14.0, 68.0, 22.0, 11.0, t.bg_bot, 1.0);
            r.stroke_rrect(cx + tw / 2.0 - 33.5, cy + 14.5, 67.0, 21.0, 10.5, WHITE, 0.12, 1.0);
            r.fill_ellipse(cx + tw / 2.0 - 22.0, cy + 25.0, 5.0, t.accent, 1.0);
            r.fill_rrect(cx + tw / 2.0 - 12.0, cy + 22.0, 34.0, 6.0, 3.0, t.accent2, 0.8);
            let mut name = t.name.to_string();
            name[..1].make_ascii_uppercase();
            let nw = r.text_width(&name, &self.f.sub);
            r.text(&name, &self.f.sub, cx + (tw - nw) / 2.0, cy + 44.0, nw + 2.0, 22.0, if sel { TEXT } else { SUB }, 1.0);
            if sel {
                r.stroke_rrect(cx + 1.0, cy + 1.0, tw - 2.0, th - 2.0, 7.0, ACCENT, 1.0, 2.0);
            }
            self.hit(cx, cy, tw, th, Hit::Theme(i as u8));
        }
        y += ((n + cols - 1) / cols) as f32 * (th + gap) + 16.0;
        y = self.header("Island display", x, y);
        self.card(x, y, w, ROW * 2.0);
        self.toggle_row(x, y, w, "Tint from album art and video thumbnails", Tog::Tint, c.dynamic_accent, false);
        self.toggle_row(x, y + ROW, w, "OLED island (true black, burn-in shift)", Tog::Oled, c.oled, true);
        y += ROW * 2.0;
        self.footer("Custom colours: set custom_bg and custom_accent in the settings file (About › Open settings file).", x, y, w)
    }

    fn page_ai(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("Assistant", x, y);
        y = self.footer("Ask from the island with Ctrl+Alt+Space or by saying “Hey Claude”. Keys are encrypted with your Windows account (DPAPI) and are only sent to the provider they belong to.", x, y - 22.0, w);
        y += 10.0;
        y = self.header("Provider", x, y);
        let n = ai::PROVIDERS.len();
        self.card(x, y, w, ROW * n as f32);
        for (i, p) in ai::PROVIDERS.iter().enumerate() {
            let ry = y + i as f32 * ROW;
            let hv = self.hover_amt(Hit::Provider(i as u8));
            let active = c.provider == p.id;
            let has = c.keys.contains_key(p.id) || std::env::var(p.env).map_or(false, |v| !v.trim().is_empty());
            self.row_hover(x, ry, w, ROW, hv);
            let r = &self.r;
            r.text(p.name, &self.f.title, x + 16.0, ry, w * 0.5, ROW, TEXT, 1.0);
            let st = if has { "Key saved" } else { "No key" };
            let sw = r.text_width(st, &self.f.sub);
            r.text(st, &self.f.sub, x + w - 48.0 - sw, ry, sw + 2.0, ROW, if has { SUB } else { FAINT }, 1.0);
            if active {
                r.glyph('\u{E73E}', x + w - 42.0, ry + (ROW - 28.0) / 2.0, 28.0, 28.0, 13.0, ACCENT, 1.0);
            }
            if i + 1 < n {
                self.sep(x, ry + ROW - 0.5, w);
            }
            self.hit(x, ry, w, ROW, Hit::Provider(i as u8));
        }
        y += ROW * n as f32 + 28.0;

        let Some(p) = ai::provider(&c.provider) else { return y };
        y = self.header(&format!("{} API key", p.name), x, y);
        let key = c.key_for(p.id);
        let shown = key.as_deref().map(crate::secret::mask).unwrap_or_default();
        self.field(x, y, w, 36.0, Hit::KeyField, &format!("Paste a key from {}", p.key_url), &shown, true, None);
        y += 36.0 + 12.0;
        let mut bx = x;
        bx += self.button(bx, y, if self.testing { "Testing…" } else { "Test key" }, Hit::TestKey, 1) + 8.0;
        if c.keys.contains_key(p.id) {
            self.button(bx, y, "Remove key", Hit::RemoveKey, 2);
        }
        y += 32.0 + 12.0;
        if let Some((m, err)) = &self.status {
            let r = &self.r;
            r.glyph(if *err { '\u{E783}' } else { '\u{E73E}' }, x - 4.0, y - 4.0, 28.0, 28.0, 13.0, if *err { RED } else { GREEN }, 1.0);
            let hgt = r.measure(m, &self.f.wrap, w - 30.0);
            r.text(m, &self.f.wrap, x + 24.0, y + 1.0, w - 30.0, hgt + 4.0, SUB, 1.0);
            y += hgt + 14.0;
        }
        y += 12.0;

        y = self.header("Model", x, y);
        let model = c.model_for(p.id);
        self.field(x, y, w, 36.0, Hit::ModelField, "Type a model ID, or use Test key to list them", &model, false, None);
        y += 36.0 + 12.0;
        if !self.models.is_empty() {
            let mut cx = x;
            let list: Vec<String> = self.models.iter().take(24).cloned().collect();
            for (i, m) in list.iter().enumerate() {
                let lk = self.look;
                let r = &self.r;
                let tw = r.text_width(m, &self.f.sub) + 24.0;
                if cx + tw > x + w {
                    cx = x;
                    y += 36.0;
                }
                let sel = *m == model;
                let hv = self.hover_amt(Hit::Model(i as u16));
                if sel {
                    r.fill_rrect(cx, y, tw, 28.0, 6.0, ACCENT, 0.18);
                    r.stroke_rrect(cx + 0.5, y + 0.5, tw - 1.0, 27.0, 5.5, ACCENT, 0.9, 1.0);
                } else {
                    r.fill_rrect(cx, y, tw, 28.0, 6.0, WHITE, lk.fill_a + 0.04 * hv);
                    r.stroke_rrect(cx + 0.5, y + 0.5, tw - 1.0, 27.0, 5.5, WHITE, lk.line_a, 1.0);
                }
                r.text(m, &self.f.sub, cx + 12.0, y, tw, 28.0, TEXT, 1.0);
                self.hit(cx, y, tw, 28.0, Hit::Model(i as u16));
                cx += tw + 8.0;
            }
            y += 28.0 + 20.0;
        } else {
            y += 8.0;
        }
        y = self.header("Screen", x, y);
        self.card(x, y, w, ROW * 3.0);
        let sel = match c.ai_screen.as_str() {
            "auto" => 1,
            "always" => 2,
            _ => 0,
        };
        self.seg_row(x, y, w, "Let it see your screen", 5, &["Off", "When asked", "Always"], sel, false);
        self.toggle_row(x, y + ROW, w, "Glow around the screen while it looks", Tog::ScreenGlow, c.screen_glow, false);
        self.toggle_row(x, y + ROW * 2.0, w, "Pull the island down to ask", Tog::PullDown, c.pull_down, true);
        y += ROW * 3.0;
        y = self.footer(
            &format!(
                "When on, a screenshot of the screen the island is on goes with your question to {} only, and is not saved. “When asked” sends one only when your question points at something on screen, like “what does this error mean?”.",
                p.name
            ),
            x,
            y,
            w,
        );
        y += 18.0;

        y = self.header("Voice", x, y);
        let natural = c.tts_voice == "natural";
        let rows = if natural { 4.0 } else { 3.0 };
        self.card(x, y, w, ROW * rows);
        self.toggle_row(x, y, w, "Listen for “Hey Claude”", Tog::Voice, c.voice, false);
        self.toggle_row(x, y + ROW, w, "Read replies aloud", Tog::Speak, c.speak, false);
        self.seg_row(x, y + ROW * 2.0, w, "Voice", 6, &["Natural", "Windows"], (!natural) as usize, !natural);
        if natural {
            let g = c.key_for("gemini").is_some();
            let names: Vec<&str> = if g { crate::tts::GOOGLE_VOICES } else { crate::tts::VOICES }.iter().map(|v| v.1).collect();
            let vi = crate::tts::VOICES.iter().position(|v| v.0 == c.voice_name).unwrap_or(0);
            self.seg_row(x, y + ROW * 3.0, w, "Sound", 7, &names, vi, true);
        }
        y += ROW * rows;
        let google = c.key_for("gemini").is_some();
        let has_key = google || c.key_for("openai").is_some();
        if natural && !has_key {
            y += 14.0;
            self.field(x, y, w, 36.0, Hit::VoiceKeyField, "Paste a Google (Gemini) key for the natural voice (aistudio.google.com/apikey)", "", true, None);
            y += 36.0;
        }
        let err = crate::tts::last_error();
        let note = if !natural {
            "Speech recognition and the Windows voice run on this PC. Nothing is sent anywhere until you finish a question.".to_string()
        } else if let (true, Some(e)) = (has_key, err) {
            format!("The natural voice didn't work ({e}), so the Windows voice was used. Check the {} key under Provider.", if google { "Google" } else { "OpenAI" })
        } else if has_key {
            format!("Natural voice: replies are spoken by {}'s neural voice with your {} key, so the reply text is sent to them. Pick a sound to hear it.", if google { "Google" } else { "OpenAI" }, if google { "Google (Gemini)" } else { "OpenAI" })
        } else {
            "The natural voice uses Google's speech service with a Gemini key (free at aistudio.google.com/apikey; an OpenAI key works too). It's encrypted like your other keys. Until one is added, the Windows voice is used.".to_string()
        };
        self.footer(&note, x, y, w)
    }

    fn page_usage(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("Usage", x, y);
        self.card(x, y, w, ROW);
        self.toggle_row(x, y, w, "Show Claude Code and Codex plan usage", Tog::Usage, c.usage, true);
        y += ROW;
        y = self.footer("Reads the sign-in Claude Code and Codex already keep on this PC; nothing is changed or refreshed. Claude usage comes from Anthropic using Claude Code's token. Codex usage comes from its local logs and is as recent as your last Codex request. Usage in the Claude apps counts toward the same plan limits.", x, y, w);
        y += 10.0;
        if !c.usage {
            return y;
        }
        let label = if self.usage_loading { "Refreshing…" } else { "Refresh" };
        let bw = self.r.text_width(label, &self.f.title) + 32.0;
        self.button(x + w - bw, y - 6.0, label, Hit::Refresh, 1);
        match self.usage.clone() {
            None => {
                self.r.text("Loading…", &self.f.title, x + 2.0, y - 6.0, 200.0, 32.0, SUB, 1.0);
                y += 40.0;
            }
            Some(rep) => {
                y = self.usage_card(x, y, w, "Claude Code", &rep.claude, false);
                y += 20.0;
                y = self.usage_card(x, y, w, "Codex", &rep.codex, true);
            }
        }
        y
    }

    fn usage_card(&mut self, x: f32, y: f32, w: f32, name: &str, s: &usage::Source, codex: bool) -> f32 {
        let title = if s.plan.is_empty() { name.to_string() } else { format!("{name}  ·  {} plan", s.plan) };
        let mut y = self.header(&title, x, y);
        let lk = self.look;
        let rh = 72.0;
        let note_h = if s.note.is_empty() { 0.0 } else { self.r.measure(&s.note, &self.f.wrap, w - 32.0) + 28.0 };
        let ch = s.windows.len() as f32 * rh + note_h;
        self.card(x, y, w, ch.max(48.0));
        let r = &self.r;
        for (i, win) in s.windows.iter().enumerate() {
            let ry = y + i as f32 * rh;
            r.text(&win.label, &self.f.title, x + 16.0, ry + 12.0, w * 0.5, 22.0, TEXT, 1.0);
            let pct = format!("{:.0}% used", win.used);
            let pw = r.text_width(&pct, &self.f.strong);
            r.text(&pct, &self.f.strong, x + w - 16.0 - pw, ry + 12.0, pw + 2.0, 22.0, TEXT, 1.0);
            let bar = w - 32.0;
            r.fill_rrect(x + 16.0, ry + 40.0, bar, 4.0, 2.0, WHITE, lk.fill_a + 0.02);
            let col = if win.used >= 90.0 { RED } else if win.used >= 70.0 { ORANGE } else { ACCENT };
            r.fill_rrect(x + 16.0, ry + 40.0, (bar * win.used / 100.0).clamp(4.0, bar), 4.0, 2.0, col, 1.0);
            if let Some(t) = win.resets_at {
                let mut l = usage::reset_label(t);
                if let Some(c) = l.get(..1) {
                    l = c.to_uppercase() + &l[1..];
                }
                r.text(&l, &self.f.small, x + 16.0, ry + 48.0, bar, 18.0, SUB, 1.0);
            }
            if i + 1 < s.windows.len() {
                r.fill_rrect(x + 16.0, ry + rh - 0.5, w - 32.0, 1.0, 0.0, WHITE, lk.line_a);
            }
        }
        if !s.note.is_empty() {
            let ny = y + s.windows.len() as f32 * rh;
            let hgt = r.measure(&s.note, &self.f.wrap, w - 32.0);
            r.text(&s.note, &self.f.wrap, x + 16.0, ny + 14.0, w - 32.0, hgt + 4.0, SUB, 1.0);
        }
        y += ch.max(48.0);
        if let (true, Some(at)) = (codex, s.as_of) {
            y = self.footer(&format!("As of {} (Codex's last request).", usage::ago_label(at)), x, y, w);
        }
        y
    }

    fn page_about(&mut self, x: f32, y: f32, w: f32) -> f32 {
        let Some(c) = self.cfg().map(|c| c.clone()) else { return y };
        let mut y = self.title("About", x, y);
        y = self.header("Startup", x, y);
        self.card(x, y, w, ROW * 2.0);
        self.toggle_row(x, y, w, "Start with Windows", Tog::Autostart, if self.offscreen { true } else { sys::autostart_enabled() }, false);
        self.toggle_row(x, y + ROW, w, "Open this window at launch", Tog::OpenOnLaunch, c.open_app_on_launch, true);
        y += ROW * 2.0;
        y = self.footer("At Windows startup only the island appears. Open this window from the tray icon or by launching Dynamic Island again.", x, y, w);
        y += 10.0;
        y = self.header("Dynamic Island", x, y);
        let rows = [
            ("Version", env!("CARGO_PKG_VERSION").to_string()),
            ("Settings file", crate::config::path().to_string_lossy().into_owned()),
            ("Ask the assistant", "Ctrl+Alt+Space".to_string()),
        ];
        self.card(x, y, w, ROW * rows.len() as f32);
        for (i, (k, v)) in rows.iter().enumerate() {
            let ry = y + i as f32 * ROW;
            let r = &self.r;
            r.text(k, &self.f.title, x + 16.0, ry, w * 0.35, ROW, TEXT, 1.0);
            r.text(v, &self.f.sub, x + w * 0.35, ry, w * 0.65 - 16.0, ROW, SUB, 1.0);
            if i + 1 < rows.len() {
                self.sep(x, ry + ROW - 0.5, w);
            }
        }
        y += ROW * rows.len() as f32 + 16.0;
        let mut bx = x;
        bx += self.button(bx, y, "Open settings file", Hit::OpenCfg, 1) + 8.0;
        self.button(bx, y, "Quit Dynamic Island", Hit::Quit, 2);
        y + 32.0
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
                    Tog::ScreenGlow => c.screen_glow = !c.screen_glow,
                    Tog::PullDown => c.pull_down = !c.pull_down,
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
            Hit::Seg(3, i) => {
                a.cfg.menu_style = if i == 1 { "oled" } else { "frosted" }.into();
                a.cfg.save();
                self.apply_style();
            }
            Hit::Seg(4, i) => {
                a.cfg.menu_font = if i == 1 { "serif" } else { "modern" }.into();
                a.cfg.save();
                self.apply_style();
            }
            Hit::Seg(5, i) => {
                a.cfg.ai_screen = ["off", "auto", "always"][i as usize].into();
                a.cfg.save();
            }
            Hit::Seg(6, i) => {
                a.cfg.tts_voice = if i == 1 { "windows" } else { "natural" }.into();
                a.cfg.save();
            }
            Hit::Seg(7, i) => {
                if let Some((id, _)) = crate::tts::VOICES.get(i as usize) {
                    a.cfg.tts_voice = "natural".into();
                    a.cfg.voice_name = id.to_string();
                    a.cfg.save();
                    // Let them hear it.
                    a.tts.speak("Hi, I'm Claude the Second. This is how I'll sound.", a.cfg.natural_voice());
                }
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
            Hit::VoiceKeyField => self.begin_edit(Hit::VoiceKeyField),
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

    /// Start typing into a field. The EDIT control lives outside the visible area; the field
    /// itself draws the text, selection and caret.
    fn begin_edit(&mut self, f: Hit) {
        if self.edit_field == Some(f) && !self.edit.is_invalid() {
            return;
        }
        self.end_edit(true);
        if self.offscreen {
            return;
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x80 /* ES_AUTOHSCROLL */ | if matches!(f, Hit::KeyField | Hit::VoiceKeyField) { 0x20 /* ES_PASSWORD */ } else { 0 });
            let Ok(e) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR::null(), style, -8000, -8000, 400, 24, Some(self.hwnd), None, Some(hinst.into()), None) else { return };
            let init = match f {
                Hit::Search => Some((self.query.clone(), false)),
                Hit::ModelField => crate::app().map(|a| (a.cfg.model_for(&a.cfg.provider), true)),
                _ => None,
            };
            if let Some((t, select_all)) = init {
                let wt = wide(&t);
                let _ = SetWindowTextW(e, PCWSTR(wt.as_ptr()));
                let n = (wt.len() - 1) as isize;
                SendMessageW(e, EM_SETSEL, Some(WPARAM(if select_all { 0 } else { n as usize })), Some(LPARAM(n)));
            }
            let _ = SetFocus(Some(e));
            self.edit = e;
            self.edit_field = Some(f);
            SetTimer(Some(self.hwnd), T_CARET, 530, None);
        }
        self.caret_t = std::time::Instant::now();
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
            let _ = KillTimer(Some(self.hwnd), T_CARET);
            // Keep keyboard focus in the window (Ctrl+F, arrows, Esc) once the field closes.
            if GetFocus() == e {
                let _ = SetFocus(Some(self.hwnd));
            }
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
                Some(Hit::VoiceKeyField) if !text.is_empty() => {
                    a.cfg.set_key("gemini", &text);
                    a.cfg.save();
                    a.tts.speak("Hi, I'm Claude the Second. This is how I'll sound.", a.cfg.natural_voice());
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
        // Caret blink while a field is being edited.
        WM_TIMER if wp.0 == T_CARET => {
            if !a.edit.is_invalid() {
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
            mm.ptMinTrackSize = POINT { x: (760.0 * s) as i32, y: (500.0 * s) as i32 };
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            let (x, y) = xy();
            let h = a.hit_at(x, y);
            a.set_hover(h);
            let text = matches!(h, Some(Hit::KeyField | Hit::VoiceKeyField | Hit::ModelField | Hit::Search | Hit::TimerField));
            let _ = SetCursor(LoadCursorW(None, if text { IDC_IBEAM } else if h.is_some() { IDC_HAND } else { IDC_ARROW }).ok());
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
            if a.pressed.is_none() || (a.edit_field.is_some() && a.pressed != a.edit_field && a.pressed != Some(Hit::ClearSearch)) {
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
            if let Some(a) = get() {
                a.animating = true;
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
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            match VIRTUAL_KEY(wp.0 as u16) {
                VK_ESCAPE if !a.query.is_empty() => {
                    a.query.clear();
                    a.scroll.snap(0.0);
                }
                VK_ESCAPE => {
                    let _ = DestroyWindow(hwnd); // frees `a`; don't touch it again
                    return LRESULT(0);
                }
                k if ctrl && k.0 == 'F' as u16 => a.begin_edit(Hit::Search),
                VK_DOWN | VK_NEXT => a.scroll_by(if wp.0 as u16 == VK_NEXT.0 { a.h * 0.8 } else { 48.0 }),
                VK_UP | VK_PRIOR => a.scroll_by(if wp.0 as u16 == VK_PRIOR.0 { -a.h * 0.8 } else { -48.0 }),
                VK_HOME => a.scroll_by(-1e6),
                VK_END => a.scroll_by(1e6),
                _ => {}
            }
            a.paint();
            return LRESULT(0);
        }
        WM_COMMAND if ((wp.0 >> 16) & 0xFFFF) == 0x0300 /* EN_CHANGE */ => {
            if HWND(lp.0 as *mut c_void) == a.edit {
                if a.edit_field == Some(Hit::Search) {
                    let mut buf = vec![0u16; 512];
                    let n = GetWindowTextW(a.edit, &mut buf);
                    a.query = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
                    a.scroll.snap(0.0);
                    a.page_s.snap(0.7);
                    a.page_s.set(1.0);
                }
                a.caret_t = std::time::Instant::now();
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
                drop(Box::from_raw(p));
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// --capture: render every page offscreen (for CI screenshots), in the Frosted style over a
/// stand-in wallpaper, plus a few pages in OLED. Returns (label, w, h, pixels).
pub fn capture_pages(usage_demo: usage::Report) -> Vec<(String, i32, i32, Vec<u8>)> {
    let mut out = Vec::new();
    let Some(mut aw) = AppWin::new(HWND::default(), true) else { return out };
    aw.usage = Some(usage_demo);
    aw.models = vec!["claude-haiku-5-5".into(), "claude-opus-5-5".into(), "claude-sonnet-5-5".into()];
    aw.status = Some(("Key works. 3 models available; pick one below.".into(), false));
    let saved = aw.cfg().map(|c| c.menu_style.clone()).unwrap_or_default();
    let mut shot = |aw: &mut AppWin, label: String| {
        for _ in 0..3 {
            aw.paint();
        }
        out.push((label, aw.r.wpx, aw.r.hpx, aw.r.pixels().to_vec()));
    };
    for style in ["frosted", "oled"] {
        if let Some(c) = aw.cfg() {
            c.menu_style = style.into();
        }
        aw.apply_style();
        for (i, (name, _)) in PAGES.iter().enumerate() {
            if style == "oled" && ![PAGE_HOME, PAGE_LOOK, PAGE_AI].contains(&i) {
                continue;
            }
            aw.page = i;
            aw.nav_s.snap(i as f32);
            aw.page_s.snap(1.0);
            let prefix = if style == "oled" { "oled_" } else { "" };
            shot(&mut aw, format!("{prefix}{i}_{}", name.to_lowercase().replace(' ', "_")));
        }
    }
    if let Some(c) = aw.cfg() {
        c.menu_style = "frosted".into();
    }
    aw.apply_style();
    // The bottom of the Assistant page (Screen + Voice).
    aw.page = PAGE_AI;
    aw.nav_s.snap(PAGE_AI as f32);
    aw.page_s.snap(1.0);
    aw.paint();
    aw.scroll.snap((aw.content_h - aw.h).max(0.0));
    shot(&mut aw, "5b_assistant_bottom".into());
    aw.scroll.snap(0.0);
    aw.query = "glass".into();
    shot(&mut aw, "9_search".into());
    if let Some(c) = aw.cfg() {
        c.menu_style = saved;
    }
    out
}
