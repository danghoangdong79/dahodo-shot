//! Floating Always-On-Top sticky screenshot window (Pin to Screen).
//! - Drag anywhere inside to reposition
//! - Drag any corner or edge to resize (aspect-ratio locked)
//! - Scroll wheel or `+` / `-` to zoom (20%..250%), `0` resets to 100%
//! - Ctrl + Scroll wheel to adjust opacity (25%..100%)
//! - Ctrl+C copies to clipboard · Esc / Double-Click / Right-Click closes
//! - Windows 11 subtle rounded corners (`DWMWCP_ROUNDSMALL`) + border tinted to Settings accent color

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Mutex;

use shot_core::{AppSettings, ImageBuf, Rgba};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateSolidBrush, DIB_RGB_COLORS,
    DeleteObject, EndPaint, FrameRect, GetMonitorInfoW, HALFTONE, InvalidateRect,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT, SRCCOPY, ScreenToClient,
    SetStretchBltMode, StretchDIBits, UpdateWindow,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW,
    DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect, GetCursorPos, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
    HTCAPTION, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsWindow, KillTimer, LWA_ALPHA,
    LoadCursorW, MINMAXINFO, MSG, PostMessageW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW,
    SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, WM_APP, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE,
    WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCRBUTTONUP, WM_PAINT, WM_RBUTTONUP,
    WM_SIZE, WM_SIZING, WM_TIMER, WM_WINDOWPOSCHANGING, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_THICKFRAME,
};

use crate::clipboard::copy_image_to_clipboard;
use crate::d2d::{apply_win11_pin_chrome, set_window_cloaked};
use crate::icon::wide;

const WMSZ_LEFT: u32 = 1;
const WMSZ_TOP: u32 = 3;
const WMSZ_TOPLEFT: u32 = 4;
const WMSZ_TOPRIGHT: u32 = 5;
const WMSZ_BOTTOM: u32 = 6;
const WMSZ_BOTTOMLEFT: u32 = 7;
#[cfg(test)]
const WMSZ_BOTTOMRIGHT: u32 = 8;

const MIN_ZOOM: f32 = 0.20;
const MAX_ZOOM: f32 = 2.50;
/// Smallest pin that can still be grabbed: long side, short side.
const MIN_LONG: f32 = 40.0;
const MIN_SHORT: f32 = 12.0;
/// Win32 window coordinates stop at 16 bits.
const MAX_SIDE: f32 = 32_000.0;
const RESIZE_GRIP: i32 = 7;
const WM_APP_PIN_ACCENT: u32 = WM_APP + 14;
const COPY_FLASH_TIMER_ID: usize = 1;

static OPEN_PINS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// Notify all live floating pin windows to refresh their border accent after Settings change.
pub fn notify_pins_settings_changed() {
    let mut pins = match OPEN_PINS.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    pins.retain(|&raw| {
        let hwnd = raw as HWND;
        unsafe {
            if !hwnd.is_null() && IsWindow(hwnd) != 0 {
                let _ = PostMessageW(hwnd, WM_APP_PIN_ACCENT, 0, 0);
                true
            } else {
                false
            }
        }
    });
}

fn unregister_pin_hwnd(hwnd: HWND) {
    let raw = hwnd as isize;
    if let Ok(mut pins) = OPEN_PINS.lock() {
        pins.retain(|&h| h != raw);
    }
}

fn rgb_to_colorref(c: Rgba) -> u32 {
    ((c.b as u32) << 16) | ((c.g as u32) << 8) | (c.r as u32)
}

fn monitor_work_rect_at(pt: POINT) -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_null() {
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut mi) != 0 {
                return mi.rcWork;
            }
        }
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN).max(800),
            bottom: GetSystemMetrics(SM_CYSCREEN).max(600),
        }
    }
}

fn clamp_pin_pos(cx: i32, cy: i32, nw: i32, nh: i32, work: RECT) -> (i32, i32) {
    let mut x = cx - nw / 2;
    let mut y = cy - nh / 2;
    if nw <= work.right - work.left {
        x = x.clamp(work.left, work.right - nw);
    } else {
        x = work.left;
    }
    if nh <= work.bottom - work.top {
        y = y.clamp(work.top, work.bottom - nh);
    } else {
        y = work.top;
    }
    (x, y)
}

struct PinState {
    image: ImageBuf,
    bgra: Vec<u8>,
    zoom: f32,
    alpha: u8,
    accent_rgba: Rgba,
    accent_colorref: u32,
    copy_flash: bool,
    dwm_chrome: bool,
    closed: bool,
}

