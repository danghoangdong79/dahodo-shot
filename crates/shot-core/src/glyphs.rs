//! Crisp resolution-independent vector strokes for digits (0-9) and toolbar glyphs.
//! Zero external font dependency — renders razor-sharp at any DPI on 4K displays.

use tiny_skia::{Color, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Draw a clean geometric number (e.g. step counter 1..99) centered at (cx, cy).
pub fn draw_number(pixmap: &mut Pixmap, cx: f32, cy: f32, num: u32, height: f32, color: Color) {
    let s = num.to_string();
    let digit_w = height * 0.56;
    let gap = height * 0.16;
    let total_w = s.len() as f32 * digit_w + (s.len().saturating_sub(1)) as f32 * gap;
    let start_x = cx - total_w * 0.5;
    let top_y = cy - height * 0.5;

    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;

    let stroke = Stroke {
        width: (height * 0.17).max(1.8),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    for (idx, ch) in s.chars().enumerate() {
        let x0 = start_x + idx as f32 * (digit_w + gap);
        draw_digit(pixmap, ch, (x0, top_y, digit_w, height), &paint, &stroke);
    }
}

fn draw_digit(
    pixmap: &mut Pixmap,
    ch: char,
    bounds: (f32, f32, f32, f32),
    paint: &Paint,
    stroke: &Stroke,
) {
    let (x, y, w, h) = bounds;
    let mut pb = PathBuilder::new();
    let xm = x + w * 0.5;
    let xr = x + w;
    let ym = y + h * 0.5;
    let yb = y + h;

    match ch {
        '0' => {
            pb.move_to(xm, y);
            pb.cubic_to(xr, y, xr, yb, xm, yb);
            pb.cubic_to(x, yb, x, y, xm, y);
        }
        '1' => {
            pb.move_to(x + w * 0.22, y + h * 0.22);
            pb.line_to(xm + w * 0.05, y);
            pb.line_to(xm + w * 0.05, yb);
            pb.move_to(x + w * 0.18, yb);
            pb.line_to(xr - w * 0.12, yb);
        }
        '2' => {
            pb.move_to(x + w * 0.08, y + h * 0.24);
            pb.cubic_to(
                x + w * 0.15,
                y - h * 0.04,
                xr,
                y - h * 0.02,
                xr - w * 0.04,
                y + h * 0.28,
            );
            pb.cubic_to(
                xr - w * 0.08,
                y + h * 0.52,
                x + w * 0.1,
                y + h * 0.72,
                x + w * 0.04,
                yb,
            );
            pb.line_to(xr, yb);
        }
        '3' => {
            pb.move_to(x + w * 0.1, y + h * 0.16);
            pb.cubic_to(
                x + w * 0.25,
                y - h * 0.04,
                xr,
                y + h * 0.02,
                xr - w * 0.05,
                y + h * 0.26,
            );
            pb.cubic_to(xr - w * 0.1, y + h * 0.44, xm, ym, xm - w * 0.08, ym);
            pb.cubic_to(xr, ym, xr, yb, xm, yb);
            pb.cubic_to(
                x + w * 0.2,
                yb,
                x + w * 0.08,
                yb - h * 0.12,
                x + w * 0.06,
                yb - h * 0.18,
            );
        }
        '4' => {
            pb.move_to(xr - w * 0.18, yb);
            pb.line_to(xr - w * 0.18, y);
            pb.line_to(x, y + h * 0.66);
            pb.line_to(xr, y + h * 0.66);
        }
        '5' => {
            pb.move_to(xr - w * 0.06, y);
            pb.line_to(x + w * 0.12, y);
            pb.line_to(x + w * 0.08, ym - h * 0.04);
            pb.cubic_to(
                x + w * 0.28,
                ym - h * 0.16,
                xr,
                ym - h * 0.02,
                xr,
                y + h * 0.72,
            );
            pb.cubic_to(
                xr,
                yb + h * 0.02,
                x + w * 0.22,
                yb + h * 0.04,
                x + w * 0.06,
                yb - h * 0.14,
            );
        }
        '6' => {
            pb.move_to(xr - w * 0.12, y + h * 0.12);
            pb.cubic_to(x + w * 0.35, y - h * 0.08, x, y + h * 0.18, x, y + h * 0.65);
            pb.cubic_to(x, yb + h * 0.04, xr, yb + h * 0.04, xr, y + h * 0.72);
            pb.cubic_to(
                xr,
                y + h * 0.44,
                x + w * 0.15,
                y + h * 0.44,
                x,
                y + h * 0.64,
            );
        }
        '7' => {
            pb.move_to(x + w * 0.04, y);
            pb.line_to(xr, y);
            pb.line_to(x + w * 0.32, yb);
        }
        '8' => {
            pb.move_to(xm, ym);
            pb.cubic_to(xr, ym, xr, y, xm, y);
            pb.cubic_to(x, y, x, ym, xm, ym);
            pb.cubic_to(xr, ym, xr, yb, xm, yb);
            pb.cubic_to(x, yb, x, ym, xm, ym);
        }
        '9' => {
            pb.move_to(x + w * 0.12, yb - h * 0.12);
            pb.cubic_to(
                xr - w * 0.2,
                yb + h * 0.08,
                xr,
                y + h * 0.76,
                xr,
                y + h * 0.34,
            );
            pb.cubic_to(xr, y - h * 0.04, x, y - h * 0.04, x, y + h * 0.28);
            pb.cubic_to(
                x,
                y + h * 0.56,
                xr - w * 0.1,
                y + h * 0.56,
                xr,
                y + h * 0.36,
            );
        }
        _ => return,
    }

    if let Some(path) = pb.finish() {
        pixmap.stroke_path(&path, paint, stroke, Transform::identity(), None);
    }
}
