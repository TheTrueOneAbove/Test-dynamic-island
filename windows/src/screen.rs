//! Lets the assistant see the screen: grabs the island's monitor with GDI, scales it down to
//! what vision models read well (long edge ≤ 1568 px), and encodes a JPEG with WIC (part of
//! Windows). The image only ever goes to the AI provider the user picked, with that question.
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;

/// Phrases that point at something on screen ("when asked" mode). Deliberately narrow:
/// "write an email" or "explain recursion" must not send a screenshot.
const HINTS: &[&str] = &[
    "screen", "screenshot", "on screen", "look at", "looking at", "see this", "see that", "what's this", "whats this",
    "what is this", "what's that on", "this page", "this error", "this window", "this tab", "this site", "this website",
    "this code", "this image", "this picture", "this message", "this email", "this video", "this chart", "this graph",
    "this document", "this doc", "this text", "this app", "this game", "this file", "this form", "this one here",
    "in front of me", "i'm looking at", "im looking at", "showing here", "what am i looking",
];

/// Should a screenshot go with this question? `mode` is the config's "off" | "auto" | "always".
pub fn wants(mode: &str, question: &str) -> bool {
    match mode {
        "always" => true,
        "auto" => {
            let q: String = question.to_lowercase().replace('\u{2019}', "'");
            let q = format!(" {} ", q.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
            HINTS.iter().any(|h| q.contains(&format!(" {h} ")))
        }
        _ => false,
    }
}

/// Captures `mon` (physical pixels, virtual-screen coordinates). Returns (w, h, BGRx pixels).
pub fn capture(mon: RECT) -> Option<(i32, i32, Vec<u8>)> {
    let (sw, sh) = (mon.right - mon.left, mon.bottom - mon.top);
    if sw <= 0 || sh <= 0 {
        return None;
    }
    let k = (1568.0 / sw.max(sh) as f32).min(1.0);
    let (w, h) = (((sw as f32 * k).round() as i32).max(1), ((sh as f32 * k).round() as i32).max(1));
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let mem = CreateCompatibleDC(Some(screen));
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let out = match CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(dib) if !bits.is_null() => {
                let old = SelectObject(mem, dib.into());
                SetStretchBltMode(mem, HALFTONE);
                let _ = SetBrushOrgEx(mem, 0, 0, None);
                let ok = StretchBlt(mem, 0, 0, w, h, Some(screen), mon.left, mon.top, sw, sh, SRCCOPY | CAPTUREBLT).as_bool();
                let _ = GdiFlush();
                let px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
                SelectObject(mem, old);
                let _ = DeleteObject(dib.into());
                ok.then_some((w, h, px))
            }
            _ => None,
        };
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        out
    }
}

/// BGRx pixels → JPEG bytes. Call from a thread that has COM initialised.
pub fn jpeg(w: i32, h: i32, px: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::StructuredStorage::*;
    use windows::Win32::System::Com::*;
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let bmp = f.CreateBitmapFromMemory(w as u32, h as u32, &GUID_WICPixelFormat32bppBGR, (w * 4) as u32, px).ok()?;
        let stream = CreateStreamOnHGlobal(Default::default(), true).ok()?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()).ok()?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
        let mut frame = None;
        let mut props = None;
        enc.CreateNewFrame(&mut frame, &mut props).ok()?;
        let frame = frame?;
        frame.Initialize(props.as_ref()).ok()?;
        frame.SetSize(w as u32, h as u32).ok()?;
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut fmt).ok()?;
        frame.WriteSource(&bmp, std::ptr::null()).ok()?;
        frame.Commit().ok()?;
        enc.Commit().ok()?;
        let hg = GetHGlobalFromStream(&stream).ok()?;
        let size = windows::Win32::System::Memory::GlobalSize(hg);
        let p = windows::Win32::System::Memory::GlobalLock(hg) as *const u8;
        if p.is_null() || size == 0 {
            return None;
        }
        // The stream may be larger than what was written; use its seek position.
        let mut pos = 0u64;
        let _ = stream.Seek(0, STREAM_SEEK_CUR, Some(&mut pos));
        let n = if pos > 0 { (pos as usize).min(size) } else { size };
        let out = std::slice::from_raw_parts(p, n).to_vec();
        let _ = windows::Win32::System::Memory::GlobalUnlock(hg);
        Some(out)
    }
}

/// Grab + encode, as base64 JPEG. Runs on a worker thread.
pub fn snapshot_b64(mon: RECT) -> Option<String> {
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let (w, h, px) = capture(mon)?;
    let j = jpeg(w, h, &px)?;
    Some(b64(&j))
}

pub fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foo"), "Zm9v");
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
    }
    #[test]
    fn auto_mode() {
        assert!(wants("auto", "what's this error?"));
        assert!(wants("auto", "Summarize this page"));
        assert!(wants("auto", "can you look at my screen"));
        assert!(wants("auto", "what is this?"));
        assert!(!wants("auto", "what's the capital of France"));
        assert!(!wants("auto", "write an email to my boss"));
        assert!(!wants("auto", "explain recursion"));
        assert!(!wants("auto", "what's that song that goes la la"));
        assert!(!wants("auto", "open notepad"));
        assert!(!wants("off", "look at my screen"));
        assert!(wants("always", "hi"));
    }
}
