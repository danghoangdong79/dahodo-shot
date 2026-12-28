//! Pure-Rust offline PII & secret detector for 1-click Smart Auto-Redact.
//! Identifies API keys, tokens, emails, IPv4 addresses, and phone numbers.
//! OCR says what the text is, pixel runs (`textseg`) say where it really is, and long strings that
//! OCR skipped are re-read in short pieces. Dates, versions, prices and normal words are left alone.

use crate::model::RectI;
use crate::textseg::TextRun;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensitiveKind {
    Email,
    SecretToken,
    IpAddress,
    Phone,
}

fn trim_edge_punct(s: &str) -> &str {
    s.trim_matches(|c: char| {
        matches!(
            c,
            ',' | ';'
                | '"'
                | '\''
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | ':'
                | '`'
                | '='
                | '—'
                | '–'
        )
    })
}

fn is_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.len() < 4 || domain.contains('@') {
        return false;
    }
    let Some((host, tld)) = domain.rsplit_once('.') else {
        return false;
    };
    !host.is_empty()
        && tld.len() >= 2
        && tld.len() <= 10
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
}

fn is_ipv4(s: &str) -> bool {
    let core = s.split(':').next().unwrap_or(s);
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    let mut nums = [0u8; 4];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.len() > 3 || !p.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        let Ok(v) = p.parse::<u8>() else {
            return false;
        };
        nums[i] = v;
    }
    // Ignore version-like 0.x.x.x
    nums[0] != 0
}

fn is_secret_token(s: &str) -> bool {
    // Well-known API key prefixes
    let prefixes = [
        "sk-",
        "sk_",
        "pk_live_",
        "pk_test_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "AIza",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "AKIA",
        "ASIA",
        "eyJ",
        "glpat-",
        "npm_",
        "hf_",
    ];
    if prefixes.iter().any(|p| s.starts_with(p)) && s.len() >= 12 {
        return true;
    }

    // High-entropy long hex or alphanumeric token (>= 28 chars, mixed digits + letters, no spaces/slashes)
    if s.len() >= 28
        && !s.contains('/')
        && !s.contains('\\')
        && !s.contains('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        let digits = s.chars().filter(|c| c.is_ascii_digit()).count();
        let letters = s.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if digits >= 5 && letters >= 5 {
            return true;
        }
    }
    false
}

fn is_phone(s: &str) -> bool {
    // Reject obvious dates like 2026-12-27 or 27/12/2026
    if s.contains('/') {
        return false;
    }
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 9 || digits.len() > 13 {
        return false;
    }
    // Must only contain phone chars
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | ' '))
    {
        return false;
    }
    // Common VN mobile (03/05/07/08/09, +84) or international (+...) with 9-12 digits
    s.starts_with('+')
        || (digits.len() == 10
            && (digits.starts_with("03")
                || digits.starts_with("05")
                || digits.starts_with("07")
                || digits.starts_with("08")
                || digits.starts_with("09")))
        || (digits.len() == 11 && digits.starts_with("84"))
}

pub fn classify_sensitive(word: &str) -> Option<SensitiveKind> {
    let clean = trim_edge_punct(word);
    if clean.len() < 6 {
        return None;
    }
    if let Some(kind) = classify_token(clean) {
        return Some(kind);
    }
    // Also inspect KEY=VALUE or =VALUE forms when OCR keeps them glued together
    if let Some((_, rhs)) = clean.split_once('=')
        && let Some(kind) = classify_token(trim_edge_punct(rhs))
    {
        return Some(kind);
    }
    None
}

fn classify_token(clean: &str) -> Option<SensitiveKind> {
    if clean.len() < 6 {
        return None;
    }
    if is_email(clean) {
        return Some(SensitiveKind::Email);
    }
    if is_secret_token(clean) {
        return Some(SensitiveKind::SecretToken);
    }
    if is_ipv4(clean) {
        return Some(SensitiveKind::IpAddress);
    }
    if let Some((_, rhs)) = clean.split_once('@')
        && is_ipv4(trim_edge_punct(rhs))
    {
        return Some(SensitiveKind::IpAddress);
    }
    if is_phone(clean) {
        return Some(SensitiveKind::Phone);
    }
    None
}

