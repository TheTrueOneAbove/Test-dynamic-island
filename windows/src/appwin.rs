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
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const PAGE_ISLAND: usize = 0;
pub const PAGE_LOOK: usize = 1;
pub const PAGE_AI: usize = 2;
pub const PAGE_USAGE: usize = 3;
pub const PAGE_ABOUT: usize = 4;
const PAGES: [(&str, char); 5] = [("Island", '\u{E80F}'), ("Appearance", '\u{E790}'), ("AI assistant", '\u{E8BD}'), ("Usage", '\u{E9D2}'), ("About", '\u{E946}')];

const WM_USAGE: u32 = WM_APP + 40;
const WM_MODELS: u32 = WM_APP + 41;

// iOS dark palette
const BG: Rgb = [0.0, 0.0, 0.0];
const SIDE: Rgb = [0.075, 0.075, 0.08];
const CARD: Rgb = [0.11, 0.11, 0.118];
const FIELD: Rgb = [0.17, 0.17, 0.18];
const SEP: Rgb = [0.22, 0.22, 0.235];
const TEXT: Rgb = [1.0, 1.0, 1.0];
const SUB: Rgb = [0.56, 0.56, 0.58];
const BLUE: Rgb = [0.04, 0.52, 1.0];
const GREEN: Rgb = [0.19, 0.82, 0.35];
const RED: Rgb = [1.0, 0.27, 0.23];
const ORANGE: Rgb = [1.0, 0.62, 0.04];

