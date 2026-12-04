//! Software Direct2D renderer into a per-pixel-alpha layered window.
//!
//! Why not a GPU swapchain? A D3D11 device + DirectComposition costs tens of MB of driver
//! working set, and loses the free per-pixel click-through of layered windows. Software D2D
//! into a DIB is plenty fast for an island this size, *as long as each frame only touches
//! what changed*: `begin` clips to a dirty rectangle and `present` uploads only that
//! rectangle via `UpdateLayeredWindowIndirect`.
//!
//! Content (text, art, controls) is drawn into one of two offscreen layers, then composited
//! into the island through a geometric mask with opacity, scale and an optional Gaussian
//! blur. That's what makes state changes cross-fade like iOS instead of popping.
use crate::config::Rgb;
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use windows::core::{w, Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::core::BOOL;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindowIndirect, UPDATELAYEREDWINDOWINFO, ULW_ALPHA};

/// Size of each content layer in DIPs (the largest island state fits inside).
pub const LAYER_W: f32 = 440.0;
pub const LAYER_H: f32 = 244.0;

/// Cached refraction field for the current island shape (rebuilt only when it changes).
#[derive(Default)]
struct Refr {
    key: [i32; 6],
    /// Per pixel of the island's box: sample offset (dx, dy) in px and rim weight (0 centre .. 1 edge).
    field: Vec<(f32, f32, f32)>,
    out: Vec<u8>,
}

pub struct Renderer {
    pub dw: IDWriteFactory,
    pub rt: ID2D1DCRenderTarget,
    main: ID2D1RenderTarget,
    cur: RefCell<ID2D1RenderTarget>,
    d2d: ID2D1Factory,
    dc: Option<ID2D1DeviceContext>,
    blur: Option<ID2D1Effect>,
    layers: [ID2D1BitmapRenderTarget; 2],
    mask: ID2D1Layer,
    // Liquid glass: what's behind the island, blurred, saturated and slightly magnified.
    backdrop: Option<ID2D1Bitmap>,
    grab: Option<(HDC, HBITMAP, HGDIOBJ, *mut u8)>,
    sat: Option<ID2D1Effect>,
    glass_blur: Option<ID2D1Effect>,
    refr: RefCell<Refr>,
    ambient: RefCell<Option<ID2D1BitmapRenderTarget>>,
    mem: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    brush: ID2D1SolidColorBrush,
    pub scale: f32,
    pub wpx: i32,
    pub hpx: i32,
    dirty: RefCell<RECT>,
    pub f_title: IDWriteTextFormat,
    pub f_sub: IDWriteTextFormat,
    pub f_small: IDWriteTextFormat,
    pub f_body: IDWriteTextFormat,
    pub f_big: IDWriteTextFormat,
    f_icon: IDWriteTextFormat,
    f_icon_l: IDWriteTextFormat,
}

