//! Pure-Rust high-DPI rendering engine for Dahodo Shot.
//! Handles privacy pixelation, anti-aliased vector annotations, and studio backdrop beautification.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path as FsPath;

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, PixmapMut, Point, RadialGradient, Rect, SpreadMode, Stroke, StrokeDash,
    Transform,
};

use crate::glyphs::draw_number;
use crate::model::{
    Annotation, ArrowStyle, BackdropPreset, BeautifyConfig, CloudArcSize, Document, ImageBuf,
    PointF, RectI, Rgba, ShapeStyle, TextNoteStyle, default_arrow_ctrl, elbow_polyline,
    smooth_polyline,
};

fn to_skia_color(c: Rgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

/// Convert straight RGBA8 into a premultiplied tiny-skia Pixmap.
fn image_to_pixmap(img: &ImageBuf) -> Pixmap {
    let mut pm = Pixmap::new(img.width.max(1), img.height.max(1)).expect("valid pixmap size");
    let dst = pm.data_mut();
    for (s, d) in img
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = s[3] as u16;
        d[0] = ((s[0] as u16 * a + 127) / 255) as u8;
        d[1] = ((s[1] as u16 * a + 127) / 255) as u8;
        d[2] = ((s[2] as u16 * a + 127) / 255) as u8;
        d[3] = s[3];
    }
    pm
}

/// Convert premultiplied tiny-skia Pixmap back into straight RGBA8 ImageBuf.
fn pixmap_to_image(pm: &Pixmap) -> ImageBuf {
    let w = pm.width();
    let h = pm.height();
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    for (s, d) in pm
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = s[3];
        if a == 0 {
            d.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            d.copy_from_slice(s);
        } else {
            let af = a as f32 / 255.0;
            d[0] = (s[0] as f32 / af).round().clamp(0.0, 255.0) as u8;
            d[1] = (s[1] as f32 / af).round().clamp(0.0, 255.0) as u8;
            d[2] = (s[2] as f32 / af).round().clamp(0.0, 255.0) as u8;
            d[3] = a;
        }
    }
    ImageBuf::from_rgba(w, h, out)
}

/// Fixed noise in -1..=1 for a mosaic block. Depends on position only, never on image content.
fn mosaic_noise(bx: i32, by: i32) -> f32 {
    let mut h = (bx as u32).wrapping_mul(0x9E37_79B1) ^ (by as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) & 0xFFFF) as f32 / 32767.5 - 1.0
}

/// Mask a rectangle with a synthetic mosaic.
///
/// A classic mosaic averages the pixels under each block, and text hidden that way can be recovered
/// by guessing characters and comparing averages. Here blocks only borrow the colour range of a
/// much larger cell (4x4 blocks) and are filled with fixed noise, so no block describes a glyph.
pub fn apply_pixelate_redact(img: &mut ImageBuf, rect: RectI, block_size: u32) {
    let r = rect.clamp(img.width, img.height);
    if r.is_empty() {
        return;
    }
    let bs = block_size.max(4) as i32;
    let cell = bs * 4;
    let sw = img.width as usize;
    // Never leave a sliver as its own cell: it would sit on too few pixels.
    let cells = |from: i32, len: i32| {
        let n = (len / cell).max(1);
        (0..n).map(move |i| {
            let a = from + i * cell;
            (a, if i == n - 1 { from + len } else { a + cell })
        })
    };
    for (y0, y1) in cells(r.y, r.h) {
        for (x0, x1) in cells(r.x, r.w) {
            let (mut sum, mut sq) = ([0f64; 4], [0f64; 4]);
            for py in y0..y1 {
                for px in x0..x1 {
                    let off = (py as usize * sw + px as usize) * 4;
                    for c in 0..4 {
                        let v = img.data[off + c] as f64;
                        sum[c] += v;
                        sq[c] += v * v;
                    }
                }
            }
            let cnt = ((x1 - x0) * (y1 - y0)) as f64;
            let mean = sum.map(|s| s / cnt);
            let dev: [f64; 4] =
                std::array::from_fn(|c| (sq[c] / cnt - mean[c] * mean[c]).max(0.0).sqrt());
            for py in y0..y1 {
                for px in x0..x1 {
                    let k = mosaic_noise((px - r.x) / bs, (py - r.y) / bs) as f64;
                    let off = (py as usize * sw + px as usize) * 4;
                    for c in 0..3 {
                        img.data[off + c] = (mean[c] + dev[c] * k).round().clamp(0.0, 255.0) as u8;
                    }
                    img.data[off + 3] = mean[3].round() as u8;
                }
            }
        }
    }
}

pub fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Draw any of the 4 Shape styles (`Rect`, `Ellipse`, `DashedRect`, `FilledBox`) with soft drop shadow.
#[allow(clippy::too_many_arguments)]
pub fn draw_shape_styled(
    pm: &mut PixmapMut<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: Rgba,
    thickness: f32,
    style: ShapeStyle,
    shadow: bool,
) {
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let path = match style {
        ShapeStyle::Ellipse => Rect::from_xywh(x, y, w, h).and_then(PathBuilder::from_oval),
        ShapeStyle::Rect | ShapeStyle::DashedRect | ShapeStyle::FilledBox => {
            rounded_rect_path(x, y, w, h, radius)
        }
    };
    let Some(path) = path else {
        return;
    };

    if style == ShapeStyle::FilledBox {
        let mut fill = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        fill.set_color(Color::from_rgba8(color.r, color.g, color.b, 56));
        pm.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
    }

    let dash = if style == ShapeStyle::DashedRect {
        StrokeDash::new(
            vec![(thickness * 2.8).max(8.0), (thickness * 2.0).max(6.0)],
            0.0,
        )
    } else {
        None
    };

    if shadow {
        for (oy, extra, alpha) in [(3.5, 4.5, 46u8), (2.0, 2.2, 72u8)] {
            let mut sh = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            sh.set_color(Color::from_rgba8(0, 0, 0, alpha));
            pm.stroke_path(
                &path,
                &sh,
                &Stroke {
                    width: thickness + extra,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    dash: dash.clone(),
                    ..Stroke::default()
                },
                Transform::from_translate(0.0, oy),
                None,
            );
        }
    }

    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(to_skia_color(color));
    pm.stroke_path(
        &path,
        &paint,
        &Stroke {
            width: thickness.max(2.2),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            dash,
            ..Stroke::default()
        },
        Transform::identity(),
        None,
    );
}

