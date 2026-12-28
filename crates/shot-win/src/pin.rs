//! Floating Always-On-Top sticky screenshot window (Pin to Screen).
//! - Drag anywhere to reposition
//! - Scroll wheel to zoom (25%..200%)
//! - Ctrl + Scroll wheel to adjust opacity (25%..100%)
//! - Ctrl+C copies to clipboard · Esc / Double-Click / Right-Click closes

use std::ffi::c_void;
use std::mem::size_of;

use shot_core::ImageBuf;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateSolidBrush, DIB_RGB_COLORS,
    DeleteObject, EndPaint, FrameRect, HALFTONE, InvalidateRect, PAINTSTRUCT, SRCCOPY,
    SetStretchBltMode, StretchDIBits,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW,
    DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, HTCAPTION, IDC_SIZEALL, IsWindow, LWA_ALPHA, LoadCursorW,
    MSG, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER,
    SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_MOUSEWHEEL, WM_NCCREATE,
    WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCRBUTTONUP, WM_PAINT, WM_RBUTTONUP,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

use crate::clipboard::copy_image_to_clipboard;
use crate::icon::wide;

struct PinState {
    image: ImageBuf,
    bgra: Vec<u8>,
    zoom: f32,
    alpha: u8,
    closed: bool,
}

pub fn open_pinned(image: ImageBuf) {
    open_pinned_at(image, None);
}

pub fn open_pinned_at(image: ImageBuf, screen_pos: Option<(i32, i32)>) {
    let mut bgra = image.data.clone();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }

    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        let (init_zoom, init_w, init_h, wx, wy) = if let Some((px, py)) = screen_pos {
            let iw = (image.width as i32).max(64);
            let ih = (image.height as i32).max(48);
            (1.0f32, iw, ih, px, py)
        } else {
            let max_w = (sw as f32 * 0.55).max(320.0);
            let max_h = (sh as f32 * 0.55).max(240.0);
            let z = (max_w / image.width.max(1) as f32)
                .min(max_h / image.height.max(1) as f32)
                .min(1.0)
                .clamp(0.25, 1.0);
            let iw = ((image.width as f32 * z).round() as i32).max(120);
            let ih = ((image.height as f32 * z).round() as i32).max(80);
            (z, iw, ih, (sw - iw) / 2, (sh - ih) / 2)
        };

        let mut state = Box::new(PinState {
            image,
            bgra,
            zoom: init_zoom,
            alpha: 255,
            closed: false,
        });

        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("DahodoShotPinClass");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(pin_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_SIZEALL),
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
            WS_POPUP | WS_VISIBLE,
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

        SetLayeredWindowAttributes(hwnd, 0, state.alpha, LWA_ALPHA);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while !state.closed && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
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

        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PinState;
        if ptr.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        let st = &mut *ptr;

        match msg {
            WM_ERASEBKGND => 1,
            WM_NCHITTEST => HTCAPTION as LRESULT,
            WM_NCLBUTTONDBLCLK | WM_LBUTTONDBLCLK | WM_NCRBUTTONUP | WM_RBUTTONUP => {
                DestroyWindow(hwnd);
                0
            }
            WM_KEYDOWN => {
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
                let vk = wparam as u32;
                if vk == VK_ESCAPE as u32 {
                    DestroyWindow(hwnd);
                } else if vk == 0x43 && ctrl {
                    let _ = copy_image_to_clipboard(&st.image);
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
                    st.zoom = (st.zoom * factor).clamp(0.20, 2.20);
                    let nw = ((st.image.width as f32 * st.zoom).round() as i32).max(100);
                    let nh = ((st.image.height as f32 * st.zoom).round() as i32).max(64);
                    let mut wr: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut wr);
                    let cx = (wr.left + wr.right) / 2;
                    let cy = (wr.top + wr.bottom) / 2;
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        cx - nw / 2,
                        cy - nh / 2,
                        nw,
                        nh,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    InvalidateRect(hwnd, std::ptr::null(), 0);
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

                // Crisp 1px Volt Lime accent border so pinned card stands out cleanly over dark apps
                let rim = CreateSolidBrush(0x004A_F5D4);
                FrameRect(hdc, &rc, rim);
                DeleteObject(rim);

                EndPaint(hwnd, &ps);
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
