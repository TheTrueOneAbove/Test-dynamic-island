//! Settings (JSON in %APPDATA%\DynamicIsland\config.json) and colour themes.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Pill,
    Notch,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub shape: Shape,
    /// True black, no gradients/glow, dimmer text, slow pixel-shift against burn-in.
    pub oled: bool,
    pub theme: String,
    pub custom_bg: String,
    pub custom_accent: String,
    /// Tint the accent colour with the current album art / video thumbnail.
    pub dynamic_accent: bool,
    pub hide_in_games: bool,
    pub idle_visible: bool,
    /// Optional wake-word listening ("Hey Claude"). Off by default.
    pub voice: bool,
    pub speak: bool,
    pub model: String,
    pub api_key: String,
    pub scale: f32,
    /// "solid", "glass" (translucent tint) or "liquid" (true liquid glass: the live background,
    /// blurred, saturated and lensed, behind a thin tint with specular rim light).
    pub material: String,
    /// No overshoot, no blur, shorter fades.
    pub reduce_motion: bool,
    /// Frame cap for continuously animating content (equaliser etc.). 0 = display refresh rate.
    /// Shape transitions always run at the full refresh rate.
    pub live_fps: u32,
    /// How often liquid glass re-samples the background while nothing else moves.
    pub glass_fps: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            shape: Shape::Pill,
            oled: false,
            theme: "aurora".into(),
            custom_bg: "#0a0a0f".into(),
            custom_accent: "#7aa2ff".into(),
            dynamic_accent: true,
            hide_in_games: true,
            idle_visible: true,
            voice: false,
            speak: false,
            model: "claude-opus-5-5".into(),
            api_key: String::new(),
            scale: 1.0,
            material: "solid".into(),
            reduce_motion: false,
            live_fps: 0,
            glass_fps: 30,
        }
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("DynamicIsland")
}

pub fn path() -> PathBuf {
    dir().join("config.json")
}

impl Config {
    pub fn load() -> Config {
        let cfg: Config = std::fs::read_to_string(path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if !path().exists() {
            cfg.save();
        }
        cfg
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path(), s);
        }
    }

    /// API key from the config file, falling back to the environment.
    pub fn key(&self) -> Option<String> {
        let k = self.api_key.trim();
        if !k.is_empty() {
            return Some(k.to_string());
        }
        std::env::var("ANTHROPIC_API_KEY").ok().filter(|s| !s.trim().is_empty())
    }
}

pub type Rgb = [f32; 3];

#[derive(Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub bg_top: Rgb,
    pub bg_bot: Rgb,
    pub accent: Rgb,
    pub accent2: Rgb,
}

pub fn hex(s: &str) -> Rgb {
    let s = s.trim().trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(s.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32 / 255.0;
    if s.len() >= 6 {
        [p(0), p(2), p(4)]
    } else {
        [0.0, 0.0, 0.0]
    }
}

pub const THEMES: &[Theme] = &[
    Theme { name: "classic", bg_top: [0.0, 0.0, 0.0], bg_bot: [0.043, 0.043, 0.051], accent: [1.0, 1.0, 1.0], accent2: [0.60, 0.63, 0.66] },
    Theme { name: "aurora", bg_top: [0.043, 0.031, 0.125], bg_bot: [0.086, 0.063, 0.18], accent: [0.545, 0.482, 1.0], accent2: [0.24, 0.878, 0.816] },
    Theme { name: "sunset", bg_top: [0.10, 0.043, 0.043], bg_bot: [0.165, 0.071, 0.063], accent: [1.0, 0.478, 0.27], accent2: [1.0, 0.24, 0.506] },
    Theme { name: "ocean", bg_top: [0.016, 0.043, 0.094], bg_bot: [0.027, 0.10, 0.188], accent: [0.22, 0.741, 0.973], accent2: [0.145, 0.388, 0.922] },
    Theme { name: "mint", bg_top: [0.016, 0.07, 0.05], bg_bot: [0.031, 0.125, 0.10], accent: [0.204, 0.827, 0.6], accent2: [0.64, 0.9, 0.2] },
    Theme { name: "rose", bg_top: [0.09, 0.031, 0.067], bg_bot: [0.15, 0.063, 0.118], accent: [0.984, 0.443, 0.522], accent2: [0.94, 0.67, 0.988] },
    Theme { name: "graphite", bg_top: [0.063, 0.067, 0.07], bg_bot: [0.106, 0.114, 0.125], accent: [0.8, 0.835, 0.882], accent2: [0.39, 0.455, 0.545] },
];

pub fn theme_for(cfg: &Config) -> Theme {
    if cfg.theme == "custom" {
        let bg = hex(&cfg.custom_bg);
        let ac = hex(&cfg.custom_accent);
        return Theme { name: "custom", bg_top: bg, bg_bot: bg, accent: ac, accent2: ac };
    }
    let mut t = THEMES.iter().find(|t| t.name == cfg.theme).copied().unwrap_or(THEMES[1]);
    if cfg.oled {
        t.bg_top = [0.0; 3];
        t.bg_bot = [0.0; 3];
        t.accent = t.accent.map(|c| c * 0.8);
        t.accent2 = t.accent2.map(|c| c * 0.7);
    }
    t
}
