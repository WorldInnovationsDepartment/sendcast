//! X's weighted length (twitter-text configuration v3): text is normalised to NFC; characters in
//! a few ranges weigh 1 and all others 2; an emoji sequence weighs 2 however many code points it
//! has; a link weighs 23 whatever its length. Checked against twitter-text's conformance vectors
//! (`vectors.json`, from `conformance/validate.yml`, WeightedTweetsWithDiscountedEmojiCounterTest).

use unicode_normalization::UnicodeNormalization;

pub const MAX: usize = 280;
/// The limit for accounts allowed long posts (X Premium).
pub const LONG_MAX: usize = 25_000;
const URL_WEIGHT: usize = 23;
const LIGHT: &[(u32, u32)] = &[(0, 4351), (8192, 8205), (8208, 8223), (8242, 8247)];

fn weight(c: char) -> usize {
    let n = c as u32;
    if LIGHT.iter().any(|(a, b)| (*a..=*b).contains(&n)) { 1 } else { 2 }
}

/// X's length of `text`.
pub fn weighted_length(text: &str) -> usize {
    let chars: Vec<char> = text.nfc().collect();
    let urls = find_urls(&chars);
    let mut total = 0;
    let mut i = 0;
    let mut next_url = urls.iter().peekable();
    while i < chars.len() {
        if let Some((start, end)) = next_url.peek()
            && *start == i
        {
            total += URL_WEIGHT;
            i = *end;
            next_url.next();
            continue;
        }
        if let Some(len) = emoji_at(&chars, i) {
            total += 2;
            i += len;
            continue;
        }
        total += weight(chars[i]);
        i += 1;
    }
    total
}

/// Whether the text contains a link (X charges more for posts with links).
pub fn has_link(text: &str) -> bool {
    let chars: Vec<char> = text.nfc().collect();
    !find_urls(&chars).is_empty()
}

// ---------------------------------------------------------------------------------------------
// Emoji

fn is_emoji_base(c: char) -> bool {
    let n = c as u32;
    matches!(n,
        0x1F000..=0x1FAFF   // pictographs, emoticons, transport, flags' letters, supplemental
        | 0x2600..=0x27BF   // miscellaneous symbols and dingbats
        | 0x2300..=0x23FF   // technical (⌚ ⏰)
        | 0x2B05..=0x2B55   // arrows, stars, circles
    ) || n == 0x00A9
        || n == 0x00AE
        || n == 0x203C
        || n == 0x2049
        || n == 0x2122
        || n == 0x2139
        || (0x2194..=0x21AA).contains(&n)
        || n == 0x3030
        || n == 0x303D
        || n == 0x3297
        || n == 0x3299
}

fn is_modifier(c: char) -> bool {
    matches!(c as u32, 0xFE0E | 0xFE0F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0x20E3)
}

fn is_regional(c: char) -> bool {
    (0x1F1E6..=0x1F1FF).contains(&(c as u32))
}

/// The length in code points of the emoji sequence starting at `i`, if one does.
fn emoji_at(chars: &[char], i: usize) -> Option<usize> {
    let c = chars[i];
    let next = chars.get(i + 1).copied();
    // A keycap: a digit, # or *, an optional variation selector, then U+20E3.
    let keycap = (c.is_ascii_digit() || c == '#' || c == '*')
        && (next == Some('\u{20E3}') || (next == Some('\u{FE0F}') && chars.get(i + 2) == Some(&'\u{20E3}')));
    // A text character turned into an emoji by U+FE0F.
    let presented = next == Some('\u{FE0F}') && !c.is_ascii_alphanumeric() && weight(c) == 1 && c != ' ';
    if !(is_emoji_base(c) || keycap || presented) {
        return None;
    }
    let mut j = i + 1;
    if is_regional(c) && chars.get(j).copied().is_some_and(is_regional) {
        return Some(2);
    }
    loop {
        match chars.get(j) {
            Some(&m) if is_modifier(m) => j += 1,
            Some('\u{200D}') if chars.get(j + 1).copied().is_some_and(is_emoji_base) => j += 2,
            _ => break,
        }
    }
    Some(j - i)
}

// ---------------------------------------------------------------------------------------------
// Links

/// Top-level domains that make a bare `name.tld` a link.
const TLDS: &[&str] = &[
    "com", "net", "org", "io", "co", "dev", "app", "ai", "me", "info", "biz", "xyz", "tech", "blog", "site",
    "online", "store", "edu", "gov", "ly", "gl", "gg", "to", "tv", "fm", "so", "sh", "is", "it", "uk", "ua",
    "de", "fr", "es", "pl", "nl", "be", "ch", "at", "se", "no", "fi", "dk", "cz", "pt", "ie", "us", "ca",
    "au", "nz", "jp", "cn", "kr", "in", "br", "mx", "ar", "ru", "eu", "news", "club", "page", "link", "live",
    "cloud", "design", "studio", "art", "music", "media", "social", "network", "email", "world", "today",
    "space", "website", "shop", "pro", "work",
];

