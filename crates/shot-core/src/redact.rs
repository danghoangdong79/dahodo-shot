//! Pure-Rust offline PII & secret detector for 1-click Smart Auto-Redact.
//! Identifies API keys, tokens, emails, IPv4 addresses, and phone numbers from OCR word boxes
//! with strict false-positive guards (never redacts dates, versions, prices, or normal words).

use crate::model::RectI;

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

/// Filter OCR word bounding boxes down to padded redaction rectangles for sensitive items.
pub fn find_sensitive_regions(
    words: &[(String, RectI)],
    max_w: u32,
    max_h: u32,
) -> Vec<(SensitiveKind, RectI)> {
    let stitched = stitch_ocr_words(words);
    let mut out: Vec<(SensitiveKind, RectI)> = Vec::new();
    for (text, rect) in stitched.iter().chain(words.iter()) {
        if let Some(kind) = classify_sensitive(text) {
            let padded = rect.inflate(4).clamp(max_w, max_h);
            if !padded.is_empty() {
                let dup = out.iter().any(|(_, r)| {
                    r.x <= padded.x + 2
                        && r.y <= padded.y + 2
                        && r.x + r.w >= padded.x + padded.w - 2
                        && r.y + r.h >= padded.y + padded.h - 2
                });
                if !dup {
                    out.push((kind, padded));
                }
            }
        }
    }
    out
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

    #[test]
    fn finds_padded_clamped_regions() {
        let words = vec![
            (
                "hello".into(),
                RectI {
                    x: 10,
                    y: 10,
                    w: 40,
                    h: 16,
                },
            ),
            (
                "dev@dahodo.com".into(),
                RectI {
                    x: 2,
                    y: 30,
                    w: 120,
                    h: 18,
                },
            ),
        ];
        let hits = find_sensitive_regions(&words, 100, 100);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, SensitiveKind::Email);
        assert_eq!(
            hits[0].1,
            RectI {
                x: 0,
                y: 26,
                w: 100,
                h: 26
            }
        );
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
