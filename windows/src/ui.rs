//! Software Direct2D renderer into a per-pixel-alpha layered window.
//!
//! Why not a GPU swapchain? A D3D11 device + DirectComposition costs tens of MB of driver
//! working set. A software D2D render target into a ~0.5 MB DIB keeps the whole process
//! tiny, and fully transparent pixels are automatically click-through for layered windows.
use crate::config::Rgb;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

pub struct Renderer {
    pub dw: IDWriteFactory,
    pub rt: ID2D1DCRenderTarget,
    d2d: ID2D1Factory,
    mem: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    brush: ID2D1SolidColorBrush,
    pub wpx: i32,
    pub hpx: i32,
    pub f_title: IDWriteTextFormat,
    pub f_sub: IDWriteTextFormat,
    pub f_small: IDWriteTextFormat,
    pub f_body: IDWriteTextFormat,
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

impl Renderer {
    pub fn new(w_dip: f32, h_dip: f32, scale: f32) -> windows::core::Result<Renderer> {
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
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&col([1.0; 3], 1.0), None)?;

            let fmt = |name: PCWSTR, size: f32, weight: DWRITE_FONT_WEIGHT| -> windows::core::Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(name, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            };
            let f_title = fmt(w!("Segoe UI"), 15.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
            let f_sub = fmt(w!("Segoe UI"), 12.5, DWRITE_FONT_WEIGHT_NORMAL)?;
            let f_small = fmt(w!("Segoe UI"), 11.0, DWRITE_FONT_WEIGHT_NORMAL)?;
            let f_body = fmt(w!("Segoe UI"), 13.5, DWRITE_FONT_WEIGHT_NORMAL)?;
            f_body.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            let f_icon = fmt(w!("Segoe MDL2 Assets"), 16.0, DWRITE_FONT_WEIGHT_NORMAL)?;
            let f_icon_l = fmt(w!("Segoe MDL2 Assets"), 22.0, DWRITE_FONT_WEIGHT_NORMAL)?;
            for f in [&f_icon, &f_icon_l] {
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }
            for f in [&f_title, &f_sub, &f_small] {
                let sign = dw.CreateEllipsisTrimmingSign(f)?;
                let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                f.SetTrimming(&t, Some(&sign))?;
            }

            Ok(Renderer { dw, rt, d2d, mem, dib, old, bits: bits as *mut u8, brush, wpx, hpx, f_title, f_sub, f_small, f_body, f_icon, f_icon_l })
        }
    }

    pub fn begin(&self) {
        unsafe {
            let r = RECT { left: 0, top: 0, right: self.wpx, bottom: self.hpx };
            let _ = self.rt.BindDC(self.mem, &r);
            self.rt.BeginDraw();
            self.rt.Clear(Some(&col([0.0; 3], 0.0)));
        }
    }

    pub fn end(&self) {
        unsafe {
            let _ = self.rt.EndDraw(None, None);
        }
    }

    /// Push the DIB to the layered window at screen position (x, y) in pixels.
    pub fn present(&self, hwnd: HWND, x: i32, y: i32) {
        unsafe {
            let pos = POINT { x, y };
            let size = SIZE { cx: self.wpx, cy: self.hpx };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let screen = GetDC(None);
            let _ = UpdateLayeredWindow(hwnd, Some(screen), Some(&pos), Some(&size), Some(self.mem), Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
            ReleaseDC(None, screen);
        }
    }

    /// The rendered frame: premultiplied BGRA, top-down, `wpx * hpx * 4` bytes.
    pub fn pixels(&self) -> &[u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.wpx * self.hpx * 4) as usize)
        }
    }

    fn b(&self, c: Rgb, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&col(c, a)) };
        &self.brush
    }

    pub fn fill_rrect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, a: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r };
        unsafe { self.rt.FillRoundedRectangle(&rr, self.b(c, a)) };
    }

    pub fn fill_ellipse(&self, cx: f32, cy: f32, r: f32, c: Rgb, a: f32) {
        let e = D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r, radiusY: r };
        unsafe { self.rt.FillEllipse(&e, self.b(c, a)) };
    }

    pub fn stroke_rrect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, a: f32, sw: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r };
        unsafe { self.rt.DrawRoundedRectangle(&rr, self.b(c, a), sw, None) };
    }

    pub fn text(&self, s: &str, f: &IDWriteTextFormat, x: f32, y: f32, w: f32, h: f32, c: Rgb, a: f32) {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.rt.DrawText(&wide, f, &rect(x, y, w, h), self.b(c, a), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Icon glyph from Segoe MDL2 Assets, centred in the given box.
    pub fn glyph(&self, ch: char, x: f32, y: f32, w: f32, h: f32, size: f32, c: Rgb, a: f32) {
        let s = ch.to_string();
        let f = if size > 19.0 { &self.f_icon_l } else { &self.f_icon };
        self.text(&s, f, x, y, w, h, c, a);
    }

    pub fn clip(&self, x: f32, y: f32, w: f32, h: f32) {
        unsafe { self.rt.PushAxisAlignedClip(&rect(x, y, w, h), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn unclip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() };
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

    pub fn fill_shape(&self, g: &ID2D1PathGeometry, top: Rgb, bot: Rgb, y0: f32, y1: f32, a: f32) -> windows::core::Result<()> {
        unsafe {
            if top == bot {
                self.rt.FillGeometry(g, self.b(top, a), None);
                return Ok(());
            }
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: col(top, a) },
                D2D1_GRADIENT_STOP { position: 1.0, color: col(bot, a) },
            ];
            let coll = self.rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: pt(0.0, y0), endPoint: pt(0.0, y1) };
            let lb = self.rt.CreateLinearGradientBrush(&props, None, &coll)?;
            self.rt.FillGeometry(g, &lb, None);
            Ok(())
        }
    }

    pub fn stroke_shape(&self, g: &ID2D1PathGeometry, c: Rgb, a: f32, sw: f32) {
        unsafe { self.rt.DrawGeometry(g, self.b(c, a), sw, None) };
    }

    /// Draw a bitmap into a rounded square (album art / video thumbnail).
    pub fn art(&self, bmp: &ID2D1Bitmap, x: f32, y: f32, size: f32, r: f32, a: f32) {
        unsafe {
            let sz = bmp.GetSize();
            let Ok(bb) = self.rt.CreateBitmapBrush(bmp, None, None) else { return };
            let m = windows::Foundation::Numerics::Matrix3x2 { m11: size / sz.width, m12: 0.0, m21: 0.0, m22: size / sz.height, m31: x, m32: y };
            bb.SetTransform(&m);
            bb.SetOpacity(a);
            let rr = D2D1_ROUNDED_RECT { rect: rect(x, y, size, size), radiusX: r, radiusY: r };
            self.rt.FillRoundedRectangle(&rr, &bb);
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
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.dib.into());
            let _ = DeleteDC(self.mem);
        }
    }
}

