//! `dynamic-island.exe --capture <dir>`: renders scripted states on a fixed 60 fps clock and
//! writes every frame (composited over a wallpaper-like gradient) as BMP. Used by CI to
//! produce filmstrips of the real Direct2D output, so animations can be inspected frame by frame.
use crate::app::{App, Cl, MediaState, Toast};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DT: Duration = Duration::from_nanos(16_666_667);

/// A busy, colourful "wallpaper" so glass blur/lensing is visible in the frames.
fn bg(x: i32, y: i32, w: i32, h: i32) -> [f32; 3] {
    let fx = x as f32 / w as f32;
    let fy = y as f32 / h as f32;
    let mut c = [150.0 + 80.0 * fx, 120.0 + 60.0 * fy, 200.0 - 90.0 * fx]; // B, G, R
    // vertical stripes
    if (x / 14) % 2 == 0 {
        c = [c[0] * 0.82, c[1] * 0.9, c[2] * 1.0];
    }
    // a few bright blobs
    for (cx, cy, r, col) in [(0.30f32, 0.12f32, 0.10f32, [40.0f32, 200.0, 255.0]), (0.62, 0.20, 0.08, [255.0, 120.0, 60.0]), (0.48, 0.05, 0.05, [90.0, 255.0, 140.0])] {
        let dx = fx - cx;
        let dy = (fy - cy) * h as f32 / w as f32;
        if (dx * dx + dy * dy).sqrt() < r {
            c = col;
        }
    }
    c
}

pub fn backdrop_pixels(w: i32, h: i32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let c = bg(x, y, w, h);
            let i = ((y * w + x) * 4) as usize;
            px[i] = c[0] as u8;
            px[i + 1] = c[1] as u8;
            px[i + 2] = c[2] as u8;
            px[i + 3] = 255;
        }
    }
    px
}

