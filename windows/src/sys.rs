//! Small Windows integrations: volume OSD, battery, game/fullscreen detection, autostart,
//! text-to-speech, tray icon, and a few safe local commands.
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SPF_ASYNC, SPF_PURGEBEFORESPEAK};
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// ---------- volume ----------
#[windows::core::implement(IAudioEndpointVolumeCallback)]
struct VolCb {
    hwnd: usize,
    msg: u32,
}

impl IAudioEndpointVolumeCallback_Impl for VolCb_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        unsafe {
            if let Some(n) = pnotify.as_ref() {
                let level = (n.fMasterVolume * 1000.0) as usize;
                let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), self.msg, WPARAM(level), LPARAM(n.bMuted.as_bool() as isize));
            }
        }
        Ok(())
    }
}

/// Keeps the endpoint + callback alive. Posts `msg` (wParam = volume*1000, lParam = muted).
pub struct VolumeWatch {
    ep: IAudioEndpointVolume,
    cb: IAudioEndpointVolumeCallback,
}

impl VolumeWatch {
    pub fn new(hwnd: usize, msg: u32) -> Option<VolumeWatch> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
            let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;
            let cb: IAudioEndpointVolumeCallback = VolCb { hwnd, msg }.into();
            ep.RegisterControlChangeNotify(&cb).ok()?;
            Some(VolumeWatch { ep, cb })
        }
    }
}

impl Drop for VolumeWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = self.ep.UnregisterControlChangeNotify(&self.cb);
        }
    }
}

// ---------- power / fullscreen ----------
pub struct Power {
    pub ac: bool,
    pub pct: u8,
}

pub fn power() -> Option<Power> {
    unsafe {
        let mut s = SYSTEM_POWER_STATUS::default();
        GetSystemPowerStatus(&mut s).ok()?;
        if s.BatteryFlag == 128 || s.BatteryLifePercent > 100 {
            return None; // no battery (desktop) or unknown
        }
        Some(Power { ac: s.ACLineStatus == 1, pct: s.BatteryLifePercent })
    }
}

/// True for exclusive-fullscreen games / presentation mode (video fullscreen stays visible).
pub fn game_fullscreen() -> bool {
    unsafe {
        matches!(
            SHQueryUserNotificationState(),
            Ok(QUNS_RUNNING_D3D_FULL_SCREEN) | Ok(QUNS_PRESENTATION_MODE)
        )
    }
}

// ---------- autostart (HKCU Run) ----------
const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn autostart_enabled() -> bool {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_READ, &mut k).is_err() {
            return false;
        }
        let r = RegQueryValueExW(k, w!("DynamicIsland"), None, None, None, None).is_ok();
        let _ = RegCloseKey(k);
        r
    }
}

pub fn set_autostart(on: bool) {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, None, KEY_WRITE, &mut k).is_err() {
            return;
        }
        if on {
            if let Ok(exe) = std::env::current_exe() {
                let v: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
                let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
                let _ = RegSetValueExW(k, w!("DynamicIsland"), None, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(k, w!("DynamicIsland"));
        }
        let _ = RegCloseKey(k);
    }
}

// ---------- speech output ----------
pub struct Tts(Option<ISpVoice>);

impl Tts {
    pub fn new() -> Tts {
        unsafe { Tts(CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok()) }
    }

    pub fn speak(&self, text: &str) {
        if let Some(v) = &self.0 {
            let w: Vec<u16> = text.encode_utf16().chain([0]).collect();
            unsafe {
                let _ = v.Speak(PCWSTR(w.as_ptr()), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None);
            }
        }
    }

    pub fn stop(&self) {
        self.speak("");
    }
}

