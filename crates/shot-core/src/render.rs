//! Pure-Rust high-DPI rendering engine for Dahodo Shot.
//! Handles privacy pixelation, anti-aliased vector annotations, and studio backdrop beautification.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path as FsPath;

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, PixmapMut, Point, RadialGradient, Rect, SpreadMode, Stroke, StrokeDash,
    Transform,
};

use crate::glyphs::draw_number;
use crate::model::{
    Annotation, ArrowStyle, BackdropPreset, BeautifyConfig, CloudArcSize, Document, Edge, ImageBuf,
    PointF, RectI, Rgba, ShapeStyle, TextNoteStyle, default_arrow_ctrl, elbow_polyline,
    points_bounds, rect_center, rect_corners_rotated, smooth_polyline,
};

/// Layers painted under a mark so it stands out: (vertical offset, extra width, colour).
fn edge_layers(edge: Edge) -> Vec<(f32, f32, Color)> {
    match edge {
        Edge::None => vec![],
        Edge::Shadow(k) => vec![
            (3.0 * k, 4.2 * k, Color::from_rgba8(0, 0, 0, 46)),
            (1.7 * k, 2.0 * k, Color::from_rgba8(0, 0, 0, 74)),
        ],
        Edge::Halo(k) => vec![(0.0, 2.5 * k, Color::from_rgba8(255, 255, 255, 235))],
    }
}

fn underlay_stroke(
    pm: &mut PixmapMut<'_>,
    path: &Path,
    width: f32,
    dash: Option<StrokeDash>,
    edge: Edge,
) {
    // A halo behind every dash would look like beads; one continuous band is calmer.
    let dash = dash.filter(|_| !matches!(edge, Edge::Halo(_)));
    for (dy, extra, color) in edge_layers(edge) {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(color);
        pm.stroke_path(
            path,
            &paint,
            &Stroke {
                width: width + extra,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                dash: dash.clone(),
                ..Stroke::default()
            },
            Transform::from_translate(0.0, dy),
            None,
        );
    }
}