fn write_bmp(path: &Path, w: i32, h: i32, px: &[u8]) {
    // Composite premultiplied BGRA over a gradient "wallpaper", output 24-bit bottom-up BMP.
    let row = ((w * 3 + 3) / 4 * 4) as usize;
    let mut data = vec![0u8; row * h as usize];
    for y in 0..h {
        let dst = &mut data[(h - 1 - y) as usize * row..];
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let (b, g, r, a) = (px[i] as f32, px[i + 1] as f32, px[i + 2] as f32, px[i + 3] as f32 / 255.0);
            let bg = bg(x, y, w, h);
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

fn media(title: &str, artist: &str, accent: [f32; 3]) -> MediaState {
    MediaState {
        title: title.into(), artist: artist.into(), app: "Spotify.exe".into(),
        playing: true, pos: 42.0, dur: 200.0, at: crate::clock::now(), key: title.into(),
        art_px: fake_art(), art: None, accent: Some(accent),
    }
}

pub fn run(a: &mut App, dir: &str) {
    // The app window's pages, with sample usage data.
    {
        let now = crate::usage::now();
        let w = |l: &str, u: f32, r: i64| crate::usage::Window { label: l.into(), used: u, resets_at: Some(now + r) };
        let demo = crate::usage::Report {
            claude: crate::usage::Source { installed: true, plan: "Max".into(), windows: vec![w("5-hour limit", 37.0, 8040), w("Weekly limit", 72.0, 302400), w("Weekly · Opus", 93.0, 302400)], as_of: Some(now), note: String::new() },
            codex: crate::usage::Source { installed: true, plan: "Plus".into(), windows: vec![w("5-hour limit", 12.0, 3000), w("Weekly limit", 41.0, 400000)], as_of: Some(now - 1500), note: String::new() },
        };
        let d = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&d);
        a.cfg.usage = true;
        for (name, pw, ph, px) in crate::appwin::capture_pages(demo) {
            write_bmp(&d.join(format!("app_{name}.bmp")), pw, ph, &px);
        }
        a.cfg.usage = false;
    }
    crate::clock::set_virtual();
    a.cfg.enabled = true;
    a.suppressed = false;
    let dir = PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    a.r.set_backdrop_pixels(&backdrop_pixels(a.r.wpx, a.r.hpx));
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
    // 1) Solid. Idle is a plain black pill.
    shoot(a, "idle", 20);
    a.media = Some(media("Blinding Lights", "The Weeknd", [1.0, 0.36, 0.45]));
    a.retarget();
    shoot(a, "media", 40);
    a.set_hover(true);
    shoot(a, "expand", 44);
    // Press and release play/pause: the island must not move or bounce, only the button reacts.
    {
        let (ix, iy, w, h) = a.island_rect();
        let (bx, by, bw, bh) = App::ctrl_rects(w, h)[1];
        let (px, py) = (((ix + bx + bw / 2.0) * a.scale) as i32, ((iy + by + bh / 2.0) * a.scale) as i32);
        let mut log = String::new();
        let mut rec = |a: &mut App, log: &mut String, label: &str, frames: u32| {
            for _ in 0..frames {
                shoot(a, label, 1);
                let (x, y, w, h) = a.island_rect();
                log.push_str(&format!("{label} {x:.2} {y:.2} {w:.2} {h:.2}\n"));
            }
        };
        a.press(true, px, py);
        rec(a, &mut log, "pressplay", 10);
        a.press(false, px, py);
        a.click(px, py);
        rec(a, &mut log, "released", 16);
        if let Some(m) = &mut a.media {
            m.playing = false;
        }
        rec(a, &mut log, "paused", 16);
        let _ = std::fs::write(dir.join("press.txt"), log);
    }
    a.set_hover(false);
    shoot(a, "collapse", 36);
    a.show_toast(Toast::Notify { title: "Alex".into(), body: "Are we still on for tonight?".into() }, 1.0);
    shoot(a, "notify", 44);
    a.expire_now();
    a.show_toast(Toast::Volume { level: 0.62, muted: false }, 0.5);
    shoot(a, "volume", 40);
    a.expire_now();
    a.media = None;
    a.set_cl(Cl::Typing(String::new()), None);
    shoot(a, "type", 30);
    a.set_typing("What year did Blinding Lights come out?".into());
    shoot(a, "typed", 16);
    a.set_cl(Cl::Thinking, None);
    shoot(a, "think", 36);
    a.looking = true;
    a.retarget();
    shoot(a, "looking", 40);
    a.looking = false;
    a.reply("Blinding Lights came out in November 2019 and spent a record 90 weeks on the Billboard Hot 100.".into(), false);
    shoot(a, "reply", 50);
    a.set_cl(Cl::Off, None);
    shoot(a, "end", 36);

    // Pull the idle island down to open the question box.
    {
        let (_, iy, _, h) = a.island_rect();
        let y0 = ((iy + h / 2.0) * a.scale) as i32;
        a.press(true, 0, y0);
        if a.pull_begin(y0) {
            for i in 1..=24 {
                a.pull_move(y0 + (i as f32 * 4.0 * a.scale) as i32);
                shoot(a, "pull", 1);
            }
            shoot(a, "pullhold", 6);
            a.press(false, 0, y0);
            if a.pull_end() {
                a.set_cl(Cl::Typing(String::new()), None);
            }
            shoot(a, "pullopen", 40);
            a.set_cl(Cl::Off, None);
            shoot(a, "pullend", 30);
        }
    }

    // How long one full glow frame takes on big screens (it runs on the UI thread).
    for (gw, gh) in [(2560, 1440), (3840, 2160)] {
        let th = (crate::glow::thickness(gw, gh) as f32 * 1.15) as i32;
        let mut ms = 0.0;
        for k in 0..5 {
            let t0 = std::time::Instant::now();
            // As the glow thread does it: the four strips in parallel.
            std::thread::scope(|sc| {
                for (x, y, w, h) in [(0, 0, gw, th), (0, gh - th, gw, th), (0, th, th, gh - 2 * th), (gw - th, th, th, gh - 2 * th)] {
                    sc.spawn(move || {
                        let mut px = vec![0u8; (w * h * 4) as usize];
                        crate::glow::render(&mut px, w, h, x, y, gw, gh, k as f32 * 0.1, 1.0);
                    });
                }
            });
            ms += t0.elapsed().as_secs_f64() * 1000.0 / 5.0;
        }
        let line = format!("glow frame {gw}x{gh}: {ms:.2} ms (glow thread, off the UI thread)\n");
        let p = dir.join("metrics.txt");
        let old = std::fs::read_to_string(&p).unwrap_or_default();
        let _ = std::fs::write(&p, old + &line);
    }

    // The screen-edge glow, on a 1280x720 "screen".
    for (i, tt) in [0.15f32, 0.6, 2.0].iter().enumerate() {
        let (gw, gh) = (1280, 720);
        let mut px = vec![0u8; (gw * gh * 4) as usize];
        let on = if i == 0 { 0.55 } else { 1.0 };
        crate::glow::render(&mut px, gw, gh, 0, 0, gw, gh, *tt, on);
        write_bmp(&dir.join(format!("glow_{i}.bmp")), gw, gh, &px);
    }

    // 2) Hidden until something happens: nothing on screen, then it grows in.
    a.cfg.idle_visible = false;
    a.restyle();
    shoot(a, "hidden", 36);
    a.media = Some(media("Midnight City", "M83", [0.45, 0.55, 1.0]));
    a.retarget();
    shoot(a, "appear", 40);
    a.media = None;
    a.retarget();
    shoot(a, "vanish", 36);
    a.cfg.idle_visible = true;

    // 3) Liquid glass over a busy background, every state.
    a.cfg.material = "liquid".into();
    a.restyle();
    a.r.set_backdrop_pixels(&backdrop_pixels(a.r.wpx, a.r.hpx));
    shoot(a, "liquid", 24);
    a.media = Some(media("Midnight City", "M83", [0.45, 0.55, 1.0]));
    a.retarget();
    shoot(a, "liqmedia", 30);
    a.set_hover(true);
    shoot(a, "liqexpand", 40);
    a.set_hover(false);
    a.media = None;
    a.show_toast(Toast::Notify { title: "Mom".into(), body: "Call me when you can".into() }, 0.8);
    shoot(a, "liqnotify", 40);
    a.expire_now();
    a.set_cl(Cl::Typing("Hey Claude, what's on my calendar?".into()), None);
    shoot(a, "liqtype", 36);
    a.set_cl(Cl::Off, None);

    // 4) Glass (tint), notch + OLED.
    a.cfg.material = "glass".into();
    a.restyle();
    a.media = Some(media("Midnight City", "M83", [0.45, 0.55, 1.0]));
    a.retarget();
    shoot(a, "glass", 30);
    a.cfg.material = "solid".into();
    a.cfg.shape = crate::config::Shape::Notch;
    a.cfg.oled = true;
    a.restyle();
    shoot(a, "notch", 30);
}
