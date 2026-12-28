//! Finds text directly from pixels, independent of OCR.
//!
//! `Windows.Media.Ocr` silently drops long strings that do not look like words, which is exactly
//! what an API key looks like. Auto-Redact therefore cannot rely on OCR to say *where* text is.
//! This module groups contrasting ink into runs (glyphs with no space between them) so that every
//! unspaced string can be re-read in short pieces and masked by its true ink bounds.

use crate::model::{ImageBuf, RectI};

/// Minimum per-channel step between neighbouring pixels that counts as a glyph edge.
const EDGE: i32 = 34;
const MAX_GLYPH_H: i32 = 140;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRun {
    /// Tight ink bounds.
    pub rect: RectI,
    /// Horizontal extents `(x0, x1)` of each separated glyph, left to right.
    pub glyphs: Vec<(i32, i32)>,
    /// Index of the first glyph after the last `=` sign, if the run contains one.
    pub value_from: Option<usize>,
}

impl TextRun {
    /// Estimated number of characters (touching glyphs count as several).
    pub fn char_count(&self) -> usize {
        let unit = (self.rect.h as f32 * 0.62).max(4.0);
        self.glyphs
            .iter()
            .map(|(a, b)| (((b - a) as f32 / unit).round() as usize).max(1))
            .sum()
    }

