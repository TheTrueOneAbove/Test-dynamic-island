#![windows_subsystem = "windows"]
//! Dynamic Island for Windows — a tiny, smooth, themeable island/notch overlay with a
//! built-in assistant. See README.md.
mod ai;
mod anim;
mod app;
mod appwin;
mod capture;
mod clock;
mod config;
mod glow;
mod media;
mod secret;
mod screen;
mod sys;
mod tts;
mod ui;
mod usage;
mod voice;

use app::*;
use config::{Config, Shape, THEMES};
use std::ffi::c_void;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MsgWaitForMultipleObjects, QS_ALLINPUT};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

static mut APP: *mut App = std::ptr::null_mut();

fn app() -> Option<&'static mut App> {
    unsafe { APP.as_mut() }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // `island.exe --notify "Title" "Body"` lets any script/app show a toast on the island.
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).map(|s| s.as_str()) == Some("--notify") {
            let title = args.get(2).cloned().unwrap_or_default();
            let body = args.get(3).cloned().unwrap_or_default();
            let payload = format!("{title}\n{body}").into_bytes();
            if let Ok(target) = FindWindowW(w!("DynamicIslandWnd"), PCWSTR::null()) {
                let cds = COPYDATASTRUCT { dwData: 1, cbData: payload.len() as u32, lpData: payload.as_ptr() as *mut c_void };
                SendMessageW(target, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
            }
            return;
        }

        let background = args.iter().any(|a| a == "--background");
        let _single = CreateMutexW(None, true, w!("Local\\DynamicIslandSingleton"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Already running: launching it again opens the app window.
            if !background {
                if let Ok(target) = FindWindowW(w!("DynamicIslandWnd"), PCWSTR::null()) {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    let _ = PostMessageW(Some(target), WM_OPEN_APP, WPARAM(0), LPARAM(0));
                }
            }
            return;
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst.into(), lpszClassName: w!("DynamicIslandWnd"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
        let pc = WNDCLASSW {
            lpfnWndProc: Some(prompt_proc),
            hInstance: hinst.into(),
            lpszClassName: w!("DynamicIslandPrompt"),
            hbrBackground: CreateSolidBrush(COLORREF(0x00140F0F)),
            hCursor: LoadCursorW(None, IDC_IBEAM).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&pc);

        let cfg = Config::load();
        let (mon, dpi) = monitor_info(None);
        let _ = mon;
        let s = dpi * cfg.scale.clamp(0.6, 2.0);
        let hwnd = match CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("DynamicIslandWnd"),
            w!("Dynamic Island"),
            WS_POPUP,
            0, 0, (WIN_W * s).ceil() as i32, (WIN_H * s).ceil() as i32,
            None, None, Some(hinst.into()), None,
        ) {
            Ok(h) => h,
            Err(_) => return,
        };

        let accent = config::theme_for(&cfg).accent;
        let icon = sys::make_icon(accent).unwrap_or_default();
        let media_tx = media::start(hwnd.0 as usize, WM_MEDIA);
        let voice_tx = voice::start(hwnd.0 as usize, voice::VoiceMsgs { msg: WM_VOICE });
        let Some(a) = App::new(hwnd, cfg, media_tx, voice_tx, icon) else { return };
        APP = Box::into_raw(Box::new(a));
        let a = app().unwrap();

        if args.get(1).map(|s| s.as_str()) == Some("--capture") {
            capture::run(a, args.get(2).map(|s| s.as_str()).unwrap_or("capture"));
            return;
        }
        a.vol = sys::VolumeWatch::new(hwnd.0 as usize, WM_VOL);
        sys::tray(hwnd, WM_TRAY, icon, "Dynamic Island", true);
        let _ = RegisterHotKey(Some(hwnd), 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32);
        SetTimer(Some(hwnd), T_SLOW, 1000, None);
        a.suppressed = true; // shown by sync_visibility once enabled
        a.sync_visibility();
        if a.cfg.voice {
            let _ = a.voice_tx.send(voice::VoiceCmd::Enable);
        }
        a.frame();
        // Older "start with Windows" entries didn't pass --background: update them.
        if sys::autostart_enabled() {
            sys::set_autostart(true);
        }
        if !background && (a.cfg.open_app_on_launch || !a.cfg.enabled) {
            appwin::open(None);
        }

        let mut msg = MSG::default();
        loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    shutdown(hwnd);
                    return;
                }
                if pretranslate(&msg) || appwin::pretranslate(&msg) {
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let Some(a) = app() else { return };
            let app_moving = appwin::get().map_or(false, |w| w.animating);
            let glowing = glow::active();
            if a.animating || a.dirty || app_moving || glowing {
                // Shape / content transitions: every vsync, at the display's native rate.
                if a.animating || a.dirty || (glowing && a.live_cap().is_some()) {
                    a.frame();
                }
                appwin::tick();
                if glowing {
                    glow::tick();
                }
                if (a.animating || app_moving || glowing) && DwmFlush().is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(4));
                }
            } else if let Some(cap) = a.live_cap() {
                // Continuous content (equaliser, orb, caret, liquid-glass refresh): vsync-paced,
                // optionally capped.
                if cap > 0 {
                    let min = std::time::Duration::from_secs_f32(1.0 / cap as f32 * 0.92);
                    let since = crate::clock::since(a.last_frame);
                    if since < min {
                        let _ = MsgWaitForMultipleObjects(None, false, (min - since).as_millis() as u32, QS_ALLINPUT);
                        continue;
                    }
                }
                a.frame();
                if DwmFlush().is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            } else {
                let _ = WaitMessage();
            }
        }
    }
}

