//! Native Win32 clipboard writers for RGBA images (CF_DIB) and UTF-16 text (CF_UNICODETEXT).

use std::mem::size_of;

use shot_core::ImageBuf;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_DIBV5: u32 = 17;

/// Retry opening the clipboard briefly because browsers, chat apps, and Win+V often hold it
/// for 5–30 ms right after a copy completes.
unsafe fn open_clipboard_with_retry() -> bool {
    for attempt in 0..5 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            return true;
        }
        if attempt < 4 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    false
}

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
        if !open_clipboard_with_retry() {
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
            let _ = GlobalFree(hmem);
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
        if res.is_null() {
            let _ = GlobalFree(hmem);
            CloseClipboard();
            return Err("SetClipboardData(CF_DIB) failed".into());
        }
        CloseClipboard();
    }
    Ok(())
}

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes = wide.len() * 2;

    unsafe {
        if !open_clipboard_with_retry() {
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
            let _ = GlobalFree(hmem);
            CloseClipboard();
            return Err("GlobalLock failed".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        let res = SetClipboardData(CF_UNICODETEXT, hmem);
        if res.is_null() {
            let _ = GlobalFree(hmem);
            CloseClipboard();
            return Err("SetClipboardData(CF_UNICODETEXT) failed".into());
        }
        CloseClipboard();
    }
    Ok(())
}

/// Read UTF-16 clipboard text for pasting straight into an active Text Note (Ctrl+V).
pub fn read_text_from_clipboard() -> Option<String> {
    unsafe {
        if !open_clipboard_with_retry() {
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

/// Decode a Windows `CF_DIB` buffer (24-bit or 32-bit `BI_RGB`/`BI_BITFIELDS`, bottom-up or
/// top-down) into a straight RGBA `ImageBuf`.
pub(crate) fn decode_dib_to_image(bytes: &[u8]) -> Option<ImageBuf> {
    const HDR_MIN: usize = 40;
    const BI_BITFIELDS: u32 = 3;

    if bytes.len() < HDR_MIN {
        return None;
    }
    let read_u32 = |off: usize| -> Option<u32> {
        Some(u32::from_le_bytes(
            bytes.get(off..off + 4)?.try_into().ok()?,
        ))
    };
    let read_i32 = |off: usize| -> Option<i32> {
        Some(i32::from_le_bytes(
            bytes.get(off..off + 4)?.try_into().ok()?,
        ))
    };
    let read_u16 = |off: usize| -> Option<u16> {
        Some(u16::from_le_bytes(
            bytes.get(off..off + 2)?.try_into().ok()?,
        ))
    };

    let bi_size = read_u32(0)? as usize;
    if bi_size < HDR_MIN || bi_size > bytes.len() {
        return None;
    }
    let width_i = read_i32(4)?;
    let height_i = read_i32(8)?;
    let bit_count = read_u16(14)?;
    let compression = read_u32(16)?;
    let clr_used = read_u32(32)? as usize;

    if width_i <= 0 || height_i == 0 {
        return None;
    }
    let top_down = height_i < 0;
    let width = width_i as usize;
    let height = height_i.unsigned_abs() as usize;
    if width > 16_384 || height > 16_384 {
        return None;
    }

    let extra_masks = if bi_size == HDR_MIN && compression == BI_BITFIELDS {
        12
    } else {
        0
    };
    let palette_bytes = clr_used.checked_mul(4)?;
    let px_offset = bi_size
        .checked_add(extra_masks)?
        .checked_add(palette_bytes)?;
    let px_bytes = bytes.get(px_offset..)?;

    let mut rgba = vec![0u8; width.checked_mul(height)?.checked_mul(4)?];

    match (bit_count, compression) {
        (32, BI_RGB) | (32, BI_BITFIELDS) => {
            let stride = width.checked_mul(4)?;
            let needed = stride.checked_mul(height)?;
            if px_bytes.len() < needed {
                return None;
            }
            let mut any_alpha = false;
            for dst_y in 0..height {
                let src_y = if top_down { dst_y } else { height - 1 - dst_y };
                let src_row = &px_bytes[src_y * stride..(src_y + 1) * stride];
                let dst_row = &mut rgba[dst_y * stride..(dst_y + 1) * stride];
                for x in 0..width {
                    let i = x * 4;
                    let a = src_row[i + 3];
                    if a != 0 {
                        any_alpha = true;
                    }
                    dst_row[i] = src_row[i + 2];
                    dst_row[i + 1] = src_row[i + 1];
                    dst_row[i + 2] = src_row[i];
                    dst_row[i + 3] = a;
                }
            }
            // Many Windows apps (Paint, Excel, browsers) write 32-bit DIBs with alpha=0 everywhere.
            if !any_alpha {
                for px in rgba.as_chunks_mut::<4>().0 {
                    px[3] = 255;
                }
            }
        }
        (24, BI_RGB) => {
            let stride = (width.checked_mul(3)?.checked_add(3)?) & !3;
            let needed = stride.checked_mul(height)?;
            if px_bytes.len() < needed {
                return None;
            }
            for dst_y in 0..height {
                let src_y = if top_down { dst_y } else { height - 1 - dst_y };
                let src_row = &px_bytes[src_y * stride..(src_y + 1) * stride];
                let dst_row = &mut rgba[dst_y * width * 4..(dst_y + 1) * width * 4];
                for x in 0..width {
                    let s = x * 3;
                    let d = x * 4;
                    dst_row[d] = src_row[s + 2];
                    dst_row[d + 1] = src_row[s + 1];
                    dst_row[d + 2] = src_row[s];
                    dst_row[d + 3] = 255;
                }
            }
        }
        _ => return None,
    }

    Some(ImageBuf::from_rgba(width as u32, height as u32, rgba))
}

/// Read an image from the Windows clipboard (`CF_DIBV5` first, fallback `CF_DIB`) for Pin Clipboard.
pub fn read_image_from_clipboard() -> Option<ImageBuf> {
    unsafe {
        if !open_clipboard_with_retry() {
            return None;
        }
        let mut decoded = None;
        for fmt in [CF_DIBV5, CF_DIB] {
            let hmem = GetClipboardData(fmt);
            if hmem.is_null() {
                continue;
            }
            let size = GlobalSize(hmem);
            let ptr = GlobalLock(hmem) as *const u8;
            if ptr.is_null() || size == 0 {
                continue;
            }
            let slice = std::slice::from_raw_parts(ptr, size);
            decoded = decode_dib_to_image(slice);
            GlobalUnlock(hmem);
            if decoded.is_some() {
                break;
            }
        }
        CloseClipboard();
        decoded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_header(bi_size: u32, w: i32, h: i32, bpp: u16, comp: u32) -> Vec<u8> {
        let mut buf = vec![0u8; bi_size as usize];
        buf[0..4].copy_from_slice(&bi_size.to_le_bytes());
        buf[4..8].copy_from_slice(&w.to_le_bytes());
        buf[8..12].copy_from_slice(&h.to_le_bytes());
        buf[12..14].copy_from_slice(&1u16.to_le_bytes());
        buf[14..16].copy_from_slice(&bpp.to_le_bytes());
        buf[16..20].copy_from_slice(&comp.to_le_bytes());
        buf
    }

    #[test]
    fn decodes_32bit_bottom_up_with_zero_alpha_opaque() {
        let mut buf = make_header(40, 2, 2, 32, BI_RGB);
        // Bottom row (y=1): red, green; Top row (y=0): blue, white (all alpha=0)
        buf.extend_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0]);
        buf.extend_from_slice(&[255, 0, 0, 0, 255, 255, 255, 0]);
        let img = decode_dib_to_image(&buf).unwrap();
        assert_eq!((img.width, img.height), (2, 2));
        assert_eq!(&img.data[0..4], &[0, 0, 255, 255]); // top-left blue
        assert_eq!(&img.data[4..8], &[255, 255, 255, 255]); // top-right white
        assert_eq!(&img.data[8..12], &[255, 0, 0, 255]); // bottom-left red
        assert_eq!(&img.data[12..16], &[0, 255, 0, 255]); // bottom-right green
    }

    #[test]
    fn decodes_32bit_top_down_and_preserves_alpha() {
        let mut buf = make_header(40, 1, -2, 32, BI_RGB);
        buf.extend_from_slice(&[10, 20, 30, 128, 40, 50, 60, 255]);
        let img = decode_dib_to_image(&buf).unwrap();
        assert_eq!(&img.data[0..4], &[30, 20, 10, 128]);
        assert_eq!(&img.data[4..8], &[60, 50, 40, 255]);
    }

    #[test]
    fn decodes_32bit_bitfields_v3_and_v5() {
        let mut v3 = make_header(40, 1, 1, 32, 3);
        v3.extend_from_slice(&[0x00, 0x00, 0xFF, 0x00]); // R mask
        v3.extend_from_slice(&[0x00, 0xFF, 0x00, 0x00]); // G mask
        v3.extend_from_slice(&[0xFF, 0x00, 0x00, 0x00]); // B mask
        v3.extend_from_slice(&[11, 22, 33, 255]);
        let img3 = decode_dib_to_image(&v3).unwrap();
        assert_eq!(&img3.data[0..4], &[33, 22, 11, 255]);

        let mut v5 = make_header(124, 1, 1, 32, 3);
        v5.extend_from_slice(&[44, 55, 66, 255]);
        let img5 = decode_dib_to_image(&v5).unwrap();
        assert_eq!(&img5.data[0..4], &[66, 55, 44, 255]);
    }

    #[test]
    fn decodes_24bit_with_row_padding() {
        let mut buf = make_header(40, 1, 2, 24, BI_RGB);
        // Row stride = (3 + 3) & !3 = 4 bytes (3 BGR + 1 pad)
        buf.extend_from_slice(&[1, 2, 3, 99]); // bottom row
        buf.extend_from_slice(&[4, 5, 6, 88]); // top row
        let img = decode_dib_to_image(&buf).unwrap();
        assert_eq!((img.width, img.height), (1, 2));
        assert_eq!(&img.data[0..4], &[6, 5, 4, 255]);
        assert_eq!(&img.data[4..8], &[3, 2, 1, 255]);
    }

    #[test]
    fn rejects_short_or_invalid_dib() {
        assert!(decode_dib_to_image(&[]).is_none());
        assert!(decode_dib_to_image(&[0u8; 20]).is_none());
        let bad = make_header(40, 0, 2, 32, BI_RGB);
        assert!(decode_dib_to_image(&bad).is_none());
        let truncated = make_header(40, 4, 4, 32, BI_RGB);
        assert!(decode_dib_to_image(&truncated).is_none());
    }
}
