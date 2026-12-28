//! Masks a whole column of figures from one click: prices in a BOQ, totals on a bill.
//! Every mask gets the width of the widest figure, so the number of digits does not show either.
//! Whatever cannot be read is masked too: a price left visible costs more than an extra mask.
//! In running text, such as a contract, only the clicked amount is masked, together with the same
//! amount written out in words next to it.

use crate::model::RectI;
use crate::redact::{as_digits, center_in, union_rect};
use crate::textseg::TextRun;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Figure,
    Label,
    Unread,
}

fn kind_of(text: &str) -> Kind {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() {
        return Kind::Unread;
    }
    let parts: Vec<&str> = t.split(['/', '-']).collect();
    let is_date = parts.len() == 3
        && parts
            .iter()
            .all(|p| (1..=4).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit()));
    if is_date {
        return Kind::Label;
    }
    let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).count();
    let letters = |s: &str| s.chars().filter(|c| c.is_alphabetic()).count();
    let fixed = as_digits(&t);
    // Small print reads as `soo.ooo` or `BOO`: only letters no digit resembles make a label.
    let unlike = t
        .chars()
        .filter(|c| c.is_alphabetic() && !"OoQDøØlIiSsBbZzGgq".contains(*c))
        .count();
    if digits(&t) > 0 && digits(&fixed) >= letters(&fixed) {
        Kind::Figure
    } else if unlike > 0 {
        Kind::Label
    } else {
        Kind::Unread
    }
}

fn overlap(a: &RectI, b: &RectI) -> i32 {
    (a.x + a.w).min(b.x + b.w) - a.x.max(b.x)
}

fn same_line(a: &RectI, b: &RectI) -> bool {
    ((a.y * 2 + a.h) - (b.y * 2 + b.h)).abs() <= a.h.max(b.h)
}

/// Close enough to be the next word of the same sentence.
fn next_word(a: &RectI, b: &RectI) -> bool {
    same_line(a, b) && -overlap(a, b) * 10 <= a.h.max(b.h) * 7
}

/// `đ`, `VND`, `USD`, `m2`: says what the figure beside it counts.
fn is_unit(text: &str) -> bool {
    (1..=3).contains(&text.chars().filter(|c| c.is_alphanumeric()).count()) && !text.ends_with(':')
}

/// Lower case without accents: OCR has no Vietnamese and returns `triéu`, `såu`, `tÿ`.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphabetic())
        .map(|c| match c {
            'à'..='å' | 'ă' | 'ạ'..='ặ' => 'a',
            'è'..='ë' | 'ẹ'..='ệ' => 'e',
            'ì'..='ï' | 'ĩ' | 'ỉ'..='ị' => 'i',
            'ò'..='ö' | 'ø' | 'ơ' | 'ọ'..='ợ' => 'o',
            'ù'..='ü' | 'ũ' | 'ư' | 'ụ'..='ự' => 'u',
            'ý' | 'ÿ' | 'ỳ'..='ỹ' => 'y',
            'đ' | 'ð' => 'd',
            c => c,
        })
        .collect()
}

const SCALES: &str = "nghin ngan trieu ty thousand million billion";
const NUMBERS: &str = "khong mot hai ba bon tu nam lam sau bay tam chin muoi linh le chan tram dong \
    one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen \
    sixteen seventeen eighteen nineteen twenty thirty forty fifty sixty seventy eighty ninety hundred and";

/// At most one letter wrong, for words long enough to stay recognisable.
fn like(word: &str, list: &str) -> bool {
    list.split_whitespace().any(|w| {
        if w == word {
            return true;
        }
        let (a, b): (Vec<char>, Vec<char>) = (w.chars().collect(), word.chars().collect());
        if a.len() < 4 || a.len().abs_diff(b.len()) > 1 {
            return false;
        }
        let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let (a, b) = (&a[head..], &b[head..]);
        match a.len().cmp(&b.len()) {
            std::cmp::Ordering::Equal => a.is_empty() || a[1..] == b[1..],
            std::cmp::Ordering::Less => *a == b[1..],
            std::cmp::Ordering::Greater => a[1..] == *b,
        }
    })
}