fn is_ocr_connector(s: &str) -> bool {
    matches!(s, "." | "-" | "_" | "@" | ":" | "=" | "—" | "–" | "+" | "/")
}

fn union_rect(a: RectI, b: RectI) -> RectI {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.w).max(b.x + b.w);
    let y1 = (a.y + a.h).max(b.y + b.h);
    RectI {
        x: x0,
        y: y0,
        w: (x1 - x0).max(1),
        h: (y1 - y0).max(1),
    }
}

/// Stitch adjacent OCR tokens on the same line split by punctuation (e.g. `alice.dev@example` + `.` + `com`).
fn stitch_ocr_words(words: &[(String, RectI)]) -> Vec<(String, RectI)> {
    let mut out: Vec<(String, RectI)> = Vec::with_capacity(words.len());
    for (txt, rect) in words {
        let t = txt.trim();
        if t.is_empty() {
            continue;
        }
        if let Some((prev_txt, prev_rect)) = out.last_mut() {
            let max_h = prev_rect.h.max(rect.h).max(8) as f32;
            let prev_cy = prev_rect.y as f32 + prev_rect.h as f32 * 0.5;
            let cur_cy = rect.y as f32 + rect.h as f32 * 0.5;
            let same_line = (prev_cy - cur_cy).abs() <= max_h * 0.55;
            let gap = rect.x - (prev_rect.x + prev_rect.w);
            let touching = gap >= -(max_h * 0.35) as i32
                && (gap as f32 <= max_h * 0.35
                    || ((is_ocr_connector(t)
                        || prev_txt.chars().last().is_some_and(|c| {
                            matches!(c, '.' | '-' | '_' | '@' | ':' | '=' | '—' | '–')
                        }))
                        && gap as f32 <= max_h * 0.72));
            if same_line && touching {
                if t == "—" || t == "–" {
                    prev_txt.push('-');
                } else {
                    prev_txt.push_str(t);
                }
                *prev_rect = union_rect(*prev_rect, *rect);
                continue;
            }
        }
        let norm = t.replace(['—', '–'], "-");
        out.push((norm, *rect));
    }
    out
}

const SECRET_LABELS: [&str; 9] = [
    "PASSWORD",
    "PASSWD",
    "PASSPHRASE",
    "SECRET",
    "TOKEN",
    "APIKEY",
    "ACCESSKEY",
    "PRIVATEKEY",
    "PWD",
];

/// `OPENAI_API_KEY`, `db.password:` ... Only the part right before the value is considered.
fn is_secret_label(text: &str) -> bool {
    let up: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase();
    SECRET_LABELS.iter().any(|l| up.ends_with(l))
        || up.ends_with("KEY") && (text.contains(['_', '-']) || up.ends_with("SSKEY"))
}

/// OCR swaps look-alikes inside numbers (`203.O.ll3.42`).
fn as_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'O' | 'o' | 'Q' | 'Ø' | 'ø' | '€' => '0',
            'l' | 'I' | '|' | 'i' => '1',
            'S' => '5',
            'B' => '8',
            c => c,
        })
        .collect()
}

fn contains_ipv4(s: &str) -> bool {
    // Any four octets in a row: joining pieces can leave an extra one in front.
    as_digits(s)
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|t| {
            let parts: Vec<&str> = t.trim_matches('.').split('.').collect();
            parts.windows(4).any(|p| {
                // A clipped neighbour can add a digit at either end (`1203.0.113.42`).
                let first = &p[0][p[0].len().saturating_sub(3)..];
                let last = &p[3][..p[3].len().min(3)];
                is_ipv4(&[first, p[1], p[2], last].join("."))
            })
        })
}