/// Draw a studio-grade rounded frame with layered soft drop shadow and crisp rim.
#[allow(clippy::too_many_arguments)]
pub fn draw_rect_styled(
    pm: &mut PixmapMut<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: Color,
    thickness: f32,
    shadow: bool,
) {
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    if shadow {
        for (oy, extra, alpha) in [(3.5, 4.5, 46u8), (2.0, 2.2, 72u8)] {
            if let Some(sp) = rounded_rect_path(x, y + oy, w, h, radius) {
                let mut sh = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                sh.set_color(Color::from_rgba8(0, 0, 0, alpha));
                pm.stroke_path(
                    &sp,
                    &sh,
                    &Stroke {
                        width: thickness + extra,
                        line_join: LineJoin::Round,
                        ..Stroke::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
        }
    }

    if let Some(path) = rounded_rect_path(x, y, w, h, radius) {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(color);
        pm.stroke_path(
            &path,
            &paint,
            &Stroke {
                width: thickness,
                line_join: LineJoin::Round,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );
    }
}

/// Fast 2-pass separable box blur over a rectangular region of a premultiplied Pixmap,
/// clipped to a rounded rectangle, to render real Frosted Glass cards over live screenshot pixels.
#[allow(clippy::too_many_arguments)]
fn draw_frosted_glass_backdrop(
    pm: &mut Pixmap,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: f32,
    accent: Rgba,
    shadow: bool,
) {
    let pw = pm.width() as i32;
    let ph = pm.height() as i32;
    let x0 = x.clamp(0, pw);
    let y0 = y.clamp(0, ph);
    let x1 = (x + w).clamp(0, pw);
    let y1 = (y + h).clamp(0, ph);
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    if rw < 4 || rh < 4 {
        return;
    }

    if shadow {
        for (oy, alpha) in [(5.0f32, 46u8), (2.5f32, 68u8)] {
            if let Some(sh) = rounded_rect_path(x as f32, y as f32 + oy, w as f32, h as f32, radius)
            {
                let mut sp = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                sp.set_color(Color::from_rgba8(0, 0, 0, alpha));
                pm.fill_path(&sh, &sp, FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    let stride = pw as usize;
    let src_all = pm.data();
    let mut patch = vec![0u8; rw * rh * 4];
    for row in 0..rh {
        let s_off = ((y0 as usize + row) * stride + x0 as usize) * 4;
        let d_off = row * rw * 4;
        patch[d_off..d_off + rw * 4].copy_from_slice(&src_all[s_off..s_off + rw * 4]);
    }

    let rad = 8i32;
    let mut tmp = vec![0u8; rw * rh * 4];
    for _pass in 0..2 {
        for row in 0..rh {
            let roff = row * rw;
            for col in 0..rw {
                let c0 = (col as i32 - rad).max(0) as usize;
                let c1 = (col as i32 + rad).min(rw as i32 - 1) as usize;
                let cnt = (c1 - c0 + 1) as u32;
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for c in c0..=c1 {
                    let o = (roff + c) * 4;
                    r += patch[o] as u32;
                    g += patch[o + 1] as u32;
                    b += patch[o + 2] as u32;
                }
                let o = (roff + col) * 4;
                tmp[o] = (r / cnt) as u8;
                tmp[o + 1] = (g / cnt) as u8;
                tmp[o + 2] = (b / cnt) as u8;
                tmp[o + 3] = 255;
            }
        }
        for col in 0..rw {
            for row in 0..rh {
                let r0 = (row as i32 - rad).max(0) as usize;
                let r1 = (row as i32 + rad).min(rh as i32 - 1) as usize;
                let cnt = (r1 - r0 + 1) as u32;
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for rr in r0..=r1 {
                    let o = (rr * rw + col) * 4;
                    r += tmp[o] as u32;
                    g += tmp[o + 1] as u32;
                    b += tmp[o + 2] as u32;
                }
                let o = (row * rw + col) * 4;
                patch[o] = (r / cnt) as u8;
                patch[o + 1] = (g / cnt) as u8;
                patch[o + 2] = (b / cnt) as u8;
                patch[o + 3] = 255;
            }
        }
    }

    // Translucent Smooth frosted obsidian tint (58% opacity -> blurred screenshot shines softly through!)
    for px in patch.as_chunks_mut::<4>().0 {
        px[0] = ((px[0] as u16 * 108 + 18 * 147) / 255) as u8;
        px[1] = ((px[1] as u16 * 108 + 21 * 147) / 255) as u8;
        px[2] = ((px[2] as u16 * 108 + 27 * 147) / 255) as u8;
        px[3] = 255;
    }

    if let Some(blur_pm) = Pixmap::from_vec(
        patch,
        tiny_skia::IntSize::from_wh(rw as u32, rh as u32).unwrap(),
    ) && let Some(clip_path) = rounded_rect_path(x as f32, y as f32, w as f32, h as f32, radius)
    {
        let mut mask = Mask::new(pm.width(), pm.height()).unwrap();
        mask.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());
        pm.draw_pixmap(
            x0,
            y0,
            blur_pm.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            Some(&mask),
        );

        let mut rim = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        rim.set_color(Color::from_rgba8(255, 255, 255, 58));
        pm.stroke_path(
            &clip_path,
            &rim,
            &Stroke {
                width: 1.2,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );

        let bar_w = ((h as f32) * 0.09).clamp(3.0, 5.0);
        let bar_m = ((h as f32) * 0.22).clamp(6.0, 12.0);
        if let Some(bar) = rounded_rect_path(
            x as f32 + bar_w * 1.3,
            y as f32 + bar_m,
            bar_w,
            (h as f32 - bar_m * 2.0).max(8.0),
            bar_w * 0.5,
        ) {
            let mut ap = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            ap.set_color(to_skia_color(accent));
            pm.fill_path(&bar, &ap, FillRule::Winding, Transform::identity(), None);
        }
    }
}

/// Build clockwise cubic Bezier scallops around a rectangle for an AutoCAD/Bluebeam-grade
/// Revision Cloud (`Khoanh mây`). Shared between `shot-core` (tiny-skia export) and `shot-win`
/// (GPU Direct2D live preview) so export matches preview pixel-for-pixel.
pub fn build_cloud_scallops(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    arc_len: f32,
) -> (PointF, Vec<(PointF, PointF, PointF)>) {
    let start = PointF::new(x, y);
    if w <= 2.0 || h <= 2.0 {
        return (start, Vec::new());
    }
    let step_target = arc_len.max(12.0);
    let edges = [
        (PointF::new(x, y), PointF::new(x + w, y), (0.0f32, -1.0f32)),
        (PointF::new(x + w, y), PointF::new(x + w, y + h), (1.0, 0.0)),
        (PointF::new(x + w, y + h), PointF::new(x, y + h), (0.0, 1.0)),
        (PointF::new(x, y + h), PointF::new(x, y), (-1.0, 0.0)),
    ];
    let mut segs = Vec::with_capacity(32);
    for (p0, p1, (nx, ny)) in edges {
        let edx = p1.x - p0.x;
        let edy = p1.y - p0.y;
        let elen = (edx * edx + edy * edy).sqrt();
        if elen < 1.0 {
            continue;
        }
        let ux = edx / elen;
        let uy = edy / elen;
        let n = (elen / step_target).round().max(2.0) as usize;
        let seg = elen / n as f32;
        let bulge = (seg * 0.44).clamp(5.0, 32.0);
        let inset = seg * 0.12;
        for i in 0..n {
            let a = PointF::new(p0.x + ux * (seg * i as f32), p0.y + uy * (seg * i as f32));
            let b = PointF::new(
                p0.x + ux * (seg * (i + 1) as f32),
                p0.y + uy * (seg * (i + 1) as f32),
            );
            let c1 = PointF::new(a.x + ux * inset + nx * bulge, a.y + uy * inset + ny * bulge);
            let c2 = PointF::new(b.x - ux * inset + nx * bulge, b.y - uy * inset + ny * bulge);
            segs.push((c1, c2, b));
        }
    }
    (start, segs)
}

/// Build AutoCAD `REVCLOUD`-style uniform outward cubic Bezier scallops along an arbitrary
/// freehand polygon loop (works identically whether drawn clockwise OR counter-clockwise!).
/// Shared between `shot-core` (PNG export) and `shot-win` (GPU Direct2D live drag preview).
pub fn build_freehand_cloud_scallops(
    points: &[PointF],
    arc_len: f32,
    closed: bool,
) -> (PointF, Vec<(PointF, PointF, PointF)>) {
    if points.len() < 2 {
        return (
            points.first().copied().unwrap_or(PointF::new(0.0, 0.0)),
            Vec::new(),
        );
    }
    let step_target = arc_len.max(14.0);

    // Build full polyline (closing back to points[0] when closed or when >= 3 points)
    let mut ring: Vec<PointF> = Vec::with_capacity(points.len() + 1);
    ring.push(points[0]);
    for &p in &points[1..] {
        if ring.last().is_none_or(|prev| prev.dist(p) >= 1.5) {
            ring.push(p);
        }
    }
    if ring.len() < 2 {
        return (ring[0], Vec::new());
    }
    if closed && ring.len() >= 3 && ring.last().unwrap().dist(ring[0]) >= 2.0 {
        ring.push(ring[0]);
    }

    // Compute total perimeter length
    let mut total_len = 0.0f32;
    for w in ring.windows(2) {
        total_len += w[0].dist(w[1]);
    }
    if total_len < 6.0 {
        return (ring[0], Vec::new());
    }

    // Uniformly resample into `n` equal arc-length chords so every cloud puff looks crisp & even
    let min_segs = if closed { 4.0 } else { 1.0 };
    let n = (total_len / step_target).round().max(min_segs) as usize;
    let chord_len = total_len / n as f32;

    let mut verts: Vec<PointF> = Vec::with_capacity(n + 1);
    verts.push(ring[0]);
    let mut seg_idx = 0usize;
    let mut seg_off = 0.0f32;
    for k in 1..n {
        let target = chord_len * k as f32;
        while seg_idx + 1 < ring.len() {
            let a = ring[seg_idx];
            let b = ring[seg_idx + 1];
            let d = a.dist(b);
            if seg_off + d >= target || seg_idx + 2 >= ring.len() {
                let t = if d > 1e-4 {
                    ((target - seg_off) / d).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                verts.push(a.lerp(b, t));
                break;
            }
            seg_off += d;
            seg_idx += 1;
        }
    }
    verts.push(*ring.last().unwrap());

    // Signed area (shoelace in screen Y-down coords): > 0 => clockwise => outward normal is (uy, -ux)
    let mut area2 = 0.0f32;
    for i in 0..verts.len() {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    let sign = if area2 >= 0.0 { 1.0f32 } else { -1.0f32 };

    let mut segs = Vec::with_capacity(verts.len());
    for w in verts.windows(2) {
        let a = w[0];
        let b = w[1];
        let edx = b.x - a.x;
        let edy = b.y - a.y;
        let elen = (edx * edx + edy * edy).sqrt();
        if elen < 1.5 {
            continue;
        }
        let ux = edx / elen;
        let uy = edy / elen;
        let nx = uy * sign;
        let ny = -ux * sign;
        let bulge = (elen * 0.44).clamp(5.0, 32.0);
        let inset = elen * 0.12;
        let c1 = PointF::new(a.x + ux * inset + nx * bulge, a.y + uy * inset + ny * bulge);
        let c2 = PointF::new(b.x - ux * inset + nx * bulge, b.y - uy * inset + ny * bulge);
        segs.push((c1, c2, b));
    }
    (verts[0], segs)
}

/// Draw a Freehand Revision Cloud (`Khoanh mây tự do`) with optional soft 2-layer drop shadow.
#[allow(clippy::too_many_arguments)]
pub fn draw_freehand_cloud_styled(
    pm: &mut PixmapMut<'_>,
    points: &[PointF],
    arc_len: f32,
    color: Color,
    thickness: f32,
    shadow: bool,
) {
    let (start, segs) = build_freehand_cloud_scallops(points, arc_len, true);
    if segs.is_empty() {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(start.x, start.y);
    for (c1, c2, end) in segs {
        pb.cubic_to(c1.x, c1.y, c2.x, c2.y, end.x, end.y);
    }
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };

    if shadow {
        for (oy, extra, alpha) in [(3.5, 4.2, 44u8), (1.8, 2.0, 74u8)] {
            let mut sh = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            sh.set_color(Color::from_rgba8(0, 0, 0, alpha));
            pm.stroke_path(
                &path,
                &sh,
                &Stroke {
                    width: thickness + extra,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                },
                Transform::from_translate(0.0, oy),
                None,
            );
        }
    }

    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(color);
    pm.stroke_path(
        &path,
        &paint,
        &Stroke {
            width: thickness.max(2.4),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        },
        Transform::identity(),
        None,
    );
}

/// Draw a crisp Revision Cloud (`Khoanh mây`) with optional soft 2-layer drop shadow.
#[allow(clippy::too_many_arguments)]
pub fn draw_cloud_styled(
    pm: &mut PixmapMut<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    arc_len: f32,
    color: Color,
    thickness: f32,
    shadow: bool,
) {
    let (start, segs) = build_cloud_scallops(x, y, w, h, arc_len);
    if segs.is_empty() {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(start.x, start.y);
    for (c1, c2, end) in segs {
        pb.cubic_to(c1.x, c1.y, c2.x, c2.y, end.x, end.y);
    }
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };

    if shadow {
        for (oy, extra, alpha) in [(3.5, 4.2, 44u8), (1.8, 2.0, 74u8)] {
            let mut sh = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            sh.set_color(Color::from_rgba8(0, 0, 0, alpha));
            pm.stroke_path(
                &path,
                &sh,
                &Stroke {
                    width: thickness + extra,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                },
                Transform::from_translate(0.0, oy),
                None,
            );
        }
    }

    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(color);
    pm.stroke_path(
        &path,
        &paint,
        &Stroke {
            width: thickness.max(2.4),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        },
        Transform::identity(),
        None,
    );
}

fn build_concave_head(tip: PointF, ux: f32, uy: f32, head_len: f32, head_w: f32) -> Option<Path> {
    let px = -uy;
    let py = ux;
    let mut pb = PathBuilder::new();
    pb.move_to(tip.x, tip.y);
    pb.line_to(
        tip.x - ux * head_len + px * head_w,
        tip.y - uy * head_len + py * head_w,
    );
    pb.line_to(
        tip.x - ux * (head_len * 0.76),
        tip.y - uy * (head_len * 0.76),
    );
    pb.line_to(
        tip.x - ux * head_len - px * head_w,
        tip.y - uy * head_len - py * head_w,
    );
    pb.close();
    pb.finish()
}

/// Draw a CleanShot-caliber arrow in 6 selectable styles (`Sleek`, `Curved`, `Classic`, `Double`,
/// `Dashed`, `Elbow`) with optional user-dragged Bezier control point (`ctrl`) and soft drop shadow.
#[allow(clippy::too_many_arguments)]
pub fn draw_arrow_styled(
    pm: &mut PixmapMut<'_>,
    start: PointF,
    end: PointF,
    ctrl: Option<PointF>,
    color: Color,
    thickness: f32,
    style: ArrowStyle,
    shadow: bool,
) {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 4.0 {
        return;
    }

    // 1. Stepped 3-segment Z-Elbow connector (`──┐ │ └──→`) matching the toolbar glyph exactly
    if style == ArrowStyle::Elbow && dx.abs() >= 6.0 && dy.abs() >= 6.0 {
        let [p0, p1, p2, p3] = elbow_polyline(start, end, ctrl);
        let l1 = p0.dist(p1);
        let l2 = p1.dist(p2);
        let l3 = p2.dist(p3);

        let (tip_ux, tip_uy, tip_leg) = if l3 >= 4.0 {
            ((p3.x - p2.x) / l3, (p3.y - p2.y) / l3, l3)
        } else if l2 >= 4.0 {
            ((p2.x - p1.x) / l2, (p2.y - p1.y) / l2, l2)
        } else {
            (dx / len, dy / len, len)
        };
        let head_len = (thickness * 4.2).max(14.0).min(tip_leg.max(10.0) * 0.65);
        let head_w = head_len * 0.56;
        let shaft_end = PointF::new(
            p3.x - tip_ux * (head_len * 0.72),
            p3.y - tip_uy * (head_len * 0.72),
        );

        let mut shaft_pb = PathBuilder::new();
        shaft_pb.move_to(p0.x, p0.y);

        let f1 = if l1 >= 6.0 && l2 >= 6.0 {
            10.0f32.min(l1 * 0.40).min(l2 * 0.40)
        } else {
            0.0
        };
        let (u1x, u1y) = if l1 >= 1.0 {
            ((p1.x - p0.x) / l1, (p1.y - p0.y) / l1)
        } else {
            (0.0, 0.0)
        };
        let (u2x, u2y) = if l2 >= 1.0 {
            ((p2.x - p1.x) / l2, (p2.y - p1.y) / l2)
        } else {
            (0.0, 0.0)
        };
        if f1 >= 2.0 {
            shaft_pb.line_to(p1.x - u1x * f1, p1.y - u1y * f1);
            shaft_pb.quad_to(p1.x, p1.y, p1.x + u2x * f1, p1.y + u2y * f1);
        } else if l1 >= 1.0 {
            shaft_pb.line_to(p1.x, p1.y);
        }

        let rem3 = p2.dist(shaft_end);
        let f2 = if l2 >= 6.0 && rem3 >= 6.0 {
            10.0f32.min((l2 - f1).max(0.0) * 0.48).min(rem3 * 0.45)
        } else {
            0.0
        };
        if f2 >= 2.0 {
            let u3x = (shaft_end.x - p2.x) / rem3;
            let u3y = (shaft_end.y - p2.y) / rem3;
            shaft_pb.line_to(p2.x - u2x * f2, p2.y - u2y * f2);
            shaft_pb.quad_to(p2.x, p2.y, p2.x + u3x * f2, p2.y + u3y * f2);
        } else if l2 >= 1.0 {
            shaft_pb.line_to(p2.x, p2.y);
        }
        shaft_pb.line_to(shaft_end.x, shaft_end.y);

        if let (Some(shaft), Some(head)) = (
            shaft_pb.finish(),
            build_concave_head(p3, tip_ux, tip_uy, head_len, head_w),
        ) {
            let stroke = Stroke {
                width: thickness.max(2.6),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            if shadow {
                let mut sh = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                sh.set_color(Color::from_rgba8(0, 0, 0, 88));
                let sh_st = Stroke {
                    width: thickness + 3.4,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                let tf = Transform::from_translate(0.0, 2.8);
                pm.stroke_path(&shaft, &sh, &sh_st, tf, None);
                pm.fill_path(&head, &sh, FillRule::Winding, tf, None);
            }
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            pm.stroke_path(&shaft, &paint, &stroke, Transform::identity(), None);
            pm.fill_path(
                &head,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        return;
    }

    // 1b. Clean straight or curved Line (zero arrowhead — great for underlines, callouts, dividers)
    if style == ArrowStyle::Line {
        let mut pb = PathBuilder::new();
        pb.move_to(start.x, start.y);
        if let Some(c) = ctrl {
            pb.quad_to(c.x, c.y, end.x, end.y);
        } else {
            pb.line_to(end.x, end.y);
        }
        if let Some(path) = pb.finish() {
            if shadow {
                let mut sh = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                sh.set_color(Color::from_rgba8(0, 0, 0, 90));
                pm.stroke_path(
                    &path,
                    &sh,
                    &Stroke {
                        width: thickness + 3.0,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Stroke::default()
                    },
                    Transform::from_translate(0.0, 2.2),
                    None,
                );
            }
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            pm.stroke_path(
                &path,
                &paint,
                &Stroke {
                    width: thickness.max(2.6),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }
        return;
    }

    let eff_ctrl = match ctrl {
        Some(c) => Some(c),
        None if style == ArrowStyle::Curved => Some(default_arrow_ctrl(start, end)),
        None => None,
    };

    // 2. Double-headed (`←──→`) and Dashed (`- - →`) arrows (work straight OR curved!)
    if matches!(style, ArrowStyle::Double | ArrowStyle::Dashed) {
        let (end_ux, end_uy, start_ux, start_uy) = if let Some(c) = eff_ctrl {
            let edx = end.x - c.x;
            let edy = end.y - c.y;
            let el = (edx * edx + edy * edy).sqrt().max(1.0);
            let sdx = start.x - c.x;
            let sdy = start.y - c.y;
            let sl = (sdx * sdx + sdy * sdy).sqrt().max(1.0);
            (edx / el, edy / el, sdx / sl, sdy / sl)
        } else {
            (dx / len, dy / len, -dx / len, -dy / len)
        };

        let max_head = if style == ArrowStyle::Double {
            len * 0.36
        } else {
            len * 0.48
        };
        let head_len = (thickness * 4.2).max(14.0).min(max_head.max(4.0));
        let head_w = head_len * 0.56;

        let shaft_start = if style == ArrowStyle::Double {
            PointF::new(
                start.x - start_ux * (head_len * 0.72),
                start.y - start_uy * (head_len * 0.72),
            )
        } else {
            start
        };
        let shaft_end = PointF::new(
            end.x - end_ux * (head_len * 0.72),
            end.y - end_uy * (head_len * 0.72),
        );

        let mut shaft_pb = PathBuilder::new();
        shaft_pb.move_to(shaft_start.x, shaft_start.y);
        if let Some(c) = eff_ctrl {
            shaft_pb.quad_to(c.x, c.y, shaft_end.x, shaft_end.y);
        } else {
            shaft_pb.line_to(shaft_end.x, shaft_end.y);
        }

        let dash = if style == ArrowStyle::Dashed {
            StrokeDash::new(
                vec![(thickness * 2.8).max(8.0), (thickness * 2.1).max(6.0)],
                0.0,
            )
        } else {
            None
        };
        let stroke = Stroke {
            width: thickness.max(2.6),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            dash: dash.clone(),
            ..Stroke::default()
        };

        let head_end = build_concave_head(end, end_ux, end_uy, head_len, head_w);
        let head_start = if style == ArrowStyle::Double {
            build_concave_head(start, start_ux, start_uy, head_len, head_w)
        } else {
            None
        };

        if let Some(shaft) = shaft_pb.finish() {
            if shadow {
                let mut sh = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                sh.set_color(Color::from_rgba8(0, 0, 0, 86));
                let sh_st = Stroke {
                    width: thickness + 3.2,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    dash,
                    ..Stroke::default()
                };
                let tf = Transform::from_translate(0.0, 2.6);
                pm.stroke_path(&shaft, &sh, &sh_st, tf, None);
                if let Some(ref h) = head_end {
                    pm.fill_path(h, &sh, FillRule::Winding, tf, None);
                }
                if let Some(ref h) = head_start {
                    pm.fill_path(h, &sh, FillRule::Winding, tf, None);
                }
            }
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            pm.stroke_path(&shaft, &paint, &stroke, Transform::identity(), None);
            if let Some(ref h) = head_end {
                pm.fill_path(h, &paint, FillRule::Winding, Transform::identity(), None);
            }
            if let Some(ref h) = head_start {
                pm.fill_path(h, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        return;
    }

    if let Some(c) = eff_ctrl {
        let tdx = end.x - c.x;
        let tdy = end.y - c.y;
        let tlen = (tdx * tdx + tdy * tdy).sqrt().max(1.0);
        let tux = tdx / tlen;
        let tuy = tdy / tlen;
        let tpx = -tuy;
        let tpy = tux;

        let head_len = (thickness * 4.4).max(15.0).min(len * 0.48);
        let head_w = head_len * 0.56;
        let shaft_end = PointF::new(
            end.x - tux * (head_len * 0.72),
            end.y - tuy * (head_len * 0.72),
        );

        let mut shaft_pb = PathBuilder::new();
        shaft_pb.move_to(start.x, start.y);
        shaft_pb.quad_to(c.x, c.y, shaft_end.x, shaft_end.y);

        let mut head_pb = PathBuilder::new();
        head_pb.move_to(end.x, end.y);
        head_pb.line_to(
            end.x - tux * head_len + tpx * head_w,
            end.y - tuy * head_len + tpy * head_w,
        );
        head_pb.line_to(
            end.x - tux * (head_len * 0.76),
            end.y - tuy * (head_len * 0.76),
        );
        head_pb.line_to(
            end.x - tux * head_len - tpx * head_w,
            end.y - tuy * head_len - tpy * head_w,
        );
        head_pb.close();

        let stroke = Stroke {
            width: thickness.max(2.6),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };

        if let (Some(shaft), Some(head)) = (shaft_pb.finish(), head_pb.finish()) {
            if shadow {
                let mut sh = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                sh.set_color(Color::from_rgba8(0, 0, 0, 88));
                let sh_st = Stroke {
                    width: thickness + 3.4,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                let tf = Transform::from_translate(0.0, 2.8);
                pm.stroke_path(&shaft, &sh, &sh_st, tf, None);
                pm.fill_path(&head, &sh, FillRule::Winding, tf, None);
            }
            let mut paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            paint.set_color(color);
            pm.stroke_path(&shaft, &paint, &stroke, Transform::identity(), None);
            pm.fill_path(
                &head,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        return;
    }

    match style {
        ArrowStyle::Sleek | ArrowStyle::Curved | ArrowStyle::Elbow => {
            let ux = dx / len;
            let uy = dy / len;
            let px = -uy;
            let py = ux;

            let head_len = (thickness * 4.4).max(15.0).min(len * 0.48);
            let head_w = head_len * 0.56;
            let notch_len = head_len * 0.78;
            let tail_r = (thickness * 0.28).max(1.4);
            let neck_r = (thickness * 0.68).max(2.2);

            let wing_x = end.x - ux * head_len;
            let wing_y = end.y - uy * head_len;
            let neck_x = end.x - ux * notch_len;
            let neck_y = end.y - uy * notch_len;

            // Sleek CleanShot-style concave-chevron tapered arrow with rounded tail cap
            let mut pb = PathBuilder::new();
            pb.move_to(start.x + px * tail_r, start.y + py * tail_r);
            pb.line_to(neck_x + px * neck_r, neck_y + py * neck_r);
            pb.line_to(wing_x + px * head_w, wing_y + py * head_w);
            pb.line_to(end.x, end.y);
            pb.line_to(wing_x - px * head_w, wing_y - py * head_w);
            pb.line_to(neck_x - px * neck_r, neck_y - py * neck_r);
            pb.line_to(start.x - px * tail_r, start.y - py * tail_r);
            pb.quad_to(
                start.x - ux * tail_r * 1.35,
                start.y - uy * tail_r * 1.35,
                start.x + px * tail_r,
                start.y + py * tail_r,
            );
            pb.close();

            if let Some(path) = pb.finish() {
                if shadow {
                    for (oy, sw, alpha) in [(3.5, 4.5, 48u8), (1.8, 2.2, 82u8)] {
                        let mut sh = Paint {
                            anti_alias: true,
                            ..Paint::default()
                        };
                        sh.set_color(Color::from_rgba8(0, 0, 0, alpha));
                        pm.fill_path(
                            &path,
                            &sh,
                            FillRule::Winding,
                            Transform::from_translate(0.0, oy),
                            None,
                        );
                        pm.stroke_path(
                            &path,
                            &sh,
                            &Stroke {
                                width: sw,
                                line_join: LineJoin::Round,
                                line_cap: LineCap::Round,
                                ..Stroke::default()
                            },
                            Transform::from_translate(0.0, oy * 0.5),
                            None,
                        );
                    }
                }
                let mut fill = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                fill.set_color(color);
                pm.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
            }
        }
        ArrowStyle::Line | ArrowStyle::Double | ArrowStyle::Dashed => {}
    }
}

fn draw_annotation(pm: &mut Pixmap, ann: &Annotation, shadow: bool) {
    match ann {
        Annotation::Blur { .. } => {
            // Applied directly to source pixels prior to vector pass.
        }
        Annotation::Highlight { rect, color } => {
            let r = rect.clamp(pm.width(), pm.height());
            if r.is_empty() {
                return;
            }
            if let Some(path) =
                rounded_rect_path(r.x as f32, r.y as f32, r.w as f32, r.h as f32, 6.0)
            {
                let mut fill = Paint::default();
                fill.set_color(Color::from_rgba8(color.r, color.g, color.b, 118));
                fill.anti_alias = true;
                pm.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);

                let mut rim = Paint::default();
                rim.set_color(Color::from_rgba8(color.r, color.g, color.b, 195));
                rim.anti_alias = true;
                pm.stroke_path(
                    &path,
                    &rim,
                    &Stroke {
                        width: 1.5,
                        ..Stroke::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
        }
        Annotation::Pen {
            points,
            color,
            thickness,
        } => {
            if points.len() < 2 {
                return;
            }
            let smooth = smooth_polyline(points, 2);
            let mut pb = PathBuilder::new();
            pb.move_to(smooth[0].x, smooth[0].y);
            for p in &smooth[1..] {
                pb.line_to(p.x, p.y);
            }
            if let Some(path) = pb.finish() {
                if shadow {
                    let mut halo = Paint {
                        anti_alias: true,
                        ..Paint::default()
                    };
                    halo.set_color(Color::from_rgba8(0, 0, 0, 95));
                    pm.stroke_path(
                        &path,
                        &halo,
                        &Stroke {
                            width: thickness + 3.2,
                            line_cap: LineCap::Round,
                            line_join: LineJoin::Round,
                            ..Stroke::default()
                        },
                        Transform::from_translate(0.0, 2.2),
                        None,
                    );
                }

                let mut paint = Paint {
                    anti_alias: true,
                    ..Paint::default()
                };
                paint.set_color(to_skia_color(*color));
                pm.stroke_path(
                    &path,
                    &paint,
                    &Stroke {
                        width: *thickness,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Stroke::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
        }
        Annotation::Rect {
            rect,
            color,
            thickness,
            style,
        } => {
            let r = rect.clamp(pm.width(), pm.height());
            if r.is_empty() {
                return;
            }
            let mut pm_mut = pm.as_mut();
            draw_shape_styled(
                &mut pm_mut,
                r.x as f32,
                r.y as f32,
                r.w as f32,
                r.h as f32,
                10.0,
                *color,
                *thickness,
                *style,
                shadow,
            );
        }
        Annotation::Cloud {
            rect,
            color,
            thickness,
            arc_size,
        } => {
            let r = rect.clamp(pm.width(), pm.height());
            if r.is_empty() {
                return;
            }
            let mut pm_mut = pm.as_mut();
            draw_cloud_styled(
                &mut pm_mut,
                r.x as f32,
                r.y as f32,
                r.w as f32,
                r.h as f32,
                arc_size.arc_px(),
                to_skia_color(*color),
                *thickness,
                shadow,
            );
        }
        Annotation::CloudFreehand {
            points,
            color,
            thickness,
            arc_size,
        } => {
            if points.len() < 3 {
                return;
            }
            let mut pm_mut = pm.as_mut();
            draw_freehand_cloud_styled(
                &mut pm_mut,
                points,
                arc_size.arc_px(),
                to_skia_color(*color),
                *thickness,
                shadow,
            );
        }
        Annotation::Arrow {
            start,
            end,
            ctrl,
            color,
            thickness,
            style,
        } => {
            let mut pm_mut = pm.as_mut();
            draw_arrow_styled(
                &mut pm_mut,
                *start,
                *end,
                *ctrl,
                to_skia_color(*color),
                *thickness,
                *style,
                shadow,
            );
        }
        Annotation::Step {
            pos,
            number,
            color,
            radius,
        } => {
            if let Some(circle) = PathBuilder::from_circle(pos.x, pos.y, *radius) {
                if shadow
                    && let Some(sh) = PathBuilder::from_circle(pos.x, pos.y + 3.0, *radius + 1.8)
                {
                    let mut sp = Paint::default();
                    sp.set_color(Color::from_rgba8(0, 0, 0, 115));
                    sp.anti_alias = true;
                    pm.fill_path(&sh, &sp, FillRule::Winding, Transform::identity(), None);
                }

                let mut fill = Paint::default();
                fill.set_color(to_skia_color(*color));
                fill.anti_alias = true;
                pm.fill_path(
                    &circle,
                    &fill,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );

                let mut rim = Paint::default();
                rim.set_color(Color::from_rgba8(255, 255, 255, 200));
                rim.anti_alias = true;
                let stroke = Stroke {
                    width: 2.0,
                    ..Stroke::default()
                };
                pm.stroke_path(&circle, &rim, &stroke, Transform::identity(), None);

                let fg = if color.is_bright() {
                    Color::from_rgba8(13, 14, 16, 255)
                } else {
                    Color::from_rgba8(250, 250, 252, 255)
                };
                draw_number(pm, pos.x, pos.y, *number, radius * 1.05, fg);
            }
        }
        Annotation::Text {
            pos,
            color,
            font_px,
            style,
            pill_w,
            pill_h,
            pill_rgba,
            ..
        } => {
            if *pill_w == 0
                || *pill_h == 0
                || pill_rgba.len() != (*pill_w as usize * *pill_h as usize * 4)
            {
                return;
            }
            let rad = ((*font_px as f32) * 0.42).clamp(8.0, 14.0);
            match style {
                TextNoteStyle::Glass => {
                    draw_frosted_glass_backdrop(
                        pm,
                        pos.x.round() as i32,
                        pos.y.round() as i32,
                        *pill_w as i32,
                        *pill_h as i32,
                        rad,
                        *color,
                        shadow,
                    );
                }
                TextNoteStyle::Solid => {
                    if shadow
                        && let Some(sh_path) = rounded_rect_path(
                            pos.x,
                            pos.y + 4.0,
                            *pill_w as f32,
                            *pill_h as f32,
                            rad,
                        )
                    {
                        let mut sp = Paint {
                            anti_alias: true,
                            ..Paint::default()
                        };
                        sp.set_color(Color::from_rgba8(0, 0, 0, 105));
                        pm.fill_path(
                            &sh_path,
                            &sp,
                            FillRule::Winding,
                            Transform::identity(),
                            None,
                        );
                    }
                    if let Some(card) =
                        rounded_rect_path(pos.x, pos.y, *pill_w as f32, *pill_h as f32, rad)
                    {
                        let mut p = Paint {
                            anti_alias: true,
                            ..Paint::default()
                        };
                        p.set_color(Color::from_rgba8(18, 20, 25, 246));
                        pm.fill_path(&card, &p, FillRule::Winding, Transform::identity(), None);
                        p.set_color(Color::from_rgba8(255, 255, 255, 40));
                        pm.stroke_path(
                            &card,
                            &p,
                            &Stroke {
                                width: 1.2,
                                ..Stroke::default()
                            },
                            Transform::identity(),
                            None,
                        );
                    }
                    let bar_w = ((*pill_h as f32) * 0.09).clamp(3.0, 5.0);
                    let bar_m = ((*pill_h as f32) * 0.22).clamp(6.0, 12.0);
                    if let Some(bar) = rounded_rect_path(
                        pos.x + bar_w * 1.3,
                        pos.y + bar_m,
                        bar_w,
                        (*pill_h as f32 - bar_m * 2.0).max(8.0),
                        bar_w * 0.5,
                    ) {
                        let mut ap = Paint {
                            anti_alias: true,
                            ..Paint::default()
                        };
                        ap.set_color(to_skia_color(*color));
                        pm.fill_path(&bar, &ap, FillRule::Winding, Transform::identity(), None);
                    }
                }
                TextNoteStyle::Plain => {}
            }
            let pill_img = ImageBuf::from_rgba(*pill_w, *pill_h, pill_rgba.clone());
            let pill_pm = image_to_pixmap(&pill_img);
            pm.draw_pixmap(
                pos.x.round() as i32,
                pos.y.round() as i32,
                pill_pm.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
}

/// Render the annotated source image (redactions + vector annotations), without outer beautify backdrop.
pub fn render_annotated(doc: &Document, preview: Option<&Annotation>) -> ImageBuf {
    let mut base = doc.source.clone();

    // Pass 1: Irreversible pixelation redactions
    for ann in &doc.annotations {
        if let Annotation::Blur { rect, block_size } = ann {
            apply_pixelate_redact(&mut base, *rect, *block_size);
        }
    }
    if let Some(Annotation::Blur { rect, block_size }) = preview {
        apply_pixelate_redact(&mut base, *rect, *block_size);
    }

    // Pass 2: Crisp anti-aliased vector annotations
    let mut pm = image_to_pixmap(&base);
    for ann in &doc.annotations {
        draw_annotation(&mut pm, ann, doc.annotation_shadow);
    }
    if let Some(ann) = preview {
        draw_annotation(&mut pm, ann, doc.annotation_shadow);
    }
    pixmap_to_image(&pm)
}

fn fill_backdrop(pm: &mut Pixmap, preset: BackdropPreset) {
    let w = pm.width() as f32;
    let h = pm.height() as f32;
    let rect = Rect::from_xywh(0.0, 0.0, w, h).unwrap();

    let (c0, c1, c2, accent) = match preset {
        BackdropPreset::QuietGraphite => (
            Color::from_rgba8(28, 31, 38, 255),
            Color::from_rgba8(16, 18, 22, 255),
            Color::from_rgba8(11, 12, 15, 255),
            Color::from_rgba8(255, 255, 255, 22),
        ),
        BackdropPreset::ObsidianLime => (
            Color::from_rgba8(24, 29, 20, 255),
            Color::from_rgba8(14, 16, 15, 255),
            Color::from_rgba8(10, 11, 12, 255),
            Color::from_rgba8(212, 245, 74, 48),
        ),
        BackdropPreset::MidnightSlate => (
            Color::from_rgba8(28, 46, 76, 255),
            Color::from_rgba8(15, 24, 40, 255),
            Color::from_rgba8(10, 14, 24, 255),
            Color::from_rgba8(96, 165, 250, 42),
        ),
        BackdropPreset::ChampagneWarm => (
            Color::from_rgba8(54, 44, 34, 255),
            Color::from_rgba8(26, 22, 19, 255),
            Color::from_rgba8(14, 12, 11, 255),
            Color::from_rgba8(212, 184, 134, 52),
        ),
        BackdropPreset::ArcticFrost => (
            Color::from_rgba8(232, 237, 245, 255),
            Color::from_rgba8(208, 217, 230, 255),
            Color::from_rgba8(186, 198, 215, 255),
            Color::from_rgba8(255, 255, 255, 110),
        ),
        BackdropPreset::None => return,
    };

    if let Some(grad) = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w, h),
        vec![
            GradientStop::new(0.0, c0),
            GradientStop::new(0.55, c1),
            GradientStop::new(1.0, c2),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut paint = Paint {
            shader: grad,
            ..Paint::default()
        };
        paint.anti_alias = true;
        pm.fill_rect(rect, &paint, Transform::identity(), None);
    }

    // Soft studio radial highlight from upper-left
    if let Some(rad) = RadialGradient::new(
        Point::from_xy(w * 0.22, h * 0.16),
        Point::from_xy(w * 0.22, h * 0.16),
        w.max(h) * 0.72,
        vec![
            GradientStop::new(0.0, accent),
            GradientStop::new(1.0, Color::from_rgba8(0, 0, 0, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let paint = Paint {
            shader: rad,
            ..Paint::default()
        };
        pm.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

/// Draw a layered soft shadow beneath the rounded screenshot card (fast & smooth).
fn draw_soft_shadow(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, radius: f32, blur: u32) {
    let steps = 8u32;
    let max_spread = blur.max(8) as f32;
    for i in (0..steps).rev() {
        let t = (i + 1) as f32 / steps as f32;
        let spread = max_spread * t;
        let oy = 6.0 + max_spread * 0.45 * t;
        let alpha = ((1.0 - t * 0.82) * 34.0).round() as u8;
        if let Some(path) = rounded_rect_path(
            x - spread * 0.6,
            y + oy - spread * 0.4,
            w + spread * 1.2,
            h + spread * 0.9,
            radius + spread * 0.5,
        ) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(0, 0, 0, alpha));
            paint.anti_alias = true;
            pm.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

/// Cached Studio Beautifier backdrop + 8-pass soft shadow + rounded card clip mask.
/// Recomputing only on preset/padding/aspect change makes committing annotations 5-8x faster on 4K.
pub struct BackdropCache {
    pub src_w: u32,
    pub src_h: u32,
    pub cfg: BeautifyConfig,
    pub out_w: u32,
    pub out_h: u32,
    pub ox: u32,
    pub oy: u32,
    backdrop: Pixmap,
    mask: Mask,
    clip_path: Option<Path>,
}

impl BackdropCache {
    pub fn build(src_w: u32, src_h: u32, cfg: BeautifyConfig) -> Self {
        let (out_w, out_h, ox, oy) = cfg.compute_layout(src_w, src_h);
        let mut backdrop = Pixmap::new(out_w.max(1), out_h.max(1)).expect("valid final pixmap");
        fill_backdrop(&mut backdrop, cfg.preset);
        draw_soft_shadow(
            &mut backdrop,
            ox as f32,
            oy as f32,
            src_w as f32,
            src_h as f32,
            cfg.radius,
            cfg.shadow_blur,
        );
        let mut mask = Mask::new(out_w.max(1), out_h.max(1)).expect("valid clip mask");
        let clip_path =
            rounded_rect_path(ox as f32, oy as f32, src_w as f32, src_h as f32, cfg.radius);
        if let Some(ref cp) = clip_path {
            mask.fill_path(cp, FillRule::Winding, true, Transform::identity());
        }
        Self {
            src_w,
            src_h,
            cfg,
            out_w,
            out_h,
            ox,
            oy,
            backdrop,
            mask,
            clip_path,
        }
    }

    pub fn matches(&self, src_w: u32, src_h: u32, cfg: BeautifyConfig) -> bool {
        self.src_w == src_w && self.src_h == src_h && self.cfg == cfg
    }

    pub fn composite(&self, annotated: &ImageBuf) -> ImageBuf {
        let mut canvas = self.backdrop.clone();
        let card_pm = image_to_pixmap(annotated);
        if let Some(ref clip_path) = self.clip_path {
            canvas.draw_pixmap(
                self.ox as i32,
                self.oy as i32,
                card_pm.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                Some(&self.mask),
            );
            if self.cfg.rim_light {
                let mut rim = Paint::default();
                rim.set_color(Color::from_rgba8(255, 255, 255, 42));
                rim.anti_alias = true;
                let stroke = Stroke {
                    width: 1.4,
                    ..Stroke::default()
                };
                canvas.stroke_path(clip_path, &rim, &stroke, Transform::identity(), None);
            }
        }
        pixmap_to_image(&canvas)
    }
}

/// Fast render reusing an existing BackdropCache (avoids recomputing 8-pass shadow on every stroke).
pub fn render_final_cached(doc: &Document, cache: &mut Option<BackdropCache>) -> ImageBuf {
    let annotated = render_annotated(doc, None);
    if !doc.beautify.enabled || doc.beautify.preset == BackdropPreset::None {
        return annotated;
    }
    let needs_rebuild = match cache {
        Some(c) => !c.matches(annotated.width, annotated.height, doc.beautify),
        None => true,
    };
    if needs_rebuild {
        *cache = Some(BackdropCache::build(
            annotated.width,
            annotated.height,
            doc.beautify,
        ));
    }
    cache.as_ref().unwrap().composite(&annotated)
}

/// Render final export image (with optional Studio Beautify backdrop, aspect ratio, rounded corners, shadow & rim).
pub fn render_final(doc: &Document, preview: Option<&Annotation>) -> ImageBuf {
    let annotated = render_annotated(doc, preview);
    if !doc.beautify.enabled || doc.beautify.preset == BackdropPreset::None {
        return annotated;
    }
    let cache = BackdropCache::build(annotated.width, annotated.height, doc.beautify);
    cache.composite(&annotated)
}

pub fn save_png(img: &ImageBuf, path: &FsPath) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = File::create(path).map_err(|e| e.to_string())?;
    let w = BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, img.width, img.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(&img.data)
        .map_err(|e| e.to_string())
}

pub fn load_png(path: &FsPath) -> Result<ImageBuf, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in raw.as_chunks::<2>().0 {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => return Err(format!("Unsupported PNG color type: {other:?}")),
    };
    Ok(ImageBuf::from_rgba(info.width, info.height, rgba))
}

/// Synthesize a realistic Quiet Graphite dashboard mockup + annotations for `--demo` & visual CI checks.
pub fn make_demo_document() -> Document {
    let (w, h) = (960u32, 560u32);
    let mut pm = Pixmap::new(w, h).unwrap();
    pm.fill(Color::from_rgba8(14, 16, 20, 255));

    // Top bar inside mock app
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(22, 25, 31, 255));
    pm.fill_rect(
        Rect::from_xywh(0.0, 0.0, w as f32, 54.0).unwrap(),
        &p,
        Transform::identity(),
        None,
    );

    // Window dots
    for (i, col) in [
        Color::from_rgba8(255, 95, 86, 255),
        Color::from_rgba8(255, 189, 46, 255),
        Color::from_rgba8(39, 201, 63, 255),
    ]
    .iter()
    .enumerate()
    {
        if let Some(c) = PathBuilder::from_circle(28.0 + i as f32 * 22.0, 27.0, 6.0) {
            p.set_color(*col);
            p.anti_alias = true;
            pm.fill_path(&c, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Three KPI cards
    for i in 0..3 {
        let x = 36.0 + i as f32 * 304.0;
        if let Some(card) = rounded_rect_path(x, 86.0, 280.0, 128.0, 12.0) {
            p.set_color(Color::from_rgba8(24, 27, 34, 255));
            pm.fill_path(&card, &p, FillRule::Winding, Transform::identity(), None);
            let mut st = Paint::default();
            st.set_color(Color::from_rgba8(255, 255, 255, 20));
            pm.stroke_path(
                &card,
                &st,
                &Stroke {
                    width: 1.0,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
        }
        // Metric bar
        if let Some(bar) = rounded_rect_path(x + 22.0, 168.0, 180.0 - i as f32 * 30.0, 10.0, 5.0) {
            p.set_color(if i == 1 {
                Color::from_rgba8(212, 245, 74, 255)
            } else {
                Color::from_rgba8(110, 120, 138, 255)
            });
            pm.fill_path(&bar, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Secret credential strip to demonstrate privacy redaction
    if let Some(row) = rounded_rect_path(36.0, 248.0, 888.0, 272.0, 14.0) {
        p.set_color(Color::from_rgba8(20, 22, 28, 255));
        pm.fill_path(&row, &p, FillRule::Winding, Transform::identity(), None);
    }
    for r in 0..4 {
        let ry = 282.0 + r as f32 * 56.0;
        if let Some(line) =
            rounded_rect_path(64.0, ry, 240.0 + (r as f32 * 37.0) % 160.0, 14.0, 7.0)
        {
            p.set_color(if r == 2 {
                Color::from_rgba8(255, 91, 61, 220)
            } else {
                Color::from_rgba8(74, 80, 92, 255)
            });
            pm.fill_path(&line, &p, FillRule::Winding, Transform::identity(), None);
        }
        // Sensitive token blocks on right
        if let Some(secret) = rounded_rect_path(580.0, ry - 4.0, 310.0, 22.0, 6.0) {
            p.set_color(Color::from_rgba8(230, 234, 242, 255));
            pm.fill_path(&secret, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    let mut doc = Document::new(pixmap_to_image(&pm));
    doc.beautify.enabled = true;
    doc.beautify.preset = BackdropPreset::QuietGraphite;
    doc.beautify.padding = 64;

    // 1. Privacy pixelate redaction over sensitive column
    doc.push(Annotation::Blur {
        rect: RectI {
            x: 572,
            y: 270,
            w: 326,
            h: 196,
        },
        block_size: 14,
    });
    // 2. Revision Cloud callout around middle KPI card
    doc.push(Annotation::Cloud {
        rect: RectI {
            x: 334,
            y: 80,
            w: 292,
            h: 140,
        },
        color: Rgba::LIME,
        thickness: 3.4,
        arc_size: CloudArcSize::Medium,
    });
    // 3. CleanShot Curved arrow pointing to alert row
    doc.push(Annotation::Arrow {
        start: PointF::new(470.0, 480.0),
        end: PointF::new(340.0, 405.0),
        ctrl: None,
        color: Rgba::CORAL,
        thickness: 5.2,
        style: ArrowStyle::Curved,
    });
    // 3b. Orthogonal Elbow arrow linking KPI 1 -> KPI 2
    doc.push(Annotation::Arrow {
        start: PointF::new(176.0, 224.0),
        end: PointF::new(324.0, 152.0),
        ctrl: None,
        color: Rgba::CYAN,
        thickness: 4.0,
        style: ArrowStyle::Elbow,
    });
    // 4. Numbered step badges
    doc.push(Annotation::Step {
        pos: PointF::new(334.0, 80.0),
        number: 1,
        color: Rgba::LIME,
        radius: 19.0,
    });
    doc.push(Annotation::Step {
        pos: PointF::new(470.0, 480.0),
        number: 2,
        color: Rgba::CORAL,
        radius: 19.0,
    });

    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_and_step_numbering() {
        let mut doc = Document::new(ImageBuf::new_solid(200, 120, Rgba::new(20, 22, 26, 255)));
        assert_eq!(doc.next_step_number(), 1);
        doc.push(Annotation::Step {
            pos: PointF::new(40.0, 40.0),
            number: 1,
            color: Rgba::LIME,
            radius: 16.0,
        });
        assert_eq!(doc.next_step_number(), 2);
        assert!(doc.undo());
        assert_eq!(doc.next_step_number(), 1);
        assert!(doc.redo());
        assert_eq!(doc.next_step_number(), 2);
    }

    #[test]
    fn pixelate_redaction_flattens_secret_region() {
        let mut img = ImageBuf::new_solid(64, 64, Rgba::new(10, 10, 10, 255));
        // Put high-contrast stripe inside region
        for y in 16..32 {
            for x in 16..24 {
                let o = (y * 64 + x) * 4;
                img.data[o..o + 4].copy_from_slice(&[250, 250, 250, 255]);
            }
        }
        apply_pixelate_redact(
            &mut img,
            RectI {
                x: 16,
                y: 16,
                w: 16,
                h: 16,
            },
            16,
        );
        let p_left = img.data[(16 * 64 + 16) * 4];
        let p_right = img.data[(16 * 64 + 31) * 4];
        assert_eq!(p_left, p_right, "one block is one flat colour");
        assert_eq!(img.data[(16 * 64 + 15) * 4], 10, "outside stays untouched");
    }

    #[test]
    fn mosaic_does_not_depend_on_which_glyphs_were_hidden() {
        // Same amount of ink in a different arrangement must give the same mosaic.
        let rect = RectI {
            x: 0,
            y: 0,
            w: 64,
            h: 32,
        };
        let secret = |phase: usize| {
            let mut img = ImageBuf::new_solid(64, 32, Rgba::new(12, 14, 18, 255));
            for y in 8..24 {
                for x in (0..64).filter(|x| (x + phase) % 16 < 4) {
                    let o = (y * 64 + x) * 4;
                    img.data[o..o + 3].copy_from_slice(&[250, 160, 160]);
                }
            }
            apply_pixelate_redact(&mut img, rect, 16);
            img.data
        };
        assert_eq!(secret(0), secret(7));
    }

    #[test]
    fn undo_after_in_place_resize_keeps_the_mosaic_on_the_secret() {
        let bg = Rgba::new(0, 0, 0, 255);
        let mut doc = Document::new(ImageBuf::new_solid(400, 200, bg));
        let blur = |x: i32| Annotation::Blur {
            rect: RectI {
                x,
                y: 50,
                w: 90,
                h: 20,
            },
            block_size: 14,
        };
        doc.push(blur(70));
        doc.push(blur(200));
        // Left edge dragged 80 px outwards.
        doc.rebase(ImageBuf::new_solid(480, 200, bg), 80.0, 0.0);
        let x_of = |d: &Document, i: usize| match &d.annotations[i] {
            Annotation::Blur { rect, .. } => rect.x,
            _ => unreachable!(),
        };
        assert_eq!(x_of(&doc, 0), 150);
        assert!(doc.undo());
        assert_eq!(x_of(&doc, 0), 150);
        assert!(doc.redo());
        assert_eq!((x_of(&doc, 0), x_of(&doc, 1)), (150, 280));
    }

    #[test]
    fn beautify_adds_exact_padding_and_renders_cleanly() {
        let doc = make_demo_document();
        let out = render_final(&doc, None);
        assert_eq!(out.width, doc.source.width + doc.beautify.padding * 2);
        assert_eq!(out.height, doc.source.height + doc.beautify.padding * 2);
        assert_eq!(out.data.len(), (out.width * out.height * 4) as usize);
    }

    #[test]
    fn aspect_presets_expand_canvas_and_center_card() {
        use crate::model::{AspectPreset, BeautifyConfig};

        let mut cfg = BeautifyConfig {
            enabled: true,
            aspect: AspectPreset::Wide16x9,
            padding: 40,
            ..BeautifyConfig::default()
        };
        let (w, h, ox, oy) = cfg.compute_layout(600, 600);
        assert_eq!(h, 680);
        assert!((w as f32 / h as f32 - 16.0 / 9.0).abs() < 0.02);
        assert_eq!(ox, (w - 600) / 2);
        assert_eq!(oy, (h - 600) / 2);

        cfg.aspect = AspectPreset::Square1x1;
        let (sw, sh, _, _) = cfg.compute_layout(800, 400);
        assert_eq!(sw, sh);
        assert_eq!(sw, 880);
    }

    #[test]
    fn text_annotation_composites_onto_canvas() {
        let mut doc = Document::new(ImageBuf::new_solid(120, 80, Rgba::new(10, 10, 10, 255)));
        doc.beautify.enabled = false;
        let pill = ImageBuf::new_solid(24, 12, Rgba::LIME);
        doc.push(Annotation::Text {
            pos: PointF::new(10.0, 10.0),
            text: "Note".to_string(),
            color: Rgba::LIME,
            font_px: 20,
            style: TextNoteStyle::Glass,
            pill_w: pill.width,
            pill_h: pill.height,
            pill_rgba: pill.data,
        });
        let out = render_final(&doc, None);
        let off = (15 * out.width as usize + 15) * 4;
        assert_eq!(
            &out.data[off..off + 3],
            &[Rgba::LIME.r, Rgba::LIME.g, Rgba::LIME.b]
        );
    }

    #[test]
    fn short_and_zero_length_arrows_never_panic() {
        let mut doc = Document::new(ImageBuf::new_solid(200, 120, Rgba::new(20, 22, 26, 255)));
        doc.beautify.enabled = false;
        for style in ArrowStyle::ALL {
            for dx in [0.0f32, 1.0, 4.1, 8.0, 15.0, 30.0, 120.0] {
                doc.push(Annotation::Arrow {
                    start: PointF::new(20.0, 40.0),
                    end: PointF::new(20.0 + dx, 40.0 + dx * 0.2),
                    ctrl: None,
                    color: Rgba::CORAL,
                    thickness: 6.0,
                    style,
                });
            }
        }
        let out = render_final(&doc, None);
        assert_eq!(out.width, 200);
        assert_eq!(out.height, 120);
    }

    #[test]
    fn revision_cloud_renders_and_resizes_cleanly() {
        use crate::model::HandleKind;

        let mut doc = Document::new(ImageBuf::new_solid(240, 180, Rgba::new(14, 16, 20, 255)));
        doc.beautify.enabled = false;
        let mut cloud = Annotation::Cloud {
            rect: RectI {
                x: 40,
                y: 40,
                w: 140,
                h: 80,
            },
            color: Rgba::CORAL,
            thickness: 3.5,
            arc_size: CloudArcSize::Medium,
        };
        let (_, segs) = build_cloud_scallops(40.0, 40.0, 140.0, 80.0, 34.0);
        assert!(segs.len() >= 10);
        cloud.drag_handle(HandleKind::RectBR, PointF::new(200.0, 150.0), false);
        assert_eq!(cloud.bounds(), (40.0, 40.0, 160.0, 110.0));
        doc.push(cloud);
        let out = render_final(&doc, None);
        assert_eq!(out.width, 240);
        assert_eq!(out.height, 180);
    }

    #[test]
    fn elbow_arrow_steps_cleanly_and_mid_handle_slides_on_path() {
        use crate::model::{HandleKind, elbow_mid_handle};

        let mut elbow = Annotation::Arrow {
            start: PointF::new(20.0, 30.0),
            end: PointF::new(220.0, 130.0),
            ctrl: None,
            color: Rgba::CYAN,
            thickness: 4.0,
            style: ArrowStyle::Elbow,
        };
        let mid = elbow_mid_handle(PointF::new(20.0, 30.0), PointF::new(220.0, 130.0), None);
        assert!((mid.x - 120.0).abs() < 0.5 && (mid.y - 80.0).abs() < 0.5);
        assert!(elbow.hit_test(mid, 14.0));
        assert_eq!(elbow.hit_test_handle(mid, 12.0), Some(HandleKind::ArrowMid));

        elbow.drag_handle(HandleKind::ArrowMid, PointF::new(170.0, 80.0), false);
        assert!(elbow.hit_test(PointF::new(170.0, 60.0), 14.0));
    }

    #[test]
    fn freehand_cloud_outward_scallops_work_both_directions() {
        let cw_pts = vec![
            PointF::new(40.0, 40.0),
            PointF::new(160.0, 40.0),
            PointF::new(160.0, 120.0),
            PointF::new(40.0, 120.0),
        ];
        let mut ccw_pts = cw_pts.clone();
        ccw_pts.reverse();

        let (_, segs_cw) = build_freehand_cloud_scallops(&cw_pts, 32.0, true);
        let (_, segs_ccw) = build_freehand_cloud_scallops(&ccw_pts, 32.0, true);
        assert!(segs_cw.len() >= 10);
        assert!(segs_ccw.len() >= 10);
        // Both clockwise and counter-clockwise loops must bulge OUTWARD (outside [40..160, 40..120])
        assert!(segs_cw.iter().any(|(c1, _, _)| c1.y < 35.0));
        assert!(segs_ccw.iter().any(|(c1, _, _)| c1.y < 35.0));

        let mut doc = Document::new(ImageBuf::new_solid(240, 180, Rgba::new(14, 16, 20, 255)));
        doc.beautify.enabled = false;
        doc.push(Annotation::CloudFreehand {
            points: ccw_pts,
            color: Rgba::CORAL,
            thickness: 3.5,
            arc_size: CloudArcSize::Medium,
        });
        let out = render_final(&doc, None);
        assert_eq!(out.width, 240);
    }

    #[test]
    fn four_shapes_and_document_crop_with_undo_work() {
        let mut doc = Document::new(ImageBuf::new_solid(300, 200, Rgba::new(14, 16, 20, 255)));
        doc.beautify.enabled = false;
        for (i, style) in ShapeStyle::ALL.iter().enumerate() {
            doc.push(Annotation::Rect {
                rect: RectI {
                    x: 20 + i as i32 * 55,
                    y: 40,
                    w: 44,
                    h: 44,
                },
                color: Rgba::LIME,
                thickness: 3.0,
                style: *style,
            });
        }
        let before = render_final(&doc, None);
        assert_eq!((before.width, before.height), (300, 200));

        assert!(doc.crop(RectI {
            x: 10,
            y: 20,
            w: 180,
            h: 120
        }));
        assert_eq!((doc.source.width, doc.source.height), (180, 120));
        assert!(doc.undo());
        assert_eq!((doc.source.width, doc.source.height), (300, 200));
        assert!(doc.redo());
        assert_eq!((doc.source.width, doc.source.height), (180, 120));
    }

    #[test]
    fn dragging_arrow_midpoint_bends_curve_and_handles_work() {
        use crate::model::{HandleKind, quad_bezier};

        let mut arrow = Annotation::Arrow {
            start: PointF::new(20.0, 50.0),
            end: PointF::new(180.0, 50.0),
            ctrl: None,
            color: Rgba::CORAL,
            thickness: 5.0,
            style: ArrowStyle::Sleek,
        };
        let mid_before = Annotation::arrow_mid_point(
            PointF::new(20.0, 50.0),
            PointF::new(180.0, 50.0),
            None,
            ArrowStyle::Sleek,
        );
        assert_eq!(
            arrow.hit_test_handle(mid_before, 12.0),
            Some(HandleKind::ArrowMid)
        );

        arrow.drag_handle(HandleKind::ArrowMid, PointF::new(100.0, 10.0), false);
        if let Annotation::Arrow {
            start, end, ctrl, ..
        } = &arrow
        {
            let c = ctrl.expect("ctrl set after midpoint drag");
            let mid_after = quad_bezier(*start, c, *end, 0.5);
            assert!((mid_after.y - 10.0).abs() < 0.5);
        }
    }

    #[test]
    fn shift_snapping_and_chaikin_smoothing_work() {
        use crate::model::{smooth_polyline, snap_angle_45, snap_square};

        let s = snap_angle_45(PointF::new(0.0, 0.0), PointF::new(100.0, 12.0));
        assert!(s.y.abs() < 0.01 && s.x > 99.0);

        let sq = snap_square(PointF::new(10.0, 10.0), PointF::new(90.0, 45.0));
        assert!(((sq.x - 10.0).abs() - (sq.y - 10.0).abs()).abs() < 0.01);

        let raw = vec![
            PointF::new(0.0, 0.0),
            PointF::new(20.0, 15.0),
            PointF::new(40.0, 2.0),
            PointF::new(60.0, 20.0),
        ];
        let sm = smooth_polyline(&raw, 2);
        assert!(sm.len() > raw.len());
        assert_eq!(sm.first(), raw.first());
        assert_eq!(sm.last(), raw.last());
    }
}
