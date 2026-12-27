//! Lightweight system tray host + live-reconfigurable global hotkeys + quiet Recycle-Bin cleanup.
//! Sleeps in `GetMessageW` (0% idle CPU).

use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};

use shot_core::{AppSettings, format_hotkey};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_SNAPSHOT,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, IsWindow, MF_SEPARATOR, MF_STRING,
    MSG, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TrackPopupMenu, TranslateMessage, WM_APP, WM_COMMAND, WM_DESTROY, WM_HOTKEY,
    WM_LBUTTONUP, WM_RBUTTONUP, WM_USER, WNDCLASSW,
};

use crate::icon::{load_app_icon, wide};
use crate::run_capture_flow;
use crate::settings_win::open_settings_window;
use crate::shell_dialogs::cleanup_old_captures;

const WM_TRAY: u32 = WM_USER + 42;
const WM_APP_TRAY_RELOAD: u32 = WM_APP + 13;
const HOTKEY_CUSTOM: i32 = 1;
const HOTKEY_PRTSC: i32 = 2;
const ID_CAPTURE: usize = 1001;
const ID_SETTINGS: usize = 1004;
const ID_FOLDER: usize = 1002;
const ID_QUIT: usize = 1003;

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);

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

        let settings = AppSettings::load();
        let prtsc_ok = if settings.use_prtsc {
            RegisterHotKey(hwnd, HOTKEY_PRTSC, MOD_NOREPEAT, VK_SNAPSHOT as u32) != 0
        } else {
            false
        };
        if settings.hotkey_vk != 0 {
            let _ = RegisterHotKey(
                hwnd,
                HOTKEY_CUSTOM,
                settings.hotkey_mods | MOD_NOREPEAT,
                settings.hotkey_vk,
            );
        }

        if update_tip {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_TIP;
            let custom = format_hotkey(settings.hotkey_mods, settings.hotkey_vk);
            let tip_str = if prtsc_ok {
                format!("Dahodo Shot — PrtSc / {custom}")
            } else {
                format!("Dahodo Shot — {custom}")
            };
            let tip = wide(&tip_str);
            let n = tip.len().min(nid.szTip.len());
            nid.szTip[..n].copy_from_slice(&tip[..n]);
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

pub fn run_tray_loop() {
    unsafe {
        // Prevent duplicate tray instances
        let mutex_name = wide("Local\\DahodoShotTraySingleInstance");
        let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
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
        let cls = wide("DahodoShotTrayHost");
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
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = tray_icon;
        let tip = wide("Dahodo Shot");
        let n = tip.len().min(nid.szTip.len());
        nid.szTip[..n].copy_from_slice(&tip[..n]);
        Shell_NotifyIconW(NIM_ADD, &nid);

        apply_hotkeys_and_tip(hwnd, true);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        TRAY_HWND.store(0, Ordering::SeqCst);
        UnregisterHotKey(hwnd, HOTKEY_PRTSC);
        UnregisterHotKey(hwnd, HOTKEY_CUSTOM);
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
        match msg {
            WM_HOTKEY => {
                let id = wparam as i32;
                if id == HOTKEY_PRTSC || id == HOTKEY_CUSTOM {
                    run_capture_flow();
                }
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
                    let settings = AppSettings::load();
                    let tr = settings.language.strings();
                    let custom = format_hotkey(settings.hotkey_mods, settings.hotkey_vk);
                    let cap_label = if settings.use_prtsc {
                        format!("{} (PrtSc / {custom})", tr.tray_capture)
                    } else {
                        format!("{} ({custom})", tr.tray_capture)
                    };

                    let menu = CreatePopupMenu();
                    AppendMenuW(menu, MF_STRING, ID_CAPTURE, wide(&cap_label).as_ptr());
                    AppendMenuW(
                        menu,
                        MF_STRING,
                        ID_SETTINGS,
                        wide(tr.tray_settings).as_ptr(),
                    );
                    AppendMenuW(menu, MF_STRING, ID_FOLDER, wide(tr.tray_folder).as_ptr());
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                    AppendMenuW(menu, MF_STRING, ID_QUIT, wide(tr.tray_quit).as_ptr());
                    let mut pt: POINT = std::mem::zeroed();
                    GetCursorPos(&mut pt);
                    SetForegroundWindow(hwnd);
                    TrackPopupMenu(
                        menu,
                        TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                        pt.x,
                        pt.y,
                        0,
                        hwnd,
                        std::ptr::null(),
                    );
                    DestroyMenu(menu);
                }
                0
            }
            WM_COMMAND => {
                match wparam & 0xFFFF {
                    ID_CAPTURE => run_capture_flow(),
                    ID_SETTINGS => open_settings_window(None),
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