fn contains_email(s: &str) -> bool {
    s.char_indices().filter(|(_, c)| *c == '@').any(|(i, _)| {
        let left = s[..i].chars().next_back();
        let host: String = s[i + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
            .collect();
        left.is_some_and(|c| c.is_ascii_alphanumeric())
            && host.starts_with(|c: char| c.is_ascii_alphabetic())
            && host
                .rsplit_once('.')
                .is_some_and(|(h, tld)| h.len() >= 2 && !tld.is_empty())
    })
}

/// Letters and digits that keep alternating: keys, hashes, tokens. Not words, paths or file names.
fn looks_random(s: &str) -> bool {
    if s.contains(['/', '\\', '(', '<', '{']) {
        return false;
    }
    let kinds: Vec<bool> = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.is_ascii_digit())
        .collect();
    let digits = kinds.iter().filter(|d| **d).count();
    let flips = kinds.windows(2).filter(|p| p[0] != p[1]).count();
    digits >= 4 && kinds.len() - digits >= 4 && flips >= 6
}

/// In a real key almost every short piece mixes letters and digits; `x86_64-pc-windows` does not.
fn mixed_throughout(pieces: &[String]) -> bool {
    let mixed = |p: &&String| {
        p.contains(|c: char| c.is_ascii_digit()) && p.contains(|c: char| c.is_ascii_alphabetic())
    };
    pieces.iter().filter(mixed).count() * 10 >= pieces.len() * 6
}

/// The `=` was not found, but the string starts like `AWS_SECRET_...`.
fn names_a_secret(s: &str) -> bool {
    let up = s.to_ascii_uppercase();
    SECRET_LABELS.iter().any(|l| up.contains(l))
}

/// Base64 secrets may hold few digits, but upper and lower case alternate all the way.
fn looks_base64(s: &str, min_flips: usize) -> bool {
    if s.contains(['\\', '.', '(', '<', '{', ' ']) || s.contains("//") {
        return false;
    }
    let letters: Vec<bool> = s
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.is_ascii_uppercase())
        .collect();
    let flips = letters.windows(2).filter(|p| p[0] != p[1]).count();
    flips >= min_flips && s.contains(|c: char| c.is_ascii_digit())
}

fn has_key_prefix(s: &str) -> bool {
    let t = s.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
    [
        "sk-",
        "sk_",
        "pk_live",
        "pk_test",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat",
        "AIza",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "AKIA",
        "ASIA",
        "eyJ",
        "glpat-",
        "npm_",
        "hf_",
    ]
    .iter()
    .any(|p| t.starts_with(p))
}

/// Join overlapping readings of the same string. A wrong seam is harmless: rules look for shape.
fn merge_pieces(pieces: &[String]) -> String {
    let mut out = String::new();
    for p in pieces {
        let p = p.trim_matches(|c: char| matches!(c, ':' | '•' | ',' | '\'' | '`' | ';'));
        let have: Vec<char> = out.chars().collect();
        let add: Vec<char> = p.chars().collect();
        let k = (1..=have.len().min(add.len()).min(7))
            .rev()
            .find(|k| have[have.len() - k..] == add[..*k])
            .unwrap_or(0);
        out.extend(&add[k..]);
    }
    out
}

fn center_in(r: &RectI, run: &RectI) -> bool {
    let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
    let s = run.h / 3;
    cx >= run.x - 2 && cx <= run.x + run.w + 2 && cy >= run.y - s && cy <= run.y + run.h + s
}

/// Phone numbers written with spaces (`0912 345 678`, `+84 912 345 678`) span several OCR words.
fn spaced_phones(words: &[(String, RectI)]) -> Vec<RectI> {
    let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).count();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let mut joined = String::new();
        let mut rect = words[i].1;
        let mut hit = None;
        for (j, (t, r)) in words.iter().enumerate().skip(i).take(6) {
            let t = t
                .trim()
                .trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')'));
            let phone_chars = t
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
            let near = j == i
                || (r.x - (rect.x + rect.w) <= rect.h.max(r.h)
                    && r.x >= rect.x
                    && (r.y - rect.y).abs() <= rect.h.max(r.h) / 2);
            if t.is_empty() || !phone_chars || !near {
                break;
            }
            joined.push_str(t);
            rect = union_rect(rect, *r);
            if j > i && digits(&joined) >= 9 && is_phone(&joined) {
                hit = Some((j, rect));
            }
        }
        if let Some((j, r)) = hit {
            out.push(r);
            i = j;
        }
        i += 1;
    }
    out
}