/// Zoom levels a picture may take. A pin always keeps the shape of its picture, so the smallest
/// size is reached by zooming, never by stretching one side.
fn zoom_range(img_w: u32, img_h: u32) -> (f32, f32) {
    let (w, h) = (img_w.max(1) as f32, img_h.max(1) as f32);
    let (long, short) = (w.max(h), w.min(h));
    let max = MAX_ZOOM.min(MAX_SIDE / long);
    let min = MIN_ZOOM
        .max(MIN_LONG / long)
        .max(MIN_SHORT / short)
        .min(max);
    (min, max)
}

/// Window size for a picture at `zoom`, with the zoom that was really used.
fn pin_size(img_w: u32, img_h: u32, zoom: f32) -> (i32, i32, f32) {
    let (min, max) = zoom_range(img_w, img_h);
    let z = zoom.clamp(min, max);
    let side = |px: u32| ((px as f32 * z).round() as i32).max(1);
    (side(img_w), side(img_h), z)
}

fn constrain_pin_rect(edge: u32, r: &mut RECT, img_w: u32, img_h: u32) -> f32 {
    let wanted = if matches!(edge, WMSZ_TOP | WMSZ_BOTTOM) {
        (r.bottom - r.top) as f32 / img_h.max(1) as f32
    } else {
        (r.right - r.left) as f32 / img_w.max(1) as f32
    };
    let (nw, nh, zoom) = pin_size(img_w, img_h, wanted);

    match edge {
        WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT => r.left = r.right - nw,
        _ => r.right = r.left + nw,
    }
    match edge {
        WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT => r.top = r.bottom - nh,
        _ => r.bottom = r.top + nh,
    }
    zoom
}

