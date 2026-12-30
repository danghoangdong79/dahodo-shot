//! Native Win32 file/folder dialogs (`Save As...`, `Change Folder...`) and safe Recycle-Bin
//! cleanup for old `DahodoShot_*.png` captures — zero external crates, zero PowerShell overhead.

use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use shot_core::Rgba;
use windows::ApplicationModel::Activation::ActivationKind;
use windows::ApplicationModel::{AppInstance, StartupTask, StartupTaskState};
use windows::core::HSTRING;
use windows_sys::Win32::Foundation::{APPMODEL_ERROR_NO_PACKAGE, HWND};
use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegDeleteValueW, RegGetValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW, GetSaveFileNameW,
    OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::{
    BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW, FO_DELETE, FOF_ALLOWUNDO,
    FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHBrowseForFolderW, SHFILEOPSTRUCTW,
    SHFileOperationW, SHGetPathFromIDListW, ShellExecuteW,
};

use crate::icon::wide;

/// Open native Windows 16.7M color picker (`ChooseColorW`) pre-seeded with the active palette.
pub fn pick_custom_color(owner: HWND, initial: Rgba, palette: &[Rgba; 7]) -> Option<Rgba> {
    let mut custom = [0x0024_2830u32; 16];
    for (i, c) in palette.iter().enumerate() {
        custom[i] = (c.r as u32) | ((c.g as u32) << 8) | ((c.b as u32) << 16);
    }
    let init_ref = (initial.r as u32) | ((initial.g as u32) << 8) | ((initial.b as u32) << 16);
    unsafe {
        let mut cc: CHOOSECOLORW = std::mem::zeroed();
        cc.lStructSize = size_of::<CHOOSECOLORW>() as u32;
        cc.hwndOwner = owner;
        cc.rgbResult = init_ref;
        cc.lpCustColors = custom.as_mut_ptr();
        cc.Flags = CC_FULLOPEN | CC_RGBINIT | CC_ANYCOLOR;
        if ChooseColorW(&mut cc) != 0 {
            let rgb = cc.rgbResult;
            return Some(Rgba::new(
                (rgb & 0xFF) as u8,
                ((rgb >> 8) & 0xFF) as u8,
                ((rgb >> 16) & 0xFF) as u8,
                255,
            ));
        }
    }
    None
}

/// Open native Windows `Save As...` dialog for saving a PNG screenshot into any project folder.
pub fn pick_save_png_path(owner: HWND, default_dir: &Path, default_name: &str) -> Option<PathBuf> {
    let mut file_buf = vec![0u16; 4096];
    let def_w = wide(default_name);
    let n = def_w.len().min(file_buf.len() - 1);
    file_buf[..n].copy_from_slice(&def_w[..n]);

    let mut filter: Vec<u16> = Vec::new();
    filter.extend("PNG Image (*.png)\0*.png\0All Files (*.*)\0*.*\0\0".encode_utf16());
    let init_dir = wide(&default_dir.to_string_lossy());
    let def_ext = wide("png");

    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrInitialDir = init_dir.as_ptr();
        ofn.lpstrDefExt = def_ext.as_ptr();
        ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

        if GetSaveFileNameW(&mut ofn) != 0 {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
            if end > 0 {
                return Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..end])));
            }
        }
    }
    None
}