const SIDEBAR: f32 = 220.0;
const ROW: f32 = 46.0;
/// iOS-like, critically damped UI motion.
const UI: Preset = Preset::new(0.30, 1.0);
const QUICK: Preset = Preset::new(0.20, 1.0);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Tog {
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
    hover_s: Spring,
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
        a.end_edit(false);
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
            hover_s: Spring::with(0.0, QUICK),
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
        })
    }

    fn go(&mut self, p: usize) {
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
        for s in [&mut self.page_s, &mut self.nav_s, &mut self.hover_s, &mut self.scroll] {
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
        // Something changed this frame (e.g. a toggle's target), so keep going one more round.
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
        self.togs.values().chain(self.segs.values()).all(|s| s.settled_eps(0.002))
            && [&self.page_s, &self.nav_s, &self.hover_s, &self.scroll].iter().all(|s| s.settled_eps(0.002))
    }

    fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, id: Hit) {
        self.hits.push(([x, y, w, h], id));
    }

    fn hover_amt(&self, id: Hit) -> f32 {
        if self.hover == Some(id) {
            self.hover_s.x.clamp(0.0, 1.0) * if self.pressed == Some(id) { 1.8 } else { 1.0 }
        } else {
            0.0
        }
    }

    fn draw(&mut self) {
        let (w, h) = (self.w, self.h);
        self.r.fill_rrect(0.0, 0.0, w, h, 0.0, BG, 1.0);
        self.draw_sidebar();
        // Page: cross-fade and a short rise, like a navigation push without the slide.
        let p = self.page_s.x.clamp(0.0, 1.0);
        let x0 = SIDEBAR + 40.0;
        let cw = (w - x0 - 40.0).clamp(300.0, 680.0);
        self.r.clip(SIDEBAR, 0.0, w - SIDEBAR, h);
        let faded = p < 0.999;
        if faded {
            self.r.push_opacity(p);
        }
        let y0 = 34.0 + (1.0 - p) * 14.0 - self.scroll.x;
        let end = match self.page {
            PAGE_ISLAND => self.page_island(x0, y0, cw),
            PAGE_LOOK => self.page_look(x0, y0, cw),
            PAGE_AI => self.page_ai(x0, y0, cw),
            PAGE_USAGE => self.page_usage(x0, y0, cw),
            PAGE_ABOUT | _ => self.page_about(x0, y0, cw),
        };
        self.content_h = end - y0 + 40.0;
        if faded {
            self.r.pop_opacity();
        }
        // Scroll indicator.
        let over = self.content_h - h;
        if over > 1.0 {
            let th = (h * h / self.content_h).max(40.0);
            let ty = (self.scroll.x / over).clamp(0.0, 1.0) * (h - th - 12.0) + 6.0;
            self.r.fill_rrect(w - 7.0, ty, 3.0, th, 1.5, TEXT, 0.22);
        }
        self.r.unclip();
    }

    fn draw_sidebar(&mut self) {
        let r = &self.r;
        r.fill_rrect(0.0, 0.0, SIDEBAR, self.h, 0.0, SIDE, 1.0);
        r.fill_rrect(SIDEBAR - 1.0, 0.0, 1.0, self.h, 0.0, SEP, 0.6);
        // Brand: a tiny island and the app name.
        r.fill_rrect(24.0, 32.0, 34.0, 12.0, 6.0, [0.0; 3], 1.0);
        r.stroke_rrect(24.0, 32.0, 34.0, 12.0, 6.0, TEXT, 0.25, 1.0);
        r.text("Dynamic Island", &r.f_big, 66.0, 26.0, SIDEBAR - 70.0, 24.0, TEXT, 1.0);
        let top = 76.0;
        let sel_y = top + self.nav_s.x * 40.0;
        r.fill_rrect(12.0, sel_y, SIDEBAR - 24.0, 36.0, 9.0, BLUE, 1.0);
        for (i, (name, icon)) in PAGES.iter().enumerate() {
            let y = top + i as f32 * 40.0;
            let hv = self.hover_amt(Hit::Nav(i));
            if hv > 0.0 && i != self.page {
                self.r.fill_rrect(12.0, y, SIDEBAR - 24.0, 36.0, 9.0, TEXT, 0.06 * hv);
            }
            // Text colour follows the moving highlight.
            let over = (1.0 - (self.nav_s.x - i as f32).abs()).clamp(0.0, 1.0);
            let c = lerp([0.86; 3], TEXT, over);
            self.r.glyph(*icon, 22.0, y + 4.0, 28.0, 28.0, 15.0, c, 1.0);
            self.r.text(name, &self.r.f_title, 56.0, y + 8.0, SIDEBAR - 70.0, 22.0, c, 1.0);
            self.hit(12.0, y, SIDEBAR - 24.0, 36.0, Hit::Nav(i));
        }
        let r = &self.r;
        r.text(&format!("Version {}", env!("CARGO_PKG_VERSION")), &r.f_small, 24.0, self.h - 34.0, SIDEBAR - 40.0, 18.0, SUB, 1.0);
    }

    fn title(&self, s: &str, x: f32, y: f32) -> f32 {
        self.r.text(s, &self.r.f_large, x, y, 600.0, 36.0, TEXT, 1.0);
        y + 52.0
    }

    fn header(&self, s: &str, x: f32, y: f32) -> f32 {
        self.r.text(&s.to_uppercase(), &self.r.f_head, x + 16.0, y, 500.0, 18.0, SUB, 1.0);
        y + 22.0
    }

    fn footer(&self, s: &str, x: f32, y: f32, w: f32) -> f32 {
        let hgt = self.r.measure(s, &self.r.f_wrap, w - 32.0);
        self.r.text(s, &self.r.f_wrap, x + 16.0, y + 6.0, w - 32.0, hgt + 4.0, SUB, 1.0);
        y + hgt + 14.0
    }

    /// A grouped card of `n` rows; returns its height.
    fn card(&self, x: f32, y: f32, w: f32, h: f32) {
        self.r.fill_rrect(x, y, w, h, 12.0, CARD, 1.0);
    }

    fn sep(&self, x: f32, y: f32, w: f32) {
        self.r.fill_rrect(x + 16.0, y, w - 16.0, 0.6, 0.0, SEP, 1.0);
    }

    fn toggle_row(&mut self, x: f32, y: f32, w: f32, label: &str, t: Tog, on: bool, last: bool) {
        let k = self.tog_spring(t, on);
        let hv = self.hover_amt(Hit::Tog(t));
        let r = &self.r;
        if hv > 0.0 {
            r.fill_rrect(x, y, w, ROW, 0.0, TEXT, 0.035 * hv);
        }
        r.text(label, &r.f_title, x + 16.0, y + 13.0, w - 100.0, 22.0, TEXT, 1.0);
        // iOS switch: 46×28 track, knob slides with the spring and stretches while moving.
        let (tw, th) = (46.0, 28.0);
        let (tx, ty) = (x + w - tw - 14.0, y + (ROW - th) / 2.0);
        r.fill_rrect(tx, ty, tw, th, th / 2.0, lerp([0.22, 0.22, 0.235], GREEN, k.clamp(0.0, 1.0)), 1.0);
        let stretch = (1.0 - (2.0 * k - 1.0).abs()).clamp(0.0, 1.0) * 5.0;
        let kw = th - 4.0 + stretch;
        let kx = tx + 2.0 + (tw - 4.0 - kw) * k.clamp(0.0, 1.0);
        r.fill_rrect(kx, ty + 3.5, kw, th - 4.0, (th - 4.0) / 2.0, [0.0; 3], 0.18);
        r.fill_rrect(kx, ty + 2.0, kw, th - 4.0, (th - 4.0) / 2.0, TEXT, 1.0);
        if !last {
            self.sep(x, y + ROW - 0.6, w);
        }
        self.hit(x, y, w, ROW, Hit::Tog(t));
    }

    fn segmented(&mut self, x: f32, y: f32, w: f32, id: u8, labels: &[&str], sel: usize) {
        let s = self.seg_spring(id, sel);
        let n = labels.len() as f32;
        let h = 34.0;
        let sw = (w - 4.0) / n;
        let r = &self.r;
        r.fill_rrect(x, y, w, h, 9.0, FIELD, 1.0);
        let sx = x + 2.0 + s * sw;
        r.fill_rrect(sx, y + 2.5, sw, h - 4.0, 7.5, [0.0; 3], 0.25);
        r.fill_rrect(sx, y + 2.0, sw, h - 4.0, 7.5, [0.39, 0.39, 0.40], 1.0);
        for (i, l) in labels.iter().enumerate() {
            let cx = x + 2.0 + i as f32 * sw;
            if i > 0 {
                let near = ((s - i as f32).abs().min((s - (i as f32 - 1.0)).abs())).clamp(0.0, 1.0);
                r.fill_rrect(cx, y + 9.0, 1.0, h - 18.0, 0.0, SEP, near);
            }
            let tw = r.text_width(l, &r.f_sub);
            let on = (1.0 - (s - i as f32).abs()).clamp(0.0, 1.0);
            r.text(l, &r.f_sub, cx + (sw - tw) / 2.0, y + 8.5, tw + 2.0, 18.0, lerp([0.8; 3], TEXT, on), 1.0);
        }
        for i in 0..labels.len() {
            self.hit(x + 2.0 + i as f32 * sw, y, sw, h, Hit::Seg(id, i as u8));
        }
    }

    fn button(&mut self, x: f32, y: f32, label: &str, id: Hit, kind: u8) -> f32 {
        let r = &self.r;
        let tw = r.text_width(label, &r.f_title);
        let (w, h) = (tw + 30.0, 34.0);
        let hv = self.hover_amt(id);
        let (bg, fg, a) = match kind {
            0 => (BLUE, TEXT, 1.0),
            1 => (FIELD, BLUE, 1.0),
            _ => (FIELD, RED, 1.0),
        };
        r.fill_rrect(x, y, w, h, 9.0, lerp(bg, TEXT, 0.10 * hv.min(1.0) - if self.pressed == Some(id) { 0.0 } else { 0.0 }), a);
        if self.pressed == Some(id) {
            r.fill_rrect(x, y, w, h, 9.0, [0.0; 3], 0.2);
        }
        r.text(label, &r.f_title, x + 15.0, y + 7.0, tw + 4.0, 22.0, fg, 1.0);
        self.hit(x, y, w, h, id);
        w
    }

    fn cfg(&self) -> Option<&'static mut crate::config::Config> {
        crate::app().map(|a| &mut a.cfg)
    }

    // ---------- pages ----------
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
            let nw = r.text_width(&name, &r.f_sub);
            r.text(&name, &r.f_sub, cx + (tw - nw) / 2.0, cy + 48.0, nw + 2.0, 18.0, if sel { TEXT } else { SUB }, 1.0);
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
            r.text(p.name, &r.f_title, x + 16.0, ry + 13.0, w * 0.5, 22.0, TEXT, 1.0);
            let st = if has { "Key saved" } else { "No key" };
            let sw = r.text_width(st, &r.f_sub);
            r.text(st, &r.f_sub, x + w - 46.0 - sw, ry + 15.0, sw + 2.0, 18.0, if has { SUB } else { [0.4; 3] }, 1.0);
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
            r.text(&t, &r.f_title, x + 16.0, y + 10.0, w - 32.0, 22.0, col, 1.0);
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
            let hgt = r.measure(m, &r.f_wrap, w - 40.0);
            r.text(m, &r.f_wrap, x + 30.0, y + 3.0, w - 40.0, hgt + 4.0, SUB, 1.0);
            y += hgt + 12.0;
        }
        y += 8.0;

        y = self.header("Model", x, y);
        let model = c.model_for(p.id);
        let r = &self.r;
        r.fill_rrect(x, y, w, fh, 10.0, CARD, 1.0);
        if self.edit_field != Some(Hit::ModelField) {
            let (t, col) = if model.is_empty() { ("Type a model id, or Test key to list them".to_string(), [0.4; 3]) } else { (model.clone(), TEXT) };
            r.text(&t, &r.f_title, x + 16.0, y + 10.0, w - 32.0, 22.0, col, 1.0);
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
                let tw = r.text_width(m, &r.f_sub) + 22.0;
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
                r.text(m, &r.f_sub, cx + 11.0, y + 5.5, tw, 18.0, TEXT, 1.0);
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
                r.text("Loading…", &r.f_title, x + 16.0, y + 4.0, 200.0, 22.0, SUB, 1.0);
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
        r.text(&title.to_uppercase(), &r.f_head, x + 16.0, y + 8.0, w - 140.0, 18.0, SUB, 1.0);
        let mut y = y + 32.0;
        let rows = s.windows.len().max(1) as f32;
        let rh = 64.0;
        let note_h = if s.note.is_empty() { 0.0 } else { r.measure(&s.note, &r.f_wrap, w - 32.0) + 24.0 };
        let ch = if s.windows.is_empty() { note_h.max(48.0) } else { rows * rh + note_h };
        r.fill_rrect(x, y, w, ch, 12.0, CARD, 1.0);
        for (i, win) in s.windows.iter().enumerate() {
            let ry = y + i as f32 * rh;
            r.text(&win.label, &r.f_title, x + 16.0, ry + 12.0, w * 0.5, 22.0, TEXT, 1.0);
            let pct = format!("{:.0}% used", win.used);
            let pw = r.text_width(&pct, &r.f_title);
            r.text(&pct, &r.f_title, x + w - 16.0 - pw, ry + 12.0, pw + 2.0, 22.0, TEXT, 1.0);
            let bar = w - 32.0;
            r.fill_rrect(x + 16.0, ry + 40.0, bar, 6.0, 3.0, FIELD, 1.0);
            let col = if win.used >= 90.0 { RED } else if win.used >= 70.0 { ORANGE } else { BLUE };
            r.fill_rrect(x + 16.0, ry + 40.0, (bar * win.used / 100.0).max(6.0), 6.0, 3.0, col, 1.0);
            if let Some(t) = win.resets_at {
                let l = usage::reset_label(t);
                let lw = r.text_width(&l, &r.f_small);
                r.text(&l, &r.f_small, x + w - 16.0 - lw, ry + 50.0, lw + 2.0, 14.0, SUB, 1.0);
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
            let hgt = r.measure(&s.note, &r.f_wrap, w - 32.0);
            r.text(&s.note, &r.f_wrap, x + 16.0, ny + 12.0, w - 32.0, hgt + 4.0, SUB, 1.0);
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
            let f = if i == 0 { &r.f_title } else { &r.f_wrap };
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
            self.hover_s.snap(0.0);
            self.hover_s.set(1.0);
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
            let (fx, fy, fw, fh) = (((rc[0] + 14.0) * s) as i32, ((rc[1] + 10.0) * s) as i32, ((rc[2] - 28.0) * s) as i32, (21.0 * s) as i32);
            let Ok(e) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR::null(), style, fx, fy, fw, fh, Some(self.hwnd), None, Some(hinst.into()), None) else { return };
            if self.edit_font.is_invalid() {
                self.edit_font = CreateFontW(-((15.0 * s) as i32), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
                self.edit_brush = CreateSolidBrush(COLORREF(0x001E1C1C));
            }
            SendMessageW(e, WM_SETFONT, Some(WPARAM(self.edit_font.0 as usize)), Some(LPARAM(1)));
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
        out.push((name.to_lowercase().replace(' ', "_"), aw.r.wpx, aw.r.hpx, aw.r.pixels().to_vec()));
    }
    out
}
