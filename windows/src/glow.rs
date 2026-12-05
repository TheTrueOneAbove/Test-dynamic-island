//! Apple Intelligence-style edge glow: a soft multicolour light that flows around the edge of
//! the screen while the assistant is looking at it. Four click-through layered strips (top,
//! bottom, left, right) hug the island's monitor; they're excluded from screen capture so the
//! screenshot the assistant sees never contains the glow itself.
use crate::anim::{Preset, Spring};
use std::cell::RefCell;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The Apple Intelligence palette, in order around the edge.
const PALETTE: &[[f32; 3]] = &[
    [0.553, 0.624, 1.000], // #8D9FFF blue
    [0.737, 0.510, 0.953], // #BC82F3 violet
    [0.961, 0.725, 0.918], // #F5B9EA pink
    [1.000, 0.404, 0.471], // #FF6778 coral
    [1.000, 0.729, 0.443], // #FFBA71 amber
    [0.776, 0.525, 1.000], // #C686FF lilac
];

const BLOOM: Preset = Preset::new(0.55, 0.62);
const FADE: Preset = Preset::new(0.45, 1.0);

struct Strip {
    hwnd: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
}

struct Glow {
    strips: Vec<Strip>,
    mon: RECT,
    t: f32,
    on: Spring,
    last: Instant,
    /// Time since the strips were last redrawn (the glow is soft; about 60 fps is plenty).
    since_draw: f32,
    above: HWND,
}

thread_local! {
    static G: RefCell<Option<Glow>> = const { RefCell::new(None) };
}