    /// Ink bounds of glyphs `from..to`, using the full height of the run.
    pub fn span(&self, from: usize, to: usize) -> RectI {
        let x0 = self.glyphs[from].0;
        let x1 = self.glyphs[to - 1].1;
        RectI {
            x: x0,
            y: self.rect.y,
            w: x1 - x0,
            h: self.rect.h,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Comp {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    px: i32,
}

impl Comp {
    fn w(&self) -> i32 {
        self.x1 - self.x0
    }
    fn h(&self) -> i32 {
        self.y1 - self.y0
    }
}

fn edge_mask(img: &ImageBuf) -> Vec<bool> {
    let (w, h) = (img.width as usize, img.height as usize);
    let d = &img.data;
    let mut mask = vec![false; w * h];
    let differs = |a: usize, b: usize| {
        (0..3).any(|c| (d[a * 4 + c] as i32 - d[b * 4 + c] as i32).abs() > EDGE)
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            mask[i] = (x + 1 < w && differs(i, i + 1)) || (y + 1 < h && differs(i, i + w));
        }
    }
    mask
}

fn find(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        parent[i as usize] = parent[parent[i as usize] as usize];
        i = parent[i as usize];
    }
    i
}

/// 8-connected components of the edge mask, joined span by span.
fn components(mask: &[bool], w: usize, h: usize) -> Vec<Comp> {
    let mut spans: Vec<(i32, i32, i32)> = Vec::new();
    let mut parent: Vec<u32> = Vec::new();
    let mut prev = 0..0;
    for y in 0..h {
        let start = spans.len();
        let row = &mask[y * w..(y + 1) * w];
        let mut x = 0;
        while x < w {
            if !row[x] {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && row[x] {
                x += 1;
            }
            parent.push(spans.len() as u32);
            spans.push((x0 as i32, x as i32, y as i32));
        }
        let mut p = prev.start;
        for i in start..spans.len() {
            let (a0, a1, _) = spans[i];
            while p < prev.end && spans[p].1 < a0 {
                p += 1;
            }
            let mut q = p;
            while q < prev.end && spans[q].0 <= a1 {
                let (ra, rb) = (find(&mut parent, i as u32), find(&mut parent, q as u32));
                parent[ra.max(rb) as usize] = ra.min(rb);
                q += 1;
            }
        }
        prev = start..spans.len();
    }
    let mut slot = vec![usize::MAX; spans.len()];
    let mut out: Vec<Comp> = Vec::new();
    for (i, &(x0, x1, y)) in spans.iter().enumerate() {
        let r = find(&mut parent, i as u32) as usize;
        if slot[r] == usize::MAX {
            slot[r] = out.len();
            out.push(Comp {
                x0,
                y0: y,
                x1,
                y1: y + 1,
                px: 0,
            });
        }
        let c = &mut out[slot[r]];
        c.x0 = c.x0.min(x0);
        c.x1 = c.x1.max(x1);
        c.y1 = y + 1;
        c.px += x1 - x0;
    }
    out
}

fn is_glyph_like(c: &Comp) -> bool {
    let (w, h) = (c.w(), c.h());
    if h > MAX_GLYPH_H || (h <= 5 && w > 60) || w * h < 3 {
        return false;
    }
    // Outlines of buttons, cards and table cells: large box, almost no ink.
    // A big letter is an outline too, but it is never wider than about its height.
    let hollow = w * h > 1500 && w * 10 > h * 18 && (c.px as f32) < (w * h) as f32 * 0.16;
    !hollow
}

struct Building {
    comps: Vec<Comp>,
    y0: i32,
    y1: i32,
    x1: i32,
    tall: i32,
}

/// Group ink into unspaced runs of glyphs, ordered top to bottom then left to right.
pub fn segment_text(img: &ImageBuf) -> Vec<TextRun> {
    let (w, h) = (img.width as usize, img.height as usize);
    if w < 4 || h < 4 {
        return Vec::new();
    }
    let mut comps: Vec<Comp> = components(&edge_mask(img), w, h)
        .into_iter()
        .filter(is_glyph_like)
        .collect();
    comps.sort_by_key(|c| (c.x0, c.y0));

    let mut done: Vec<Building> = Vec::new();
    let mut live: Vec<Building> = Vec::new();
    for c in comps {
        let mut i = 0;
        while i < live.len() {
            if c.x0 - live[i].x1 > MAX_GLYPH_H / 2 {
                done.push(live.swap_remove(i));
            } else {
                i += 1;
            }
        }
        let cy = (c.y0 + c.y1) as f32 * 0.5;
        let best = live
            .iter_mut()
            .filter(|b| {
                let tall = b.tall.max(c.h()).max(6) as f32;
                let gap = (c.x0 - b.x1) as f32;
                let slack = tall * 0.28;
                let mid = (b.y0 + b.y1) as f32 * 0.5;
                let inside = cy >= b.y0 as f32 - slack && cy <= b.y1 as f32 + slack;
                let around = mid >= c.y0 as f32 - slack && mid <= c.y1 as f32 + slack;
                let merged_h = (b.y1.max(c.y1) - b.y0.min(c.y0)) as f32;
                gap <= tall * 0.45 && (inside || around) && merged_h <= tall * 1.7
            })
            .max_by_key(|b| b.x1);
        match best {
            Some(b) => {
                b.y0 = b.y0.min(c.y0);
                b.y1 = b.y1.max(c.y1);
                b.x1 = b.x1.max(c.x1);
                b.tall = b.tall.max(c.h());
                b.comps.push(c);
            }
            None => live.push(Building {
                y0: c.y0,
                y1: c.y1,
                x1: c.x1,
                tall: c.h(),
                comps: vec![c],
            }),
        }
    }
    done.append(&mut live);

    let mut runs: Vec<TextRun> = done
        .into_iter()
        .filter(|b| b.tall >= 5)
        .flat_map(|b| split_words(finish_run(img, &b)))
        .collect();
    runs.sort_by_key(|r| (r.rect.y, r.rect.x));
    runs
}

/// Split a run into glyphs. The edge mask is too fat for that (neighbours touch), so this looks at
/// how far each column gets from the background colour. Channels are averaged so that ClearType
/// colour fringes do not bridge the gap between two letters.
fn finish_run(img: &ImageBuf, b: &Building) -> TextRun {
    let x0 = b.comps.iter().map(|c| c.x0).min().unwrap_or(0);
    let rect = RectI {
        x: x0,
        y: b.y0,
        w: b.x1 - x0,
        h: b.y1 - b.y0,
    };
    let (area, dist) = ink_distance(img, rect.inflate(2), |d| d.iter().sum::<i32>() / 3);
    let (w, h) = (area.w as usize, area.h as usize);
    let peak = dist.iter().copied().max().unwrap_or(0).max(24);
    let ink = |x: usize, y: usize| dist[y * w + x] * 100 >= peak * 38;

    let mut glyphs: Vec<(i32, i32)> = Vec::new();
    let mut value_from = None;
    let mut open = None;
    for x in 0..=w {
        let on = x < w && (0..h).any(|y| ink(x, y));
        match (on, open) {
            (true, None) => open = Some(x),
            (false, Some(a)) => {
                if is_equals_sign(a, x, h, b.tall, &ink) {
                    value_from = Some(glyphs.len() + 1);
                }
                glyphs.push((area.x + a as i32, area.x + x as i32));
                open = None;
            }
            _ => {}
        }
    }
    if glyphs.is_empty() {
        glyphs.push((rect.x, rect.x + rect.w));
    }
    TextRun {
        rect,
        value_from: value_from.filter(|i| *i < glyphs.len()),
        glyphs,
    }
}

/// Word spaces in proportional fonts are too narrow for the ink grouping above. In a fixed-pitch
/// font real spaces are already separate, and wide gaps around `.` or `1` must not be split.
fn split_words(run: TextRun) -> Vec<TextRun> {
    let g = &run.glyphs;
    if g.len() < 4 {
        return vec![run];
    }
    let median = |mut v: Vec<i32>| {
        v.sort_unstable();
        v[v.len() / 2]
    };
    let steps: Vec<i32> = g
        .windows(2)
        .map(|p| (p[1].0 + p[1].1 - p[0].0 - p[0].1) / 2)
        .collect();
    let pitch = median(steps.clone()).max(1);
    // Touching letters count as one glyph, so centres sit on multiples of half a pitch.
    let regular = steps
        .iter()
        .filter(|s| {
            let half = pitch as f32 * 0.5;
            let k = (**s as f32 / half).round();
            k >= 2.0 && (**s as f32 - k * half).abs() <= (pitch as f32 * 0.12).max(1.0)
        })
        .count();
    if regular * 100 >= steps.len() * 85 {
        return vec![run];
    }
    let gaps: Vec<i32> = g.windows(2).map(|p| p[1].0 - p[0].1).collect();
    let space = (median(gaps.clone()) * 2 + 1)
        .max(run.rect.h * 28 / 100)
        .max(3);
    let mut out = Vec::new();
    let mut a = 0;
    for b in 1..=g.len() {
        if b == g.len() || gaps[b - 1] >= space {
            out.push(TextRun {
                rect: run.span(a, b),
                glyphs: g[a..b].to_vec(),
                value_from: run.value_from.filter(|v| *v > a && *v < b).map(|v| v - a),
            });
            a = b;
        }
    }
    out
}

/// Two stacked, solid horizontal bars.
fn is_equals_sign(
    a: usize,
    b: usize,
    h: usize,
    tall: i32,
    ink: &impl Fn(usize, usize) -> bool,
) -> bool {
    let w = b - a;
    if w < 4 {
        return false;
    }
    let mut bars: Vec<usize> = Vec::new();
    let mut inside = false;
    for y in 0..h {
        let n = (a..b).filter(|x| ink(*x, y)).count();
        if n == 0 {
            inside = false;
        } else if n * 10 < w * 7 {
            return false;
        } else if inside {
            *bars.last_mut().unwrap() += 1;
        } else {
            bars.push(1);
            inside = true;
        }
    }
    bars.len() == 2 && bars.iter().all(|t| *t < w && *t as i32 * 4 <= tall.max(8))
}

/// Per-pixel distance from the background colour (median of the border) inside `rect`.
fn ink_distance(
    img: &ImageBuf,
    rect: RectI,
    combine: impl Fn([i32; 3]) -> i32,
) -> (RectI, Vec<i32>) {
    let r = rect.clamp(img.width, img.height);
    let (w, h) = (r.w.max(1) as usize, r.h.max(1) as usize);
    let at = |x: usize, y: usize| {
        let o = ((r.y as usize + y) * img.width as usize + r.x as usize + x) * 4;
        [img.data[o], img.data[o + 1], img.data[o + 2]]
    };
    let mut edge: [Vec<u8>; 3] = Default::default();
    for x in 0..w {
        for y in [0, h - 1] {
            (0..3).for_each(|c| edge[c].push(at(x, y)[c]));
        }
    }
    let bg = edge.map(|mut v| {
        v.sort_unstable();
        v[v.len() / 2] as i32
    });
    let mut dist = vec![0i32; w * h];
    for y in 0..h {
        for x in 0..w {
            let p = at(x, y);
            dist[y * w + x] = combine(std::array::from_fn(|c| (p[c] as i32 - bg[c]).abs()));
        }
    }
    (r, dist)
}

/// Black-on-white copy of `rect`, independent of theme and text colour, padded and enlarged so the
/// glyphs land in the size range Windows OCR reads best.
pub fn normalized_crop(img: &ImageBuf, rect: RectI, text_h: i32) -> ImageBuf {
    let (r, dist) = ink_distance(img, rect.inflate(3), |d| d.into_iter().max().unwrap_or(0));
    let (mut w, mut h) = (r.w.max(1) as usize, r.h.max(1) as usize);
    // Very large text (4K at 300%) reads worse than normal text: average it down first.
    let shrink = ((text_h as f32 / 38.0).round() as usize).max(1);
    let dist = if shrink > 1 {
        let (sw, sh) = (w.div_ceil(shrink), h.div_ceil(shrink));
        let mut small = vec![0i32; sw * sh];
        for y in 0..sh {
            for x in 0..sw {
                let (x1, y1) = ((x + 1) * shrink, (y + 1) * shrink);
                let (x1, y1) = (x1.min(w), y1.min(h));
                let mut sum = 0;
                for yy in y * shrink..y1 {
                    sum += dist[yy * w + x * shrink..yy * w + x1].iter().sum::<i32>();
                }
                small[y * sw + x] = sum / ((x1 - x * shrink) * (y1 - y * shrink)) as i32;
            }
        }
        (w, h) = (sw, sh);
        small
    } else {
        dist
    };
    let text_h = text_h / shrink as i32;
    let peak = dist.iter().copied().max().unwrap_or(0).max(24) as f32;
    let scale = (34.0 / text_h.max(6) as f32).clamp(1.0, 4.0);
    let pad = 24usize;
    let (tw, th) = (
        (w as f32 * scale).round() as usize,
        (h as f32 * scale).round() as usize,
    );
    let (ow, oh) = (tw + 2 * pad, th + 2 * pad);
    let mut out = vec![255u8; ow * oh * 4];
    for y in 0..th {
        let fy = ((y as f32 + 0.5) / scale - 0.5).clamp(0.0, (h - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(h - 1);
        for x in 0..tw {
            let fx = ((x as f32 + 0.5) / scale - 0.5).clamp(0.0, (w - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(w - 1);
            let g = |x: usize, y: usize| dist[y * w + x] as f32;
            let v = (g(x0, y0) * (1.0 - tx) + g(x1, y0) * tx) * (1.0 - ty)
                + (g(x0, y1) * (1.0 - tx) + g(x1, y1) * tx) * ty;
            let ink = 255 - (v / peak * 255.0).clamp(0.0, 255.0) as u8;
            let o = ((y + pad) * ow + x + pad) * 4;
            out[o..o + 3].fill(ink);
        }
    }
    ImageBuf::from_rgba(ow as u32, oh as u32, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Rgba;

    fn bar(img: &mut ImageBuf, x: i32, y: i32, w: i32, h: i32) {
        for yy in y..y + h {
            for xx in x..x + w {
                let o = ((yy as u32 * img.width + xx as u32) * 4) as usize;
                img.data[o..o + 3].fill(240);
            }
        }
    }

    #[test]
    fn splits_words_and_finds_equals_sign() {
        let mut img = ImageBuf::new_solid(300, 60, Rgba::new(12, 14, 18, 255));
        // "||=||" then a wide space, then "||"
        for x in [10, 22, 50, 62] {
            bar(&mut img, x, 20, 6, 18);
        }
        bar(&mut img, 34, 26, 10, 2);
        bar(&mut img, 34, 32, 10, 2);
        for x in [110, 122] {
            bar(&mut img, x, 20, 6, 18);
        }
        let runs = segment_text(&img);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert_eq!(runs[0].glyphs.len(), 5);
        assert_eq!(runs[0].value_from, Some(3));
        assert_eq!(runs[1].glyphs.len(), 2);
    }
}
