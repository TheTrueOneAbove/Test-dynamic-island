//! `dynamic-island.exe --capture <dir>`: renders scripted states on a fixed 60 fps clock and
//! writes every frame (composited over a wallpaper-like gradient) as BMP. Used by CI to
//! produce filmstrips of the real Direct2D output, so animations can be inspected frame by frame.
use crate::app::{App, Cl, MediaState, Toast};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DT: Duration = Duration::from_nanos(16_666_667);

fn write_bmp(path: &Path, w: i32, h: i32, px: &[u8]) {
    // Composite premultiplied BGRA over a gradient "wallpaper", output 24-bit bottom-up BMP.
    let row = ((w * 3 + 3) / 4 * 4) as usize;
    let mut data = vec![0u8; row * h as usize];
    for y in 0..h {
        let dst = &mut data[(h - 1 - y) as usize * row..];
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let (b, g, r, a) = (px[i] as f32, px[i + 1] as f32, px[i + 2] as f32, px[i + 3] as f32 / 255.0);
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            let bg = [150.0 + 80.0 * fx, 120.0 + 60.0 * fy, 200.0 - 90.0 * fx];
            let o = (x * 3) as usize;
            dst[o] = (b + bg[0] * (1.0 - a)).min(255.0) as u8;
            dst[o + 1] = (g + bg[1] * (1.0 - a)).min(255.0) as u8;
            dst[o + 2] = (r + bg[2] * (1.0 - a)).min(255.0) as u8;
        }
    }
    let size = 54 + data.len() as u32;
    let mut f = Vec::with_capacity(size as usize);
    f.extend_from_slice(b"BM");
    f.extend_from_slice(&size.to_le_bytes());
    f.extend_from_slice(&0u32.to_le_bytes());
    f.extend_from_slice(&54u32.to_le_bytes());
    f.extend_from_slice(&40u32.to_le_bytes());
    f.extend_from_slice(&w.to_le_bytes());
    f.extend_from_slice(&h.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&24u16.to_le_bytes());
    f.extend_from_slice(&[0u8; 24]);
    f.extend_from_slice(&data);
    if let Ok(mut file) = std::fs::File::create(path) {
        let _ = file.write_all(&f);
    }
}

fn fake_art() -> Vec<u8> {
    let mut px = vec![0u8; 144 * 144 * 4];
    for y in 0..144 {
        for x in 0..144 {
            let i = (y * 144 + x) * 4;
            let t = (x + y) as f32 / 288.0;
            let d = (((x as f32 - 50.0).powi(2) + (y as f32 - 95.0).powi(2)).sqrt() < 40.0) as u8 as f32;
            px[i] = (110.0 * (1.0 - t) + 60.0 * t + 40.0 * d) as u8; // B
            px[i + 1] = (70.0 * (1.0 - t) + 160.0 * t + 40.0 * d) as u8; // G
            px[i + 2] = (255.0 * (1.0 - t * 0.2)) as u8; // R
            px[i + 3] = 255;
        }
    }
    px
}

pub fn run(a: &mut App, dir: &str) {
    crate::clock::set_virtual();
    let dir = PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let mut n = 0u32;
    let mut shoot = |a: &mut App, label: &str, frames: u32| {
        for _ in 0..frames {
            crate::clock::advance(DT);
            a.dirty = true;
            a.frame();
            let (w, h) = (a.r.wpx, a.r.hpx);
            write_bmp(&dir.join(format!("{n:04}_{label}.bmp")), w, h, a.r.pixels());
            n += 1;
        }
    };
    shoot(a, "idle", 30);
    a.media = Some(MediaState {
        title: "Blinding Lights".into(), artist: "The Weeknd".into(), app: "Spotify.exe".into(),
        playing: true, pos: 42.0, dur: 200.0, at: crate::clock::now(), key: "k".into(),
        art_px: fake_art(), art: None, accent: Some([1.0, 0.36, 0.45]),
    });
    a.retarget();
    shoot(a, "media", 50);
    a.set_hover(true);
    shoot(a, "expand", 50);
    a.set_hover(false);
    shoot(a, "collapse", 45);
    a.show_toast(Toast::Notify { title: "Alex".into(), body: "Are we still on for tonight?".into() }, 1.2);
    shoot(a, "notify", 50);
    a.expire_now();
    shoot(a, "back", 40);
    a.show_toast(Toast::Volume { level: 0.62, muted: false }, 0.6);
    shoot(a, "volume", 50);
    a.expire_now();
    a.set_cl(Cl::Thinking, None);
    shoot(a, "think", 50);
    a.reply("Sure — the Weeknd's 'Blinding Lights' came out in November 2019 and spent a record 90 weeks on the Billboard Hot 100.".into(), false);
    shoot(a, "reply", 60);
    a.set_cl(Cl::Off, None);
    a.media = None;
    a.retarget();
    shoot(a, "end", 45);
    // Same media expand in the glass material and in notch + OLED.
    a.cfg.material = "glass".into();
    a.restyle();
    a.media = Some(MediaState {
        title: "Midnight City".into(), artist: "M83".into(), app: "Spotify.exe".into(),
        playing: true, pos: 61.0, dur: 243.0, at: crate::clock::now(), key: "k2".into(),
        art_px: fake_art(), art: None, accent: Some([0.45, 0.55, 1.0]),
    });
    a.retarget();
    shoot(a, "glass", 30);
    a.set_hover(true);
    shoot(a, "glassx", 40);
    a.cfg.material = "solid".into();
    a.cfg.shape = crate::config::Shape::Notch;
    a.cfg.oled = true;
    a.set_hover(false);
    a.restyle();
    shoot(a, "notch", 40);
}
