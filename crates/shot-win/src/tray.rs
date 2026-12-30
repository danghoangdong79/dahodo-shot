//! Lightweight system tray host + Smooth Live Acrylic Direct2D context menu + live hotkeys.
//! Sleeps in `GetMessageW` (0% idle CPU).

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use shot_core::{AppSettings, format_hotkey};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, UpdateWindow, ValidateRect,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE, VK_SNAPSHOT,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, FindWindowW, GWLP_USERDATA,
    GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, HTCLIENT,
    IDC_ARROW, IDC_HAND, IsWindow, LoadCursorW, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SetCursor, SetForegroundWindow,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, WM_ACTIVATE, WM_APP, WM_COMMAND, WM_DESTROY,
    WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCCALCSIZE, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_USER,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::d2d::{
    D2dColor, D2dRenderer, TextAlign, enable_win11_glass_backdrop, set_window_cloaked,
};
use crate::icon::{load_app_icon, wide};
use crate::settings_win::open_settings_window;
use crate::shell_dialogs::{
    cleanup_old_captures, started_at_sign_in, windows_uses_prtsc, windows_uses_prtsc_by_default,
};
use crate::{pin_clipboard_flow, run_capture_flow};

const WM_TRAY: u32 = WM_USER + 42;
const WM_APP_TRAY_RELOAD: u32 = WM_APP + 13;
/// Sent by a second start: the user opened the app again and wants to see something.
const WM_APP_TRAY_SHOW: u32 = WM_APP + 16;
const TRAY_CLASS: &str = "DahodoShotTrayHost";
const HOTKEY_CUSTOM: i32 = 1;
const HOTKEY_PRTSC: i32 = 2;
const HOTKEY_PIN_CLIP: i32 = 3;
const ID_CAPTURE: usize = 1001;
const ID_PIN_CLIPBOARD: usize = 1005;
const ID_SETTINGS: usize = 1004;
const ID_FOLDER: usize = 1002;
const ID_QUIT: usize = 1003;

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static MENU_OPEN: AtomicBool = AtomicBool::new(false);
static CAPTURE_HOTKEY_BUSY: AtomicBool = AtomicBool::new(false);
static PIN_HOTKEY_BUSY: AtomicBool = AtomicBool::new(false);
static PRTSC_BUSY: AtomicBool = AtomicBool::new(false);
/// PrtSc reached us once, so Windows does not keep it, whatever its version suggests.
static PRTSC_ARRIVED: AtomicBool = AtomicBool::new(false);

/// True when another app has registered PrtSc.
pub fn prtsc_busy() -> bool {
    PRTSC_BUSY.load(Ordering::SeqCst)
}

/// True when PrtSc opens the snipping tool of Windows instead of this app.
pub fn prtsc_goes_to_windows() -> bool {
    windows_uses_prtsc()
        .unwrap_or_else(|| !PRTSC_ARRIVED.load(Ordering::SeqCst) && windows_uses_prtsc_by_default())
}

/// The shortcuts that really start a capture now, or `None` if the tray is not in this process.
pub fn capture_keys(settings: &AppSettings) -> Option<String> {
    if TRAY_HWND.load(Ordering::SeqCst) == 0 {
        return None;
    }
    let prtsc = settings.use_prtsc && !prtsc_busy() && !prtsc_goes_to_windows();
    let custom = settings.hotkey_vk != 0 && !CAPTURE_HOTKEY_BUSY.load(Ordering::SeqCst);
    let mut keys = Vec::new();
    if prtsc {
        keys.push("PrtSc".to_string());
    }
    if custom {
        keys.push(format_hotkey(settings.hotkey_mods, settings.hotkey_vk));
    }
    Some(keys.join(" / "))
}

/// Start a capture as the tray menu does.
pub fn request_capture() {
    let hwnd = TRAY_HWND.load(Ordering::SeqCst) as HWND;
    if !hwnd.is_null() {
        unsafe { PostMessageW(hwnd, WM_COMMAND, ID_CAPTURE, 0) };
    }
}

pub fn hotkey_busy_flags() -> (bool, bool) {
    (
        CAPTURE_HOTKEY_BUSY.load(Ordering::SeqCst),
        PIN_HOTKEY_BUSY.load(Ordering::SeqCst),
    )
}