/// Amounts written out (`Mười bốn tỷ, ba trăm triệu đồng`), one rectangle for each line they use.
fn amounts_in_words(words: &[(String, RectI)]) -> Vec<Vec<RectI>> {
    let mut sorted: Vec<&(String, RectI)> = words.iter().collect();
    sorted.sort_by_key(|(_, r)| r.y * 2 + r.h);
    let mut lines: Vec<Vec<&(String, RectI)>> = Vec::new();
    for w in sorted {
        match lines.last_mut() {
            Some(l) if same_line(&l[0].1, &w.1) => l.push(w),
            _ => lines.push(vec![w]),
        }
    }
    for l in &mut lines {
        l.sort_by_key(|(_, r)| r.x);
    }
    let known: Vec<Vec<bool>> = lines
        .iter()
        .map(|l| {
            let all = |t: &str| {
                // `forty-eight` is two numbers.
                let mut parts = t.split('-').map(fold).filter(|f| !f.is_empty()).peekable();
                parts.peek().is_some() && parts.all(|f| like(&f, NUMBERS) || like(&f, SCALES))
            };
            l.iter().map(|(t, _)| all(t)).collect()
        })
        .collect();
    let mut out = Vec::new();
    let mut used = vec![0usize; lines.len()];
    for at in 0..lines.len() {
        while let Some(from) = (used[at]..lines[at].len()).find(|&i| known[at][i]) {
            let line = &lines[at];
            // `Bằng chữ:` or `In words:` in front says that an amount follows, however badly it was read.
            let label = (from.saturating_sub(2)..=from)
                .find(|&i| i > 0 && line[i - 1].0.ends_with(':'))
                .filter(|&i| i > 1 && matches!(fold(&line[i - 2].0).as_str(), "bang" | "in"));
            let slack = if label.is_some() { 2 } else { 1 };
            let (mut row, mut i) = (at, label.unwrap_or(from));
            let (mut count, mut scale, mut parts) = (0, false, Vec::new());
            loop {
                let line = &lines[row];
                let (first, mut last, mut closed) = (i, None, false);
                while i < line.len() {
                    let (t, r) = line[i];
                    let gap = if i > first {
                        r.x - line[i - 1].1.x - line[i - 1].1.w
                    } else {
                        0
                    };
                    if gap > r.h * 3 || i > last.map_or(first, |l| l + 1) + slack {
                        break;
                    }
                    if known[row][i] {
                        count += 1;
                        scale |= like(&fold(t), SCALES);
                        last = Some(i);
                    }
                    i += 1;
                    if t.contains(')') {
                        closed = true;
                        break;
                    }
                }
                let Some(last) = last else { break };
                used[row] = last + 1;
                parts.push(
                    line[first..=last]
                        .iter()
                        .fold(line[first].1, |a, w| union_rect(a, w.1)),
                );
                // Goes on at the start of the next line.
                let goes_on = !closed
                    && last + 1 == line.len()
                    && known.get(row + 1).is_some_and(|k| k[0])
                    && lines[row + 1][0].1.y - line[last].1.y <= line[last].1.h * 3;
                if !goes_on {
                    break;
                }
                (row, i) = (row + 1, 0);
            }
            used[at] = used[at].max(from + 1);
            if count >= 3 && scale {
                out.push(parts);
            }
        }
    }
    out
}