pub fn palette(u: f32) -> [f32; 3] {
    let n = PALETTE.len() as f32;
    let x = u.rem_euclid(1.0) * n;
    let i = x.floor() as usize % PALETTE.len();
    let f = x.fract();
    let f = f * f * (3.0 - 2.0 * f);
    let (a, b) = (PALETTE[i], PALETTE[(i + 1) % PALETTE.len()]);
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

/// Glow thickness for a screen.
pub fn thickness(sw: i32, sh: i32) -> i32 {
    ((sw.min(sh) as f32 * 0.06) as i32).clamp(44, 140)
}

/// Renders one rectangle of the glow (premultiplied BGRA, top-down) for a `sw`×`sh` screen.
/// (`ox`, `oy`) is the rectangle's offset on the screen. `on` 0..1+ is the overall intensity.
pub fn render(px: &mut [u8], w: i32, h: i32, ox: i32, oy: i32, sw: i32, sh: i32, t: f32, on: f32) {
    let th = thickness(sw, sh) as f32;
    let per = 2.0 * (sw + sh) as f32;
    let on = on.max(0.0);
    // Bloom: the band swells past its resting width as it arrives.
    let swell = 0.75 + 0.35 * on.min(1.4);
    // Edge position along the perimeter (clockwise from the top-left) → colour and width.
    let edge = |s: f32| -> ([f32; 3], f32) {
        let u = s / per;
        let c = palette(u * 2.0 - t * 0.11);
        let wv = 0.78 + 0.22 * ((u * std::f32::consts::TAU * 3.0 + t * 1.3).sin() * 0.6 + (u * std::f32::consts::TAU * 5.0 - t * 0.9).sin() * 0.4);
        (c, (th * wv * swell).max(1.0))
    };
    let top: Vec<_> = (0..w).map(|x| edge((ox + x) as f32)).collect();
    let bot: Vec<_> = (0..w).map(|x| edge(sw as f32 + sh as f32 + (sw - 1 - (ox + x)) as f32)).collect();
    let left: Vec<_> = (0..h).map(|y| edge(2.0 * sw as f32 + sh as f32 + (sh - 1 - (oy + y)) as f32)).collect();
    let right: Vec<_> = (0..h).map(|y| edge(sw as f32 + (oy + y) as f32)).collect();
    let k = on.min(1.0);
    for y in 0..h {
        let gy = oy + y;
        let row = &mut px[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
        for x in 0..w {
            let gx = ox + x;
            let (dt, db, dl, dr) = (gy as f32, (sh - 1 - gy) as f32, gx as f32, (sw - 1 - gx) as f32);
            let mut a = 0.0f32;
            let mut col = [0.0f32; 3];
            for (d, (c, wdt)) in [(dt, top[x as usize]), (db, bot[x as usize]), (dl, left[y as usize]), (dr, right[y as usize])] {
                if d >= wdt {
                    continue;
                }
                let n = 1.0 - d / wdt;
                // Soft outer haze + a bright, thin core right at the bezel.
                let v = n * n * n * 0.62 + (1.0 - d / 3.5).max(0.0) * 0.38;
                if v > a {
                    a = v;
                    col = c;
                }
            }
            let a = (a * k).min(1.0);
            let p = &mut row[(x * 4) as usize..(x * 4 + 4) as usize];
            if a <= 0.002 {
                p.copy_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            // Lift towards white in the core so the edge reads as light, not paint.
            let lift = ((a - 0.55) * 1.6).clamp(0.0, 0.55);
            let ch = |c: f32| (((c + (1.0 - c) * lift) * a) * 255.0) as u8;
            p.copy_from_slice(&[ch(col[2]), ch(col[1]), ch(col[0]), (a * 255.0) as u8]);
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

unsafe fn make_strip(x: i32, y: i32, w: i32, h: i32) -> Option<Strip> {
    let inst = GetModuleHandleW(None).ok()?;
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("DynamicIslandGlow"),
        w!(""),
        WS_POPUP,
        x,
        y,
        w,
        h,
        None,
        None,
        Some(inst.into()),
        None,
    )
    .ok()?;
    // Never in screenshots, screen shares, or the assistant's own capture.
    let _ = SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(0x11));
    let screen = GetDC(None);
    let dc = CreateCompatibleDC(Some(screen));
    ReleaseDC(None, screen);
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let dib = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
    let old = SelectObject(dc, dib.into());
    Some(Strip { hwnd, x, y, w, h, dc, dib, old, bits: bits as *mut u8 })
}

unsafe fn destroy(g: Glow) {
    for s in g.strips {
        SelectObject(s.dc, s.old);
        let _ = DeleteObject(s.dib.into());
        let _ = DeleteDC(s.dc);
        let _ = DestroyWindow(s.hwnd);
    }
}

/// Start the glow on `mon`, just beneath `island` in the z-order.
pub fn show(mon: RECT, island: HWND) {
    if crate::app().is_some_and(|a| a.cfg.reduce_motion) {
        return;
    }
    G.with(|g| unsafe {
        let mut g = g.borrow_mut();
        if let Some(cur) = g.as_mut() {
            if cur.mon == mon {
                cur.on.set_with(1.0, BLOOM);
                return;
            }
        }
        if let Some(old) = g.take() {
            destroy(old);
        }
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: GetModuleHandleW(None).map(|h| h.into()).unwrap_or_default(), lpszClassName: w!("DynamicIslandGlow"), ..Default::default() };
        RegisterClassW(&wc);
        let (sw, sh) = (mon.right - mon.left, mon.bottom - mon.top);
        let th = (thickness(sw, sh) as f32 * 1.15) as i32;
        let mut strips = Vec::new();
        for (x, y, w, h) in [(0, 0, sw, th), (0, sh - th, sw, th), (0, th, th, sh - 2 * th), (sw - th, th, th, sh - 2 * th)] {
            if w > 0 && h > 0 {
                if let Some(s) = make_strip(x, y, w, h) {
                    strips.push(s);
                }
            }
        }
        let mut on = Spring::with(0.0, BLOOM);
        on.set(1.0);
        *g = Some(Glow { strips, mon, t: 0.0, on, last: Instant::now(), since_draw: 1.0, above: island });
    });
}

/// Fade the glow out.
pub fn hide() {
    G.with(|g| {
        if let Some(cur) = g.borrow_mut().as_mut() {
            cur.on.set_with(0.0, FADE);
        }
    });
}

pub fn active() -> bool {
    G.with(|g| g.borrow().is_some())
}

/// Advance and redraw; call once per frame while `active()`.
pub fn tick() {
    G.with(|cell| unsafe {
        let mut b = cell.borrow_mut();
        let Some(g) = b.as_mut() else { return };
        let now = Instant::now();
        let dt = (now - g.last).as_secs_f32().min(0.05);
        g.last = now;
        g.t += dt;
        g.on.step(dt);
        if g.on.target == 0.0 && g.on.x < 0.01 {
            if let Some(old) = b.take() {
                destroy(old);
            }
            return;
        }
        g.since_draw += dt;
        if g.since_draw < 0.0158 {
            return;
        }
        g.since_draw = 0.0;
        let (sw, sh) = (g.mon.right - g.mon.left, g.mon.bottom - g.mon.top);
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        for s in &g.strips {
            let px = std::slice::from_raw_parts_mut(s.bits, (s.w * s.h * 4) as usize);
            render(px, s.w, s.h, s.x, s.y, sw, sh, g.t, g.on.x);
            let pos = POINT { x: g.mon.left + s.x, y: g.mon.top + s.y };
            let size = SIZE { cx: s.w, cy: s.h };
            let src = POINT { x: 0, y: 0 };
            let _ = UpdateLayeredWindow(s.hwnd, None, Some(&pos), Some(&size), Some(s.dc), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
            if !IsWindowVisible(s.hwnd).as_bool() {
                let _ = SetWindowPos(s.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                // Keep the island itself on top of the glow.
                let _ = SetWindowPos(g.above, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    });
}
