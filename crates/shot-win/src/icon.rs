//! Distinct precision viewfinder app icon (`assets/shot.ico`) + transparent-alpha multi-line text renderer.

use std::ffi::c_void;
use std::mem::size_of;

use shot_core::{Rgba, TextNoteStyle};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLEARTYPE_QUALITY,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS, DT_CALCRECT, DT_LEFT,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_NORMAL,
    FW_SEMIBOLD, GetDC, HFONT, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, HICON, IDI_APPLICATION, LR_DEFAULTCOLOR, LoadIconW, MSG,
    PostQuitMessage, WM_QUIT,
};

const SHOT_ICO: &[u8] = include_bytes!("../../../assets/shot.ico");

/// Window loops run nested inside the tray loop. If one of them receives `WM_QUIT` it must hand it
/// back, otherwise the tray host keeps running invisibly after "Quit".
pub fn forward_quit(msg: &MSG) {
    if msg.message == WM_QUIT {
        unsafe { PostQuitMessage(msg.wParam as i32) };
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Load the distinct viewfinder product icon at the requested pixel size (16, 32, 48, 256).
pub fn load_app_icon(desired_px: i32) -> HICON {
    unsafe {
        if SHOT_ICO.len() >= 6 {
            let count = u16::from_le_bytes([SHOT_ICO[4], SHOT_ICO[5]]) as usize;
            if SHOT_ICO.len() >= 6 + count * 16 && count > 0 {
                let mut best: Option<(usize, usize, i32)> = None;
                for i in 0..count {
                    let off = 6 + i * 16;
                    let raw_w = SHOT_ICO[off];
                    let w = if raw_w == 0 { 256 } else { raw_w as i32 };
                    let bytes = u32::from_le_bytes([
                        SHOT_ICO[off + 8],
                        SHOT_ICO[off + 9],
                        SHOT_ICO[off + 10],
                        SHOT_ICO[off + 11],
                    ]) as usize;
                    let data_off = u32::from_le_bytes([
                        SHOT_ICO[off + 12],
                        SHOT_ICO[off + 13],
                        SHOT_ICO[off + 14],
                        SHOT_ICO[off + 15],
                    ]) as usize;
                    if data_off + bytes <= SHOT_ICO.len() {
                        let diff = (w - desired_px).abs();
                        if best.is_none_or(|(_, _, bd)| diff < bd) {
                            best = Some((data_off, bytes, diff));
                        }
                    }
                }

                if let Some((data_off, bytes, _)) = best {
                    let h = CreateIconFromResourceEx(
                        SHOT_ICO.as_ptr().add(data_off),
                        bytes as u32,
                        1,
                        0x0003_0000,
                        desired_px,
                        desired_px,
                        LR_DEFAULTCOLOR,
                    );
                    if !h.is_null() {
                        return h;
                    }
                }
            }
        }
        LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
    }
}

pub fn create_ui_font(px_height: i32, bold: bool) -> HFONT {
    let face = wide("Segoe UI Variable Text");
    unsafe {
        CreateFontW(
            -px_height.max(10),
            0,
            0,
            0,
            if bold { FW_SEMIBOLD } else { FW_NORMAL } as i32,
            0,
            0,
            0,
            1,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            face.as_ptr(),
        )
    }
}

fn create_alpha_font(px_height: i32, bold: bool) -> HFONT {
    let face = wide("Segoe UI Variable Text");
    unsafe {
        CreateFontW(
            -px_height.max(10),
            0,
            0,
            0,
            if bold { FW_SEMIBOLD } else { FW_NORMAL } as i32,
            0,
            0,
            0,
            1,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            face.as_ptr(),
        )
    }
}

/// Render crisp transparent-background multi-line note text (RGBA8) ready to composite over
/// real Frosted Glass blur (`Glass`), opaque card (`Solid`), or bare screenshot (`Plain`).
pub fn render_text_pill_rgba(
    text: &str,
    accent: Rgba,
    font_px: i32,
    style: TextNoteStyle,
) -> (u32, u32, Vec<u8>) {
    let lines: Vec<&str> = if text.is_empty() {
        vec![" "]
    } else {
        text.split('\n').collect()
    };

    let (pad_left, pad_right, pad_y) = match style {
        TextNoteStyle::Plain => (
            ((font_px as f32) * 0.25).round().max(6.0) as i32,
            ((font_px as f32) * 0.25).round().max(6.0) as i32,
            ((font_px as f32) * 0.22).round().max(5.0) as i32,
        ),
        TextNoteStyle::Glass | TextNoteStyle::Solid => {
            let bar_w = ((font_px as f32) * 0.16).round().clamp(3.0, 6.0) as i32;
            (
                bar_w + ((font_px as f32) * 0.68).round().max(12.0) as i32,
                ((font_px as f32) * 0.62).round().max(12.0) as i32,
                ((font_px as f32) * 0.36).round().max(7.0) as i32,
            )
        }
    };
    let line_gap = ((font_px as f32) * 0.20).round().max(3.0) as i32;

    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        ReleaseDC(std::ptr::null_mut(), screen);

        let font = create_alpha_font(font_px, true);
        let old_font = SelectObject(dc, font);

        let mut max_line_w = 24i32;
        let mut line_h = font_px.max(14);
        for &ln in &lines {
            let sample = if ln.is_empty() { " " } else { ln };
            let wt = wide(sample);
            let mut m = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            DrawTextW(
                dc,
                wt.as_ptr(),
                (wt.len() - 1) as i32,
                &mut m,
                DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
            );
            max_line_w = max_line_w.max(m.right - m.left);
            line_h = line_h.max(m.bottom - m.top);
        }

        let content_h =
            (lines.len() as i32) * line_h + ((lines.len() as i32 - 1).max(0)) * line_gap;
        let w = (max_line_w + pad_left + pad_right).clamp(48, 2200);
        let h = (content_h + pad_y * 2).clamp(26, 1200);

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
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
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let old_bmp = SelectObject(dc, bmp);

        let px_count = (w as usize) * (h as usize);
        let dib = std::slice::from_raw_parts_mut(bits as *mut u8, px_count * 4);
        dib.fill(0);

        // Draw pure white antialiased glyphs on pure black -> channel intensity == exact alpha mask!
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0x00FF_FFFF);
        for (idx, &ln) in lines.iter().enumerate() {
            if ln.is_empty() {
                continue;
            }
            let wt = wide(ln);
            let y0 = pad_y + (idx as i32) * (line_h + line_gap);
            let mut text_rc = RECT {
                left: pad_left,
                top: y0,
                right: w - pad_right,
                bottom: y0 + line_h,
            };
            DrawTextW(
                dc,
                wt.as_ptr(),
                (wt.len() - 1) as i32,
                &mut text_rc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        let fg = match style {
            TextNoteStyle::Plain => accent,
            TextNoteStyle::Glass | TextNoteStyle::Solid => Rgba::new(248, 250, 252, 255),
        };

        let mut out = vec![0u8; px_count * 4];
        let wu = w as usize;
        let hu = h as usize;

        // Soft 2px drop shadow behind glyphs (essential for Plain style, extra crispness on Glass)
        let sh_alpha_scale: u16 = if style == TextNoteStyle::Plain {
            225
        } else {
            110
        };
        for y in 0..hu {
            for x in 0..wu {
                let cov = dib[(y * wu + x) * 4 + 1] as u16;
                if cov == 0 {
                    continue;
                }
                for (ox, oy) in [(0usize, 2usize), (1, 2), (1, 1)] {
                    let sy = y + oy;
                    let sx = x + ox;
                    if sy < hu && sx < wu {
                        let o = (sy * wu + sx) * 4;
                        let sa = ((cov * sh_alpha_scale) / 255) as u8;
                        if sa > out[o + 3] {
                            out[o] = 0;
                            out[o + 1] = 0;
                            out[o + 2] = 0;
                            out[o + 3] = sa;
                        }
                    }
                }
            }
        }

        // Composite crisp foreground glyph over shadow
        for i in 0..px_count {
            let cov = dib[i * 4 + 1] as u16;
            if cov == 0 {
                continue;
            }
            let o = i * 4;
            let dst_a = out[o + 3] as u16;
            let out_a = (cov + (dst_a * (255 - cov)) / 255).clamp(1, 255);
            out[o] = ((fg.r as u16 * cov) / out_a) as u8;
            out[o + 1] = ((fg.g as u16 * cov) / out_a) as u8;
            out[o + 2] = ((fg.b as u16 * cov) / out_a) as u8;
            out[o + 3] = out_a as u8;
        }

        SelectObject(dc, old_bmp);
        SelectObject(dc, old_font);
        DeleteObject(bmp);
        DeleteObject(font);
        DeleteDC(dc);

        (w as u32, h as u32, out)
    }
}
