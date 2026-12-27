//! Native Win32 clipboard writers for RGBA images (CF_DIB) and UTF-16 text (CF_UNICODETEXT).

use std::mem::size_of;

use shot_core::ImageBuf;
use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;

pub fn copy_image_to_clipboard(img: &ImageBuf) -> Result<(), String> {
    let w = img.width as usize;
    let h = img.height as usize;
    if w == 0 || h == 0 {
        return Err("Empty image".into());
    }

    let hdr_size = size_of::<BITMAPINFOHEADER>();
    let px_size = w * h * 4;
    let total = hdr_size + px_size;

    let hdr = BITMAPINFOHEADER {
        biSize: hdr_size as u32,
        biWidth: img.width as i32,
        biHeight: img.height as i32, // bottom-up standard CF_DIB for maximum app compatibility
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: px_size as u32,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("OpenClipboard failed".into());
        }
        EmptyClipboard();

        let hmem = GlobalAlloc(GMEM_MOVEABLE, total);
        if hmem.is_null() {
            CloseClipboard();
            return Err("GlobalAlloc failed".into());
        }
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            CloseClipboard();
            return Err("GlobalLock failed".into());
        }

        std::ptr::copy_nonoverlapping(&hdr as *const BITMAPINFOHEADER as *const u8, ptr, hdr_size);
        let dst = std::slice::from_raw_parts_mut(ptr.add(hdr_size), px_size);

        // Write bottom-up BGRA (pre-composited over black if alpha < 255 for apps that ignore alpha)
        for row in 0..h {
            let src_row = h - 1 - row;
            for col in 0..w {
                let s = (src_row * w + col) * 4;
                let d = (row * w + col) * 4;
                let a = img.data[s + 3] as u16;
                dst[d] = ((img.data[s + 2] as u16 * a) / 255) as u8;
                dst[d + 1] = ((img.data[s + 1] as u16 * a) / 255) as u8;
                dst[d + 2] = ((img.data[s] as u16 * a) / 255) as u8;
                dst[d + 3] = 255;
            }
        }

        GlobalUnlock(hmem);
        let res = SetClipboardData(CF_DIB, hmem);
        CloseClipboard();
        if res.is_null() {
            return Err("SetClipboardData(CF_DIB) failed".into());
        }
    }
    Ok(())
}

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes = wide.len() * 2;

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("OpenClipboard failed".into());
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            CloseClipboard();
            return Err("GlobalAlloc failed".into());
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            CloseClipboard();
            return Err("GlobalLock failed".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        let res = SetClipboardData(CF_UNICODETEXT, hmem);
        CloseClipboard();
        if res.is_null() {
            return Err("SetClipboardData(CF_UNICODETEXT) failed".into());
        }
    }
    Ok(())
}

/// Read UTF-16 clipboard text for pasting straight into an active Text Note (Ctrl+V).
pub fn read_text_from_clipboard() -> Option<String> {
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let hmem = GetClipboardData(CF_UNICODETEXT);
        if hmem.is_null() {
            CloseClipboard();
            return None;
        }
        let ptr = GlobalLock(hmem) as *const u16;
        if ptr.is_null() {
            CloseClipboard();
            return None;
        }
        let mut len = 0usize;
        while len < 8192 && *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        let text = String::from_utf16_lossy(slice);
        GlobalUnlock(hmem);
        CloseClipboard();
        Some(text.replace("\r\n", "\n").replace('\r', "\n"))
    }
}