pub fn col(c: Rgb, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

fn pt(x: f32, y: f32) -> windows::Foundation::Numerics::Vector2 {
    windows::Foundation::Numerics::Vector2 { x, y }
}

const IDENTITY: Matrix3x2 = Matrix3x2 { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: 0.0, m32: 0.0 };

fn has_family(dw: &IDWriteFactory, name: PCWSTR) -> bool {
    unsafe {
        let mut coll = None;
        if dw.GetSystemFontCollection(&mut coll, false).is_err() {
            return false;
        }
        let Some(coll) = coll else { return false };
        let (mut idx, mut exists) = (0u32, BOOL(0));
        coll.FindFamilyName(name, &mut idx, &mut exists).is_ok() && exists.as_bool()
    }
}

impl Renderer {
    /// `glass`: also allocate the liquid-glass backdrop buffers (only when that material is on).
    pub fn new(w_dip: f32, h_dip: f32, scale: f32, glass: bool) -> windows::core::Result<Renderer> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wpx = (w_dip * scale).ceil() as i32;
            let hpx = (h_dip * scale).ceil() as i32;

            let mem = CreateCompatibleDC(None);
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wpx,
                biHeight: -hpx, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let old = SelectObject(mem, dib.into());

            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = d2d.CreateDCRenderTarget(&props)?;
            rt.BindDC(mem, &RECT { left: 0, top: 0, right: wpx, bottom: hpx })?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let main: ID2D1RenderTarget = rt.cast()?;
            let brush = rt.CreateSolidColorBrush(&col([1.0; 3], 1.0), None)?;

            let mk_layer = || -> windows::core::Result<ID2D1BitmapRenderTarget> {
                let l = rt.CreateCompatibleRenderTarget(Some(&D2D_SIZE_F { width: LAYER_W, height: LAYER_H }), None, None, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE)?;
                l.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                Ok(l)
            };
            let layers = [mk_layer()?, mk_layer()?];
            let mask = rt.CreateLayer(None)?;

            // Gaussian blur for content transitions (D2D 1.1). Optional: older systems just fade.
            let dc: Option<ID2D1DeviceContext> = rt.cast().ok();
            let blur = dc.as_ref().and_then(|dc| {
                let e = dc.CreateEffect(&CLSID_D2D1GaussianBlur).ok()?;
                let opt = D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED.0 as u32;
                let _ = e.SetValue(D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &opt.to_le_bytes());
                Some(e)
            });

            // Second, independent blur + saturation chain for the glass backdrop.
            let (glass_blur, sat) = match &dc {
                Some(dc) => {
                    let gb = dc.CreateEffect(&CLSID_D2D1GaussianBlur).ok();
                    let st = dc.CreateEffect(&CLSID_D2D1Saturation).ok();
                    if let (Some(gb), Some(st)) = (&gb, &st) {
                        let opt = D2D1_GAUSSIANBLUR_OPTIMIZATION_SPEED.0 as u32;
                        let _ = gb.SetValue(D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &opt.to_le_bytes());
                        let border = D2D1_BORDER_MODE_HARD.0 as u32;
                        let _ = gb.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &border.to_le_bytes());
                        let _ = gb.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &12.0f32.to_le_bytes());
                        let _ = st.SetValue(D2D1_SATURATION_PROP_SATURATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &1.7f32.to_le_bytes());
                        if let Ok(o) = gb.GetOutput() {
                            st.SetInput(0, &o, true);
                        }
                    }
                    (gb, st)
                }
                None => (None, None),
            };
            // Window-sized, opaque backdrop bitmap (alpha ignored) at the window's DPI, so it
            // lines up 1:1 with the island in DIPs.
            let (backdrop, grab) = if glass {
                let bd = rt
                    .CreateBitmap(
                        D2D_SIZE_U { width: wpx as u32, height: hpx as u32 },
                        None,
                        0,
                        &D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                            dpiX: 96.0 * scale,
                            dpiY: 96.0 * scale,
                        },
                    )
                    .ok();
                let gdc = CreateCompatibleDC(None);
                let mut gbits = std::ptr::null_mut();
                let gbmp = CreateDIBSection(Some(gdc), &bmi, DIB_RGB_COLORS, &mut gbits, None, 0)?;
                let gold = SelectObject(gdc, gbmp.into());
                (bd, Some((gdc, gbmp, gold, gbits as *mut u8)))
            } else {
                (None, None)
            };

            let display = if has_family(&dw, w!("Segoe UI Variable Display")) { w!("Segoe UI Variable Display") } else { w!("Segoe UI") };
            let textf = if has_family(&dw, w!("Segoe UI Variable Text")) { w!("Segoe UI Variable Text") } else { w!("Segoe UI") };
            let icons = if has_family(&dw, w!("Segoe Fluent Icons")) { w!("Segoe Fluent Icons") } else { w!("Segoe MDL2 Assets") };

            let fmt = |name: PCWSTR, size: f32, weight: DWRITE_FONT_WEIGHT| -> windows::core::Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(name, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            };
            let f_title = fmt(display, 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let f_sub = fmt(textf, 12.5, DWRITE_FONT_WEIGHT_NORMAL)?;
            let f_small = fmt(textf, 11.0, DWRITE_FONT_WEIGHT_MEDIUM)?;
            let f_body = fmt(textf, 13.5, DWRITE_FONT_WEIGHT_NORMAL)?;
            let f_big = fmt(display, 17.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            f_body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            f_body.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_PROPORTIONAL, 1.12, 0.85)?;
            let f_icon = fmt(icons, 16.0, DWRITE_FONT_WEIGHT_NORMAL)?;
            let f_icon_l = fmt(icons, 22.0, DWRITE_FONT_WEIGHT_NORMAL)?;
            for f in [&f_icon, &f_icon_l] {
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
            for f in [&f_title, &f_sub, &f_small, &f_big] {
                let sign = dw.CreateEllipsisTrimmingSign(f)?;
                let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                f.SetTrimming(&t, Some(&sign))?;
            }

            Ok(Renderer {
                dw, rt, cur: RefCell::new(main.clone()), main, d2d, dc, blur, layers, mask, backdrop, grab, sat, glass_blur, refr: RefCell::new(Refr::default()), ambient: RefCell::new(None), mem, dib, old,
                bits: bits as *mut u8, brush, scale, wpx, hpx,
                dirty: RefCell::new(RECT { left: 0, top: 0, right: wpx, bottom: hpx }),
                f_title, f_sub, f_small, f_body, f_big, f_icon, f_icon_l,
            })
        }
    }

    #[inline]
    fn t(&self) -> ID2D1RenderTarget {
        self.cur.borrow().clone()
    }

    pub fn has_blur(&self) -> bool {
        self.blur.is_some()
    }

    /// Start a frame. Only `dirty` (pixels, clamped to the window) is cleared and later uploaded;
    /// everything outside it is left exactly as it was.
    pub fn begin(&self, dirty: RECT) {
        let d = RECT {
            left: dirty.left.clamp(0, self.wpx),
            top: dirty.top.clamp(0, self.hpx),
            right: dirty.right.clamp(0, self.wpx),
            bottom: dirty.bottom.clamp(0, self.hpx),
        };
        *self.dirty.borrow_mut() = d;
        unsafe {
            self.rt.BeginDraw();
            let s = self.scale;
            let r = D2D_RECT_F { left: d.left as f32 / s, top: d.top as f32 / s, right: d.right as f32 / s, bottom: d.bottom as f32 / s };
            self.rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
            self.rt.Clear(Some(&col([0.0; 3], 0.0)));
        }
    }

    pub fn end(&self) {
        unsafe {
            self.rt.PopAxisAlignedClip();
            let _ = self.rt.EndDraw(None, None);
        }
    }

    /// Upload the dirty part of the DIB to the layered window at screen position (x, y).
    pub fn present(&self, hwnd: HWND, x: i32, y: i32) {
        let d = *self.dirty.borrow();
        if d.right <= d.left || d.bottom <= d.top {
            return;
        }
        unsafe {
            let pos = POINT { x, y };
            let size = SIZE { cx: self.wpx, cy: self.hpx };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                hdcDst: HDC::default(),
                pptDst: &pos,
                psize: &size,
                hdcSrc: self.mem,
                pptSrc: &src,
                crKey: COLORREF(0),
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: &d,
            };
            if !UpdateLayeredWindowIndirect(hwnd, &info).as_bool() {
                // Some drivers reject partial updates: fall back to a full upload.
                let full = RECT { left: 0, top: 0, right: self.wpx, bottom: self.hpx };
                let info = UPDATELAYEREDWINDOWINFO { prcDirty: &full, ..info };
                let _ = UpdateLayeredWindowIndirect(hwnd, &info);
            }
        }
    }

    /// Copy the whole frame onto an ordinary window's DC (the settings app).
    pub fn blit(&self, hdc: HDC) {
        unsafe {
            let _ = BitBlt(hdc, 0, 0, self.wpx, self.hpx, Some(self.mem), 0, 0, SRCCOPY);
        }
    }

    /// The rendered frame: premultiplied BGRA, top-down, `wpx * hpx * 4` bytes.
    pub fn pixels(&self) -> &[u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.wpx * self.hpx * 4) as usize)
        }
    }

    // ---------- content layers ----------
    pub fn begin_layer(&self, i: usize) {
        let l = &self.layers[i & 1];
        unsafe {
            l.BeginDraw();
            l.Clear(Some(&col([0.0; 3], 0.0)));
        }
        if let Ok(t) = l.cast::<ID2D1RenderTarget>() {
            *self.cur.borrow_mut() = t;
        }
    }

    pub fn end_layer(&self, i: usize) {
        unsafe {
            let _ = self.layers[i & 1].EndDraw(None, None);
        }
        *self.cur.borrow_mut() = self.main.clone();
    }

    /// Composite content layer `i` into the island: top-left at (x, y), uniform `scale`,
    /// clipped to `mask`, with `opacity` and Gaussian `blur` (DIPs).
    pub fn composite(&self, i: usize, mask: &ID2D1PathGeometry, x: f32, y: f32, scale: f32, opacity: f32, blur: f32) {
        if opacity <= 0.004 {
            return;
        }
        unsafe {
            let Ok(bmp) = self.layers[i & 1].GetBitmap() else { return };
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 },
                geometricMask: ManuallyDrop::new(mask.cast::<ID2D1Geometry>().ok()),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: IDENTITY,
                opacity: opacity.min(1.0),
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            self.rt.PushLayer(&params, &self.mask);
            let m = Matrix3x2 { m11: scale, m12: 0.0, m21: 0.0, m22: scale, m31: x, m32: y };
            match (&self.dc, &self.blur) {
                (Some(dc), Some(fx)) if blur > 0.35 => {
                    fx.SetInput(0, &bmp, true);
                    let _ = fx.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &blur.to_le_bytes());
                    if let Ok(img) = fx.GetOutput() {
                        dc.SetTransform(&m);
                        dc.DrawImage(&img, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                        dc.SetTransform(&IDENTITY);
                    }
                    fx.SetInput(0, None, true);
                }
                _ => {
                    let dst = rect(x, y, LAYER_W * scale, LAYER_H * scale);
                    self.rt.DrawBitmap(&bmp, Some(&dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                }
            }
            self.rt.PopLayer();
            let mut p = params;
            ManuallyDrop::drop(&mut p.geometricMask);
        }
    }

    /// Everything drawn until `pop_opacity` is faded as one group.
    pub fn push_opacity(&self, a: f32) {
        unsafe {
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 },
                geometricMask: ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: IDENTITY,
                opacity: a.clamp(0.0, 1.0),
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            self.rt.PushLayer(&params, None);
        }
    }

    pub fn pop_opacity(&self) {
        unsafe { self.rt.PopLayer() };
    }

    // ---------- liquid glass ----------
    pub fn can_glass(&self) -> bool {
        self.backdrop.is_some() && self.sat.is_some()
    }

    /// Copy what's on screen behind `r` (window pixels; the window's top-left is at screen
    /// `(sx, sy)`) into the backdrop. Plain BitBlt without CAPTUREBLT skips layered windows,
    /// so the island itself is never captured.
    pub fn grab_backdrop(&self, sx: i32, sy: i32, r: RECT) {
        let (Some(bd), Some((gdc, _, _, gbits))) = (&self.backdrop, self.grab) else { return };
        let r = RECT { left: r.left.clamp(0, self.wpx), top: r.top.clamp(0, self.hpx), right: r.right.clamp(0, self.wpx), bottom: r.bottom.clamp(0, self.hpx) };
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        unsafe {
            let screen = GetDC(None);
            let _ = BitBlt(gdc, r.left, r.top, r.right - r.left, r.bottom - r.top, Some(screen), sx + r.left, sy + r.top, SRCCOPY);
            ReleaseDC(None, screen);
            let _ = GdiFlush();
            let pitch = (self.wpx * 4) as u32;
            let src = gbits.add((r.top * self.wpx * 4 + r.left * 4) as usize);
            let dst = D2D_RECT_U { left: r.left as u32, top: r.top as u32, right: r.right as u32, bottom: r.bottom as u32 };
            let _ = bd.CopyFromMemory(Some(&dst), src as *const _, pitch);
        }
    }

    /// Load a whole synthetic backdrop (window-sized BGRA), used by `--capture`.
    pub fn set_backdrop_pixels(&self, px: &[u8]) {
        if let Some((_, _, _, g)) = self.grab {
            let n = (self.wpx * self.hpx * 4) as usize;
            unsafe { std::ptr::copy_nonoverlapping(px.as_ptr(), g, n.min(px.len())) };
        }
        if let Some(bd) = &self.backdrop {
            unsafe {
                let _ = bd.CopyFromMemory(None, px.as_ptr() as *const _, (self.wpx * 4) as u32);
            }
        }
    }

    /// Real liquid glass: bends the captured background through the island's edge like a
    /// thick glass slab. The middle stays clear; within a rim band the sample point is pushed
    /// outwards along the edge normal (more strongly nearer the edge), so the rim shows the
    /// background from just outside the island, compressed and curved. Red and blue are
    /// displaced by slightly different amounts (dispersion). The result is written into the
    /// backdrop bitmap over the island's box. Returns the mean luminance (0..1) of what's
    /// behind, so the caller can darken the tint over bright backgrounds.
    pub fn refract(&self, ix: f32, iy: f32, w: f32, h: f32, rad: f32) -> f32 {
        let (Some(bd), Some((_, _, _, src))) = (&self.backdrop, self.grab) else { return 0.0 };
        let s = self.scale;
        let x0 = ((ix * s).floor() as i32).clamp(0, self.wpx);
        let y0 = ((iy * s).floor() as i32).clamp(0, self.hpx);
        let x1 = (((ix + w) * s).ceil() as i32).clamp(0, self.wpx);
        let y1 = (((iy + h) * s).ceil() as i32).clamp(0, self.hpx);
        let (bw, bh) = (x1 - x0, y1 - y0);
        if bw <= 2 || bh <= 2 {
            return 0.0;
        }
        let mut c = self.refr.borrow_mut();
        let key = [x0, y0, bw, bh, (w * s * 4.0) as i32 ^ ((h * s * 4.0) as i32) << 12, (rad * s * 4.0) as i32];
        if c.key != key || c.field.len() != (bw * bh) as usize {
            c.key = key;
            c.field.clear();
            c.field.reserve((bw * bh) as usize);
            let (cx, cy) = ((ix + w / 2.0) * s, (iy + h / 2.0) * s);
            let (hw, hh) = (w * s / 2.0, h * s / 2.0);
            let r = (rad * s).min(hw).min(hh);
            // Rim band: ~15 dip, but never more than 40% of the short side (thin pills).
            let band = (15.0 * s).min(hw.min(hh) * 0.8).max(2.0);
            let push = band * 0.85;
            for y in y0..y1 {
                for x in x0..x1 {
                    let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                    let (qx, qy) = (px.abs() - (hw - r), py.abs() - (hh - r));
                    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                    let sd = outside + qx.max(qy).min(0.0) - r; // < 0 inside
                    let depth = -sd;
                    if depth >= band || depth < -1.0 {
                        c.field.push((0.0, 0.0, 0.0));
                        continue;
                    }
                    let (nx, ny) = if qx > 0.0 && qy > 0.0 {
                        let l = outside.max(1e-4);
                        (qx / l * px.signum(), qy / l * py.signum())
                    } else if qx > qy {
                        (px.signum(), 0.0)
                    } else {
                        (0.0, py.signum())
                    };
                    // Circular-arc profile of a glass bevel: steep at the edge, flat inside.
                    let t = (1.0 - depth.max(0.0) / band).clamp(0.0, 1.0);
                    let k = 1.0 - (1.0 - t * t).max(0.0).sqrt();
                    let d = push * (k * 0.75 + t * t * 0.25);
                    c.field.push((nx * d, ny * d, t));
                }
            }
        }
        let n = (bw * bh * 4) as usize;
        if c.out.len() < n {
            c.out.resize(n, 255);
        }
        let (wpx, hpx) = (self.wpx, self.hpx);
        let sample = |x: f32, y: f32, ch: usize| -> f32 {
            let x = x.clamp(0.0, (wpx - 1) as f32 - 0.001);
            let y = y.clamp(0.0, (hpx - 1) as f32 - 0.001);
            let (xi, yi) = (x as i32, y as i32);
            let (fx, fy) = (x - xi as f32, y - yi as f32);
            let i = ((yi * wpx + xi) * 4) as usize + ch;
            let row = (wpx * 4) as usize;
            unsafe {
                let a = *src.add(i) as f32;
                let b = *src.add(i + 4) as f32;
                let cc = *src.add(i + row) as f32;
                let dd = *src.add(i + row + 4) as f32;
                (a + (b - a) * fx) + ((cc + (dd - cc) * fx) - (a + (b - a) * fx)) * fy
            }
        };
        let mut lum = 0.0f64;
        let Refr { field, out, .. } = &mut *c;
        for yy in 0..bh {
            for xx in 0..bw {
                let fi = (yy * bw + xx) as usize;
                let (dx, dy, t) = field[fi];
                let (x, y) = ((x0 + xx) as f32, (y0 + yy) as f32);
                let o = fi * 4;
                let (bb, g, rr) = if t <= 0.0 {
                    let i = (((y0 + yy) * wpx + x0 + xx) * 4) as usize;
                    unsafe { (*src.add(i) as f32, *src.add(i + 1) as f32, *src.add(i + 2) as f32) }
                } else {
                    // Dispersion: red bends a touch more, blue a touch less.
                    let disp = 1.0 + 0.12 * t;
                    (
                        sample(x + dx * (2.0 - disp), y + dy * (2.0 - disp), 0),
                        sample(x + dx, y + dy, 1),
                        sample(x + dx * disp, y + dy * disp, 2),
                    )
                };
                lum += (0.0722 * bb + 0.7152 * g + 0.2126 * rr) as f64;
                out[o] = bb as u8;
                out[o + 1] = g as u8;
                out[o + 2] = rr as u8;
                out[o + 3] = 255;
            }
        }
        unsafe {
            let dst = D2D_RECT_U { left: x0 as u32, top: y0 as u32, right: x1 as u32, bottom: y1 as u32 };
            let _ = bd.CopyFromMemory(Some(&dst), out.as_ptr() as *const _, (bw * 4) as u32);
        }
        (lum / (bw * bh) as f64 / 255.0) as f32
    }

    /// Fill the island with the blurred, saturated backdrop, magnified by `lens` about the
    /// island's centre (cx, cy) so the edges bend the background like a thick glass lens.
    pub fn fill_backdrop(&self, mask: &ID2D1PathGeometry, cx: f32, cy: f32, lens: f32, blur: f32, sat: f32, bbox: D2D_RECT_F) {
        let (Some(dc), Some(bd), Some(gb), Some(st)) = (&self.dc, &self.backdrop, &self.glass_blur, &self.sat) else { return };
        unsafe {
            let params = D2D1_LAYER_PARAMETERS {
                contentBounds: bbox,
                geometricMask: ManuallyDrop::new(mask.cast::<ID2D1Geometry>().ok()),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: IDENTITY,
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            self.rt.PushLayer(&params, &self.mask);
            gb.SetInput(0, bd, true);
            let _ = st.SetValue(D2D1_SATURATION_PROP_SATURATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &sat.to_le_bytes());
            let _ = gb.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &blur.to_le_bytes());
            if let Ok(img) = st.GetOutput() {
                let m = Matrix3x2 { m11: lens, m12: 0.0, m21: 0.0, m22: lens, m31: cx - cx * lens, m32: cy - cy * lens };
                dc.SetTransform(&m);
                // Only compute the region we need (the island's box, pre-magnification).
                let src = D2D_RECT_F {
                    left: cx + (bbox.left - cx) / lens - 24.0,
                    top: cy + (bbox.top - cy) / lens - 24.0,
                    right: cx + (bbox.right - cx) / lens + 24.0,
                    bottom: cy + (bbox.bottom - cy) / lens + 24.0,
                };
                dc.DrawImage(&img, Some(&pt(src.left, src.top)), Some(&src), D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                dc.SetTransform(&IDENTITY);
            }
            gb.SetInput(0, None, true);
            self.rt.PopLayer();
            let mut p = params;
            ManuallyDrop::drop(&mut p.geometricMask);
        }
    }

    /// Width of a single line of text in DIPs.
    pub fn text_width(&self, s: &str, f: &IDWriteTextFormat) -> f32 {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&wide, f, 4000.0, 100.0) else { return 0.0 };
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.widthIncludingTrailingWhitespace
        }
    }

    // ---------- primitives (draw into the current target: main or a layer) ----------
    fn b(&self, c: Rgb, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&col(c, a)) };
        &self.brush
    }

    pub fn fill_rrect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, a: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r };
        unsafe { self.t().FillRoundedRectangle(&rr, self.b(c, a)) };
    }

    pub fn fill_ellipse(&self, cx: f32, cy: f32, r: f32, c: Rgb, a: f32) {
        let e = D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r, radiusY: r };
        unsafe { self.t().FillEllipse(&e, self.b(c, a)) };
    }

    pub fn stroke_rrect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, a: f32, sw: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r };
        unsafe { self.t().DrawRoundedRectangle(&rr, self.b(c, a), sw, None) };
    }

    /// Filled polygon with slightly rounded joins (icons: play, skip).
    pub fn fill_poly(&self, pts: &[(f32, f32)], c: Rgb, a: f32) {
        if pts.len() < 3 {
            return;
        }
        unsafe {
            let Ok(g) = self.d2d.CreatePathGeometry() else { return };
            let Ok(s) = g.Open() else { return };
            s.BeginFigure(pt(pts[0].0, pts[0].1), D2D1_FIGURE_BEGIN_FILLED);
            for p in &pts[1..] {
                s.AddLine(pt(p.0, p.1));
            }
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = s.Close();
            let t = self.t();
            t.FillGeometry(&g, self.b(c, a), None);
            // A hairline stroke in the same colour rounds the corners a touch.
            t.DrawGeometry(&g, self.b(c, a), 1.6, None);
        }
    }

    pub fn text(&self, s: &str, f: &IDWriteTextFormat, x: f32, y: f32, w: f32, h: f32, c: Rgb, a: f32) {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.t().DrawText(&wide, f, &rect(x, y, w, h), self.b(c, a), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Icon glyph (Segoe Fluent Icons / MDL2 Assets), centred in the given box.
    pub fn glyph(&self, ch: char, x: f32, y: f32, w: f32, h: f32, size: f32, c: Rgb, a: f32) {
        let s = ch.to_string();
        let f = if size > 19.0 { &self.f_icon_l } else { &self.f_icon };
        self.text(&s, f, x, y, w, h, c, a);
    }

    pub fn clip(&self, x: f32, y: f32, w: f32, h: f32) {
        unsafe { self.t().PushAxisAlignedClip(&rect(x, y, w, h), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn unclip(&self) {
        unsafe { self.t().PopAxisAlignedClip() };
    }

    /// Wrapped text height in DIPs for a given width (used to size the reply card).
    pub fn measure(&self, s: &str, f: &IDWriteTextFormat, width: f32) -> f32 {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&wide, f, width, 4000.0) else { return 20.0 };
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.height
        }
    }

    /// Soft drop shadow: a stack of increasingly large, increasingly faint rounded rects.
    /// Cheap (no blur pass) and smooth enough at this size.
    pub fn soft_shadow(&self, x: f32, y: f32, w: f32, h: f32, r: f32, strength: f32) {
        if strength <= 0.0 {
            return;
        }
        const N: usize = 8;
        for i in 0..N {
            let f = (N - i) as f32; // 8 .. 1
            let grow = f * 1.6;
            let a = strength * 0.026 * (1.0 - (f - 1.0) / N as f32).powf(1.4) + strength * 0.006;
            self.fill_rrect(x - grow, y - grow * 0.35 + 2.5, w + grow * 2.0, h + grow * 1.55, r + grow, [0.0; 3], a);
        }
    }

    /// The island silhouette. `fillet > 0` gives the "notch" look: flush with the top edge
    /// of the screen, square top corners flaring out with concave fillets.
    pub fn shape(&self, x: f32, y: f32, w: f32, h: f32, r: f32, fillet: f32) -> windows::core::Result<ID2D1PathGeometry> {
        unsafe {
            let g = self.d2d.CreatePathGeometry()?;
            let s = g.Open()?;
            let r = r.min(h / 2.0).min(w / 2.0).max(0.0);
            let (x1, y1) = (x + w, y + h);
            let arc = |px: f32, py: f32, rad: f32, dir: D2D1_SWEEP_DIRECTION| D2D1_ARC_SEGMENT {
                point: pt(px, py),
                size: D2D_SIZE_F { width: rad, height: rad },
                rotationAngle: 0.0,
                sweepDirection: dir,
                arcSize: D2D1_ARC_SIZE_SMALL,
            };
            let cw = D2D1_SWEEP_DIRECTION_CLOCKWISE;
            let ccw = D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE;
            if fillet > 0.0 {
                let f = fillet.min(h / 2.0);
                s.BeginFigure(pt(x - f, y), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(pt(x1 + f, y));
                s.AddArc(&arc(x1, y + f, f, ccw));
                s.AddLine(pt(x1, y1 - r));
                s.AddArc(&arc(x1 - r, y1, r, cw));
                s.AddLine(pt(x + r, y1));
                s.AddArc(&arc(x, y1 - r, r, cw));
                s.AddLine(pt(x, y + f));
                s.AddArc(&arc(x - f, y, f, ccw));
            } else {
                s.BeginFigure(pt(x + r, y), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(pt(x1 - r, y));
                s.AddArc(&arc(x1, y + r, r, cw));
                s.AddLine(pt(x1, y1 - r));
                s.AddArc(&arc(x1 - r, y1, r, cw));
                s.AddLine(pt(x + r, y1));
                s.AddArc(&arc(x, y1 - r, r, cw));
                s.AddLine(pt(x, y + r));
                s.AddArc(&arc(x + r, y, r, cw));
            }
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            Ok(g)
        }
    }

    fn lgrad(&self, stops: &[(f32, Rgb, f32)], p0: (f32, f32), p1: (f32, f32)) -> Option<ID2D1LinearGradientBrush> {
        unsafe {
            let st: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|(p, c, a)| D2D1_GRADIENT_STOP { position: *p, color: col(*c, *a) }).collect();
            let t = self.t();
            let coll = t.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(p0.0, p0.1), endPoint: pt(p1.0, p1.1) };
            t.CreateLinearGradientBrush(&props, None, &coll).ok()
        }
    }

    /// Rounded rect filled with a linear gradient from p0 to p1.
    pub fn fill_rrect_grad(&self, x: f32, y: f32, w: f32, h: f32, r: f32, stops: &[(f32, Rgb, f32)], p0: (f32, f32), p1: (f32, f32)) {
        let rr = D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r };
        if let Some(b) = self.lgrad(stops, p0, p1) {
            unsafe { self.t().FillRoundedRectangle(&rr, &b) };
        }
    }

    pub fn stroke_rrect_grad(&self, x: f32, y: f32, w: f32, h: f32, r: f32, stops: &[(f32, Rgb, f32)], p0: (f32, f32), p1: (f32, f32), sw: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r };
        if let Some(b) = self.lgrad(stops, p0, p1) {
            unsafe { self.t().DrawRoundedRectangle(&rr, &b, sw, None) };
        }
    }

    /// Text painted with a horizontal gradient.
    pub fn text_grad(&self, s: &str, f: &IDWriteTextFormat, x: f32, y: f32, w: f32, h: f32, stops: &[(f32, Rgb, f32)], gw: f32) {
        let wide: Vec<u16> = s.encode_utf16().collect();
        if let Some(b) = self.lgrad(stops, (x, y), (x + gw, y + h * 0.3)) {
            unsafe { self.t().DrawText(&wide, f, &rect(x, y, w, h), &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) };
        }
    }

    /// Soft radial glow (colour fading to transparent).
    pub fn glow(&self, cx: f32, cy: f32, rx: f32, ry: f32, c: Rgb, a: f32) {
        unsafe {
            let t = self.t();
            let st = [
                D2D1_GRADIENT_STOP { position: 0.0, color: col(c, a) },
                D2D1_GRADIENT_STOP { position: 0.45, color: col(c, a * 0.45) },
                D2D1_GRADIENT_STOP { position: 1.0, color: col(c, 0.0) },
            ];
            let Ok(coll) = t.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: pt(cx, cy), gradientOriginOffset: pt(0.0, 0.0), radiusX: rx, radiusY: ry };
            if let Ok(b) = t.CreateRadialGradientBrush(&props, None, &coll) {
                let e = D2D1_ELLIPSE { point: pt(cx, cy), radiusX: rx, radiusY: ry };
                t.FillEllipse(&e, &b);
            }
        }
    }

    /// Big soft colour fields behind the app, drawn at 1/6 resolution and scaled up (they're
    /// blurry anyway), so animating them costs almost nothing. `blobs`: (cx, cy, r, colour, alpha)
    /// in DIPs of the full surface.
    pub fn ambient(&self, w: f32, h: f32, base: Rgb, blobs: &[(f32, f32, f32, Rgb, f32)]) {
        const K: f32 = 6.0;
        unsafe {
            let mut slot = self.ambient.borrow_mut();
            if slot.is_none() {
                let sz = D2D_SIZE_F { width: (w / K).ceil(), height: (h / K).ceil() };
                *slot = self.main.CreateCompatibleRenderTarget(Some(&sz), None, None, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE).ok();
            }
            let Some(bt) = slot.as_ref() else { return };
            let prev = self.cur.replace(bt.cast::<ID2D1RenderTarget>().unwrap());
            bt.BeginDraw();
            bt.Clear(Some(&col(base, 1.0)));
            for (cx, cy, r, c, a) in blobs {
                self.glow(cx / K, cy / K, r / K, r / K * 0.82, *c, *a);
            }
            let _ = bt.EndDraw(None, None);
            *self.cur.borrow_mut() = prev;
            if let Ok(bmp) = bt.GetBitmap() {
                self.t().DrawBitmap(&bmp, Some(&rect(0.0, 0.0, w, h)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
    }

    fn vgrad(&self, stops: &[(f32, Rgb, f32)], y0: f32, y1: f32) -> Option<ID2D1LinearGradientBrush> {
        unsafe {
            let st: Vec<D2D1_GRADIENT_STOP> = stops.iter().map(|(p, c, a)| D2D1_GRADIENT_STOP { position: *p, color: col(*c, *a) }).collect();
            let t = self.t();
            let coll = t.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(0.0, y0), endPoint: pt(0.0, y1) };
            t.CreateLinearGradientBrush(&props, None, &coll).ok()
        }
    }

    pub fn fill_shape(&self, g: &ID2D1PathGeometry, top: Rgb, bot: Rgb, y0: f32, y1: f32, a: f32) {
        unsafe {
            if top == bot {
                self.t().FillGeometry(g, self.b(top, a), None);
            } else if let Some(lb) = self.vgrad(&[(0.0, top, a), (1.0, bot, a)], y0, y1) {
                self.t().FillGeometry(g, &lb, None);
            }
        }
    }

    /// Fill with an arbitrary vertical gradient (used for glass sheen).
    pub fn fill_shape_grad(&self, g: &ID2D1PathGeometry, stops: &[(f32, Rgb, f32)], y0: f32, y1: f32) {
        unsafe {
            if let Some(lb) = self.vgrad(stops, y0, y1) {
                self.t().FillGeometry(g, &lb, None);
            }
        }
    }

    /// Rim light: brighter at the top edge, fading towards the bottom.
    pub fn stroke_shape_grad(&self, g: &ID2D1PathGeometry, stops: &[(f32, Rgb, f32)], y0: f32, y1: f32, sw: f32) {
        unsafe {
            if let Some(lb) = self.vgrad(stops, y0, y1) {
                self.t().DrawGeometry(g, &lb, sw, None);
            }
        }
    }

    /// Draw a bitmap into a rounded square (album art / video thumbnail).
    pub fn art(&self, bmp: &ID2D1Bitmap, x: f32, y: f32, size: f32, r: f32, a: f32) {
        unsafe {
            let t = self.t();
            let sz = bmp.GetSize();
            let Ok(bb) = t.CreateBitmapBrush(bmp, None, None) else { return };
            let m = Matrix3x2 { m11: size / sz.width, m12: 0.0, m21: 0.0, m22: size / sz.height, m31: x, m32: y };
            bb.SetTransform(&m);
            bb.SetOpacity(a);
            let rr = D2D1_ROUNDED_RECT { rect: rect(x, y, size, size), radiusX: r, radiusY: r };
            t.FillRoundedRectangle(&rr, &bb);
        }
    }

    pub fn make_bitmap(&self, px: &[u8], w: u32, h: u32) -> Option<ID2D1Bitmap> {
        unsafe {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            self.rt.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(px.as_ptr() as *const _), w * 4, &props).ok()
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            if let Some((dc, bmp, old, _)) = self.grab {
                SelectObject(dc, old);
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(dc);
            }
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.dib.into());
            let _ = DeleteDC(self.mem);
        }
    }
}