/// Open native Windows folder picker (`SHBrowseForFolderW` modern style) for choosing `save_dir`.
pub fn pick_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    let title_w = wide(title);
    unsafe {
        let hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let need_uninit = hr >= 0;

        let mut bi: BROWSEINFOW = std::mem::zeroed();
        bi.hwndOwner = owner;
        bi.lpszTitle = title_w.as_ptr();
        bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;

        let pidl = SHBrowseForFolderW(&bi);
        let result = if !pidl.is_null() {
            let mut path_buf = vec![0u16; 1024];
            let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr()) != 0;
            CoTaskMemFree(pidl as *const _);
            if ok {
                let end = path_buf.iter().position(|&c| c == 0).unwrap_or(0);
                if end > 0 {
                    Some(PathBuf::from(String::from_utf16_lossy(&path_buf[..end])))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if need_uninit {
            CoUninitialize();
        }
        result
    }
}

/// Move `DahodoShot_*.png` files older than `max_age_days` directly inside `dir` safely into
/// the Windows Recycle Bin (`FO_DELETE | FOF_ALLOWUNDO`). Never touches other user files.
pub fn cleanup_old_captures(dir: &Path, max_age_days: u32) -> usize {
    if max_age_days == 0 {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let max_age = Duration::from_secs(max_age_days as u64 * 86_400);
    let now = SystemTime::now();
    let mut to_recycle: Vec<PathBuf> = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("DahodoShot_") || !name.ends_with(".png") {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && let Ok(mtime) = meta.modified()
            && let Ok(age) = now.duration_since(mtime)
            && age >= max_age
        {
            to_recycle.push(path);
        }
    }

    if to_recycle.is_empty() {
        return 0;
    }

    // Build double-null-terminated UTF-16 list for SHFileOperationW
    let mut from_w: Vec<u16> = Vec::new();
    for p in &to_recycle {
        from_w.extend(p.to_string_lossy().encode_utf16());
        from_w.push(0);
    }
    from_w.push(0);

    unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE;
        op.pFrom = from_w.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
        if SHFileOperationW(&mut op) == 0 {
            to_recycle.len()
        } else {
            0
        }
    }
}

const RUN_REG_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "DahodoShot";

/// Call before using WinRT on a worker thread. If only that thread had started COM, Windows would
/// unload everything when the thread ends, and the next call would crash on a cached pointer.
pub fn keep_winrt_loaded() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut cookie = std::ptr::null_mut();
        unsafe { CoIncrementMTAUsage(&mut cookie) };
    });
}

/// `TaskId` of the startup task in `packaging/store/AppxManifest.xml`.
const STARTUP_TASK_ID: &str = "DahodoShotStartup";

/// True for the Microsoft Store build. Windows keeps the registry writes of a packaged app
/// private, so a `Run` value would never start it: it has to use its startup task.
pub fn is_packaged() -> bool {
    let mut len = 0u32;
    unsafe {
        GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) != APPMODEL_ERROR_NO_PACKAGE
    }
}

/// Argument of the `Run` value, so that a start at sign-in can be told from one by hand.
pub const STARTUP_ARG: &str = "--startup";

/// Did Windows start this process at sign-in? Then it stays in the tray without a window.
pub fn started_at_sign_in() -> bool {
    if std::env::args().any(|a| a == STARTUP_ARG) {
        return true;
    }
    if is_packaged() {
        let work = || -> windows::core::Result<ActivationKind> {
            AppInstance::GetActivatedEventArgs()?.Kind()
        };
        keep_winrt_loaded();
        return matches!(
            std::thread::spawn(work).join(),
            Ok(Ok(ActivationKind::StartupTask))
        );
    }
    // Versions up to 0.8.15 wrote the path alone. Add the argument, and stay quiet this once.
    let old = std::env::current_exe().map(|exe| format!("\"{}\"", exe.to_string_lossy()));
    let run = reg_string(HKEY_CURRENT_USER, RUN_REG_PATH, RUN_VALUE_NAME);
    match (old, run) {
        (Ok(old), Some(run)) if run.eq_ignore_ascii_case(&old) => {
            let _ = set_autostart_enabled(true);
            true
        }
        _ => false,
    }
}

