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
    // Notes are larger than UI text: the optical "Text" cut looks loose there and only exists on
    // Windows 11.
    let face = wide(if bold {
        "Segoe UI Semibold"
    } else {
        "Segoe UI"
    });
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
/// real Frosted Glass blur (`Glass`), opaque card (`Solid`, `Light`), or bare screenshot (`Plain`).
/// Long lines wrap at about 17 em. `on_light` only matters for `Plain`: white outline on paper,
/// dark shadow elsewhere.
pub fn render_text_pill_rgba(
    text: &str,
    accent: Rgba,
    font_px: i32,
    style: TextNoteStyle,
    on_light: bool,
) -> (u32, u32, Vec<u8>) {
    let (pad_left, pad_right, pad_y) = match style {
        TextNoteStyle::Plain => (
            ((font_px as f32) * 0.25).round().max(6.0) as i32,
            ((font_px as f32) * 0.25).round().max(6.0) as i32,
            ((font_px as f32) * 0.22).round().max(5.0) as i32,
        ),
        TextNoteStyle::Light => (
            ((font_px as f32) * 0.80).round() as i32,
            ((font_px as f32) * 0.80).round() as i32,
            ((font_px as f32) * 0.40).round() as i32,
        ),
        TextNoteStyle::Auto | TextNoteStyle::Glass | TextNoteStyle::Solid => {
            let bar_w = ((font_px as f32) * 0.16).round().max(3.0) as i32;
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

        let measure = |line: &str| -> (i32, i32) {
            let wt = wide(if line.is_empty() { " " } else { line });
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
            (m.right - m.left, m.bottom - m.top)
        };
        let lines = wrap_lines(text, font_px * 17, |l| measure(l).0);
        let mut max_line_w = 24i32;
        let mut line_h = font_px.max(14);
        for ln in &lines {
            let (lw, lh) = measure(ln);
            max_line_w = max_line_w.max(lw);
            line_h = line_h.max(lh);
        }

        let content_h =
            (lines.len() as i32) * line_h + ((lines.len() as i32 - 1).max(0)) * line_gap;
        let w = (max_line_w + pad_left + pad_right).clamp(48, 6000);
        let h = (content_h + pad_y * 2).clamp(26, 6000);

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
        for (idx, ln) in lines.iter().enumerate() {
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
            TextNoteStyle::Light => Rgba::new(27, 31, 39, 255),
            TextNoteStyle::Auto | TextNoteStyle::Glass | TextNoteStyle::Solid => {
                Rgba::new(248, 250, 252, 255)
            }
        };

        let mut out = vec![0u8; px_count * 4];
        let wu = w as usize;
        let hu = h as usize;

        // Lift the glyphs off what is behind them. Dark text on a white card needs nothing.
        let r = ((font_px as f32) * 0.07).round().max(1.0) as i32;
        let (ink, strength, offsets): (u8, u16, Vec<(i32, i32)>) = match style {
            TextNoteStyle::Light => (0, 0, vec![]),
            TextNoteStyle::Plain if on_light => {
                let ring = (-r..=r).flat_map(|y| (-r..=r).map(move |x| (x, y)));
                (
                    255,
                    245,
                    ring.filter(|(x, y)| x * x + y * y <= r * r + 1).collect(),
                )
            }
            TextNoteStyle::Plain => (0, 225, vec![(0, r), (r / 2, r), (r / 2, r / 2)]),
            _ => (0, 110, vec![(0, r), (r / 2, r), (r / 2, r / 2)]),
        };
        for y in 0..hu {
            for x in 0..wu {
                let cov = dib[(y * wu + x) * 4 + 1] as u16;
                if cov == 0 {
                    continue;
                }
                let sa = ((cov * strength) / 255) as u8;
                for &(ox, oy) in &offsets {
                    let (sx, sy) = (x as i32 + ox, y as i32 + oy);
                    if sx < 0 || sy < 0 || sx >= w || sy >= h {
                        continue;
                    }
                    let o = (sy as usize * wu + sx as usize) * 4;
                    if sa > out[o + 3] {
                        out[o..o + 3].fill(ink);
                        out[o + 3] = sa;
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
            // Straight alpha: keep the share of the underlay, or edges turn black.
            let under = out_a - cov.min(out_a);
            for (c, v) in [fg.r, fg.g, fg.b].into_iter().enumerate() {
                out[o + c] = ((v as u32 * cov as u32 + out[o + c] as u32 * under as u32)
                    / out_a as u32)
                    .min(255) as u8;
            }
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

/// Split on typed line breaks, then break at spaces wherever a line would exceed `max_w`.
fn wrap_lines(text: &str, max_w: i32, measure: impl Fn(&str) -> i32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let longer = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && measure(&longer) > max_w {
                out.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = longer;
            }
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_wrap_at_spaces_and_keep_typed_breaks() {
        let len = |s: &str| s.chars().count() as i32;
        assert_eq!(
            wrap_lines("doi cua sang trai\n\nxong", 9, len),
            ["doi cua", "sang trai", "", "xong"]
        );
        assert_eq!(
            wrap_lines("motkhoirattodai a", 5, len),
            ["motkhoirattodai", "a"]
        );
        assert_eq!(wrap_lines("", 5, len), [""]);
    }

    #[test]
    fn light_note_has_dark_text_and_no_shadow_pixels() {
        let (w, h, px) = render_text_pill_rgba("Abc", Rgba::RED, 40, TextNoteStyle::Light, true);
        assert_eq!(px.len(), (w * h * 4) as usize);
        assert!(px.chunks(4).any(|p| p[3] == 255));
        assert!(
            px.chunks(4)
                .filter(|p| p[3] > 0)
                .all(|p| p[2] >= 36 && p[2] <= 40)
        );
    }
}