unsafe fn shutdown(hwnd: HWND) {
    if let Some(a) = app() {
        sys::tray(hwnd, WM_TRAY, a.icon, "", false);
        a.vol = None;
    }
    let _ = UnregisterHotKey(Some(hwnd), 1);
}

// ---------- prompt popup (type to Claude the Second) ----------
unsafe fn pretranslate(m: &MSG) -> bool {
    let Some(a) = app() else { return false };
    if m.hwnd == a.edit && !a.edit.is_invalid() && m.message == WM_KEYDOWN {
        if m.wParam.0 == VK_RETURN.0 as usize {
            let mut buf = [0u16; 2048];
            let n = GetWindowTextW(a.edit, &mut buf);
            let text = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            close_prompt();
            submit(&text, false);
            return true;
        }
        if m.wParam.0 == VK_ESCAPE.0 as usize {
            close_prompt();
            return true;
        }
    }
    false
}

pub fn open_prompt() {
    unsafe {
        let Some(a) = app() else { return };
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let s = a.scale;
        let (pw, ph) = ((460.0 * s) as i32, (46.0 * s) as i32);
        // The real edit box lives off-screen; the island draws what you type, so the
        // prompt gets the same material (solid / glass / liquid glass) as everything else.
        let (x, y) = (-32000, -32000);
        if a.prompt.is_invalid() {
            let Ok(p) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("DynamicIslandPrompt"), w!("Ask Claude"), WS_POPUP, x, y, pw, ph, None, None, Some(hinst.into()), None) else { return };
            let e = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR::null(), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32), (18.0 * s) as i32, (12.0 * s) as i32, pw - (36.0 * s) as i32, (24.0 * s) as i32, Some(p), None, Some(hinst.into()), None).unwrap_or_default();
            let font = CreateFontW(-((17.0 * s) as i32), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
            SendMessageW(e, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            a.prompt = p;
            a.edit = e;
        }
        let _ = SetWindowPos(a.prompt, Some(HWND_TOPMOST), x, y, pw, ph, SWP_SHOWWINDOW);
        let _ = SetWindowTextW(a.edit, w!(""));
        let _ = SetForegroundWindow(a.prompt);
        let _ = SetFocus(Some(a.edit));
        a.set_cl(Cl::Typing(String::new()), None);
    }
}

pub fn close_prompt() {
    unsafe {
        let Some(a) = app() else { return };
        if !a.prompt.is_invalid() {
            let _ = ShowWindow(a.prompt, SW_HIDE);
        }
        if matches!(a.cl, Cl::Listening(_) | Cl::Typing(_)) {
            a.set_cl(Cl::Off, None);
        }
    }
}