/// Tight text joins a price and the words around it (`14.300.000.000 VND`) into one run: cut it
/// between them, in the middle of each gap so that no ink is left out.
fn cut_run(run: RectI, seen: &[&(String, RectI)]) -> Vec<(RectI, Option<String>)> {
    let wordy = |t: &str| {
        let letters = |c: &char| c.is_alphabetic() && !"OoQDøØlIiSsBbZzGgq".contains(*c);
        kind_of(t) == Kind::Label && t.chars().filter(letters).count() >= 2
    };
    let mut out: Vec<(RectI, Option<String>)> = Vec::new();
    let mut was = None;
    for (i, (t, w)) in seen.iter().enumerate() {
        let is = wordy(t);
        if was == Some(is) {
            if let Some((_, Some(text))) = out.last_mut() {
                text.push_str(t);
            }
            continue;
        }
        let mut rect = run;
        if i > 0 {
            let before = seen[i - 1].1;
            let cut = ((before.x + before.w + w.x) / 2).clamp(run.x, run.x + run.w);
            if let Some((r, _)) = out.last_mut() {
                r.w = cut - r.x;
            }
            rect.x = cut;
            rect.w = run.x + run.w - cut;
        }
        out.push((rect, Some(t.clone())));
        was = Some(is);
    }
    if out.is_empty() {
        out.push((run, None));
    }
    out.retain(|(r, _)| r.w > 0);
    out
}

struct Scan<F> {
    items: Vec<(RectI, Option<String>)>,
    kinds: Vec<Option<Kind>>,
    read: F,
}

impl<F: FnMut(RectI, i32) -> String> Scan<F> {
    fn kind(&mut self, i: usize) -> Kind {
        if let Some(k) = self.kinds[i] {
            return k;
        }
        let (rect, text) = &self.items[i];
        let k = match text {
            Some(t) => kind_of(t),
            None => kind_of(&(self.read)(*rect, rect.h)),
        };
        self.kinds[i] = Some(k);
        k
    }

    /// `3 700 000` is one figure: take in neighbours a space away, but never a label.
    fn cell(&mut self, seed: usize) -> (RectI, Vec<usize>) {
        let mut rect = self.items[seed].0;
        let mut got = vec![seed];
        while let Some(i) = (0..self.items.len()).find(|&i| {
            let r = self.items[i].0;
            !got.contains(&i)
                && same_line(&r, &rect)
                && -overlap(&r, &rect) * 2 <= rect.h
                && self.kind(i) != Kind::Label
        }) {
            rect = union_rect(rect, self.items[i].0);
            got.push(i);
        }
        (rect, got)
    }

    /// Text right beside a figure, units aside, makes it part of a sentence.
    fn in_sentence(&mut self, rect: RectI) -> bool {
        (0..self.items.len()).any(|i| {
            let (r, text) = &self.items[i];
            let unit = r.x > rect.x && text.as_deref().is_some_and(is_unit);
            overlap(r, &rect) <= 0 && next_word(r, &rect) && !unit && self.kind(i) == Kind::Label
        })
    }

    /// The figure under the pointer, or the first one below when a heading was clicked.
    fn seed(&mut self, (x, y): (i32, i32)) -> Option<usize> {
        let hit = (0..self.items.len())
            .filter(|&i| {
                let r = self.items[i].0;
                let p = r.h / 2;
                x >= r.x - p && x <= r.x + r.w + p && y >= r.y - p && y <= r.y + r.h + p
            })
            .min_by_key(|&i| {
                let r = self.items[i].0;
                let off = |p: i32, a: i32, len: i32| (a - p).max(p - a - len).max(0);
                (
                    off(x, r.x, r.w) + off(y, r.y, r.h),
                    (r.y * 2 + r.h - y * 2).abs(),
                )
            })?;
        if self.kind(hit) != Kind::Label {
            return Some(hit);
        }
        // `VND` or `đ` stands for the amount in front of it.
        let (unit, text) = self.items[hit].clone();
        if text.is_some_and(|t| is_unit(&t))
            && let Some(i) = (0..self.items.len()).find(|&i| {
                let r = self.items[i].0;
                r.x < unit.x && next_word(&r, &unit) && self.kind(i) == Kind::Figure
            })
        {
            return Some(i);
        }
        let mut head = self.items[hit].0;
        while let Some(r) = self.items.iter().map(|(r, _)| *r).find(|r| {
            same_line(r, &head)
                && -overlap(r, &head) * 10 <= head.h * 7
                && union_rect(head, *r) != head
        }) {
            head = union_rect(head, r);
        }
        // A sentence is no heading.
        if head.w > head.h * 16 {
            return None;
        }
        let mut below: Vec<usize> = (0..self.items.len())
            .filter(|&i| {
                let r = self.items[i].0;
                r.y >= head.y + head.h && overlap(&r, &head) * 10 >= r.w.min(head.w) * 3
            })
            .collect();
        below.sort_by_key(|&i| self.items[i].0.y);
        let i = below.into_iter().find(|&i| self.kind(i) == Kind::Figure)?;
        let rect = self.items[i].0;
        (!self.in_sentence(rect)).then_some(i)
    }
}