/// Notify the running System Tray host to reload global hotkeys & tooltip live after Settings change.
pub fn notify_tray_settings_changed() {
    let hwnd = TRAY_HWND.load(Ordering::SeqCst) as HWND;
    if !hwnd.is_null() {
        unsafe {
            if IsWindow(hwnd) != 0 {
                let _ = PostMessageW(hwnd, WM_APP_TRAY_RELOAD, 0, 0);
            }
        }
    }
}

unsafe fn apply_hotkeys_and_tip(hwnd: HWND, update_tip: bool) {
    unsafe {
        UnregisterHotKey(hwnd, HOTKEY_PRTSC);
        UnregisterHotKey(hwnd, HOTKEY_CUSTOM);
        UnregisterHotKey(hwnd, HOTKEY_PIN_CLIP);

        let settings = AppSettings::load();
        let prtsc_ok = if settings.use_prtsc {
            RegisterHotKey(hwnd, HOTKEY_PRTSC, MOD_NOREPEAT, VK_SNAPSHOT as u32) != 0
        } else {
            false
        };
        let cap_ok = if settings.hotkey_vk != 0 {
            RegisterHotKey(
                hwnd,
                HOTKEY_CUSTOM,
                settings.hotkey_mods | MOD_NOREPEAT,
                settings.hotkey_vk,
            ) != 0
        } else {
            true
        };
        let pin_ok = if settings.pin_hotkey_vk != 0 {
            RegisterHotKey(
                hwnd,
                HOTKEY_PIN_CLIP,
                settings.pin_hotkey_mods | MOD_NOREPEAT,
                settings.pin_hotkey_vk,
            ) != 0
        } else {
            true
        };
        PRTSC_BUSY.store(settings.use_prtsc && !prtsc_ok, Ordering::SeqCst);
        CAPTURE_HOTKEY_BUSY.store(settings.hotkey_vk != 0 && !cap_ok, Ordering::SeqCst);
        PIN_HOTKEY_BUSY.store(settings.pin_hotkey_vk != 0 && !pin_ok, Ordering::SeqCst);
        crate::settings_win::notify_settings_hotkey_status();

        if update_tip {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_TIP;
            let tip_str = match capture_keys(&settings) {
                Some(keys) if !keys.is_empty() => format!("Dahodo Shot — {keys}"),
                _ => "Dahodo Shot".to_string(),
            };
            let tip = wide(&tip_str);
            let n = tip.len().min(nid.szTip.len());
            nid.szTip[..n].copy_from_slice(&tip[..n]);
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

unsafe fn add_tray_icon(hwnd: HWND) -> NOTIFYICONDATAW {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = TRAY_ICON.load(Ordering::SeqCst) as _;
        let tip = wide("Dahodo Shot");
        let n = tip.len().min(nid.szTip.len());
        nid.szTip[..n].copy_from_slice(&tip[..n]);
        Shell_NotifyIconW(NIM_ADD, &nid);
        nid
    }
}

pub fn run_tray_loop() {
    unsafe {
        // Prevent duplicate tray instances
        let mutex_name = wide("Local\\DahodoShotTraySingleInstance");
        let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            let running = FindWindowW(wide(TRAY_CLASS).as_ptr(), std::ptr::null());
            if !running.is_null() && !started_at_sign_in() {
                AllowSetForegroundWindow(ASFW_ANY);
                PostMessageW(running, WM_APP_TRAY_SHOW, 0, 0);
            }
            return;
        }

        // Quietly recycle expired screenshots in background if user enabled auto-clean
        let boot_settings = AppSettings::load();
        if boot_settings.auto_clean_days > 0 {
            let dir = boot_settings.resolved_save_dir();
            let days = boot_settings.auto_clean_days;
            std::thread::spawn(move || {
                let _ = cleanup_old_captures(&dir, days);
            });
        }

        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide(TRAY_CLASS);
        let app_icon = load_app_icon(32);
        let tray_icon = load_app_icon(16);

        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(tray_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: app_icon,
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            wide("Dahodo Shot").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return;
        }
        TRAY_HWND.store(hwnd as isize, Ordering::SeqCst);

        // Add tray icon first, then register configured hotkeys & update tooltip
        TRAY_ICON.store(tray_icon as isize, Ordering::SeqCst);
        let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        TASKBAR_CREATED.store(taskbar_created, Ordering::SeqCst);
        let nid = add_tray_icon(hwnd);

        apply_hotkeys_and_tip(hwnd, true);
        // Pre-warm Direct2D/DirectWrite factories on this tray thread for instant first capture.
        crate::d2d::warm_up();
        // Opened by hand: the tray icon is often hidden, so show that it runs and with which key.
        if !started_at_sign_in() {
            open_settings_window(false);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        TRAY_HWND.store(0, Ordering::SeqCst);
        UnregisterHotKey(hwnd, HOTKEY_PRTSC);
        UnregisterHotKey(hwnd, HOTKEY_CUSTOM);
        UnregisterHotKey(hwnd, HOTKEY_PIN_CLIP);
        Shell_NotifyIconW(NIM_DELETE, &nid);
        if !tray_icon.is_null() {
            DestroyIcon(tray_icon);
        }
        if !app_icon.is_null() {
            DestroyIcon(app_icon);
        }
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
    }
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        // Explorer restarted: the taskbar is new and has lost our icon.
        if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::SeqCst) {
            add_tray_icon(hwnd);
            apply_hotkeys_and_tip(hwnd, true);
            return 0;
        }
        match msg {
            WM_HOTKEY => {
                let id = wparam as i32;
                if id == HOTKEY_PRTSC && !PRTSC_ARRIVED.swap(true, Ordering::SeqCst) {
                    apply_hotkeys_and_tip(hwnd, true);
                }
                if id == HOTKEY_PRTSC || id == HOTKEY_CUSTOM {
                    run_capture_flow();
                } else if id == HOTKEY_PIN_CLIP {
                    pin_clipboard_flow();
                }
                0
            }
            WM_APP_TRAY_SHOW => {
                open_settings_window(false);
                0
            }
            WM_APP_TRAY_RELOAD => {
                apply_hotkeys_and_tip(hwnd, true);
                0
            }
            WM_TRAY => {
                let ev = lparam as u32;
                if ev == WM_LBUTTONUP {
                    run_capture_flow();
                } else if ev == WM_RBUTTONUP {
                    let mut pt: POINT = std::mem::zeroed();
                    GetCursorPos(&mut pt);
                    let owner = hwnd as isize;
                    std::thread::spawn(move || show_smooth_tray_menu(owner, pt));
                }
                0
            }
            WM_COMMAND => {
                match wparam & 0xFFFF {
                    ID_CAPTURE => run_capture_flow(),
                    ID_PIN_CLIPBOARD => pin_clipboard_flow(),
                    ID_SETTINGS => open_settings_window(false),
                    ID_FOLDER => {
                        let dir = AppSettings::load().resolved_save_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        ShellExecuteW(
                            std::ptr::null_mut(),
                            wide("open").as_ptr(),
                            wide(&dir.to_string_lossy()).as_ptr(),
                            std::ptr::null(),
                            std::ptr::null(),
                            1,
                        );
                    }
                    ID_QUIT => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

// ============================================================================
// Native Smooth Smoked-Obsidian Live Acrylic Tray Context Menu (zero Win95 white popup!)
// ============================================================================

#[derive(Clone, Copy)]
struct MenuHit {
    y: f32,
    h: f32,
    cmd: usize,
}

struct TrayMenuState {
    d2d: D2dRenderer,
    settings: AppSettings,
    hits: Vec<MenuHit>,
    hover_idx: Option<usize>,
    chosen_cmd: Option<usize>,
    scale: f32,
    closed: bool,
}

impl TrayMenuState {
    fn render(&mut self, hwnd: HWND, cw: i32, ch: i32) {
        let s = self.scale;
        if self.d2d.ensure_target(hwnd, cw as u32, ch as u32).is_err() {
            return;
        }
        self.hits.clear();
        let w = cw as f32;
        let pad = 6.0 * s;
        let row_h = 34.0 * s;
        let gap = 2.0 * s;
        let rad = 8.0 * s;
        let accent = self.settings.accent.rgba();
        let tr = self.settings.language.strings();
        let key_hint = if self.settings.use_prtsc {
            "PrtSc".to_string()
        } else {
            format_hotkey(self.settings.hotkey_mods, self.settings.hotkey_vk)
        };
        let pin_hint = if self.settings.pin_hotkey_vk != 0 {
            format_hotkey(self.settings.pin_hotkey_mods, self.settings.pin_hotkey_vk)
                .replace(" + ", "+")
        } else {
            String::new()
        };

        self.d2d.begin_frame();

        let mut y = pad;
        let rows: [(&str, &str, &str, usize, bool, bool); 5] = [
            (
                "\u{F407}",
                tr.tray_capture,
                &key_hint,
                ID_CAPTURE,
                true,
                false,
            ),
            (
                "\u{E718}",
                tr.tray_pin_clipboard,
                &pin_hint,
                ID_PIN_CLIPBOARD,
                false,
                false,
            ),
            ("\u{E713}", tr.tray_settings, "", ID_SETTINGS, false, false),
            ("\u{E8B7}", tr.tray_folder, "", ID_FOLDER, false, false),
            ("\u{E7E8}", tr.tray_quit, "", ID_QUIT, false, true),
        ];

        for (i, (glyph, label, hint, cmd, is_primary, is_quit)) in rows.into_iter().enumerate() {
            if i == 4 {
                // Hairline separator above Quit
                y += 3.0 * s;
                self.d2d.fill_rounded_rect(
                    pad + 6.0 * s,
                    y,
                    w - (pad + 6.0 * s) * 2.0,
                    1.0,
                    0.5,
                    D2dColor::rgba(255, 255, 255, 0.11),
                );
                y += 5.0 * s;
            }
            let idx = self.hits.len();
            let hov = self.hover_idx == Some(idx);
            self.hits.push(MenuHit { y, h: row_h, cmd });

            if hov {
                let bg = if is_quit {
                    D2dColor::rgba(235, 68, 56, 0.20)
                } else {
                    D2dColor::rgba(255, 255, 255, 0.10)
                };
                self.d2d
                    .fill_rounded_rect(pad, y, w - pad * 2.0, row_h, rad, bg);
            }

            let icon_col = if is_quit {
                if hov {
                    D2dColor::rgba(255, 118, 108, 1.0)
                } else {
                    D2dColor::rgba(218, 148, 144, 0.86)
                }
            } else if is_primary {
                D2dColor::from_shot(accent, 1.0)
            } else {
                D2dColor::rgba(214, 220, 230, 0.88)
            };

            self.d2d
                .draw_fluent_icon(glyph, pad + 8.0 * s, y, 20.0 * s, row_h, 13.5 * s, icon_col);

            let text_col = if is_quit && hov {
                D2dColor::rgba(255, 132, 122, 1.0)
            } else {
                D2dColor::rgba(244, 246, 250, if hov { 1.0 } else { 0.92 })
            };
            let hint_w = if hint.is_empty() { 0.0 } else { 78.0 * s };
            self.d2d.draw_text(
                label,
                pad + 34.0 * s,
                y,
                w - pad * 2.0 - 40.0 * s - hint_w,
                row_h,
                12.6 * s,
                if is_primary { 500 } else { 400 },
                TextAlign::Left,
                text_col,
            );

            if !hint.is_empty() {
                self.d2d.draw_text(
                    hint,
                    w - pad - hint_w - 6.0 * s,
                    y,
                    hint_w,
                    row_h,
                    10.8 * s,
                    500,
                    TextAlign::Right,
                    D2dColor::rgba(164, 174, 190, 0.72),
                );
            }
            y += row_h + gap;
        }

        self.d2d.end_frame();
    }
}

fn show_smooth_tray_menu(owner_raw: isize, cursor: POINT) {
    if MENU_OPEN
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    struct MenuGuard;
    impl Drop for MenuGuard {
        fn drop(&mut self) {
            MENU_OPEN.store(false, Ordering::SeqCst);
        }
    }
    let _guard = MenuGuard;

    let Ok(d2d) = D2dRenderer::new() else {
        return;
    };
    let mut state = Box::new(TrayMenuState {
        d2d,
        settings: AppSettings::load(),
        hits: Vec::new(),
        hover_idx: None,
        chosen_cmd: None,
        scale: 1.0,
        closed: false,
    });

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("DahodoShotSmoothTrayMenuV1");
        let dark_br = CreateSolidBrush(0x0010_0E0C);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(tray_menu_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: dark_br,
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let sys_scale = (GetDpiForSystem() as f32 / 96.0).clamp(1.0, 3.0);
        let mw = (284.0 * sys_scale).round() as i32;
        let mh = (198.0 * sys_scale).round() as i32;
        let mut mon = RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        };
        let hmon = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_null() {
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut mi) != 0 {
                mon = mi.rcMonitor;
            }
        }
        let margin = (8.0 * sys_scale).round() as i32;

        // Open cleanly above cursor (or flip smoothly if near screen edge on cursor's monitor)
        let mut wx = cursor.x;
        if wx + mw > mon.right - margin {
            wx = (cursor.x - mw).max(mon.left + margin);
        }
        if wx < mon.left + margin {
            wx = mon.left + margin;
        }
        let mut wy = cursor.y - mh - (6.0 * sys_scale).round() as i32;
        if wy < mon.top + margin {
            wy = (cursor.y + (6.0 * sys_scale).round() as i32)
                .min((mon.bottom - mh - margin).max(mon.top + margin));
        }

        let ptr = &mut *state as *mut TrayMenuState;
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            wide("Dahodo Shot Menu").as_ptr(),
            WS_POPUP,
            wx,
            wy,
            mw,
            mh,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            ptr as *const c_void,
        );
        if hwnd.is_null() {
            DeleteObject(dark_br);
            return;
        }

        // Zero-white-flash Acrylic reveal
        set_window_cloaked(hwnd, true);
        enable_win11_glass_backdrop(hwnd);
        let dpi = GetDpiForWindow(hwnd);
        state.scale = (dpi as f32 / 96.0).clamp(1.0, 3.0);
        state.render(hwnd, mw, mh);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        set_window_cloaked(hwnd, false);
        SetForegroundWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while !state.closed && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        DeleteObject(dark_br);

        if let Some(cmd) = state.chosen_cmd {
            let owner = owner_raw as HWND;
            if !owner.is_null() && IsWindow(owner) != 0 {
                let _ = PostMessageW(owner, WM_COMMAND, cmd, 0);
            }
        }
    }
}

unsafe extern "system" fn tray_menu_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let cs = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_NCCALCSIZE && wparam != 0 {
            return 0;
        }
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayMenuState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let st = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_ACTIVATE => {
                if (wparam & 0xFFFF) == 0 {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_KEYDOWN => {
                if wparam as u32 == VK_ESCAPE as u32 {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_SETCURSOR => {
                if (lparam & 0xFFFF) as u32 == HTCLIENT {
                    let cur = if st.hover_idx.is_some() {
                        IDC_HAND
                    } else {
                        IDC_ARROW
                    };
                    SetCursor(LoadCursorW(std::ptr::null_mut(), cur));
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_MOUSEMOVE => {
                let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                let next = st.hits.iter().position(|h| my >= h.y && my <= h.y + h.h);
                if next != st.hover_idx {
                    st.hover_idx = next;
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_LBUTTONDOWN => {
                let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
                if let Some(hit) = st.hits.iter().find(|h| my >= h.y && my <= h.y + h.h) {
                    st.chosen_cmd = Some(hit.cmd);
                }
                DestroyWindow(hwnd);
                0
            }
            WM_PAINT => {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let cw = (rc.right - rc.left).max(1);
                let ch = (rc.bottom - rc.top).max(1);
                let dpi = GetDpiForWindow(hwnd);
                st.scale = (dpi as f32 / 96.0).clamp(1.0, 3.0);
                st.render(hwnd, cw, ch);
                ValidateRect(hwnd, std::ptr::null());
                0
            }
            WM_NCDESTROY => {
                st.closed = true;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