const PIECE: usize = 10;
const PIECE_STEP: usize = 6;
/// Upper bound on extra OCR reads, so a wall of text cannot stall the scan.
const MAX_PIECES: usize = 600;

/// Decide what to mask. `words` is the whole-image OCR pass, `runs` the ink found in the pixels and
/// `read` re-reads a small rectangle (rect, text height).
pub fn find_sensitive(
    words: &[(String, RectI)],
    runs: &[TextRun],
    max_w: u32,
    max_h: u32,
    mut read: impl FnMut(RectI, i32) -> String,
) -> Vec<(SensitiveKind, RectI)> {
    let mut hits: Vec<(SensitiveKind, RectI)> = Vec::new();
    let mut budget = MAX_PIECES;

    // 1. Anything the plain OCR pass already recognises, snapped to the real ink.
    let stitched = stitch_ocr_words(words);
    for (text, rect) in stitched.iter().chain(words.iter()) {
        if let Some(kind) = classify_sensitive(text) {
            hits.push((kind, snap_to_ink(*rect, text.chars().count(), runs)));
        }
    }
    for rect in spaced_phones(words) {
        hits.push((SensitiveKind::Phone, snap_height(rect, runs)));
    }

    // 2. Unspaced strings: read again in short overlapping pieces.
    for (i, run) in runs.iter().enumerate() {
        let from = run.value_from.unwrap_or(0);
        let value = run.span(from, run.glyphs.len());
        let mut inside: Vec<&(String, RectI)> = words
            .iter()
            .filter(|(_, r)| center_in(r, &run.rect))
            .collect();
        inside.sort_by_key(|(_, r)| r.x);
        let plain: String = inside.iter().map(|(t, _)| t.as_str()).collect();

        let label = if from > 1 {
            // `NAME=value` in one string: read the name on its own.
            budget = budget.saturating_sub(2);
            let end = from - 1;
            let whole = read(run.span(0, end), run.rect.h);
            if is_secret_label(&whole) || end <= PIECE {
                whole
            } else {
                read(run.span(end - PIECE, end), run.rect.h)
            }
        } else {
            left_label(i, runs, words)
        };
        let chars = run.char_count();
        // `password: x` counts, `the token expired` does not, `secret wJalr...` (long) does.
        let labelled =
            is_secret_label(&label) && (from > 0 || label.ends_with([':', '=']) || chars >= 20);
        if chars < 6 || (chars < 8 && !labelled) {
            continue;
        }
        let covered: i32 = inside.iter().map(|(_, r)| r.w).sum();
        let ordinary = covered * 10 >= run.rect.w * 8
            && !plain.contains(['@', '='])
            && plain.chars().filter(|c| c.is_ascii_digit()).count() < 3;
        if ordinary && !labelled {
            continue;
        }

        let readable = covered * 2 >= run.rect.w;
        let rhs = plain.rsplit_once('=').map_or(plain.as_str(), |(_, r)| r);
        let value_chars = chars.saturating_sub(from);
        let judge = |pieces: &[String]| {
            let text = merge_pieces(pieces);
            let text = text.as_str();
            let has_digit = text.chars().any(|c| c.is_ascii_digit());
            // `KEY=process.env.API_KEY`, `KEY=getKey()` are code, not secrets.
            let code =
                text.contains(['(', '$', '{']) || text.contains("env") || rhs.contains("env");
            if contains_ipv4(text) || contains_ipv4(rhs) {
                Some(SensitiveKind::IpAddress)
            } else if contains_email(text) || contains_email(rhs) {
                Some(SensitiveKind::Email)
            } else if value_chars >= 12 && (has_key_prefix(text) || has_key_prefix(rhs))
                || value_chars >= 18 && looks_random(text) && mixed_throughout(pieces)
                || value_chars >= 32 && !readable && looks_base64(text, 9)
                || value_chars >= 28 && (from > 0 || names_a_secret(text)) && looks_base64(text, 6)
                || labelled && !code && (value_chars >= 16 || value_chars >= 6 && has_digit)
            {
                Some(SensitiveKind::SecretToken)
            } else {
                None
            }
        };
        // Different cuts give OCR another chance when the first reading is inconclusive.
        let kind = [(PIECE, PIECE_STEP), (7, 4), (14, 9)]
            .iter()
            .find_map(|&(size, step)| {
                let n = run.glyphs.len();
                let mut pieces = Vec::new();
                let mut a = from;
                while a < n && budget > 0 {
                    let b = (a + size).min(n);
                    budget -= 1;
                    pieces.push(read(run.span(a, b), run.rect.h));
                    if b == n {
                        break;
                    }
                    a += step;
                }
                judge(&pieces)
            });
        if let Some(kind) = kind {
            hits.push((kind, value));
        }
    }

    // 3. Phone numbers written with spaces where OCR skipped or misread a group.
    let short: Vec<(&TextRun, Option<String>)> = runs
        .iter()
        .filter(|r| r.char_count() <= 7)
        .filter_map(|r| {
            let seen: String = words
                .iter()
                .filter(|(_, w)| center_in(w, &r.rect))
                .map(|(t, _)| as_digits(t))
                .collect();
            let phone = |s: &str| s.chars().all(|c| c.is_ascii_digit() || c == '+');
            if seen.is_empty() {
                Some((r, None))
            } else {
                phone(&seen).then_some((r, Some(seen)))
            }
        })
        .collect();
    for (first, _) in &short {
        let mut group = Vec::new();
        let mut rect = first.rect;
        let mut next = short.iter().position(|(r, _)| std::ptr::eq(*r, *first));
        while let Some(i) = next {
            group.push(i);
            rect = union_rect(rect, short[i].0.rect);
            if group.len() == 5 {
                break;
            }
            next = short.iter().position(|(r, _)| {
                let gap = r.rect.x - (rect.x + rect.w);
                gap >= 0
                    && gap <= rect.h * 3 / 2
                    && (r.rect.y + r.rect.h / 2 - rect.y - rect.h / 2).abs() <= rect.h / 3
            });
        }
        let chars: usize = group.iter().map(|i| short[*i].0.char_count()).sum();
        if group.len() < 2 || !(9..=15).contains(&chars) || budget < group.len() {
            continue;
        }
        let mut text = String::new();
        for i in &group {
            let (run, seen) = &short[*i];
            text.push_str(&seen.clone().unwrap_or_else(|| {
                budget -= 1;
                as_digits(&read(run.rect, run.rect.h))
            }));
        }
        if is_phone(&text) {
            hits.push((SensitiveKind::Phone, rect));
        }
    }

    // 4. Pad, clamp, drop anything already covered by a bigger mask.
    let mut out: Vec<(SensitiveKind, RectI)> = Vec::new();
    hits.sort_by_key(|(_, r)| -(r.w * r.h));
    for (kind, rect) in hits {
        let r = rect.inflate(5).clamp(max_w, max_h);
        let dup = out.iter().any(|(_, o)| {
            let ix = (o.x + o.w).min(r.x + r.w) - o.x.max(r.x);
            let iy = (o.y + o.h).min(r.y + r.h) - o.y.max(r.y);
            ix * 100 >= r.w * 97 && iy * 100 >= r.h * 90
        });
        if !r.is_empty() && !dup {
            out.push((kind, r));
        }
    }
    out.sort_by_key(|(_, r)| (r.y, r.x));
    out
}