/// `185.000` or `1,250,000.00`: the number of thousand groups, 0 when it is not written that way.
fn thousands(num: &str) -> usize {
    ['.', ',']
        .into_iter()
        .map(|sep| {
            let other = if sep == '.' { ',' } else { '.' };
            let whole = match num.rsplit_once(other) {
                Some((w, cents)) if (1..=2).contains(&cents.len()) => w,
                _ => num,
            };
            let parts: Vec<&str> = whole.split(sep).collect();
            let digits = |p: &str| p.chars().all(|c| c.is_ascii_digit());
            let ok = (1..=3).contains(&parts[0].len())
                && parts.iter().all(|p| digits(p))
                && parts[1..].iter().all(|p| p.len() == 3);
            if ok { parts.len() - 1 } else { 0 }
        })
        .max()
        .unwrap_or(0)
}

/// A figure as OCR returns it, slashed zeros (`eee`) and all; anything else is left alone.
fn figure_text(text: &str) -> String {
    let t: String = as_digits(text).replace('e', "0").replace(['g', 'q'], "9");
    if t.chars().all(|c| c.is_ascii_digit() || ".,".contains(c)) {
        t
    } else {
        text.to_string()
    }
}

/// True when the picture seems to hold prices, which Auto-Redact leaves alone. A few lone `3.700`
/// are not enough: drawings have those too.
pub fn has_prices(words: &[(String, RectI)], masked: &[RectI]) -> bool {
    let left: Vec<&(String, RectI)> = words
        .iter()
        .filter(|(_, r)| !masked.iter().any(|m| center_in(r, m)))
        .collect();
    let folded: Vec<String> = left.iter().map(|(t, _)| fold(t)).collect();
    // `Đơn giá` also comes back as `Don gla`.
    let pair = |a: &str, b: &[&str]| {
        (1..folded.len()).any(|i| {
            folded[i - 1] == a
                && b.contains(&folded[i].as_str())
                && next_word(&left[i - 1].1, &left[i].1)
        })
    };
    let heading = pair("don", &["gia", "gla"])
        || pair("thanh", &["tien", "tlen"])
        || pair("tong", &["cong", "tien"])
        || pair("unit", &["price"]);
    let hint = heading
        || folded
            .iter()
            .any(|f| matches!(f.as_str(), "price" | "amount" | "subtotal"));
    let (mut grouped, mut cents, mut long) = (0, 0, 0);
    let mut i = 0;
    while i < left.len() {
        let (text, mut rect) = left[i].clone();
        i += 1;
        let bare = text.trim_matches(|c: char| !c.is_alphanumeric() && c != '₫');
        if matches!(bare, "VND" | "VNĐ" | "USD" | "EUR" | "₫") {
            return true;
        }
        let mut num = figure_text(&text);
        // `185.` and `000` can come back as two words.
        while let Some((t, r)) = left.get(i) {
            let more = figure_text(t);
            let joins = num.ends_with(['.', ',']) || more.starts_with(['.', ',']);
            let part = |s: &str| s.chars().all(|c| c.is_ascii_digit() || ".,".contains(c));
            if !(joins && next_word(&rect, r) && part(&num) && part(&more)) {
                break;
            }
            num.push_str(&more);
            rect = union_rect(rect, *r);
            i += 1;
        }
        // OCR reads `$4.50` as `S4.50`.
        let sign = text.starts_with(['$', '£', '¥', '₫', 'S']) || text.ends_with(['đ', '₫']);
        // `+3.700` is a level on a drawing.
        if text.starts_with(['+', '-', '±']) {
            continue;
        }
        let num = num.trim_matches(|c: char| !c.is_ascii_digit());
        if !text.chars().any(|c| c.is_ascii_digit())
            || !num.chars().all(|c| c.is_ascii_digit() || ".,".contains(c))
        {
            continue;
        }
        let groups = thousands(num);
        let two = num.rsplit_once(['.', ',']).is_some_and(|(w, c)| {
            c.len() == 2 && !w.is_empty() && w.chars().all(|c| c.is_ascii_digit())
        });
        let dong = left.get(i).is_some_and(|(t, r)| {
            matches!(t.as_str(), "đ" | "d")
                && same_line(&rect, r)
                && (0..=rect.h * 5 / 4).contains(&-overlap(&rect, r))
        });
        if groups >= 2 || groups == 1 && (sign || dong) || two && sign {
            return true;
        }
        grouped += groups;
        cents += usize::from(two);
        long += usize::from(num.len() >= 3);
    }
    heading && long > 0 || hint && (grouped >= 2 || cents >= 2)
}