unsafe extern "system" fn prompt_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND if ((wp.0 >> 16) & 0xFFFF) == 0x0300 /* EN_CHANGE */ => {
            if let Some(a) = app() {
                let mut buf = [0u16; 2048];
                let n = GetWindowTextW(a.edit, &mut buf);
                a.set_typing(String::from_utf16_lossy(&buf[..n.max(0) as usize]));
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut c_void);
            SetTextColor(hdc, COLORREF(0x00F2F2F2));
            SetBkColor(hdc, COLORREF(0x00140F0F));
            static mut BR: HBRUSH = HBRUSH(std::ptr::null_mut());
            if BR.0.is_null() {
                BR = CreateSolidBrush(COLORREF(0x00140F0F));
            }
            LRESULT(BR.0 as isize)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                close_prompt();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---------- commands ----------
fn local_intent(a: &mut App, t: &str) -> Option<String> {
    let l: String = t.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
    let l = l.trim();
    if l.split_whitespace().count() > 4 {
        return None;
    }
    let playing = a.media.as_ref().map(|m| m.playing);
    let has = |s: &[&str]| s.iter().any(|k| l == *k);
    use media::MediaCmd::*;
    if has(&["pause", "stop", "pause music", "pause the music", "stop music", "stop the music", "pause video"]) {
        return Some(match playing { Some(true) => { let _ = a.media_tx.send(PlayPause); "Paused.".into() } _ => "Nothing is playing.".into() });
    }
    if has(&["play", "resume", "play music", "resume music", "continue"]) {
        return Some(match playing { Some(false) => { let _ = a.media_tx.send(PlayPause); "Playing.".into() } Some(true) => "Already playing.".into(), None => "No media to play.".into() });
    }
    if has(&["next", "skip", "next song", "next track", "skip song"]) {
        let _ = a.media_tx.send(Next);
        return Some("Skipping.".into());
    }
    if has(&["previous", "previous song", "previous track", "go back", "last song"]) {
        let _ = a.media_tx.send(Prev);
        return Some("Going back.".into());
    }
    if has(&["volume up", "louder", "turn it up"]) {
        sys::tap_key(VK_VOLUME_UP, 5);
        return Some(String::new()); // the volume OSD is the feedback
    }
    if has(&["volume down", "quieter", "turn it down"]) {
        sys::tap_key(VK_VOLUME_DOWN, 5);
        return Some(String::new());
    }
    if has(&["mute", "unmute"]) {
        sys::tap_key(VK_VOLUME_MUTE, 1);
        return Some(String::new());
    }
    if let Some(name) = l.strip_prefix("open ") {
        if sys::open_app(name.trim()) {
            return Some(format!("Opening {}.", name.trim()));
        }
    }
    if has(&["what time is it", "time", "whats the time"]) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        return Some(format!("It's {:02}:{:02}.", t.wHour, t.wMinute));
    }
    None
}

pub fn submit(text: &str, voice: bool) {
    let Some(a) = app() else { return };
    let t = text.trim();
    if t.is_empty() {
        return;
    }
    if let Some(k) = t.strip_prefix("/key ") {
        let p = a.cfg.provider.clone();
        a.cfg.set_key(&p, k);
        a.cfg.save();
        a.reply("API key saved (encrypted). Ask me anything.".into(), false);
        return;
    }
    if t == "/clear" {
        a.history.clear();
        a.reply("Conversation cleared.".into(), false);
        return;
    }
    if let Some(msg) = local_intent(a, t) {
        if !msg.is_empty() {
            a.reply(msg, false);
        }
        return;
    }
    let Some(key) = a.cfg.key() else {
        let name = ai::provider(&a.cfg.provider).map_or("AI", |p| p.name);
        a.reply(format!("Add your {name} API key in the Dynamic Island app (AI page)."), true);
        appwin::open(Some(appwin::PAGE_AI));
        return;
    };
    a.history.push(ai::Turn { user: true, text: t.to_string() });
    while a.history.len() > 12 || a.history.first().map_or(false, |h| !h.user) {
        a.history.remove(0);
    }
    a.from_voice = voice;
    let look = screen::wants(&a.cfg.ai_screen, t);
    a.looking = look;
    a.set_cl(Cl::Thinking, None);
    if look && a.cfg.screen_glow {
        glow::show(a.mon, a.hwnd);
    }
    let p = a.cfg.provider.clone();
    let model = a.cfg.model_for(&p);
    ai::ask(a.hwnd.0 as usize, WM_CLAUDE, p, key, model, a.history.clone(), look.then_some(a.mon));
}