unsafe fn apply_pin_zoom(hwnd: HWND, st: &mut PinState, next_zoom: f32) {
    let (nw, nh, zoom) = pin_size(st.image.width, st.image.height, next_zoom);
    st.zoom = zoom;
    unsafe {
        let mut wr: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut wr);
        let cx = (wr.left + wr.right) / 2;
        let cy = (wr.top + wr.bottom) / 2;
        let work = monitor_work_rect_at(POINT { x: cx, y: cy });
        let (nx, ny) = clamp_pin_pos(cx, cy, nw, nh, work);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            nx,
            ny,
            nw,
            nh,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

pub fn open_pinned(image: ImageBuf) {
    open_pinned_at(image, None);
}

pub fn open_pinned_at(image: ImageBuf, screen_pos: Option<(i32, i32)>) {
    let accent = AppSettings::load().accent.rgba();
    let accent_colorref = rgb_to_colorref(accent);

    let mut bgra = image.data.clone();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }

    unsafe {
        let mut cur: POINT = std::mem::zeroed();
        GetCursorPos(&mut cur);
        let work = monitor_work_rect_at(cur);
        let sw = (work.right - work.left).max(800);
        let sh = (work.bottom - work.top).max(600);
        let (init_zoom, init_w, init_h, wx, wy) = if let Some((px, py)) = screen_pos {
            let (iw, ih, z) = pin_size(image.width, image.height, 1.0);
            (z, iw, ih, px, py)
        } else {
            let max_w = (sw as f32 * 0.55).max(320.0);
            let max_h = (sh as f32 * 0.55).max(240.0);
            let z = (max_w / image.width.max(1) as f32)
                .min(max_h / image.height.max(1) as f32)
                .min(1.0);
            let (iw, ih, z) = pin_size(image.width, image.height, z);
            (
                z,
                iw,
                ih,
                work.left + (sw - iw) / 2,
                work.top + (sh - ih) / 2,
            )
        };

        let mut state = Box::new(PinState {
            image,
            bgra,
            zoom: init_zoom,
            alpha: 255,
            accent_rgba: accent,
            accent_colorref,
            copy_flash: false,
            dwm_chrome: false,
            closed: false,
        });

        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("DahodoShotPinClassV2");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(pin_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(
                std::ptr::null_mut(),
                windows_sys::Win32::UI::WindowsAndMessaging::IDC_SIZEALL,
            ),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let ptr = &mut *state as *mut PinState;
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            cls.as_ptr(),
            wide("Dahodo Shot — Pinned").as_ptr(),
            WS_POPUP | WS_THICKFRAME,
            wx,
            wy,
            init_w,
            init_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            ptr as *const c_void,
        );
        if hwnd.is_null() {
            return;
        }
        if let Ok(mut pins) = OPEN_PINS.lock() {
            pins.push(hwnd as isize);
        }

        set_window_cloaked(hwnd, true);
        // Creation applies the title bar minimum too: ask again for the real size.
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            wx,
            wy,
            init_w,
            init_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        state.dwm_chrome = apply_win11_pin_chrome(hwnd, accent);
        SetLayeredWindowAttributes(hwnd, 0, state.alpha, LWA_ALPHA);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        set_window_cloaked(hwnd, false);
        SetForegroundWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while !state.closed && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        unregister_pin_hwnd(hwnd);
        crate::icon::forward_quit(&msg);
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn pin_wndproc(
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
        if msg == WM_WINDOWPOSCHANGING {
            // The default handler also refuses to go below a title bar's height.
            return 0;
        }
        if msg == WM_GETMINMAXINFO && lparam != 0 {
            // Windows caps resizable windows at the screen size, which would squash a zoomed pin.
            let mm = &mut *(lparam as *mut MINMAXINFO);
            mm.ptMinTrackSize = POINT { x: 1, y: 1 };
            mm.ptMaxTrackSize = POINT {
                x: MAX_SIDE as i32,
                y: MAX_SIDE as i32,
            };
            return 0;
        }

        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PinState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let st = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: (lparam & 0xFFFF) as i16 as i32,
                    y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
                };
                ScreenToClient(hwnd, &mut pt);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                // Thin strips keep half their height for moving the pin.
                let gx = RESIZE_GRIP.min(rc.right / 4);
                let gy = RESIZE_GRIP.min(rc.bottom / 4);
                let l = pt.x < gx;
                let r = pt.x >= rc.right - gx;
                let t = pt.y < gy;
                let b = pt.y >= rc.bottom - gy;
                let hit = match (l, r, t, b) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTLEFT,
                    (_, true, _, _) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    _ => HTCAPTION,
                };
                hit as LRESULT
            }
            WM_SIZING => {
                if lparam != 0 {
                    let r = &mut *(lparam as *mut RECT);
                    st.zoom = constrain_pin_rect(wparam as u32, r, st.image.width, st.image.height);
                }
                1
            }
            WM_SIZE => {
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_NCLBUTTONDBLCLK | WM_LBUTTONDBLCLK | WM_NCRBUTTONUP | WM_RBUTTONUP => {
                DestroyWindow(hwnd);
                0
            }
            WM_KEYDOWN => {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let vk = wparam as u32;
                match vk {
                    k if k == VK_ESCAPE as u32 => {
                        DestroyWindow(hwnd);
                    }
                    0x43 if ctrl => {
                        if copy_image_to_clipboard(&st.image).is_ok() {
                            st.copy_flash = true;
                            let fa = if st.alpha > 110 {
                                st.alpha - 45
                            } else {
                                (st.alpha as u16 + 45).min(255) as u8
                            };
                            SetLayeredWindowAttributes(hwnd, 0, fa, LWA_ALPHA);
                            let _ = apply_win11_pin_chrome(hwnd, Rgba::new(255, 255, 255, 255));
                            InvalidateRect(hwnd, std::ptr::null(), 0);
                            SetTimer(hwnd, COPY_FLASH_TIMER_ID, 130, None);
                        }
                    }
                    0xBB | 0x6B => apply_pin_zoom(hwnd, st, st.zoom * 1.10),
                    0xBD | 0x6D => apply_pin_zoom(hwnd, st, st.zoom * 0.91),
                    0x30 | 0x60 => apply_pin_zoom(hwnd, st, 1.0),
                    _ => {}
                }
                0
            }
            WM_APP_PIN_ACCENT => {
                let accent = AppSettings::load().accent.rgba();
                st.accent_rgba = accent;
                st.accent_colorref = rgb_to_colorref(accent);
                if !st.copy_flash {
                    st.dwm_chrome = apply_win11_pin_chrome(hwnd, accent);
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
                0
            }
            WM_TIMER => {
                if wparam == COPY_FLASH_TIMER_ID {
                    KillTimer(hwnd, COPY_FLASH_TIMER_ID);
                    st.copy_flash = false;
                    SetLayeredWindowAttributes(hwnd, 0, st.alpha, LWA_ALPHA);
                    st.dwm_chrome = apply_win11_pin_chrome(hwnd, st.accent_rgba);
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
                0
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam >> 16) & 0xFFFF) as i16;
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                if ctrl {
                    let step = if delta > 0 { 22i32 } else { -22i32 };
                    st.alpha = (st.alpha as i32 + step).clamp(64, 255) as u8;
                    SetLayeredWindowAttributes(hwnd, 0, st.alpha, LWA_ALPHA);
                } else {
                    let factor = if delta > 0 { 1.10 } else { 0.91 };
                    apply_pin_zoom(hwnd, st, st.zoom * factor);
                }
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let cw = (rc.right - rc.left).max(1);
                let ch = (rc.bottom - rc.top).max(1);

                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: st.image.width as i32,
                        biHeight: -(st.image.height as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB,
                        biSizeImage: 0,
                        biXPelsPerMeter: 0,
                        biYPelsPerMeter: 0,
                        biClrUsed: 0,
                        biClrImportant: 0,
                    },
                    bmiColors: [std::mem::zeroed(); 1],
                };
                SetStretchBltMode(hdc, HALFTONE);
                StretchDIBits(
                    hdc,
                    0,
                    0,
                    cw,
                    ch,
                    0,
                    0,
                    st.image.width as i32,
                    st.image.height as i32,
                    st.bgra.as_ptr() as *const c_void,
                    &bmi,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );

                // Fallback 1px accent rim on systems where DWM border/corner styling is unavailable.
                if !st.dwm_chrome {
                    let col = if st.copy_flash {
                        0x00FF_FFFF
                    } else {
                        st.accent_colorref
                    };
                    let rim = CreateSolidBrush(col);
                    FrameRect(hdc, &rc, rim);
                    DeleteObject(rim);
                }

                EndPaint(hwnd, &ps);
                0
            }
            WM_NCDESTROY => {
                unregister_pin_hwnd(hwnd);
                st.closed = true;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constrain_pin_rect_locks_aspect_on_corner_and_edges() {
        let mut br = RECT {
            left: 100,
            top: 100,
            right: 500,
            bottom: 450,
        };
        let z = constrain_pin_rect(WMSZ_BOTTOMRIGHT, &mut br, 800, 400);
        assert_eq!(br.left, 100);
        assert_eq!(br.top, 100);
        assert_eq!(br.right - br.left, 400);
        assert_eq!(br.bottom - br.top, 200);
        assert!((z - 0.5).abs() < 0.01);

        let mut left = RECT {
            left: 300,
            top: 100,
            right: 500,
            bottom: 300,
        };
        constrain_pin_rect(WMSZ_LEFT, &mut left, 800, 400);
        assert_eq!(left.right, 500);
        assert_eq!(left.right - left.left, 200);
        assert_eq!(left.bottom - left.top, 100);

        let mut top = RECT {
            left: 100,
            top: 50,
            right: 300,
            bottom: 350,
        };
        constrain_pin_rect(WMSZ_TOP, &mut top, 800, 400);
        assert_eq!(top.bottom, 350);
        assert_eq!(top.bottom - top.top, 300);
        assert_eq!(top.right - top.left, 600);
    }

    #[test]
    fn pins_keep_the_shape_of_the_picture() {
        for (w, h) in [
            (600, 30),
            (900, 40),
            (1200, 12),
            (60, 300),
            (24, 24),
            (5, 5),
            (1600, 900),
            (2600, 1400),
            (5600, 2720),
            (16_000, 200),
        ] {
            let (min, max) = zoom_range(w, h);
            assert!(min <= max, "{w}x{h}");
            for zoom in [0.0, 0.2, 0.5, 1.0, 1.7, 9.0] {
                let (nw, nh, z) = pin_size(w, h, zoom);
                // One pixel of rounding is all the shape may lose.
                assert!((nw as f32 - w as f32 * z).abs() <= 1.0, "{w}x{h} at {zoom}");
                assert!((nh as f32 - h as f32 * z).abs() <= 1.0, "{w}x{h} at {zoom}");
                assert!(nw <= MAX_SIDE as i32 && nh <= MAX_SIDE as i32);
            }
        }
        // A one-line strip opens at its own size.
        assert_eq!(pin_size(600, 30, 1.0), (600, 30, 1.0));
    }

    #[test]
    fn constrain_pin_rect_clamps_minimum_size() {
        let mut tiny = RECT {
            left: 0,
            top: 0,
            right: 20,
            bottom: 10,
        };
        constrain_pin_rect(WMSZ_BOTTOMRIGHT, &mut tiny, 800, 400);
        assert!(tiny.right - tiny.left >= 160);
        assert!(tiny.bottom - tiny.top >= 80);
    }

    #[test]
    fn clamp_pin_pos_keeps_window_within_work_area() {
        let primary = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        assert_eq!(clamp_pin_pos(100, 50, 400, 300, primary), (0, 0));
        assert_eq!(clamp_pin_pos(1900, 1020, 400, 300, primary), (1520, 740));

        // Secondary monitor to the left with negative coordinates.
        let left_mon = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        assert_eq!(clamp_pin_pos(-1900, 200, 400, 300, left_mon), (-1920, 50));
        assert_eq!(clamp_pin_pos(-50, 1050, 400, 300, left_mon), (-400, 780));

        // Oversized pin aligns cleanly to top-left of work area.
        assert_eq!(clamp_pin_pos(500, 500, 2400, 1400, primary), (0, 0));
    }
}