/// Masks for every figure in the column at `at`, or for the one amount there when it is part of a
/// sentence. Empty when there is no figure.
pub fn find_column(
    words: &[(String, RectI)],
    runs: &[TextRun],
    at: (i32, i32),
    max_w: u32,
    max_h: u32,
    read: impl FnMut(RectI, i32) -> String,
) -> Vec<RectI> {
    let mut items: Vec<(RectI, Option<String>)> = Vec::new();
    for run in runs.iter().filter(|r| r.rect.h >= 5) {
        let mut seen: Vec<&(String, RectI)> = words
            .iter()
            .filter(|(_, w)| center_in(w, &run.rect))
            .collect();
        seen.sort_by_key(|(_, w)| w.x);
        items.extend(cut_run(run.rect, &seen));
    }
    // Text that OCR saw but the pixel scan did not, such as a figure touching a grid line.
    for (t, w) in words {
        if !runs
            .iter()
            .any(|r| overlap(&r.rect, w) > 0 && same_line(&r.rect, w))
        {
            items.push((*w, Some(t.clone())));
        }
    }
    let written = amounts_in_words(words);
    let point = RectI {
        x: at.0,
        y: at.1,
        w: 1,
        h: 1,
    };
    let mask = |r: &RectI| r.inflate((r.h / 4).clamp(3, 8)).clamp(max_w, max_h);
    if let Some(parts) = written.iter().find(|p| {
        p.iter()
            .any(|r| overlap(r, &point) > 0 && same_line(r, &point))
    }) {
        return parts.iter().map(mask).collect();
    }
    let kinds = vec![None; items.len()];
    let mut scan = Scan { items, kinds, read };
    let Some(seed) = scan.seed(at) else {
        return Vec::new();
    };
    let (first, mut taken) = scan.cell(seed);
    let near = first.h * 6 / 5;
    let mut span = first;
    let mut cells = vec![first];
    let mut figures = vec![first];
    loop {
        let next = (0..scan.items.len()).find(|&i| {
            if taken.contains(&i) {
                return false;
            }
            let r = scan.items[i].0;
            let over = overlap(&r, &span);
            let aligned = (r.x + r.w - first.x - first.w).abs() <= near
                || (r.x - first.x).abs() <= near
                || (r.x * 2 + r.w - first.x * 2 - first.w).abs() <= near * 2;
            r.h * 5 >= first.h * 2
                && r.h <= first.h * 3
                && (over * 5 >= r.w * 4 || aligned && over * 2 >= r.w.min(span.w))
                && scan.kind(i) != Kind::Label
        });
        let Some(i) = next else { break };
        let (rect, got) = scan.cell(i);
        taken.extend(got);
        span = RectI {
            x: span.x.min(rect.x),
            w: (span.x + span.w).max(rect.x + rect.w) - span.x.min(rect.x),
            ..span
        };
        cells.push(rect);
        if scan.kind(i) == Kind::Figure || !scan.in_sentence(rect) {
            figures.push(rect);
        }
    }
    let pad = (first.h / 4).clamp(3, 8);
    // In a sentence, figures that merely stand above or below are not a column. Real columns share
    // an edge, also when the text of the next cell comes close.
    let edge = (first.h / 8).max(2);
    let lined_up = figures
        .iter()
        .filter(|c| (c.x - first.x).abs() <= edge || (c.x + c.w - first.x - first.w).abs() <= edge)
        .count();
    let sentence = lined_up < 3 && scan.in_sentence(first);
    if sentence {
        cells = vec![first];
        span = first;
    }
    // Written out in words, the amount would still be there to read.
    let long = |c: &RectI| {
        let digits = |t: &str| as_digits(t).chars().filter(|c| c.is_ascii_digit()).count();
        let of = |(r, t): &(RectI, Option<String>)| match t {
            _ if overlap(r, c) <= 0 || !same_line(r, c) => 0,
            // Read badly or not at all, but too wide for a quantity.
            t => (t.as_deref().map_or(0, digits)).max((r.w / r.h.max(1)) as usize * 2),
        };
        scan.items.iter().map(of).sum::<usize>() >= 4
    };
    let written: Vec<RectI> = if cells.iter().any(long) {
        written
            .iter()
            .filter(|p| !sentence || (p[0].y - first.y).abs() <= first.h * 3)
            .flatten()
            .map(mask)
            .collect()
    } else {
        Vec::new()
    };
    let mut out: Vec<RectI> = cells
        .into_iter()
        .map(|c| {
            RectI {
                x: span.x,
                w: span.w,
                ..c
            }
            .inflate(pad)
            .clamp(max_w, max_h)
        })
        .collect();
    out.extend(written);
    out.sort_by_key(|r| r.y);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32) -> RectI {
        RectI { x, y, w, h: 14 }
    }

    #[test]
    fn prices_are_noticed_but_not_dimensions_logs_or_addresses() {
        let has = |text: &str| {
            let mut x = 0;
            let words: Vec<(String, RectI)> = text
                .split(' ')
                .map(|t| {
                    let w = t.chars().count() as i32 * 8;
                    x += w + 6;
                    (t.to_string(), r(x - w - 6, 0, w))
                })
                .collect();
            has_prices(&words, &[])
        };
        for yes in [
            "Đơn giá 185.000 420.000",
            "Tổng cộng 15.240.000",
            "Unit price 7.50 17.00",
            "phí 500.000 đ mỗi lần",
            "fee $150.00",
            "USD 2,614.00",
            "Amount 1,130.00 2,260.00",
            // As OCR returned them.
            "Don gla 185. eee 420. eee",
            "Thänh tién 3. lee .eee",
            "Coffee S4.50 Total S12.75",
            "Phi 500.000 d möi chuyén",
            "Unit price 7.50 95. ee",
            "tri Hop döng: VND",
        ] {
            assert!(has(yes), "{yes}");
        }
        for no in [
            "3.700 2.700 D1 900x2200",
            "3700 2700 PHÒNG NGỦ",
            "10.0.0.1 port 8080",
            "2026-12-28 13:27:49 build 1.2.3 in 18.42s",
            "total 214 files 18.4 MB",
            "ratio 1.08 + 0.25 total: 214",
            "Tiến độ 75% Họp 09.30 - 11.00 phòng 1204",
            "+3.700 +7.400 +11.100 +14.500",
            "0900 000 000",
            "Recessed light 9W 20",
        ] {
            assert!(!has(no), "{no}");
        }
        let masked = [r(0, 0, 200)];
        assert!(!has_prices(&[("1.250.000".into(), r(10, 0, 80))], &masked));
    }

    /// Amounts right-aligned at x = 500, quantities at x = 300, names from x = 20.
    fn table(read: &[(&str, RectI)], click: (i32, i32)) -> Vec<RectI> {
        let words: Vec<_> = read
            .iter()
            .filter(|(t, _)| !t.is_empty())
            .map(|(t, r)| (t.to_string(), *r))
            .collect();
        let runs: Vec<_> = read
            .iter()
            .map(|(_, r)| TextRun {
                rect: *r,
                glyphs: vec![(r.x, r.x + r.w)],
                value_from: None,
            })
            .collect();
        find_column(&words, &runs, click, 600, 400, |_, _| String::new())
    }

    fn boq() -> Vec<(&'static str, RectI)> {
        vec![
            ("28/12/2026", r(420, 10, 80)),
            ("Thành", r(430, 40, 36)),
            ("tiền", r(470, 40, 30)),
            ("Đèn", r(20, 70, 30)),
            ("20", r(284, 70, 16)),
            ("3.700.000", r(430, 70, 70)),
            ("12", r(284, 100, 16)),
            // OCR could not read this one.
            ("", r(430, 100, 70)),
            ("126", r(276, 130, 24)),
            ("144.900.000", r(414, 130, 86)),
            // Small print, read as letters.
            ("sooooo", r(450, 160, 50)),
            ("Tổng", r(20, 190, 40)),
            ("217.015.200", r(414, 190, 86)),
        ]
    }

    #[test]
    fn one_click_masks_every_figure_in_the_column() {
        let got = table(&boq(), (460, 77));
        let rows: Vec<_> = got.iter().map(|r| r.y + 3).collect();
        assert_eq!(rows, [70, 100, 130, 160, 190]);
        // Equal widths: the length of a price is hidden as well.
        assert!(got.iter().all(|r| (r.x, r.w) == (411, 92)));
    }

    #[test]
    fn clicking_the_heading_or_a_short_figure_gives_the_same_column() {
        let whole = table(&boq(), (460, 77));
        assert_eq!(table(&boq(), (445, 47)), whole);
        assert_eq!(table(&boq(), (475, 167)), whole);
    }

    #[test]
    fn other_columns_and_empty_spots_are_left_alone() {
        assert_eq!(table(&boq(), (290, 107)).len(), 3);
        assert!(table(&boq(), (200, 300)).is_empty());
        assert!(table(&boq(), (30, 77)).is_empty());
    }

    #[test]
    fn spaced_thousands_stay_in_one_mask() {
        let t = [
            ("3", r(430, 70, 7)),
            ("700", r(441, 70, 24)),
            ("000", r(469, 70, 24)),
            ("185", r(441, 100, 24)),
            ("000", r(469, 100, 24)),
        ];
        let got = table(&t, (480, 107));
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|r| r.x == 427 && r.x + r.w == 496));
    }
    /// A contract page as Windows OCR reads it.
    fn contract() -> Vec<(&'static str, RectI)> {
        vec![
            ("Digu", r(20, 20, 30)),
            ("19", r(130, 20, 16)),
            ("Giå", r(20, 50, 24)),
            ("tri", r(50, 50, 16)),
            ("dång:", r(72, 50, 36)),
            ("14.300.OOO.OOO", r(114, 50, 100)),
            ("VND", r(220, 50, 28)),
            ("(gom", r(254, 50, 30)),
            ("8%).", r(290, 50, 26)),
            ("(Bäng", r(20, 80, 36)),
            ("cliff:", r(62, 80, 26)),
            ("Mubi", r(94, 80, 30)),
            ("bón", r(130, 80, 22)),
            ("ty,", r(158, 80, 14)),
            ("ba", r(178, 80, 18)),
            ("träm", r(202, 80, 28)),
            ("triéu", r(236, 80, 30)),
            ("dbng/.).", r(272, 80, 44)),
            ("quå", r(20, 110, 24)),
            ("30", r(130, 110, 16)),
            ("ngåy", r(152, 110, 30)),
            ("Hai", r(20, 140, 20)),
            ("Bén", r(46, 140, 24)),
            ("sé", r(76, 140, 14)),
        ]
    }

    #[test]
    fn an_amount_in_a_sentence_is_masked_alone_with_its_words() {
        let price = RectI {
            x: 111,
            y: 47,
            w: 106,
            h: 20,
        };
        let words = RectI {
            x: 91,
            y: 77,
            w: 228,
            h: 20,
        };
        // Middle, last digit, the gap, and the currency.
        for x in [160, 213, 216, 230] {
            assert_eq!(table(&contract(), (x, 57)), [price, words], "{x}");
        }
        assert_eq!(table(&contract(), (180, 87)), [words]);
        // Ordinary words mask nothing, wherever a number stands below them.
        for at in [(60, 57), (30, 27), (30, 147), (60, 87)] {
            assert!(table(&contract(), at).is_empty(), "{at:?}");
        }
        assert_eq!(table(&contract(), (138, 117)).len(), 1);
    }

    #[test]
    fn amounts_in_words_follow_the_column_of_prices_only() {
        let mut t = boq();
        t.extend([
            ("Hai", r(20, 230, 20)),
            ("trăm", r(46, 230, 30)),
            ("mười", r(82, 230, 30)),
            ("bảy", r(118, 230, 24)),
            ("triệu", r(20, 250, 30)),
            ("đồng", r(56, 250, 30)),
            ("chẵn", r(92, 250, 30)),
        ]);
        let got = table(&t, (460, 77));
        assert_eq!(got.len(), 7);
        assert_eq!((got[5].x, got[5].w), (17, 128));
        assert_eq!((got[6].x, got[6].w), (17, 108));
        // Quantities say nothing about the total.
        assert_eq!(table(&t, (290, 107)).len(), 3);
    }

    #[test]
    fn a_price_glued_to_words_is_cut_out() {
        let words = [
            ("dång:".to_string(), r(20, 50, 36)),
            ("14.300.OOO.OOO".to_string(), r(62, 50, 100)),
            ("VND".to_string(), r(168, 50, 28)),
        ];
        let runs = [TextRun {
            rect: r(20, 50, 176),
            glyphs: vec![(20, 196)],
            value_from: None,
        }];
        for x in [70, 160, 180] {
            let got = find_column(&words, &runs, (x, 57), 600, 400, |_, _| String::new());
            assert_eq!(
                got,
                [RectI {
                    x: 56,
                    y: 47,
                    w: 112,
                    h: 20
                }],
                "{x}"
            );
        }
    }

    #[test]
    fn hyphenated_english_numbers_are_masked_from_the_first_word() {
        let t = [
            ("Total:", r(20, 50, 40)),
            ("48,600", r(66, 50, 50)),
            ("USD,", r(122, 50, 28)),
            ("(In", r(20, 80, 16)),
            ("words:", r(42, 80, 40)),
            ("forty-eight", r(88, 80, 70)),
            ("thousand", r(164, 80, 60)),
            ("six", r(230, 80, 18)),
            ("hundred)", r(254, 80, 54)),
        ];
        let got = table(&t, (90, 57));
        assert_eq!(table(&t, (130, 57)), got);
        assert_eq!(got.len(), 2);
        assert_eq!((got[1].x, got[1].x + got[1].w), (85, 311));
    }

    #[test]
    fn everyday_text_is_no_amount() {
        let line = |t: &str| {
            let mut x = 0;
            let w: Vec<_> = t
                .split(' ')
                .map(|w| {
                    let n = w.chars().count() as i32 * 8;
                    x += n + 5;
                    (w.to_string(), r(x - n - 5, 10, n))
                })
                .collect();
            amounts_in_words(&w).len()
        };
        for t in [
            "Hai Bên sẽ thống nhất trong năm nay",
            "một trăm phần trăm khối lượng",
            "Hợp đồng gồm hai bản, mỗi bên giữ một bản",
            "one of the two hundred ways",
        ] {
            assert_eq!(line(t), 0, "{t}");
        }
        for t in [
            "Năm tỷ một trăm hai mươi triệu đồng",
            "ba triệu bảy trăm nghìn đồng",
            "fourteen billion three hundred million dong",
        ] {
            assert_eq!(line(t), 1, "{t}");
        }
    }
}