// ---------- local commands ----------
pub fn tap_key(vk: VIRTUAL_KEY, times: u32) {
    unsafe {
        for _ in 0..times {
            keybd_event(vk.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
            keybd_event(vk.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        }
    }
}

/// Only a fixed allow-list can be launched by (possibly mis-heard) voice/text commands.
pub fn open_app(name: &str) -> bool {
    let target = match name {
        "notepad" => "notepad.exe",
        "calculator" | "calc" => "calc.exe",
        "paint" => "mspaint.exe",
        "explorer" | "files" | "file explorer" => "explorer.exe",
        "settings" => "ms-settings:",
        "task manager" => "taskmgr.exe",
        _ => return false,
    };
    let t: Vec<u16> = target.encode_utf16().chain([0]).collect();
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
    true
}

// ---------- tray icon ----------
/// Draws a 32x32 "island pill" icon at runtime (no resource files needed).
pub fn make_icon(accent: [f32; 3]) -> Option<HICON> {
    unsafe {
        let (w, h) = (32i32, 32i32);
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
        let sd = |x: f32, y: f32| -> f32 {
            // signed distance to a rounded rect (pill) centred in the icon
            let (cx, cy, hw, hh, r) = (16.0, 16.0, 14.0, 7.0, 7.0);
            let (dx, dy) = ((x - cx).abs() - (hw - r), (y - cy).abs() - (hh - r));
            let ox = dx.max(0.0);
            let oy = dy.max(0.0);
            (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - r
        };
        for y in 0..h {
            for x in 0..w {
                let d = sd(x as f32 + 0.5, y as f32 + 0.5);
                let a = (0.5 - d).clamp(0.0, 1.0);
                let dot = ((x as f32 + 0.5 - 24.0).powi(2) + (y as f32 + 0.5 - 16.0).powi(2)).sqrt();
                let da = (0.5 - (dot - 3.0)).clamp(0.0, 1.0);
                let ch = |bg: f32, fg: f32| (bg * (1.0 - da) + fg * da) * a;
                let (r, g, b) = (ch(0.04, accent[0]), ch(0.04, accent[1]), ch(0.06, accent[2]));
                px[(y * w + x) as usize] = ((a * 255.0) as u32) << 24 | ((r * 255.0) as u32) << 16 | ((g * 255.0) as u32) << 8 | (b * 255.0) as u32;
            }
        }
        let mask = CreateBitmap(w, h, 1, 1, None);
        let ii = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&ii).ok();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

pub fn tray(hwnd: HWND, msg: u32, icon: HICON, tip: &str, add: bool) {
    unsafe {
        let mut nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: msg, hIcon: icon, ..Default::default() };
        for (i, c) in tip.encode_utf16().take(120).enumerate() {
            nid.szTip[i] = c;
        }
        let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &nid);
    }
}

/// Ask DWM to blur whatever is behind the window (used by the "glass" material). Uses the
/// long-standing but undocumented `SetWindowCompositionAttribute(WCA_ACCENT_POLICY)`, loaded
/// dynamically; if it is missing or refused, the island just renders as tinted glass.
pub fn set_backdrop_blur(hwnd: HWND, on: bool) {
    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        gradient: u32,
        anim: u32,
    }
    #[repr(C)]
    struct WinCompAttrData {
        attrib: u32,
        data: *mut core::ffi::c_void,
        size: usize,
    }
    type SetWca = unsafe extern "system" fn(HWND, *mut WinCompAttrData) -> i32;
    unsafe {
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        let Ok(user32) = LoadLibraryW(windows::core::w!("user32.dll")) else { return };
        let Some(f) = GetProcAddress(user32, windows::core::s!("SetWindowCompositionAttribute")) else { return };
        let f: SetWca = std::mem::transmute(f);
        // 3 = ACCENT_ENABLE_BLURBEHIND, 0 = ACCENT_DISABLED
        let mut p = AccentPolicy { state: if on { 3 } else { 0 }, flags: 0, gradient: 0, anim: 0 };
        let mut d = WinCompAttrData { attrib: 19 /* WCA_ACCENT_POLICY */, data: &mut p as *mut _ as *mut _, size: std::mem::size_of::<AccentPolicy>() };
        f(hwnd, &mut d);
    }
}