fn reg_string(root: HKEY, key: &str, value: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = size_of::<[u16; 1024]>() as u32;
    let rc = unsafe {
        RegGetValueW(
            root,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    let end = buf.iter().position(|&c| c == 0)?;
    (rc == 0).then(|| String::from_utf16_lossy(&buf[..end]))
}

/// Does Windows open its own snipping tool on PrtSc? It then takes the key before anyone else,
/// while `RegisterHotKey` still reports success. `None`: the user never touched the setting, so
/// it depends on the Windows version.
pub fn windows_uses_prtsc() -> Option<bool> {
    let mut on = 0u32;
    let mut len = size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide("Control Panel\\Keyboard").as_ptr(),
            wide("PrintScreenKeyForSnippingEnabled").as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut on).cast(),
            &mut len,
        )
    };
    (rc == 0).then_some(on != 0)
}

/// Windows 11 turned that setting on by default during 22H2.
pub fn windows_uses_prtsc_by_default() -> bool {
    reg_string(
        HKEY_LOCAL_MACHINE,
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
        "CurrentBuildNumber",
    )
    .and_then(|b| b.parse::<u32>().ok())
    .is_some_and(|b| b >= 22621)
}

/// Open a page of Windows Settings, such as `ms-settings:startupapps`.
pub fn open_windows_settings(page: &str) {
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("open").as_ptr(),
            wide(page).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        );
    }
}

/// Read the startup task of the package, after turning it on or off if `change` says so.
fn startup_task(change: Option<bool>) -> Result<StartupTaskState, String> {
    // Waiting on WinRT would block a window thread, so it gets a thread of its own.
    let work = move || -> windows::core::Result<StartupTaskState> {
        let task = StartupTask::GetAsync(&HSTRING::from(STARTUP_TASK_ID))?.get()?;
        match change {
            Some(true) => task.RequestEnableAsync()?.get(),
            Some(false) => {
                task.Disable()?;
                task.State()
            }
            None => task.State(),
        }
    };
    keep_winrt_loaded();
    std::thread::spawn(work)
        .join()
        .map_err(|_| "startup task thread failed".to_string())?
        .map_err(|e| e.to_string())
}

/// Is the app set to start on sign-in (startup task of the package, or `HKCU\...\Run`)?
pub fn is_autostart_enabled() -> bool {
    if is_packaged() {
        return matches!(
            startup_task(None),
            Ok(StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy)
        );
    }
    let subkey = wide(RUN_REG_PATH);
    let val_name = wide(RUN_VALUE_NAME);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != 0
        {
            return false;
        }
        let mut typ = 0u32;
        let mut len = 0u32;
        let exists = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            std::ptr::null_mut(),
            &mut typ,
            std::ptr::null_mut(),
            &mut len,
        ) == 0
            && len > 2;
        RegCloseKey(hkey);
        exists
    }
}

/// Enable or disable `Start with Windows` via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
/// pointing to the current executable path (portable single-exe friendly, zero admin required).
/// The Store build uses its startup task instead.
pub fn set_autostart_enabled(enable: bool) -> Result<(), String> {
    if is_packaged() {
        // Once turned off in Windows, only the user can turn it on again, and only there.
        if startup_task(Some(enable))? == StartupTaskState::DisabledByUser && enable {
            open_windows_settings("ms-settings:startupapps");
        }
        return Ok(());
    }
    let subkey = wide(RUN_REG_PATH);
    let val_name = wide(RUN_VALUE_NAME);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if rc != 0 {
            return Err(format!("RegOpenKeyExW failed: {rc}"));
        }
        let res = if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\" {STARTUP_ARG}", exe.to_string_lossy());
            let cmd_w = wide(&cmd);
            let bytes = (cmd_w.len() * 2) as u32;
            let s_rc = RegSetValueExW(
                hkey,
                val_name.as_ptr(),
                0,
                REG_SZ,
                cmd_w.as_ptr() as *const u8,
                bytes,
            );
            if s_rc == 0 {
                Ok(())
            } else {
                Err(format!("RegSetValueExW failed: {s_rc}"))
            }
        } else {
            let _ = RegDeleteValueW(hkey, val_name.as_ptr());
            Ok(())
        };
        RegCloseKey(hkey);
        res
    }
}