/// Character ranges `[start, end)` of the links in `chars`.
fn find_urls(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        let at_word_start = i == 0
            || !(chars[i - 1].is_alphanumeric() || matches!(chars[i - 1], '@' | '.' | '-' | '_' | '/'));
        if !at_word_start || chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        if let Some(end) = url_at(chars, i) {
            out.push((i, end));
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

fn starts_with(chars: &[char], i: usize, s: &str) -> bool {
    let mut k = i;
    for c in s.chars() {
        match chars.get(k) {
            Some(x) if x.to_ascii_lowercase() == c => k += 1,
            _ => return false,
        }
    }
    true
}

fn url_at(chars: &[char], i: usize) -> Option<usize> {
    let (host_start, protocol) = if starts_with(chars, i, "https://") {
        (i + 8, true)
    } else if starts_with(chars, i, "http://") {
        (i + 7, true)
    } else {
        (i, false)
    };
    // The host runs to the first character that cannot be in one.
    let mut h = host_start;
    while h < chars.len()
        && (chars[h].is_alphanumeric() || matches!(chars[h], '.' | '-' | '_'))
        && weight_ok(chars[h])
    {
        h += 1;
    }
    let mut host: String = chars[host_start..h].iter().collect();
    while host.ends_with('.') || host.ends_with('-') {
        host.pop();
        h -= 1;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty() || l.starts_with('-') || l.ends_with('-')) {
        return None;
    }
    if labels.iter().any(|l| ascii_length(l) > 63) {
        return None;
    }
    let tld = labels.last()?.to_lowercase();
    if !protocol && (!TLDS.contains(&tld.as_str()) || !host.is_ascii()) {
        return None;
    }
    if protocol && !tld.chars().all(|c| c.is_alphabetic()) {
        return None;
    }
    // Port, path, query and fragment, without trailing punctuation.
    let mut e = h;
    if chars.get(e) == Some(&':') && chars.get(e + 1).is_some_and(char::is_ascii_digit) {
        e += 1;
        while chars.get(e).is_some_and(char::is_ascii_digit) {
            e += 1;
        }
    }
    if matches!(chars.get(e), Some('/') | Some('?') | Some('#')) {
        while e < chars.len() && !chars[e].is_whitespace() {
            e += 1;
        }
        while e > h && matches!(chars[e - 1], '.' | ',' | ';' | ':' | '!' | '?' | ')' | '\'' | '"') {
            e -= 1;
        }
    }
    Some(e)
}

/// Emoji and symbols end a host.
fn weight_ok(c: char) -> bool {
    !is_emoji_base(c)
}

/// The length of a domain label as it travels (punycode for non-ASCII labels).
fn ascii_length(label: &str) -> usize {
    if label.is_ascii() { label.len() } else { 4 + punycode_len(label) }
}

/// Length of the RFC 3492 punycode encoding of `input`.
fn punycode_len(input: &str) -> usize {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    const SKEW: u32 = 38;
    const DAMP: u32 = 700;
    let adapt = |mut delta: u32, num: u32, first: bool| {
        delta = if first { delta / DAMP } else { delta / 2 };
        delta += delta / num;
        let mut k = 0;
        while delta > ((BASE - TMIN) * TMAX) / 2 {
            delta /= BASE - TMIN;
            k += BASE;
        }
        k + (BASE - TMIN + 1) * delta / (delta + SKEW)
    };
    let cps: Vec<u32> = input.to_lowercase().chars().map(|c| c as u32).collect();
    let basic = cps.iter().filter(|c| **c < 0x80).count();
    let mut out = basic + usize::from(basic > 0);
    let (mut n, mut delta, mut bias) = (0x80u32, 0u32, 72u32);
    let mut h = basic as u32;
    while (h as usize) < cps.len() {
        let m = cps.iter().copied().filter(|c| *c >= n).min().unwrap_or(n);
        delta = delta.saturating_add((m - n).saturating_mul(h + 1));
        n = m;
        for &c in &cps {
            if c < n {
                delta += 1;
            }
            if c == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias {
                        TMIN
                    } else if k >= bias + TMAX {
                        TMAX
                    } else {
                        k - bias
                    };
                    if q < t {
                        break;
                    }
                    out += 1;
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out += 1;
                bias = adapt(delta, h + 1, h == basic as u32);
                delta = 0;
                h += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Vector {
        description: String,
        text: String,
        weighted_length: usize,
        valid: bool,
    }

    #[test]
    fn twitter_text_conformance_vectors() {
        let vectors: Vec<Vector> = serde_json::from_str(include_str!("vectors.json")).unwrap();
        assert_eq!(vectors.len(), 22);
        let mut wrong = vec![];
        for v in &vectors {
            let n = weighted_length(&v.text);
            if n != v.weighted_length || (n <= MAX) != v.valid {
                wrong.push(format!("{}: expected {}, counted {n}", v.description, v.weighted_length));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_long_link_counts_23() {
        let link = format!("https://example.com/{}", "a".repeat(300));
        let text = format!("{} {link}", "x".repeat(250));
        assert_eq!(weighted_length(&text), 250 + 1 + 23);
        assert!(has_link(&text) && has_link("see example.com") && !has_link("no link here."));
    }

    #[test]
    fn punycode_lengths() {
        assert_eq!(punycode_len("bücher"), "bcher-kva".len());
        assert_eq!(punycode_len("münchen"), "mnchen-3ya".len());
    }
}
