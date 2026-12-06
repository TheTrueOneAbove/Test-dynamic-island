//! Settings (JSON in %APPDATA%\DynamicIsland\config.json) and colour themes.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    /// Model for the Anthropic provider (kept under this name for older config files).
    pub model: String,
    /// Legacy plain-text key; migrated into `keys` (encrypted) on first load, then cleared.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api_key: String,
    /// Which AI provider the assistant uses ("anthropic", "openai", "openrouter", ...).
    pub provider: String,
    /// Provider id → DPAPI-encrypted API key ("dpapi:…"). Never plain text.
    pub keys: BTreeMap<String, String>,
    /// Provider id → chosen model.
    pub models: BTreeMap<String, String>,
    /// Show Claude Code / Codex plan usage in the app (reads their local sign-in; opt-in).
    pub usage: bool,
    /// The settings app opens on launch (not when started with Windows).
    pub open_app_on_launch: bool,
    /// Master switch: the island stays off until it's turned on in the app.
    pub enabled: bool,
    /// Individual features.
    pub feat_media: bool,
    pub feat_notify: bool,
    pub feat_volume: bool,
    pub feat_battery: bool,
    pub feat_assistant: bool,
    pub feat_timer: bool,
    /// Last custom timer length in minutes.
    pub timer_minutes: u32,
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
    /// The app window's look: "frosted" (Windows 11 acrylic) or "oled" (pure black).
    pub menu_style: String,
    /// The app window's typeface: "modern" (Segoe UI) or "serif" (Times New Roman).
    pub menu_font: String,
    /// Let the assistant see the screen: "off", "auto" (when the question mentions it) or "always".
    pub ai_screen: String,
    /// Glowing screen edge while the assistant looks at the screen.
    pub screen_glow: bool,
    /// Pull the island down to open the question box.
    pub pull_down: bool,
    /// "natural" (OpenAI neural voice, needs an OpenAI key) or "windows" (offline SAPI voice).
    pub tts_voice: String,
    pub voice_name: String,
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
            provider: "anthropic".into(),
            keys: BTreeMap::new(),
            models: BTreeMap::new(),
            usage: false,
            open_app_on_launch: true,
            enabled: false,
            feat_media: true,
            feat_notify: true,
            feat_volume: true,
            feat_battery: true,
            feat_assistant: true,
            feat_timer: true,
            timer_minutes: 25,
            scale: 1.0,
            material: "solid".into(),
            reduce_motion: false,
            live_fps: 0,
            glass_fps: 30,
            menu_style: "frosted".into(),
            menu_font: "modern".into(),
            ai_screen: "off".into(),
            screen_glow: true,
            pull_down: true,
            tts_voice: "natural".into(),
            voice_name: "nova".into(),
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
        let mut cfg: Config = std::fs::read_to_string(path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let legacy = std::mem::take(&mut cfg.api_key);
        if !legacy.trim().is_empty() {
            // Move an old plain-text key into the encrypted store.
            cfg.set_key("anthropic", legacy.trim());
            cfg.save();
        } else if !path().exists() {
            cfg.save();
        }
        cfg
    }

    pub fn set_key(&mut self, provider: &str, key: &str) {
        let key = key.trim();
        if key.is_empty() {
            self.keys.remove(provider);
        } else {
            let p = crate::secret::protect(key);
            if !p.is_empty() {
                self.keys.insert(provider.to_string(), p);
            }
        }
    }

    pub fn key_for(&self, provider: &str) -> Option<String> {
        if let Some(k) = self.keys.get(provider).and_then(|s| crate::secret::unprotect(s)).filter(|k| !k.trim().is_empty()) {
            return Some(k);
        }
        let env = crate::ai::provider(provider)?.env;
        std::env::var(env).ok().filter(|s| !s.trim().is_empty())
    }

    pub fn model_for(&self, provider: &str) -> String {
        if provider == "anthropic" {
            return self.model.clone();
        }
        self.models.get(provider).cloned().unwrap_or_else(|| crate::ai::provider(provider).map(|p| p.default_model.to_string()).unwrap_or_default())
    }

    pub fn set_model(&mut self, provider: &str, m: &str) {
        if provider == "anthropic" {
            self.model = m.to_string();
        } else {
            self.models.insert(provider.to_string(), m.to_string());
        }
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path(), s);
        }
    }

    /// (key, voice, google) when replies should use the natural voice. A Google (Gemini) key
    /// is preferred (its free tier covers speech); an OpenAI key works too.
    pub fn natural_voice(&self) -> Option<(String, String, bool)> {
        if self.tts_voice != "natural" {
            return None;
        }
        let i = crate::tts::VOICES.iter().position(|v| v.0 == self.voice_name).unwrap_or(0);
        if let Some(k) = self.key_for("gemini") {
            return Some((k, crate::tts::GOOGLE_VOICES[i].0.to_string(), true));
        }
        Some((self.key_for("openai")?, self.voice_name.clone(), false))
    }

    /// Key for the selected provider (encrypted store, then the provider's env variable).
    pub fn key(&self) -> Option<String> {
        self.key_for(&self.provider)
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
