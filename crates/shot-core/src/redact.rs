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
    /// A figure in a column the user pointed at. Never found on its own.
    Figure,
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
    // `1.250.000.000` is money. Zero-padded addresses (`192.168.001.010`) pad every octet.
    if parts.contains(&"000") && (parts.iter().any(|p| p.len() != 3) || parts[3] == "000") {
        return false;
    }
    // Ignore version-like 0.x.x.x
    nums[0] != 0
}

/// Vietnamese money: `120.000.000`, `1.250.000.000`. Amounts never start with 0, phone numbers do.
/// Four groups or more must end in `000`, otherwise it could be an IP address.
fn is_dotted_amount(s: &str) -> bool {
    let groups: Vec<&str> = s.split('.').collect();
    groups.len() >= 2
        && (1..=3).contains(&groups[0].len())
        && !groups[0].starts_with('0')
        && groups[1..].iter().all(|g| g.len() == 3)
        && groups.iter().all(|g| g.chars().all(|c| c.is_ascii_digit()))
        && (groups.len() <= 3 || groups.ends_with(&["000"]))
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
        if digits >= 5 && letters >= 5 && !is_size(s) {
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
    // `84.000.000.000` and `+120.000.000` are money: no subscriber number starts with 0 or ends in
    // six zeros, except round Vietnamese ones (`+84 900 000 000`).
    let vn = digits.starts_with("84") && !digits.starts_with("840");
    if s.starts_with('+') {
        return vn || !digits.ends_with("000000");
    }
    // Common VN mobile (03/05/07/08/09), landline (02x, 11 digits) or 84 without the plus
    (digits.len() == 10
        && (digits.starts_with("03")
            || digits.starts_with("05")
            || digits.starts_with("07")
            || digits.starts_with("08")
            || digits.starts_with("09")))
        || (digits.len() == 11 && (vn || digits.starts_with("02")))
}

/// `is_phone` for OCR text, where `000` often comes back as `OOO`.
fn reads_as_phone(s: &str) -> bool {
    s.contains(|c: char| c.is_ascii_digit() || c == '.') && is_phone(&number_text(s))
}

/// `28.12.2026`, `28-12-2026`, also when OCR lost a separator (`28.122026`).
fn is_date(s: &str) -> bool {
    let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let between = |s: &str, max: u8| s.parse::<u8>().is_ok_and(|v| (1..=max).contains(&v));
    d.len() == 8
        && !s.starts_with('+')
        && between(&d[..2], 31)
        && between(&d[2..4], 12)
        && (d[4..].starts_with("19") || d[4..].starts_with("20"))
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
    if is_ipv4(clean) || is_ipv4(&number_text(clean)) {
        return Some(SensitiveKind::IpAddress);
    }
    if let Some((_, rhs)) = clean.split_once('@')
        && is_ipv4(trim_edge_punct(rhs))
    {
        return Some(SensitiveKind::IpAddress);
    }
    if reads_as_phone(clean) {
        return Some(SensitiveKind::Phone);
    }
    None
}

fn is_ocr_connector(s: &str) -> bool {
    matches!(s, "." | "-" | "_" | "@" | ":" | "=" | "—" | "–" | "+" | "/")
}

pub(crate) fn union_rect(a: RectI, b: RectI) -> RectI {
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
pub(crate) fn as_digits(s: &str) -> String {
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

/// Text made only of digits, separators and look-alikes, read as a number: small zeros come back as
/// `ooo`, slashed ones as `eee`, 9 as `g`. Anything else (`Bill`, `v0.8.2`) is returned unchanged.
fn number_text(s: &str) -> String {
    let mut n = 0;
    let mapped: String = as_digits(s)
        .chars()
        .map(|c| match c {
            'e' => '0',
            'g' | 'q' => '9',
            c => c,
        })
        .inspect(|c| n += usize::from(c.is_ascii_digit()))
        .collect();
    let numeric = mapped
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | ':' | ' '));
    if numeric && (n >= 3 || s.contains(|c: char| c.is_ascii_digit())) {
        mapped
    } else {
        s.to_string()
    }
}

fn contains_ipv4(s: &str) -> bool {
    // Any four octets in a row: joining pieces can leave an extra one in front.
    as_digits(s)
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|t| {
            let t = t.trim_matches('.');
            if is_dotted_amount(t) {
                return false;
            }
            let parts: Vec<&str> = t.split('.').collect();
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

/// `L3100*W600*H850mm`, `30x60x1.4`: a size, however much it looks like a key. Kept narrow, because
/// a key taken for a size would stay readable.
fn is_size(s: &str) -> bool {
    // Small print turns `mm` into `rnrn`.
    let s = s.replace("rn", "m");
    let end = s.trim_end_matches(|c: char| !c.is_alphanumeric());
    let ends_in_mm = end
        .strip_suffix("mm")
        .is_some_and(|n| n.ends_with(|c: char| c.is_ascii_digit()));
    ends_in_mm || size_chain(&s) || {
        let t = as_digits(&s);
        let digits = t.chars().filter(|c| c.is_ascii_digit()).count();
        digits * 100 >= t.chars().count() * 55 && size_chain(&t)
    }
}

/// Numbers joined by `x` or `*`, with at most one letter in front (`xW600`, `*(H)850`): three in a
/// row, or two pairs apart.
fn size_chain(s: &str) -> bool {
    let c: Vec<char> = s.chars().collect();
    // Digits from `i` on, a decimal point included: how many, and where they stop.
    let number = |mut i: usize| {
        let mut n = 0;
        while let Some(d) = c.get(i) {
            let point = matches!(d, '.' | ',') && n > 0;
            if !d.is_ascii_digit() && !(point && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
                break;
            }
            n += usize::from(d.is_ascii_digit());
            i += 1;
        }
        (n, i)
    };
    // The number after the joint at `i`, if there is one.
    let after = |mut i: usize| {
        if !c.get(i).is_some_and(|x| matches!(x, 'x' | 'X' | '*' | '×')) {
            return None;
        }
        i += 1;
        i += usize::from(c.get(i) == Some(&'('));
        i += usize::from(c.get(i).is_some_and(|l| l.is_alphabetic()));
        i += usize::from(c.get(i) == Some(&')'));
        Some(number(i)).filter(|(n, _)| *n > 0)
    };
    let (mut pairs, mut i) = (0, 0);
    while i < c.len() {
        let (a, end) = number(i);
        if a == 0 {
            i += 1;
            continue;
        }
        i = end;
        if a >= 2
            && let Some((b, next)) = after(end)
            && b >= 2
        {
            if after(next).is_some_and(|(d, _)| a + b + d >= 6) {
                return true;
            }
            pairs += 1;
            i = next;
        }
    }
    pairs >= 2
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

pub(crate) fn center_in(r: &RectI, run: &RectI) -> bool {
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
            let t = number_text(t);
            let t = t.as_str();
            let phone_chars = t
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
            // In `028 12102034` the second group is no date, but `12.10.2034` is.
            let date = is_date(t) && (j == i || t.contains(['.', '-']));
            let near = j == i
                || (r.x - (rect.x + rect.w) <= rect.h.max(r.h)
                    && r.x >= rect.x
                    && (r.y - rect.y).abs() <= rect.h.max(r.h) / 2);
            if t.is_empty() || !phone_chars || !near || date {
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
        // The whole amount or date was read in one go: a bad seam between pieces must not turn it
        // into an IP address or a phone number.
        let number = as_digits(rhs);
        let number = number.trim_matches(|c: char| !c.is_ascii_digit());
        let harmless = (is_dotted_amount(number) || number.contains('.') && is_date(number))
            && rhs.chars().count() + from >= run.glyphs.len();
        let rhs_size = is_size(rhs);
        let judge = |pieces: &[String]| {
            let text = merge_pieces(pieces);
            let text = text.as_str();
            let size = rhs_size || is_size(text);
            let has_digit = text.chars().any(|c| c.is_ascii_digit());
            // `KEY=process.env.API_KEY`, `KEY=getKey()` are code, not secrets.
            let code =
                text.contains(['(', '$', '{']) || text.contains("env") || rhs.contains("env");
            if !harmless && contains_ipv4(text) || contains_ipv4(rhs) {
                Some(SensitiveKind::IpAddress)
            } else if !harmless && pieces.len() == 1 && reads_as_phone(trim_edge_punct(text)) {
                // Only when read in one go: badly joined pieces of an amount can look like a phone.
                Some(SensitiveKind::Phone)
            } else if contains_email(text) || contains_email(rhs) {
                Some(SensitiveKind::Email)
            } else if value_chars >= 12 && (has_key_prefix(text) || has_key_prefix(rhs))
                || value_chars >= 18 && !size && looks_random(text) && mixed_throughout(pieces)
                || value_chars >= 32 && !size && !readable && looks_base64(text, 9)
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
                .map(|(t, _)| as_digits(&number_text(t)))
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
            // A wide gap (`203.0.1` `13.42`) can split one string into two runs: keep the rest too.
            let slack = rect.h / 4;
            let mut r = value;
            if from == 0 && rect.x < r.x - slack {
                r.w += r.x - rect.x;
                r.x = rect.x;
            }
            if rect.x + rect.w > r.x + r.w + slack {
                r.w = rect.x + rect.w - r.x;
            }
            return snap_height(r, runs);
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
    fn sizes_are_not_keys_and_keys_are_not_sizes() {
        for size in [
            "L3100*W600*H850mm",
            "L2950xW150xH2700",
            "D31OOxR450xC2650",
            "KT:2x(L1450xW450xH2100)mm",
            "(L)3100x(W)600x(H)850",
            "3.100x450x2.650",
            "Khungthephop30x60x1.4",
            "Ø600xH750mm,chaninoxØ50x1.2",
            "MFC-AC-4041-ST9-18rnrn",
        ] {
            assert!(is_size(size), "{size}");
        }
        for other in [
            "sk-proj-9a8b7c6d5e4f3a2b1c0d9e8f",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "550e8400-e29b-41d4-a716-446655440000",
            "x86_64-pc-windows",
            "0x4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b9c",
        ] {
            assert!(!is_size(other), "{other}");
        }
        // Random keys, always the same ones: next to none may pass for a size.
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut wrong = 0;
        for n in 0..200_000usize {
            let key: String = (0..20 + n % 45)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    ABC[(seed >> 33) as usize % ABC.len()] as char
                })
                .collect();
            wrong += usize::from(is_size(&key));
        }
        assert!(wrong <= 40, "{wrong} of 200000");
    }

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

    /// Four 0.8.8 phone misses, the four that already worked, and the same with OCR's `OOO`.
    #[test]
    fn masks_vietnamese_phone_numbers() {
        for phone in [
            "0900 000 000",
            "0900 OOO OOO",
            "0333 000 999",
            "0333 OOO 999",
            "028 3822 0000",
            "028 3822 OOOO",
            "(028) 3822 0000",
            "0236 3822 000",
            "0900.000.000",
            "0900.OOO.ooo",
            "028.3822.0000",
            "0912 345 678",
            "0987 654 321",
            "0905 111 222",
            "0905 lll 222",
            "€906 eee €36",
            "ogoo ooo ooo",
            "egee.eee.eee",
            "028 12102034",
            "0938000123",
            "+84 900 OOO OOO",
            "84.912.345.678",
            "+84.912.345.000",
            "+855 123 456",
        ] {
            let mut x = 48;
            let mut w = words(&[("thoai", 0, 0, 38)]);
            for part in phone.split(' ') {
                let width = part.chars().count() as i32 * 10 - 2;
                w.extend(words(&[(part, x, 0, width)]));
                x += width + 10;
            }
            let hits = find_sensitive(&w, &[], 900, 200, |_, _| String::new());
            assert_eq!(hits.len(), 1, "{phone}: {hits:?}");
            assert_eq!(hits[0].0, SensitiveKind::Phone, "{phone}");
            assert!(hits[0].1.x > 38, "{phone}: label stays readable");
            assert!(hits[0].1.x + hits[0].1.w >= x - 10, "{phone}: half masked");
        }
        // OCR skipped the number entirely; only the short pieces can tell.
        let phone = "0900.OOO.OOO";
        let hits = find_sensitive(&[], &[run(0, 0, phone.len(), None)], 900, 200, |rect, _| {
            let a = (rect.x / 10) as usize;
            phone[a..a + ((rect.w + 2) / 10) as usize].to_string()
        });
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, SensitiveKind::Phone);
    }

    #[test]
    fn tells_money_from_ip_addresses() {
        for amount in [
            "1.250.000.000",
            "120.000.000",
            "5.000.000",
            "15.000.000",
            "3.000.000",
            "1.000.000",
            "10.000.000",
            "12.500.000",
            "150.000",
            "3,000,000",
            "2.000.000.000",
            "200.000.000.000",
            "+120.000.000",
            "+1.250.000.000",
            "-120.000.000",
            "84.000.000.000",
            "120.250.200",
        ] {
            let seen = amount.replace("000", "OOO");
            for text in [amount, seen.as_str()] {
                assert_eq!(classify_sensitive(text), None, "{text}");
                let w = words(&[(text, 0, 0, text.len() as i32 * 10 - 2)]);
                // Pieces that join badly (`120.000.001` + `0.000`), as Windows OCR returns them.
                let hits = find_sensitive(&w, &[run(0, 0, text.len(), None)], 900, 200, |r, _| {
                    let a = (r.x / 10) as usize;
                    let piece = &amount[a..a + ((r.w + 2) / 10) as usize];
                    if a == 0 {
                        format!("{piece}1")
                    } else {
                        piece.to_string()
                    }
                });
                assert!(hits.is_empty(), "{text}: {hits:?}");
            }
        }
        for ip in [
            "203.0.113.42",
            "192.168.1.10",
            "10.0.0.1",
            "8.8.8.8",
            "127.0.0.1",
            "192.168.100.200:8080",
            "100.100.100.200",
            "255.255.255.0",
            "192.168.001.010",
            "203.013.0.1",
            "2e3.e.113.42",
            "le.e.e.l",
        ] {
            assert_eq!(
                classify_sensitive(ip),
                Some(SensitiveKind::IpAddress),
                "{ip}"
            );
            let w = words(&[(ip, 0, 0, ip.len() as i32 * 10 - 2)]);
            let hits = find_sensitive(&w, &[run(0, 0, ip.len(), None)], 900, 200, |r, _| {
                let a = (r.x / 10) as usize;
                ip[a..a + ((r.w + 2) / 10) as usize].to_string()
            });
            assert_eq!(hits.len(), 1, "{ip}");
            assert_eq!(hits[0].0, SensitiveKind::IpAddress, "{ip}");
        }
    }

    #[test]
    fn a_date_next_to_a_number_is_not_a_phone() {
        for (date, n) in [
            ("02.12.2026", "100"),
            ("02.122026", "100"),
            ("02122026", "100"),
            ("03-12-2026", "10"),
        ] {
            let w = words(&[(date, 0, 0, 98), (n, 108, 0, 28)]);
            let hits = find_sensitive(&w, &[], 900, 200, |_, _| String::new());
            assert!(hits.is_empty(), "{date} {n}: {hits:?}");
        }
        // `+120.000.000` whose dots OCR missed.
        for w in [
            words(&[("+120", 0, 0, 38), ("OOO", 48, 0, 28), ("OOO", 86, 0, 28)]),
            words(&[("+120000.000", 0, 0, 108)]),
        ] {
            let hits = find_sensitive(&w, &[], 900, 200, |_, _| String::new());
            assert!(hits.is_empty(), "{w:?}: {hits:?}");
        }
    }

    /// A wide gap after `1` splits the ink in two; 0.8.8 left `13.42` readable.
    #[test]
    fn masks_the_whole_address_when_the_ink_is_split() {
        let w = words(&[("203.0.113.42", 0, 0, 123)]);
        let runs = [run(0, 0, 7, None), run(75, 0, 5, None)];
        let hits = find_sensitive(&w, &runs, 900, 200, |_, _| String::new());
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].1.x + hits[0].1.w >= 123, "{hits:?}");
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
            "google.google",
            "e.g.",
            "i.e.",
            "Bill",
            "https://example.com/docs/",
            "C:\\Projects\\dahodo-shot",
            "localhost",
        ] {
            assert_eq!(classify_sensitive(safe), None, "false positive on {safe}");
        }
    }
}
