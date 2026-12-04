# Dynamic Island for Windows + Android

A small, smooth, themeable **Dynamic Island / notch** overlay for Windows, with a built-in
assistant (**Claude the Second**), plus a lightweight **Android companion** that does the same
over your phone's camera cut-out.

```
windows/   Rust app (≈0.5 MB exe, no runtime needed)
android/   Kotlin companion app (≈60 KB release APK, zero dependencies)
```

> **Status — please read.** Both apps compile (Windows `x86_64-pc-windows-gnu` cross-build, Android
> `assembleDebug`/`assembleRelease`; CI builds the real MSVC `.exe`). They have **not been run on a
> real Windows PC or Android phone yet** — they were written and compile-checked in a Linux sandbox.
> Expect to tweak visuals/edge cases on first run; open an issue with a screenshot. See
> [What is and isn't verified](#what-is-and-isnt-verified).

## Download

| Platform | File |
|---|---|
| Windows 10/11 (64-bit) | [**DynamicIsland.exe**](https://github.com/TheTrueOneAbove/Test-dynamic-island/releases/latest/download/DynamicIsland.exe) |
| Android 8+ | [**DynamicIslandCompanion.apk**](https://github.com/TheTrueOneAbove/Test-dynamic-island/releases/latest/download/DynamicIslandCompanion.apk) |

All releases: [Releases page](https://github.com/TheTrueOneAbove/Test-dynamic-island/releases). Windows may show a SmartScreen warning because the exe is unsigned; Android asks you to allow installing from your browser/files app.

## Windows app

| | |
|---|---|
| **Smooth** | iOS-style springs (response + damping): a lively expand, a critically-damped collapse, velocity kept when interrupted. Integrated at 480 Hz so it looks identical at 60/120/144/240 Hz, and paced to your monitor via DWM. Content cross-fades through the island's silhouette with scale + blur ("focuses" in, "defocuses" out) instead of popping, and never reflows mid-morph. Press feedback on click. With Solid/Glass the loop **stops completely when settled** (measured idle CPU 0.00%). |
| **Tiny RAM** | Native Rust + Win32. Software Direct2D into one ~0.5 MB bitmap in a layered window — no WebView, no GPU swapchain, no async runtime. Measured on a Windows CI machine (idle, 10 s): **~35 MB working set / ~18 MB private** for Solid and Glass; Liquid glass ~37 MB / ~21 MB and **~5.5 % of one CPU core** (it keeps re-sampling and blurring the background 30×/s; lower `glass_fps` in `config.json` to trade freshness for CPU). |
| **Looks** | Pill or **Notch** (flush with the top edge, concave fillets). Plain black pill at rest; theme colours bloom in when something happens. 7 colour themes + custom colours. Album-art / video-thumbnail tinting. 4 sizes. Optional **hide until something plays or happens** (the island blooms in from nothing). |
| **Materials** | **Solid**, **Glass** (translucent tint), or **Liquid glass**: the live background behind the island, blurred, saturated and lensed, under a thin tint with a specular rim — in every state, including typing to Claude. Liquid glass re-samples the background at `glass_fps` (default 30) while idle. DRM-protected video (e.g. Netflix in Edge) can't be sampled and shows as dark behind the glass. OLED mode overrides the material (always true black). |
| **OLED mode** | True `#000000`, no gradients/borders/shadow, dimmer text and accents, and a 1–2 px **pixel-shift every minute** against burn-in. |
| **Works with other apps & video** | Anything that publishes to Windows' media controls shows up: Spotify, **YouTube / Netflix / Twitch in Chrome, Edge, Firefox**, VLC, Apple Music… with title, artist, thumbnail, progress and ⏮ ⏯ ⏭ buttons. |
| **System events** | Volume OSD, charger plugged/unplugged, low battery. Auto-hides for fullscreen games / presentations. |
| **Your own notifications** | `DynamicIsland.exe --notify "Title" "Body"` from any script or app. |
| **Claude the Second** | Built-in assistant. `Ctrl+Alt+Space` (or click the idle island / tray icon) → type right inside the island. Optional voice: say **"Hey Claude"**. |

### Run it
1. Download `DynamicIsland.exe` (link above) and run it. A tray icon appears; right-click it (or right-click the island) for all settings.
2. Settings live in `%APPDATA%\DynamicIsland\config.json` (tray → *Open settings file*).

### Tray menu
Shape (Pill/Notch) · Colour theme · **Material (Solid / Glass / Liquid glass)** · **Size** · **OLED mode** · **Reduce motion** · album-art tint · hide until something happens · hide in games · Ask Claude · **Voice activation** · Speak replies · Start with Windows · Test notification · Reload settings.

### Claude the Second
* Needs your own Anthropic API key. Type `/key sk-ant-…` into the prompt box (saved to `config.json`, **plaintext in your user profile**) or set the `ANTHROPIC_API_KEY` environment variable. Nothing is bundled or sent anywhere else.
* Default model `claude-opus-5-5` (change `"model"` in `config.json`, e.g. `claude-haiku-5-5` for cheaper/faster). Replies are asked to be ≤ ~60 words and shown in the island.
* Instant local commands (no API call): *pause, play, next, previous, volume up/down, mute, "open notepad/calc/paint/explorer/settings/task manager", "what time is it"*. `/clear` resets the conversation.
* **Voice (off by default; tray → Voice activation).** Wake phrase is matched on-device with a tiny closed phrase list ("hey claude", "hey claude the second", "okay claude"). After the wake word it tries one dictation request for your command; Windows only allows that if **Settings → Privacy → Speech → Online speech recognition** is on — otherwise it just opens the text prompt. Desktop-app microphone access must be enabled. Replies are spoken after a voice command, or always with *Speak replies aloud*.

### Build from source
```
cd windows
cargo build --release            # on Windows (MSVC)
# or cross-compile from Linux:
rustup target add x86_64-pc-windows-gnu && sudo apt install mingw-w64
RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --target x86_64-pc-windows-gnu
```

## Android companion

Over the camera cut-out (or top-centre if there's none): animated pill/notch, **media & video** (YouTube, Spotify, Netflix… any media session) with controls and progress, **notifications** (tap to open; calls stay longer), charger/low-battery toasts, the same themes, **OLED** mode, album-art tint. No AI assistant on the phone (PC-only, as requested).

**v0.2 overhaul.** The island now runs from its own foreground service, so it works with just **Display over other apps**: notification access is optional (it adds music/video/call/notification tracking). New app UI: master on/off switch, live animated preview, setup checklist with status dots, size and position sliders, theme swatches, test buttons (message / charging / music) and a copyable diagnostics panel.

1. Install `DynamicIslandCompanion.apk` (link above; debug-signed so it installs directly).
2. Open the app → grant **Display over other apps** → flip **Island** on. The island should appear immediately.
3. For music/video/notifications grant **Notification access**. On Android 13+ sideloaded apps are blocked from this: App info → ⋮ → **Allow restricted settings**, then grant it again (the app shows this help).
4. Optional: allow background running + the small status notification so battery savers don't kill it.

Build: `cd android && ./gradlew assembleRelease` (needs JDK 17 + Android SDK 34).

## What is and isn't verified

**Verified:** Windows crate cross-compiles to a stand-alone `.exe` (imports only system DLLs); Android builds and the release APK is signed/valid.

**Not verified (no Windows/Android device was available):** rendering, animation feel, click-through behaviour, hover/expand, tray menu, volume/battery events, SMTC media on your machines, wake-word recognition, the Claude request against the live API, and all Android overlay behaviour (cut-out positioning, touch handling, Android-version quirks). RAM/CPU figures above are design goals, not measurements.

**Known limits**
* **Windows can't mirror other apps' toast notifications** — that API requires a packaged (MSIX) app with a special grant. Media, volume, battery and `--notify` are supported instead.
* Volume OSD follows the default output device at launch (restart after switching devices).
* The island is shown on the primary monitor. Exclusive-fullscreen games hide it (configurable); borderless/windowed video keeps it visible.
* Android: the overlay sits *below* the status bar layer, so status icons draw over the top of an expanded card, and Android 12+ blocks taps that pass through a near-opaque overlay (only the island's own small area is affected). OEM battery savers can kill listener services — exempt the app. Overlays aren't drawn over the lock screen.

## Not affiliated
This is an independent project. It is not affiliated with or endorsed by Apple, Microsoft or Google; "Dynamic Island" is used descriptively for the interaction style.
