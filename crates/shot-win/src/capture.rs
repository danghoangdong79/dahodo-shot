//! Native Win32 1:1 physical pixel virtual-desktop capture (4K PerMonitorV2 safe).

use std::ffi::c_void;
use std::mem::size_of;

use shot_core::{ImageBuf, RectI};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

#[derive(Clone, Debug)]
pub struct ScreenCapture {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    /// Pre-converted opaque BGRA8 pixels ready for zero-copy Direct2D backdrop upload.
    pub bgra: Vec<u8>,
}

impl ScreenCapture {
    pub fn crop_rgba(&self, rect: RectI) -> ImageBuf {
        crop_bgra_to_rgba(&self.bgra, self.width, self.height, rect)
    }
}

/// Crop a region out of an opaque BGRA8 desktop buffer and convert only those pixels to RGBA8.
pub fn crop_bgra_to_rgba(bgra: &[u8], full_w: u32, full_h: u32, rect: RectI) -> ImageBuf {
    let r = rect.clamp(full_w, full_h);
    let rw = r.w.max(1) as usize;
    let rh = r.h.max(1) as usize;
    let fw = full_w as usize;
    let rx = r.x.max(0) as usize;
    let ry = r.y.max(0) as usize;
    let mut out = vec![0u8; rw * rh * 4];
    for row in 0..rh {
        let src_y = ry + row;
        if src_y >= full_h as usize {
            break;
        }
        let src_start = (src_y * fw + rx) * 4;
        let dst_start = row * rw * 4;
        let avail_px = full_w.saturating_sub(rx as u32).min(rw as u32) as usize;
        let src_end = (src_start + avail_px * 4).min(bgra.len());
        let valid_px = src_end.saturating_sub(src_start) / 4;
        for col in 0..valid_px {
            let s = src_start + col * 4;
            let d = dst_start + col * 4;
            out[d] = bgra[s + 2];
            out[d + 1] = bgra[s + 1];
            out[d + 2] = bgra[s];
            out[d + 3] = 255;
        }
    }
    ImageBuf::from_rgba(rw as u32, rh as u32, out)
}

pub fn capture_virtual_screen() -> Result<ScreenCapture, String> {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw <= 0 || vh <= 0 {
            return Err("Invalid virtual screen bounds".into());
        }

        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return Err("GetDC failed".into());
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmp = CreateCompatibleBitmap(screen_dc, vw, vh);
        let old = SelectObject(mem_dc, bmp);

        let ok = BitBlt(mem_dc, 0, 0, vw, vh, screen_dc, vx, vy, SRCCOPY);
        if ok == 0 {
            SelectObject(mem_dc, old);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err("BitBlt failed".into());
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: vw,
                biHeight: -vh, // top-down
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

        let mut bgra = vec![0u8; (vw as usize) * (vh as usize) * 4];
        let lines = GetDIBits(
            mem_dc,
            bmp,
            0,
            vh as u32,
            bgra.as_mut_ptr() as *mut c_void,
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(mem_dc, old);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);

        if lines == 0 {
            return Err("GetDIBits failed".into());
        }

        // Normalize alpha to opaque in BGRA (kept for zero-copy GPU backdrop upload and lazy crop).
        for px in bgra.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }

        Ok(ScreenCapture {
            origin_x: vx,
            origin_y: vy,
            width: vw as u32,
            height: vh as u32,
            bgra,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_bgra_to_rgba_swaps_channels_and_clamps() {
        // 4x2 BGRA image where pixel (x, y) is (B=10*x, G=50+y, R=200+x, A=0)
        let mut bgra = vec![0u8; 4 * 2 * 4];
        for y in 0..2u8 {
            for x in 0..4u8 {
                let off = ((y as usize) * 4 + (x as usize)) * 4;
                bgra[off] = x * 10;
                bgra[off + 1] = 50 + y;
                bgra[off + 2] = 200 + x;
                bgra[off + 3] = 0;
            }
        }
        let img = crop_bgra_to_rgba(
            &bgra,
            4,
            2,
            RectI {
                x: 2,
                y: 1,
                w: 5,
                h: 5,
            },
        );
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(&img.data[0..4], &[202, 51, 20, 255]);
        assert_eq!(&img.data[4..8], &[203, 51, 30, 255]);
    }
}