fn underlay_fill(pm: &mut PixmapMut<'_>, path: &Path, edge: Edge) {
    for (dy, extra, color) in edge_layers(edge) {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(color);
        let tf = Transform::from_translate(0.0, dy);
        pm.fill_path(path, &paint, FillRule::Winding, tf, None);
        let stroke = Stroke {
            width: extra,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pm.stroke_path(path, &paint, &stroke, tf, None);
    }
}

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

/// The colour behind text, when most of `r` has it.
fn flat_background(img: &ImageBuf, r: RectI) -> Option<[u8; 3]> {
    let at = |i: i32| {
        let off = ((r.y + i / r.w) as usize * img.width as usize + (r.x + i % r.w) as usize) * 4;
        [img.data[off], img.data[off + 1], img.data[off + 2]]
    };
    let total = r.w * r.h;
    // An odd step does not keep landing on the same columns.
    let step = (total / 16_384).max(1) | 1;
    let mut seen = std::collections::HashMap::<[u8; 3], u32>::new();
    for i in (0..total).step_by(step as usize) {
        *seen.entry(at(i)).or_default() += 1;
    }
    let count: u32 = seen.values().sum();
    let (bg, _) = seen.iter().max_by_key(|(c, n)| (**n, **c))?;
    let like = |c: &[u8; 3]| c.iter().zip(bg).all(|(a, b)| a.abs_diff(*b) <= 8);
    let same: u32 = seen.iter().filter(|(c, _)| like(c)).map(|(_, n)| n).sum();
    (same * 2 >= count).then_some(*bg)
}

/// Mask a rectangle with a synthetic mosaic.
///
/// Over text on a plain background it is made of the background colour and fixed noise only, so
/// even the length of a masked price does not show. Anything else keeps its rough colours:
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
    if let Some(bg) = flat_background(img, r) {
        let light = bg.iter().map(|c| *c as u32).sum::<u32>() >= 3 * 128;
        let ink = if light { 0.0 } else { 255.0 };
        for py in r.y..r.y + r.h {
            for px in r.x..r.x + r.w {
                let k = mosaic_noise((px - r.x) / bs, (py - r.y) / bs) * 0.22 + 0.22;
                let off = (py as usize * sw + px as usize) * 4;
                for c in 0..3 {
                    let b = bg[c] as f32;
                    img.data[off + c] = (b + (ink - b) * k).round() as u8;
                }
                img.data[off + 3] = 255;
            }
        }
        return;
    }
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

/// Apply mosaic pixelation redaction respecting box rotation (`angle` in radians around rect center).
pub fn apply_pixelate_redact_rotated(img: &mut ImageBuf, rect: RectI, angle: f32, block_size: u32) {
    if angle.abs() < 1e-4 {
        apply_pixelate_redact(img, rect, block_size);
        return;
    }
    let (bx, by, bw, bh) = points_bounds(&rect_corners_rotated(rect, angle));
    let aabb = RectI::from_points(
        bx.floor() as i32,
        by.floor() as i32,
        (bx + bw).ceil() as i32,
        (by + bh).ceil() as i32,
    )
    .clamp(img.width, img.height);
    if aabb.is_empty() {
        return;
    }
    let bs = block_size.max(4) as i32;
    let cell = bs * 4;
    let sw = img.width as usize;
    let c = rect_center(rect);
    let (sin_n, cos_n) = (-angle).sin_cos();
    let rx0 = rect.x as f32;
    let ry0 = rect.y as f32;
    let rx1 = (rect.x + rect.w) as f32;
    let ry1 = (rect.y + rect.h) as f32;
    let local_pos = |px: i32, py: i32| -> Option<(f32, f32)> {
        let dx = px as f32 + 0.5 - c.x;
        let dy = py as f32 + 0.5 - c.y;
        let lx = c.x + dx * cos_n - dy * sin_n;
        let ly = c.y + dx * sin_n + dy * cos_n;
        if lx >= rx0 && lx <= rx1 && ly >= ry0 && ly <= ry1 {
            Some((lx, ly))
        } else {
            None
        }
    };
    let cells = |from: i32, len: i32| {
        let n = (len / cell).max(1);
        (0..n).map(move |i| {
            let a = from + i * cell;
            (a, if i == n - 1 { from + len } else { a + cell })
        })
    };
    for (y0, y1) in cells(aabb.y, aabb.h) {
        for (x0, x1) in cells(aabb.x, aabb.w) {
            let (mut sum, mut sq) = ([0f64; 4], [0f64; 4]);
            let mut cnt = 0f64;
            for py in y0..y1 {
                for px in x0..x1 {
                    if local_pos(px, py).is_some() {
                        let off = (py as usize * sw + px as usize) * 4;
                        for ch in 0..4 {
                            let v = img.data[off + ch] as f64;
                            sum[ch] += v;
                            sq[ch] += v * v;
                        }
                        cnt += 1.0;
                    }
                }
            }
            if cnt == 0.0 {
                continue;
            }
            let mean = sum.map(|s| s / cnt);
            let dev: [f64; 4] =
                std::array::from_fn(|ch| (sq[ch] / cnt - mean[ch] * mean[ch]).max(0.0).sqrt());
            let is_flat = dev[0] < 4.0 && dev[1] < 4.0 && dev[2] < 4.0;
            let light = mean[0] + mean[1] + mean[2] >= 3.0 * 128.0;
            let ink = if light { 0.0 } else { 255.0 };
            for py in y0..y1 {
                for px in x0..x1 {
                    if let Some((lx, ly)) = local_pos(px, py) {
                        let n = mosaic_noise(
                            ((lx - rx0) / bs as f32).floor() as i32,
                            ((ly - ry0) / bs as f32).floor() as i32,
                        ) as f64;
                        let off = (py as usize * sw + px as usize) * 4;
                        if is_flat {
                            let k = n * 0.22 + 0.22;
                            for ch in 0..3 {
                                img.data[off + ch] =
                                    (mean[ch] + (ink - mean[ch]) * k).round().clamp(0.0, 255.0)
                                        as u8;
                            }
                            img.data[off + 3] = 255;
                        } else {
                            for ch in 0..3 {
                                img.data[off + ch] =
                                    (mean[ch] + dev[ch] * n).round().clamp(0.0, 255.0) as u8;
                            }
                            img.data[off + 3] = mean[3].round() as u8;
                        }
                    }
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
    angle: f32,
    edge: Edge,
) {
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let path = match style {
        ShapeStyle::Ellipse => Rect::from_xywh(x, y, w, h).and_then(PathBuilder::from_oval),
        ShapeStyle::Triangle => {
            let mut pb = PathBuilder::new();
            pb.move_to(x + w * 0.5, y);
            pb.line_to(x + w, y + h);
            pb.line_to(x, y + h);
            pb.close();
            pb.finish()
        }
        ShapeStyle::Rect | ShapeStyle::DashedRect | ShapeStyle::FilledBox => {
            rounded_rect_path(x, y, w, h, radius)
        }
    };
    let Some(mut path) = path else {
        return;
    };
    if angle.abs() > 1e-4 {
        let xf = Transform::from_rotate_at(angle.to_degrees(), x + w * 0.5, y + h * 0.5);
        let Some(rot) = path.transform(xf) else {
            return;
        };
        path = rot;
    }

    let dash = if style == ShapeStyle::DashedRect {
        StrokeDash::new(
            vec![(thickness * 2.8).max(8.0), (thickness * 2.0).max(6.0)],
            0.0,
        )
    } else {
        None
    };

    underlay_stroke(pm, &path, thickness, dash.clone(), edge);
    if matches!(style, ShapeStyle::FilledBox | ShapeStyle::Triangle) {
        let mut fill = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let a = if style == ShapeStyle::Triangle {
            44
        } else {
            56
        };
        fill.set_color(Color::from_rgba8(color.r, color.g, color.b, a));
        pm.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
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
    k: f32,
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
        draw_card_shadow(pm, x as f32, y as f32, w as f32, h as f32, radius, k, true);
    }

    let stride = pw as usize;
    let src_all = pm.data();
    let mut patch = vec![0u8; rw * rh * 4];
    for row in 0..rh {
        let s_off = ((y0 as usize + row) * stride + x0 as usize) * 4;
        let d_off = row * rw * 4;
        patch[d_off..d_off + rw * 4].copy_from_slice(&src_all[s_off..s_off + rw * 4]);
    }

    let rad = (8.0 * k).round() as i32;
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
                width: 1.2 * k,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );

        draw_accent_bar(pm, x as f32, y as f32, h as f32, accent, k);
    }
}

/// Colour stripe on the left of dark note cards.
fn draw_accent_bar(pm: &mut Pixmap, x: f32, y: f32, h: f32, accent: Rgba, k: f32) {
    let bar_w = (h * 0.09).clamp(3.0 * k, 5.0 * k);
    let bar_m = (h * 0.22).clamp(6.0 * k, 12.0 * k);
    if let Some(bar) = rounded_rect_path(
        x + bar_w * 1.3,
        y + bar_m,
        bar_w,
        (h - bar_m * 2.0).max(8.0),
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

/// Scallops around a rectangle for an AutoCAD/Bluebeam-grade Revision Cloud (`Khoanh mây`): whole
/// puffs along each side plus one puff wrapping every corner. Shared between `shot-core` (export)
/// and `shot-win` (Direct2D live preview) so both match.
pub fn build_cloud_scallops(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    arc_len: f32,
) -> (PointF, Vec<(PointF, PointF, PointF)>) {
    if w <= 2.0 || h <= 2.0 {
        return (PointF::new(x, y), Vec::new());
    }
    let r = (arc_len * std::f32::consts::FRAC_1_SQRT_2)
        .min(w * 0.3)
        .min(h * 0.3);
    let nx = ((w - r * 2.0) / arc_len).round().max(1.0) as usize;
    let ny = ((h - r * 2.0) / arc_len).round().max(1.0) as usize;
    let (x1, y1) = (x + w, y + h);
    let start = PointF::new(x + r, y);
    let sides = [
        (start, PointF::new(x1 - r, y), nx),
        (PointF::new(x1, y + r), PointF::new(x1, y1 - r), ny),
        (PointF::new(x1 - r, y1), PointF::new(x + r, y1), nx),
        (PointF::new(x, y1 - r), PointF::new(x, y + r), ny),
    ];
    let mut segs = Vec::with_capacity((nx + ny) * 2 + 4);
    for (i, (a, b, n)) in sides.into_iter().enumerate() {
        for k in 0..n {
            segs.push(scallop(
                a.lerp(b, k as f32 / n as f32),
                a.lerp(b, (k + 1) as f32 / n as f32),
                1.0,
            ));
        }
        segs.push(scallop(b, sides[(i + 1) % 4].0, 1.0));
    }
    (start, segs)
}

/// One outward puff from `a` to `b` (`sign` = 1 for clockwise outlines, -1 for the other way).
fn scallop(a: PointF, b: PointF, sign: f32) -> (PointF, PointF, PointF) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let (ox, oy) = (dy * sign * 0.44, -dx * sign * 0.44);
    (
        PointF::new(a.x + dx * 0.08 + ox, a.y + dy * 0.08 + oy),
        PointF::new(b.x - dx * 0.08 + ox, b.y - dy * 0.08 + oy),
        b,
    )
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
    let step_target = arc_len.max(6.0);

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
        if a.dist(b) >= 1.5 {
            segs.push(scallop(a, b, sign));
        }
    }
    (verts[0], segs)
}

/// Stroke a Revision Cloud outline built by one of the two scallop builders.
fn draw_cloud_outline(
    pm: &mut PixmapMut<'_>,
    (start, segs): (PointF, Vec<(PointF, PointF, PointF)>),
    color: Color,
    thickness: f32,
    edge: Edge,
    rotate: Option<(f32, PointF)>,
) {
    if segs.is_empty() {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(start.x, start.y);
    for (c1, c2, end) in segs {
        pb.cubic_to(c1.x, c1.y, c2.x, c2.y, end.x, end.y);
    }
    pb.close();
    let Some(mut path) = pb.finish() else {
        return;
    };
    if let Some((angle, c)) = rotate
        && angle.abs() >= 1e-4
    {
        let Some(p) = path.transform(Transform::from_rotate_at(angle.to_degrees(), c.x, c.y))
        else {
            return;
        };
        path = p;
    }
    underlay_stroke(pm, &path, thickness, None, edge);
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
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        },
        Transform::identity(),
        None,
    );
}

/// Soft shadow under a note card: navy, low contrast, no hard rim.
#[allow(clippy::too_many_arguments)]
fn draw_card_shadow(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rad: f32, k: f32, dark: bool) {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(if dark {
        Color::from_rgba8(0, 0, 0, 7)
    } else {
        Color::from_rgba8(11, 18, 32, 5)
    });
    for i in 0..12 {
        let s = i as f32 * 0.5 * k;
        if let Some(path) =
            rounded_rect_path(x - s, y - s + 2.0 * k, w + s * 2.0, h + s * 2.0, rad + s)
        {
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
    edge: Edge,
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
            underlay_stroke(pm, &shaft, thickness, None, edge);
            underlay_fill(pm, &head, edge);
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
            underlay_stroke(pm, &path, thickness, None, edge);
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
            underlay_stroke(pm, &shaft, thickness, dash, edge);
            for h in [&head_end, &head_start].into_iter().flatten() {
                underlay_fill(pm, h, edge);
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
            underlay_stroke(pm, &shaft, thickness, None, edge);
            underlay_fill(pm, &head, edge);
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
        ArrowStyle::Sleek | ArrowStyle::Curved | ArrowStyle::Elbow | ArrowStyle::Path => {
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
                underlay_fill(pm, &path, edge);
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

fn draw_path_arrow(
    pm: &mut PixmapMut<'_>,
    points: &[PointF],
    color: Rgba,
    thickness: f32,
    edge: Edge,
) {
    if points.len() < 2 {
        return;
    }
    let end = points[points.len() - 1];
    let prev = points[points.len() - 2];
    let dx = end.x - prev.x;
    let dy = end.y - prev.y;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let (ux, uy) = (dx / len, dy / len);
    let head_len = (thickness * 4.2).max(14.0).min(len * 0.65);
    let head_w = head_len * 0.56;
    let shaft_end = PointF::new(
        end.x - ux * (head_len * 0.72),
        end.y - uy * (head_len * 0.72),
    );

    let mut pb = PathBuilder::new();
    pb.move_to(points[0].x, points[0].y);
    for p in &points[1..points.len() - 1] {
        pb.line_to(p.x, p.y);
    }
    if len > 2.0 {
        pb.line_to(shaft_end.x, shaft_end.y);
    } else {
        pb.line_to(end.x, end.y);
    }

    let head = build_concave_head(end, ux, uy, head_len, head_w);
    if let Some(shaft) = pb.finish() {
        underlay_stroke(pm, &shaft, thickness, None, edge);
        if let Some(ref h) = head {
            underlay_fill(pm, h, edge);
        }
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        paint.set_color(to_skia_color(color));
        pm.stroke_path(
            &shaft,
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
        if let Some(ref h) = head {
            pm.fill_path(h, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn draw_triangle(
    pm: &mut PixmapMut<'_>,
    points: &[PointF; 3],
    color: Rgba,
    thickness: f32,
    edge: Edge,
) {
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].x, points[0].y);
    pb.line_to(points[1].x, points[1].y);
    pb.line_to(points[2].x, points[2].y);
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };
    underlay_stroke(pm, &path, thickness, None, edge);
    let mut fill = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    fill.set_color(Color::from_rgba8(color.r, color.g, color.b, 44));
    pm.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);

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
            ..Stroke::default()
        },
        Transform::identity(),
        None,
    );
}

/// Corner radius of a note card, shared with the live typing preview.
pub fn note_radius(font_px: i32, k: f32) -> f32 {
    (font_px as f32 * 0.45).clamp(7.0 * k, 13.0 * k)
}

fn draw_annotation(pm: &mut Pixmap, ann: &Annotation, doc: &Document) {
    let k = doc.mark_scale;
    let edge = doc.edge_for(ann.bounds());
    match ann {
        Annotation::Blur { .. } => {
            // Applied directly to source pixels prior to vector pass.
        }
        Annotation::Highlight { rect, angle, color } => {
            let path = if angle.abs() < 1e-4 {
                let r = rect.clamp(pm.width(), pm.height());
                if r.is_empty() {
                    return;
                }
                rounded_rect_path(r.x as f32, r.y as f32, r.w as f32, r.h as f32, 5.0 * k)
            } else if rect.w > 0 && rect.h > 0 {
                let c = rect_center(*rect);
                rounded_rect_path(
                    rect.x as f32,
                    rect.y as f32,
                    rect.w as f32,
                    rect.h as f32,
                    5.0 * k,
                )
                .and_then(|p| p.transform(Transform::from_rotate_at(angle.to_degrees(), c.x, c.y)))
            } else {
                None
            };
            if let Some(path) = path {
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
                        width: 1.4 * k,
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
                underlay_stroke(&mut pm.as_mut(), &path, *thickness, None, edge);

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
            angle,
            color,
            thickness,
            style,
        } => {
            if rect.w <= 0 || rect.h <= 0 {
                return;
            }
            let mut pm_mut = pm.as_mut();
            draw_shape_styled(
                &mut pm_mut,
                rect.x as f32,
                rect.y as f32,
                rect.w as f32,
                rect.h as f32,
                8.0 * k,
                *color,
                *thickness,
                *style,
                *angle,
                edge,
            );
        }
        Annotation::Path {
            points,
            color,
            thickness,
        } => {
            let mut pm_mut = pm.as_mut();
            draw_path_arrow(&mut pm_mut, points, *color, *thickness, edge);
        }
        Annotation::Triangle {
            points,
            color,
            thickness,
        } => {
            let mut pm_mut = pm.as_mut();
            draw_triangle(&mut pm_mut, points, *color, *thickness, edge);
        }
        Annotation::Cloud {
            rect,
            angle,
            color,
            thickness,
            arc_size,
            ..
        } => {
            if angle.abs() < 1e-4 {
                let r = rect.clamp(pm.width(), pm.height());
                if r.is_empty() {
                    return;
                }
                let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
                let puffs = build_cloud_scallops(x, y, w, h, arc_size.arc_px(k, w, h));
                let color = to_skia_color(*color);
                draw_cloud_outline(&mut pm.as_mut(), puffs, color, *thickness, edge, None);
            } else if rect.w > 0 && rect.h > 0 {
                let (x, y, w, h) = (rect.x as f32, rect.y as f32, rect.w as f32, rect.h as f32);
                let puffs = build_cloud_scallops(x, y, w, h, arc_size.arc_px(k, w, h));
                let color = to_skia_color(*color);
                let c = rect_center(*rect);
                draw_cloud_outline(
                    &mut pm.as_mut(),
                    puffs,
                    color,
                    *thickness,
                    edge,
                    Some((*angle, c)),
                );
            }
        }
        Annotation::CloudFreehand {
            points,
            color,
            thickness,
            arc_size,
            ..
        } => {
            if points.len() < 3 {
                return;
            }
            let (_, _, w, h) = ann.bounds();
            let puffs = build_freehand_cloud_scallops(points, arc_size.arc_px(k, w, h), true);
            let color = to_skia_color(*color);
            draw_cloud_outline(&mut pm.as_mut(), puffs, color, *thickness, edge, None);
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
                edge,
            );
        }
        Annotation::Step {
            pos,
            number,
            color,
            radius,
        } => {
            if let Some(circle) = PathBuilder::from_circle(pos.x, pos.y, *radius) {
                underlay_fill(&mut pm.as_mut(), &circle, edge);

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
                    width: 1.6 * k,
                    ..Stroke::default()
                };
                if !matches!(edge, Edge::Halo(_)) {
                    pm.stroke_path(&circle, &rim, &stroke, Transform::identity(), None);
                }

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
            link,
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
            if let Some(l) = doc.leader(*link, ann.bounds()) {
                draw_arrow_styled(
                    &mut pm.as_mut(),
                    l.start,
                    l.end,
                    Some(l.ctrl),
                    to_skia_color(l.color),
                    l.thickness,
                    ArrowStyle::Sleek,
                    edge,
                );
            }
            let (x, y, w, h) = (pos.x, pos.y, *pill_w as f32, *pill_h as f32);
            let rad = note_radius(*font_px, k);
            let shadow = doc.annotation_shadow;
            match style {
                TextNoteStyle::Glass | TextNoteStyle::Auto => {
                    draw_frosted_glass_backdrop(
                        pm,
                        x.round() as i32,
                        y.round() as i32,
                        *pill_w as i32,
                        *pill_h as i32,
                        rad,
                        *color,
                        shadow,
                        k,
                    );
                }
                TextNoteStyle::Solid | TextNoteStyle::Light => {
                    let light = *style == TextNoteStyle::Light;
                    if shadow {
                        draw_card_shadow(pm, x, y, w, h, rad, k, !light);
                    }
                    let (fill, rim, rim_w) = if light {
                        (Rgba::new(255, 255, 255, 255), *color, 1.6 * k)
                    } else {
                        (
                            Rgba::new(18, 20, 25, 246),
                            Rgba::new(255, 255, 255, 40),
                            1.2 * k,
                        )
                    };
                    if let Some(card) = rounded_rect_path(x, y, w, h, rad) {
                        let mut p = Paint {
                            anti_alias: true,
                            ..Paint::default()
                        };
                        p.set_color(to_skia_color(fill));
                        pm.fill_path(&card, &p, FillRule::Winding, Transform::identity(), None);
                        p.set_color(to_skia_color(rim));
                        pm.stroke_path(
                            &card,
                            &p,
                            &Stroke {
                                width: rim_w,
                                ..Stroke::default()
                            },
                            Transform::identity(),
                            None,
                        );
                    }
                    if !light {
                        draw_accent_bar(pm, x, y, h, *color, k);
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

/// The source image with every mask applied and nothing drawn on it. Anything that reads the
/// picture for the user (copy text) has to read this one, never `doc.source`.
pub fn render_redacted(doc: &Document) -> ImageBuf {
    let mut base = doc.source.clone();
    for ann in &doc.annotations {
        if let Annotation::Blur {
            rect,
            angle,
            block_size,
        } = ann
        {
            apply_pixelate_redact_rotated(&mut base, *rect, *angle, *block_size);
        }
    }
    base
}

/// Render the annotated source image (redactions + vector annotations), without outer beautify backdrop.
pub fn render_annotated(doc: &Document, preview: Option<&Annotation>) -> ImageBuf {
    // Pass 1: Irreversible pixelation redactions
    let mut base = render_redacted(doc);
    if let Some(Annotation::Blur {
        rect,
        angle,
        block_size,
    }) = preview
    {
        apply_pixelate_redact_rotated(&mut base, *rect, *angle, *block_size);
    }

    // Pass 2: Crisp anti-aliased vector annotations
    let mut pm = image_to_pixmap(&base);
    for ann in &doc.annotations {
        draw_annotation(&mut pm, ann, doc);
    }
    if let Some(ann) = preview {
        draw_annotation(&mut pm, ann, doc);
    }
    pixmap_to_image(&pm)
}

fn fill_backdrop(pm: &mut Pixmap, preset: BackdropPreset) {
    let w = pm.width() as f32;
    let h = pm.height() as f32;
    let rect = Rect::from_xywh(0.0, 0.0, w, h).unwrap();

    let (c0, c1, c2, accent) = match preset {
        BackdropPreset::Auto | BackdropPreset::QuietGraphite => (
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
            Color::from_rgba8(240, 243, 248, 255),
            Color::from_rgba8(230, 235, 243, 255),
            Color::from_rgba8(216, 223, 234, 255),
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
    let mut faded = accent;
    faded.set_alpha(0.0);
    if let Some(rad) = RadialGradient::new(
        Point::from_xy(w * 0.22, h * 0.16),
        Point::from_xy(w * 0.22, h * 0.16),
        w.max(h) * 0.72,
        vec![
            GradientStop::new(0.0, accent),
            // Fade out in the same colour; fading to black greys out light backdrops.
            GradientStop::new(1.0, faded),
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

/// Shadow beneath the framed card: a wide ambient fall-off plus a tight contact line, computed
/// from the distance to the card so there are no bands, even on a light backdrop.
fn draw_soft_shadow(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, cfg: &BeautifyConfig) {
    let light = cfg.preset == BackdropPreset::ArcticFrost;
    let blur = cfg.shadow_blur.max(8) as f32;
    let tint = if light { [11.0, 18.0, 32.0] } else { [0.0; 3] };
    let layers = if light {
        [
            (blur * 1.5, blur * 0.50, 0.13),
            (blur * 0.30, blur * 0.08, 0.07),
        ]
    } else {
        [
            (blur * 1.5, blur * 0.45, 0.55),
            (blur * 0.30, blur * 0.10, 0.30),
        ]
    };
    let reach = (blur * 2.4).ceil();
    let (pw, ph) = (pm.width() as usize, pm.height() as usize);
    let clip = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
    let (x0, x1) = (clip(x - reach, pw), clip(x + w + reach, pw));
    let (y0, y1) = (clip(y - reach, ph), clip(y + h + reach, ph));
    let r = cfg.radius;
    // The card itself hides everything away from its rounded corners.
    let (in_x0, in_x1) = (x + r + 1.0, x + w - r - 1.0);
    let (in_y0, in_y1) = (y + r + 1.0, y + h - r - 1.0);
    let data = pm.data_mut();
    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        let mut px = x0;
        while px < x1 {
            let fx = px as f32 + 0.5;
            if fy > in_y0 && fy < in_y1 && fx > in_x0 && fx < in_x1 {
                px = in_x1.ceil() as usize;
                continue;
            }
            let mut keep = 1.0;
            for (spread, dy, strength) in layers {
                let qx = (fx - (x + w * 0.5)).abs() - (w * 0.5 - r);
                let qy = (fy - dy - (y + h * 0.5)).abs() - (h * 0.5 - r);
                let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
                let t = (1.0 - (d + spread * 0.35) / (spread * 1.35)).clamp(0.0, 1.0);
                keep *= 1.0 - strength * t * t * (3.0 - 2.0 * t);
            }
            let o = (py * pw + px) * 4;
            for c in 0..3 {
                let v = data[o + c] as f32;
                data[o + c] = (tint[c] + (v - tint[c]) * keep).round() as u8;
            }
            px += 1;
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
            &cfg,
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
                rim.set_color(if self.cfg.preset == BackdropPreset::ArcticFrost {
                    Color::from_rgba8(11, 18, 32, 20)
                } else {
                    Color::from_rgba8(255, 255, 255, 42)
                });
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
    write_png(img, File::create(path).map_err(|e| e.to_string())?)
}

/// Save as `<stem>.png` in `dir`, or `<stem>_2.png` and so on: never over a file that is there.
/// Returns the name it got.
pub fn save_png_new(img: &ImageBuf, dir: &FsPath, stem: &str) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{stem}.png")
        } else {
            format!("{stem}_{n}.png")
        };
        let path = dir.join(&name);
        match File::create_new(&path) {
            Ok(file) => {
                if let Err(e) = write_png(img, file) {
                    let _ = std::fs::remove_file(&path);
                    return Err(e);
                }
                return Ok(name);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(format!("{stem}.png already exists"))
}

fn write_png(img: &ImageBuf, file: File) -> Result<(), String> {
    let mut w = BufWriter::new(file);
    let mut encoder = png::Encoder::new(&mut w, img.width, img.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer
        .write_image_data(&img.data)
        .map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    // Dropping the buffer would hide a full disk.
    w.flush().map_err(|e| e.to_string())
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
        angle: 0.0,
        block_size: 14,
    });
    // 2. Revision Cloud callout around middle KPI card
    doc.push(Annotation::Cloud {
        id: 1,
        rect: RectI {
            x: 334,
            y: 80,
            w: 292,
            h: 140,
        },
        angle: 0.0,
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
    fn redacted_image_hides_masked_pixels_and_draws_nothing_else() {
        let mut img = ImageBuf::new_solid(80, 40, Rgba::new(250, 250, 250, 255));
        for x in (10..50).step_by(3) {
            for y in 10..24 {
                let i = (y * 80 + x) * 4;
                img.data[i..i + 3].fill(0);
            }
        }
        let other = img.clone();
        let mut doc = Document::new(img);
        assert_eq!(render_redacted(&doc).data, other.data);
        let rect = RectI {
            x: 8,
            y: 8,
            w: 44,
            h: 18,
        };
        doc.push(Annotation::Blur {
            rect,
            angle: 0.0,
            block_size: 15,
        });
        let out = render_redacted(&doc);
        let px = |b: &ImageBuf, x: usize, y: usize| b.data[(y * 80 + x) * 4];
        // Ink and paper next to each other can no longer be told apart.
        for y in 12..22 {
            for x in (16..46).step_by(3) {
                assert!(px(&other, x, y).abs_diff(px(&other, x + 1, y)) > 200);
                assert!(px(&out, x, y).abs_diff(px(&out, x + 1, y)) < 120);
            }
        }
        assert_eq!(px(&out, 70, 30), 250);
    }

    #[test]
    fn saving_twice_keeps_both_files_and_a_failure_is_reported() {
        let dir = std::env::temp_dir().join(format!("dahodo-shot-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = ImageBuf::new_solid(4, 4, Rgba::new(1, 2, 3, 255));
        let b = ImageBuf::new_solid(5, 5, Rgba::new(9, 9, 9, 255));
        assert_eq!(save_png_new(&a, &dir, "shot").unwrap(), "shot.png");
        assert_eq!(save_png_new(&b, &dir, "shot").unwrap(), "shot_2.png");
        assert_eq!(load_png(&dir.join("shot.png")).unwrap().width, 4);
        assert_eq!(load_png(&dir.join("shot_2.png")).unwrap().width, 5);
        // A folder that cannot exist, because a file has its name.
        assert!(save_png_new(&a, &dir.join("shot.png"), "x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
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
    fn mask_over_plain_background_hides_how_long_the_text_was() {
        let masked = |ink: RectI| {
            let mut img = ImageBuf::new_solid(200, 40, Rgba::new(250, 250, 250, 255));
            for y in ink.y..ink.y + ink.h {
                for x in (ink.x..ink.x + ink.w).step_by(3) {
                    let i = (y as usize * 200 + x as usize) * 4;
                    img.data[i..i + 3].copy_from_slice(&[20, 20, 20]);
                }
            }
            let r = RectI {
                x: 10,
                y: 8,
                w: 180,
                h: 24,
            };
            apply_pixelate_redact(&mut img, r, 15);
            img.data
        };
        let ink = |x, w| RectI { x, y: 12, w, h: 16 };
        let (long, short) = (masked(ink(14, 170)), masked(ink(150, 34)));
        assert!(long == short);
        // Still a visible mosaic, not a blank patch.
        let shades: std::collections::HashSet<u8> = long.iter().step_by(4).copied().collect();
        assert!(shades.len() > 6);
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
            angle: 0.0,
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
            link: 0,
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
            id: 1,
            rect: RectI {
                x: 40,
                y: 40,
                w: 140,
                h: 80,
            },
            angle: 0.0,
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
        assert_eq!(
            elbow.hit_test_handle(mid, 12.0, &SPACE),
            Some(HandleKind::ArrowMid)
        );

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
            id: 1,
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
                angle: 0.0,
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
            arrow.hit_test_handle(mid_before, 12.0, &SPACE),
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
    fn circle(n: usize, turn: f32, shake: f32) -> Vec<PointF> {
        (0..n)
            .map(|i| {
                let t = i as f32 / (n - 1) as f32 * turn * std::f32::consts::TAU;
                let r = 100.0 + if i % 2 == 0 { shake } else { -shake };
                PointF::new(300.0 + r * t.cos(), 200.0 + r * t.sin())
            })
            .collect()
    }

    #[test]
    fn cloud_gesture_tells_box_from_loop() {
        use crate::model::{CloudMode, CloudShape, read_cloud_gesture};

        let read = |p: &[PointF], mode| read_cloud_gesture(p, p[0], p[p.len() - 1], mode, 30.0);
        let line = |pts: &[(f32, f32)]| -> Vec<PointF> {
            let v: Vec<PointF> = pts.iter().map(|&(x, y)| PointF::new(x, y)).collect();
            v.windows(2)
                .flat_map(|w| (0..10).map(move |i| w[0].lerp(w[1], i as f32 / 9.0)))
                .collect()
        };
        let boxes = [
            line(&[(20.0, 20.0), (220.0, 140.0)]),
            line(&[(20.0, 20.0), (220.0, 30.0), (220.0, 140.0)]), // across, then down
            line(&[(20.0, 20.0), (260.0, 200.0), (240.0, 130.0)]), // overshoot, come back
        ];
        for b in &boxes {
            assert!(matches!(read(b, CloudMode::Auto), CloudShape::Box(_)));
        }
        // Unfinished, exact and overlapping loops all count as going round.
        for turn in [0.6, 0.8, 1.0, 1.15] {
            let p = circle(80, turn, 0.0);
            assert!(
                matches!(read(&p, CloudMode::Auto), CloudShape::Loop(_)),
                "{turn}"
            );
            assert!(matches!(read(&p, CloudMode::Box), CloudShape::Box(_)));
        }
        // A swipe along a text line becomes a cloud around the line, not a sliver.
        let swipe = line(&[(20.0, 50.0), (220.0, 52.0)]);
        let CloudShape::Box(r) = read(&swipe, CloudMode::Auto) else {
            panic!("expected a box");
        };
        assert!(r.h >= 30 && r.w == 200 && r.y < 50 && r.y + r.h > 52);
    }

    #[test]
    fn shaky_loop_is_smoothed_without_shrinking() {
        use crate::model::tidy_loop;

        let radius = |p: &PointF| p.dist(PointF::new(300.0, 200.0));
        for turn in [1.0, 1.12] {
            let out = tidy_loop(&circle(120, turn, 5.0), 12.0);
            let (lo, hi) = out
                .iter()
                .map(radius)
                .fold((f32::MAX, 0f32), |(lo, hi), r| (lo.min(r), hi.max(r)));
            assert!(lo > 92.0 && hi < 109.0, "{turn}: {lo}..{hi}");
        }
    }

    #[test]
    fn note_arrow_follows_the_cloud_and_goes_with_it() {
        let mut doc = Document::new(ImageBuf::new_solid(600, 400, Rgba::new(255, 255, 255, 255)));
        let id = doc.next_cloud_id();
        doc.push(Annotation::Cloud {
            id,
            rect: RectI {
                x: 40,
                y: 40,
                w: 120,
                h: 80,
            },
            angle: 0.0,
            color: Rgba::RED,
            thickness: 3.0,
            arc_size: CloudArcSize::Medium,
        });
        let note = (100.0, 240.0, 160.0, 40.0);
        let a = doc.leader(id, note).unwrap();
        assert!(a.end.x > 40.0 && a.end.y > 120.0 && a.end.y < 240.0);
        doc.annotations[0].translate(100.0, 0.0);
        let b = doc.leader(id, note).unwrap();
        assert!(b.end.x > a.end.x + 20.0);
        // Touching or missing clouds draw nothing, and a free note never gets an arrow.
        assert!(doc.leader(id, (150.0, 60.0, 80.0, 30.0)).is_none());
        assert!(doc.leader(0, note).is_none());
        doc.remove_at(0);
        assert!(doc.leader(id, note).is_none());
        assert_eq!(doc.next_cloud_id(), id + 1);
    }

    #[test]
    fn marks_get_a_halo_on_paper_and_a_shadow_on_dark_screens() {
        let paper = Document::new(ImageBuf::new_solid(80, 60, Rgba::new(255, 255, 255, 255)));
        let dark = Document::new(ImageBuf::new_solid(80, 60, Rgba::new(20, 22, 26, 255)));
        let area = (10.0, 10.0, 40.0, 30.0);
        assert_eq!(paper.edge_for(area), Edge::Halo(1.0));
        assert_eq!(dark.edge_for(area), Edge::Shadow(1.0));
        assert_eq!(
            BackdropPreset::Auto.resolve(true),
            BackdropPreset::ArcticFrost
        );
    }

    const SPACE: crate::model::HandleSpace = crate::model::HandleSpace {
        unit: 1.0,
        width: 1000.0,
        height: 1000.0,
    };

    /// Grab the top of a shape and drag it to `to`, with Shift held.
    fn turn(ann: &Annotation, to: PointF) -> Annotation {
        let c = ann.rotation_center();
        ann.dragged_around(PointF::new(c.x, c.y - 50.0), to, true).0
    }

    #[test]
    fn rotation_knob_is_always_in_reach_and_never_in_the_way() {
        use crate::model::{HandleKind, HandleSpace};
        let boxed = |x, y, w, h, angle| Annotation::Rect {
            rect: RectI { x, y, w, h },
            angle,
            color: Rgba::RED,
            thickness: 3.0,
            style: ShapeStyle::Rect,
        };
        let tri = |x: f32, y: f32| Annotation::Triangle {
            points: [
                PointF::new(x, y),
                PointF::new(x + 200.0, y + 300.0),
                PointF::new(x - 200.0, y + 300.0),
            ],
            color: Rgba::RED,
            thickness: 3.0,
        };
        // Normal picture on a 200% screen, a huge one shown small, a small one at 100%.
        for (unit, width, height) in [
            (2.2, 2800.0, 1360.0),
            (4.4, 5600.0, 2720.0),
            (1.0, 700.0, 400.0),
        ] {
            let space = HandleSpace {
                unit,
                width,
                height,
            };
            let rad = 12.0 * unit;
            for ann in [
                boxed(200, 150, 300, 200, 0.0),
                boxed(200, 2, 300, 150, 0.0),
                boxed(0, 0, width as i32, height as i32, 0.0),
                boxed(200, 150, 300, 200, 0.6),
                tri(350.0, 90.0),
                tri(350.0, 1.0),
            ] {
                let (_, knob) = ann.rotate_handle_stem(&space).unwrap();
                assert!(knob.x >= 0.0 && knob.x <= width, "{ann:?} {knob:?}");
                assert!(knob.y >= 0.0 && knob.y <= height, "{ann:?} {knob:?}");
                assert_eq!(
                    ann.hit_test_handle(knob, rad, &space),
                    Some(HandleKind::Rotate),
                    "{ann:?} unit {unit}"
                );
            }
            // The middle of the top edge moves the box, the tip of a triangle moves the tip.
            let edge = PointF::new(350.0, 150.0);
            assert_eq!(
                boxed(200, 150, 300, 200, 0.0).hit_test_handle(edge, rad, &space),
                None
            );
            assert_eq!(
                tri(350.0, 90.0).hit_test_handle(PointF::new(350.0, 90.0), rad, &space),
                Some(HandleKind::Vertex(0))
            );
        }
    }

    #[test]
    fn grabbing_the_knob_does_not_jump_and_a_full_circle_ends_straight() {
        let rect = Annotation::Rect {
            rect: RectI {
                x: 100,
                y: 100,
                w: 120,
                h: 60,
            },
            angle: 0.5,
            color: Rgba::RED,
            thickness: 3.0,
            style: ShapeStyle::Rect,
        };
        let angle = |a: &Annotation| match a {
            Annotation::Rect { angle, .. } => *angle,
            _ => panic!("expected Rect"),
        };
        // Knob below the box: the angle must start where it was, not half a turn away.
        let below = PointF::new(170.0, 220.0);
        assert!((angle(&rect.dragged_around(below, below, false).0) - 0.5).abs() < 1e-4);

        let mut a = rect.rotated_by(rect.rotation_center(), -0.5);
        for _ in 0..4 {
            a = a.rotated_by(a.rotation_center(), std::f32::consts::FRAC_PI_2);
        }
        assert!(angle(&a).abs() < 1e-4);
    }

    #[test]
    fn rotated_rect_path_and_triangle_interact_and_render() {
        use crate::model::HandleKind;
        let mut rect = Annotation::Rect {
            rect: RectI {
                x: 100,
                y: 100,
                w: 120,
                h: 60,
            },
            angle: 0.0,
            color: Rgba::RED,
            thickness: 3.0,
            style: ShapeStyle::FilledBox,
        };
        let c = PointF::new(160.0, 130.0);
        rect = turn(&rect, PointF::new(260.0, 130.0));
        let Annotation::Rect {
            angle,
            rect: base_r,
            ..
        } = rect
        else {
            panic!("expected Rect");
        };
        assert!((angle - std::f32::consts::FRAC_PI_2).abs() < 0.02);
        assert!(rect.hit_test(PointF::new(160.0, 180.0), 4.0));
        assert!(!rect.hit_test(PointF::new(215.0, 130.0), 4.0));
        let before = crate::model::rect_corners_rotated(base_r, angle)[3];
        rect.drag_handle(
            HandleKind::RectTL,
            PointF::new(c.x + 40.0, c.y - 70.0),
            false,
        );
        let Annotation::Rect {
            rect: after_r,
            angle: after_a,
            ..
        } = rect
        else {
            panic!("expected Rect");
        };
        let after = crate::model::rect_corners_rotated(after_r, after_a)[3];
        assert!(before.dist(after) < 2.0);

        let mut path = Annotation::Path {
            points: vec![
                PointF::new(20.0, 20.0),
                PointF::new(90.0, 120.0),
                PointF::new(180.0, 40.0),
            ],
            color: Rgba::MINT,
            thickness: 3.0,
        };
        assert!(path.hit_test(PointF::new(90.0, 120.0), 8.0));
        path.drag_handle(HandleKind::Vertex(1), PointF::new(100.0, 140.0), false);
        assert!(path.hit_test(PointF::new(100.0, 140.0), 8.0));
        path.translate(10.0, 5.0);

        let mut tri = Annotation::Triangle {
            points: [
                PointF::new(250.0, 40.0),
                PointF::new(340.0, 160.0),
                PointF::new(200.0, 160.0),
            ],
            color: Rgba::AMBER,
            thickness: 3.0,
        };
        assert!(tri.hit_test(PointF::new(260.0, 130.0), 4.0));
        assert!(!tri.hit_test(PointF::new(200.0, 40.0), 4.0));
        tri.drag_handle(HandleKind::Vertex(0), PointF::new(270.0, 30.0), false);

        let mut doc = Document::new(ImageBuf::new_solid(400, 240, Rgba::new(16, 18, 22, 255)));
        doc.push(rect);
        doc.push(path);
        doc.push(tri);
        let out = render_final(&doc, None);
        let changed = out
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] != 16 || p[1] != 18 || p[2] != 22)
            .count();
        assert!(changed > 500);
    }

    #[test]
    fn all_drawn_shapes_support_rotation() {
        use crate::model::HandleKind;

        let base_bg = Rgba::new(24, 26, 30, 255);
        let mut cloud = Annotation::Cloud {
            id: 10,
            rect: RectI {
                x: 60,
                y: 60,
                w: 120,
                h: 60,
            },
            angle: 0.0,
            color: Rgba::LIME,
            thickness: 3.0,
            arc_size: CloudArcSize::Medium,
        };
        cloud = turn(&cloud, PointF::new(240.0, 90.0));
        assert!(
            matches!(cloud, Annotation::Cloud { angle, .. } if (angle - std::f32::consts::FRAC_PI_2).abs() < 0.02)
        );
        assert!(cloud.hit_test(PointF::new(150.0, 90.0), 4.0));
        assert!(cloud.rotate_handle_stem(&SPACE).is_some());

        let mut hl = Annotation::Highlight {
            rect: RectI {
                x: 200,
                y: 60,
                w: 100,
                h: 40,
            },
            angle: 0.0,
            color: Rgba::AMBER,
        };
        hl = turn(&hl, PointF::new(340.0, 80.0));
        assert!(hl.hit_test(PointF::new(250.0, 120.0), 4.0));
        assert!(!hl.hit_test(PointF::new(295.0, 80.0), 2.0));
        assert!(hl.rotate_handle_stem(&SPACE).is_some());

        let mut blur = Annotation::Blur {
            rect: RectI {
                x: 100,
                y: 120,
                w: 120,
                h: 40,
            },
            angle: 0.0,
            block_size: 12,
        };
        // Rotate 45° around (160, 140)
        blur = turn(&blur, PointF::new(220.0, 80.0));
        assert!(
            matches!(blur, Annotation::Blur { angle, .. } if (angle - std::f32::consts::FRAC_PI_4).abs() < 0.02)
        );
        assert!(blur.hit_test(PointF::new(160.0, 140.0), 2.0));
        assert!(blur.rotate_handle_stem(&SPACE).is_some());

        let mut blur_doc = Document::new(ImageBuf::new_solid(340, 260, base_bg));
        blur_doc.beautify.enabled = false;
        blur_doc.push(blur.clone());
        let blur_out = render_annotated(&blur_doc, None);
        let px = |x: u32, y: u32| {
            let off = ((y * blur_out.width + x) * 4) as usize;
            (
                blur_out.data[off],
                blur_out.data[off + 1],
                blur_out.data[off + 2],
            )
        };
        // Center of rotated blur must be modified; far AABB corner must stay untouched.
        assert_ne!(px(160, 140), (base_bg.r, base_bg.g, base_bg.b));
        assert_eq!(px(108, 92), (base_bg.r, base_bg.g, base_bg.b));

        // Point-based shapes: Triangle, Path, CloudFreehand, Pen all expose Rotate handle & rotate around center.
        let tri = Annotation::Triangle {
            points: [
                PointF::new(40.0, 10.0),
                PointF::new(80.0, 70.0),
                PointF::new(0.0, 70.0),
            ],
            color: Rgba::RED,
            thickness: 3.0,
        };
        let path = Annotation::Path {
            points: vec![
                PointF::new(10.0, 10.0),
                PointF::new(60.0, 40.0),
                PointF::new(110.0, 10.0),
            ],
            color: Rgba::MINT,
            thickness: 3.0,
        };
        let cf = Annotation::CloudFreehand {
            id: 11,
            points: vec![
                PointF::new(10.0, 10.0),
                PointF::new(90.0, 10.0),
                PointF::new(90.0, 60.0),
                PointF::new(10.0, 60.0),
            ],
            color: Rgba::CORAL,
            thickness: 3.0,
            arc_size: CloudArcSize::Medium,
        };
        let pen = Annotation::Pen {
            points: vec![PointF::new(10.0, 20.0), PointF::new(90.0, 20.0)],
            color: Rgba::BLUE,
            thickness: 3.0,
        };
        for ann in [&tri, &path, &cf, &pen] {
            assert!(ann.is_point_rotatable());
            assert!(ann.rotate_handle_stem(&SPACE).is_some());
            assert!(
                ann.handles(&SPACE)
                    .iter()
                    .any(|(k, _)| *k == HandleKind::Rotate)
            );
            let (bx, by, bw, bh) = ann.bounds();
            let c = PointF::new(bx + bw * 0.5, by + bh * 0.5);
            let rot = ann.rotated_by(c, std::f32::consts::FRAC_PI_2);
            assert_ne!(rot.bounds().0.round() as i32, ann.bounds().0.round() as i32);
        }

        // Smoke render Cloud + Highlight rotated together.
        let mut doc = Document::new(ImageBuf::new_solid(360, 220, base_bg));
        doc.beautify.enabled = false;
        doc.push(cloud);
        doc.push(hl);
        let out = render_annotated(&doc, None);
        let changed = out
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] != base_bg.r || p[1] != base_bg.g || p[2] != base_bg.b)
            .count();
        assert!(changed > 300);
    }
}