unsafe fn show_menu(a: &mut App) {
    let add = |m: HMENU, id: usize, text: &str, checked: bool| {
        let w = wide(text);
        let _ = AppendMenuW(m, if checked { MF_STRING | MF_CHECKED } else { MF_STRING }, id, PCWSTR(w.as_ptr()));
    };
    let menu = CreatePopupMenu().unwrap_or_default();
    add(menu, ID_OPEN_APP, "Open Dynamic Island…", false);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let shape = CreatePopupMenu().unwrap_or_default();
    add(shape, ID_SHAPE_PILL, "Pill (floating island)", a.cfg.shape == Shape::Pill);
    add(shape, ID_SHAPE_NOTCH, "Notch (flush to top)", a.cfg.shape == Shape::Notch);
    let theme = CreatePopupMenu().unwrap_or_default();
    for (i, t) in THEMES.iter().enumerate() {
        let mut n = t.name.to_string();
        n[..1].make_ascii_uppercase();
        add(theme, ID_THEME0 + i, &n, a.cfg.theme == t.name);
    }
    add(theme, ID_THEME0 + THEMES.len(), "Custom (from config.json)", a.cfg.theme == "custom");

    let ap = wide("Shape");
    let _ = AppendMenuW(menu, MF_POPUP, shape.0 as usize, PCWSTR(ap.as_ptr()));
    let ap = wide("Color theme");
    let _ = AppendMenuW(menu, MF_POPUP, theme.0 as usize, PCWSTR(ap.as_ptr()));
    let mat = CreatePopupMenu().unwrap_or_default();
    add(mat, ID_MAT_SOLID, "Solid", a.cfg.material != "glass" && a.cfg.material != "liquid");
    add(mat, ID_MAT_GLASS, "Glass (translucent tint)", a.cfg.material == "glass");
    add(mat, ID_MAT_LIQUID, "Liquid glass (live blurred background)", a.cfg.material == "liquid");
    let size = CreatePopupMenu().unwrap_or_default();
    for (i, (s, n)) in SIZES.iter().enumerate() {
        add(size, ID_SIZE0 + i, n, (a.cfg.scale - s).abs() < 0.01);
    }
    let ap = wide("Material");
    let _ = AppendMenuW(menu, MF_POPUP, mat.0 as usize, PCWSTR(ap.as_ptr()));
    let ap = wide("Size");
    let _ = AppendMenuW(menu, MF_POPUP, size.0 as usize, PCWSTR(ap.as_ptr()));
    add(menu, ID_OLED, "OLED mode (true black, burn-in shift)", a.cfg.oled);
    add(menu, ID_REDUCE, "Reduce motion", a.cfg.reduce_motion);
    add(menu, ID_DYNACCENT, "Tint with album art / video thumbnail", a.cfg.dynamic_accent);
    add(menu, ID_IDLE, "Hide until something plays or happens", !a.cfg.idle_visible);
    add(menu, ID_GAMES, "Hide in fullscreen games", a.cfg.hide_in_games);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    add(menu, ID_ASK, "Ask Claude the Second…   (Ctrl+Alt+Space)", false);
    add(menu, ID_VOICE, "Voice activation: say “Hey Claude”", a.cfg.voice);
    add(menu, ID_SPEAK, "Speak replies aloud", a.cfg.speak);
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    add(menu, ID_AUTOSTART, "Start with Windows", sys::autostart_enabled());
    add(menu, ID_TEST, "Test notification", false);
    add(menu, ID_OPEN_CFG, "Open settings file…", false);
    add(menu, ID_RELOAD, "Reload settings", false);
    add(menu, ID_QUIT, "Quit", false);

    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let _ = SetForegroundWindow(a.hwnd);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, None, a.hwnd, None);
    let _ = PostMessageW(Some(a.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);
    if cmd.0 > 0 {
        command(a, cmd.0 as usize);
    }
}

fn command(a: &mut App, id: usize) {
    match id {
        ID_SHAPE_PILL => a.cfg.shape = Shape::Pill,
        ID_SHAPE_NOTCH => a.cfg.shape = Shape::Notch,
        ID_OLED => a.cfg.oled = !a.cfg.oled,
        ID_MAT_SOLID => a.cfg.material = "solid".into(),
        ID_MAT_GLASS => a.cfg.material = "glass".into(),
        ID_MAT_LIQUID => a.cfg.material = "liquid".into(),
        i if (ID_SIZE0..ID_SIZE0 + SIZES.len()).contains(&i) => {
            a.cfg.scale = SIZES[i - ID_SIZE0].0;
            a.cfg.save();
            a.rebuild_display();
        }
        ID_REDUCE => a.cfg.reduce_motion = !a.cfg.reduce_motion,
        ID_DYNACCENT => a.cfg.dynamic_accent = !a.cfg.dynamic_accent,
        ID_IDLE => a.cfg.idle_visible = !a.cfg.idle_visible,
        ID_GAMES => a.cfg.hide_in_games = !a.cfg.hide_in_games,
        ID_VOICE => {
            a.cfg.voice = !a.cfg.voice;
            if a.cfg.voice {
                a.reply("Voice on — say “Hey Claude”. (Needs mic access for desktop apps.)".into(), false);
            }
        }
        ID_SPEAK => a.cfg.speak = !a.cfg.speak,
        ID_AUTOSTART => sys::set_autostart(!sys::autostart_enabled()),
        ID_ASK => open_prompt(),
        ID_OPEN_APP => {
            appwin::open(None);
            return;
        }
        ID_TEST => a.show_toast(Toast::Notify { title: "Dynamic Island".into(), body: "Notifications look like this.".into() }, 4.0),
        ID_OPEN_CFG => unsafe {
            a.cfg.save();
            let p = wide(&config::path().to_string_lossy());
            ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        },
        ID_RELOAD => a.cfg = Config::load(),
        ID_QUIT => unsafe {
            let _ = DestroyWindow(a.hwnd);
        },
        i if i >= ID_THEME0 && i <= ID_THEME0 + THEMES.len() => {
            a.cfg.theme = THEMES.get(i - ID_THEME0).map(|t| t.name).unwrap_or("custom").to_string();
        }
        _ => return,
    }
    a.apply_cfg();
}