/// Text just left of run `i` on the same line.
fn left_label(i: usize, runs: &[TextRun], words: &[(String, RectI)]) -> String {
    let me = &runs[i].rect;
    words
        .iter()
        .filter(|(_, r)| {
            let gap = me.x - (r.x + r.w);
            (r.y + r.h / 2 - me.y - me.h / 2).abs() <= me.h / 2 && gap >= -2 && gap <= me.h * 2
        })
        .max_by_key(|(_, r)| r.x + r.w)
        .map(|(t, _)| t.trim())
        .unwrap_or("")
        .to_string()
}

fn snap_height(rect: RectI, runs: &[TextRun]) -> RectI {
    runs.iter()
        .filter(|r| {
            r.rect.x < rect.x + rect.w
                && r.rect.x + r.rect.w > rect.x
                && (r.rect.y + r.rect.h / 2 - rect.y - rect.h / 2).abs() <= rect.h / 2
        })
        .fold(rect, |acc, r| {
            let mut ink = r.rect;
            ink.x = ink.x.max(rect.x);
            ink.w = (r.rect.x + r.rect.w).min(rect.x + rect.w) - ink.x;
            union_rect(acc, ink)
        })
}

/// OCR boxes are tight and sometimes stop short. Use the whole string when the word is most of it.
fn snap_to_ink(rect: RectI, chars: usize, runs: &[TextRun]) -> RectI {
    let owner = runs.iter().find(|r| center_in(&rect, &r.rect));
    if let Some(run) = owner {
        let from = run.value_from.unwrap_or(0);
        let value = run.span(from, run.glyphs.len());
        let value_chars = run.char_count().saturating_sub(from);
        if value_chars * 10 <= chars * 14 && rect.x + rect.w > value.x {
            return value;
        }
        let mut r = snap_height(rect, runs);
        for g in &run.glyphs {
            if g.0 < r.x + r.w && g.1 > r.x {
                r = union_rect(
                    r,
                    RectI {
                        x: g.0,
                        y: r.y,
                        w: g.1 - g.0,
                        h: r.h,
                    },
                );
            }
        }
        return r;
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_real_secrets_and_pii() {
        assert_eq!(
            classify_sensitive("alice@example.com"),
            Some(SensitiveKind::Email)
        );
        assert_eq!(
            classify_sensitive("(user+dev@gmail.com),"),
            Some(SensitiveKind::Email)
        );
        assert_eq!(
            classify_sensitive("sk-proj-9a8b7c6d5e4f3a2b1c0d"),
            Some(SensitiveKind::SecretToken)
        );
        assert_eq!(
            classify_sensitive("gho_1234567890abcdef123456"),
            Some(SensitiveKind::SecretToken)
        );
        assert_eq!(
            classify_sensitive("203.0.113.42:8080"),
            Some(SensitiveKind::IpAddress)
        );
        assert_eq!(classify_sensitive("0912345678"), Some(SensitiveKind::Phone));
        assert_eq!(
            classify_sensitive("+84901234567"),
            Some(SensitiveKind::Phone)
        );
        assert_eq!(
            classify_sensitive("OPENAI_KEY=sk-proj-9a8b7c6d5e4f3a2b1c0d"),
            Some(SensitiveKind::SecretToken)
        );
        assert_eq!(
            classify_sensitive("admin@203.0.113.42"),
            Some(SensitiveKind::IpAddress)
        );
        assert_eq!(
            classify_sensitive("=admin@203.0.113.42:8080"),
            Some(SensitiveKind::IpAddress)
        );
        assert_eq!(
            classify_sensitive("=alice.dev@example.com"),
            Some(SensitiveKind::Email)
        );
    }

    fn words(items: &[(&str, i32, i32, i32)]) -> Vec<(String, RectI)> {
        items
            .iter()
            .map(|(t, x, y, w)| {
                (
                    t.to_string(),
                    RectI {
                        x: *x,
                        y: *y,
                        w: *w,
                        h: 18,
                    },
                )
            })
            .collect()
    }

    /// Evenly spaced 8 px glyphs, 10 px pitch.
    fn run(x: i32, y: i32, n: usize, value_from: Option<usize>) -> TextRun {
        let glyphs: Vec<_> = (0..n as i32)
            .map(|i| (x + i * 10, x + i * 10 + 8))
            .collect();
        TextRun {
            rect: RectI {
                x,
                y,
                w: n as i32 * 10 - 2,
                h: 18,
            },
            glyphs,
            value_from,
        }
    }

    #[test]
    fn masks_a_key_that_ocr_skipped_entirely() {
        let secret = "sk-proj-9a8b7c6d5e4f3a2b1c0d9e8f";
        let full = format!("OPENAI_API_KEY={secret}");
        let r = run(0, 40, full.len(), Some(15));
        // Whole-image OCR only saw the label.
        let w = words(&[("OPENAI_API_KEY", 0, 40, 140)]);
        let hits = find_sensitive(&w, &[r], 900, 200, |rect, _| {
            let a = (rect.x / 10) as usize;
            full[a..a + ((rect.w + 2) / 10) as usize].to_string()
        });
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].0, SensitiveKind::SecretToken);
        assert_eq!(hits[0].1.x, 145, "label stays readable");
        assert!(hits[0].1.x + hits[0].1.w >= full.len() as i32 * 10 - 2);
    }

    #[test]
    fn masks_misread_ip_spaced_phone_and_labelled_password() {
        let ip = "admin@2O3.0.ll3.42:8080";
        let hits = find_sensitive(&[], &[run(0, 0, ip.len(), None)], 900, 200, |rect, _| {
            let a = (rect.x / 10) as usize;
            ip[a..a + ((rect.w + 2) / 10) as usize].to_string()
        });
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, SensitiveKind::IpAddress);

        for w in [
            words(&[
                ("call", 0, 0, 38),
                ("0912", 48, 0, 38),
                ("345", 96, 0, 28),
                ("678", 134, 0, 28),
            ]),
            words(&[
                ("+84", 0, 0, 28),
                ("912", 38, 0, 28),
                ("345", 76, 0, 28),
                ("678", 114, 0, 28),
            ]),
        ] {
            let hits = find_sensitive(&w, &[], 900, 200, |_, _| String::new());
            assert_eq!(hits.len(), 1, "{w:?}");
            assert_eq!(hits[0].0, SensitiveKind::Phone);
        }

        let w = words(&[("password:", 0, 0, 88)]);
        let hits = find_sensitive(
            &w,
            &[run(0, 0, 9, None), run(104, 0, 8, None)],
            900,
            200,
            |_, _| "hunter42".into(),
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1.x, 99);
    }

    #[test]
    fn leaves_ordinary_code_alone() {
        for safe in [
            "DASHBOARD_SECTION=UserSettings/ApiAccess/Overview",
            "x86_64-pc-windows-msvc",
            "Screenshot_2026-12-28_132749.png",
            "verify_sha256(&binary)?;",
            "2026-12-28T13:27:49",
            "C:\\Projects\\app\\v2\\build31",
            "https://example.com/a1b2/c3d4",
            "@types/node18",
            "1_300_000",
        ] {
            let hits = find_sensitive(
                &[],
                &[run(0, 0, safe.chars().count(), None)],
                900,
                200,
                |rect, _| {
                    let a = (rect.x / 10) as usize;
                    safe.chars()
                        .skip(a)
                        .take(((rect.w + 2) / 10) as usize)
                        .collect()
                },
            );
            assert!(hits.is_empty(), "false positive on {safe}");
        }
    }

    #[test]
    fn ignores_safe_everyday_text() {
        for safe in [
            "README.md",
            "2026-12-27",
            "27/12/2026",
            "v0.8.2",
            "PROJ_2026",
            "BTCUSD",
            "123,456,789",
            "https://example.com/docs/",
            "C:\\Projects\\dahodo-shot",
            "localhost",
        ] {
            assert_eq!(classify_sensitive(safe), None, "false positive on {safe}");
        }
    }
}