// ---------- main window ----------
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(a) = app() else { return DefWindowProcW(hwnd, msg, wp, lp) };
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let _ = KillTimer(Some(hwnd), T_HOVER);
            let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut t);
            if a.pull_from.is_some() {
                a.pull_move(((lp.0 >> 16) & 0xFFFF) as i16 as i32);
            }
            a.set_hover(true);
        }
        0x02A3 /* WM_MOUSELEAVE */ => {
            SetTimer(Some(hwnd), T_HOVER, 350, None);
        }
        WM_LBUTTONDOWN => {
            let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
            a.press(true, x, y);
            if a.pull_begin(y) {
                SetCapture(hwnd);
            }
        }
        WM_LBUTTONUP => {
            let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
            a.press(false, x, y);
            let dragging = a.pull_from.is_some();
            let consumed = a.pull_end();
            if dragging {
                let _ = ReleaseCapture();
            }
            if !consumed {
                a.click(x, y);
            }
        }
        WM_CAPTURECHANGED => {
            if a.pull_from.is_some() {
                a.pull_from = None;
                a.pull_end();
            }
        }
        WM_RBUTTONUP => show_menu(a),
        WM_TRAY => {
            let ev = (lp.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_menu(a);
            } else if ev == WM_LBUTTONUP {
                appwin::open(None);
            }
        }
        WM_TIMER => match wp.0 {
            T_TICK => a.dirty = true,
            T_SLOW => a.slow_tick(),
            T_HOVER => {
                let _ = KillTimer(Some(hwnd), T_HOVER);
                a.set_hover(false);
            }
            T_MEDIA_GONE => a.media_gone(),
            T_EXPIRE => {
                let _ = KillTimer(Some(hwnd), T_EXPIRE);
                a.expire();
            }
            _ => {}
        },
        WM_HOTKEY => {
            if a.cfg.enabled && a.cfg.feat_assistant {
                open_prompt();
            } else {
                appwin::open(Some(appwin::PAGE_HOME));
            }
        }
        WM_OPEN_APP => appwin::open(None),
        WM_MEDIA => {
            let s = Box::from_raw(lp.0 as *mut media::Snapshot);
            a.on_media(*s);
        }
        WM_VOL => a.on_volume(wp.0 as f32 / 1000.0, lp.0 != 0),
        WM_CLAUDE => {
            let r = Box::from_raw(lp.0 as *mut Result<String, String>);
            glow::hide();
            a.looking = false;
            match *r {
                Ok(text) => {
                    a.history.push(ai::Turn { user: false, text: text.clone() });
                    if a.cfg.speak || a.from_voice {
                        a.tts.speak(&text, a.cfg.natural_voice());
                    }
                    a.reply(text, false);
                }
                Err(e) => {
                    if a.history.last().map_or(false, |h| h.user) {
                        a.history.pop();
                    }
                    a.reply(e, true);
                }
            }
            a.from_voice = false;
        }
        WM_VOICE => match wp.0 {
            0 => a.set_cl(Cl::Listening("Listening…".into()), Some(12.0)),
            1 => {
                let t = Box::from_raw(lp.0 as *mut String);
                submit(&t, true);
            }
            _ => {
                a.set_cl(Cl::Off, None);
                open_prompt();
            }
        },
        WM_COPYDATA => {
            let cds = &*(lp.0 as *const COPYDATASTRUCT);
            if cds.dwData == 1 && !cds.lpData.is_null() {
                let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                let s = String::from_utf8_lossy(bytes);
                let (title, body) = s.split_once('\n').unwrap_or((&s, ""));
                a.show_toast(Toast::Notify { title: title.chars().take(60).collect(), body: body.chars().take(120).collect() }, 5.0);
            }
            return LRESULT(1);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => a.rebuild_display(),
        WM_DESTROY => {
            PostQuitMessage(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
