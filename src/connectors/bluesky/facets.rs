//! Rich-text facets: where links, mentions and hashtags sit in a post's text, as UTF-8 byte
//! ranges with an inclusive start and an exclusive end (`app.bsky.richtext.facet#byteSlice`).
//! Rust string indices are byte offsets already, so the ranges found here are sent as they are.
//! Mentions are found here and resolved to DIDs by the connector; one that does not resolve stays
//! plain text.

use unicode_segmentation::UnicodeSegmentation;

/// What a range of text is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feature {
    /// A link to this address.
    Link(String),
    /// A mention of this handle (without `@`), to be resolved to a DID.
    Mention(String),
    /// A hashtag (without `#`).
    Tag(String),
}

/// One range of the text and what it is. `start..end` are UTF-8 byte offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub feature: Feature,
}

/// The longest hashtag Bluesky takes, in graphemes, without the `#`.
const TAG_MAX_GRAPHEMES: usize = 64;

/// Every link, mention and hashtag in `text`, sorted by start, never overlapping.
pub fn detect(text: &str) -> Vec<Span> {
    let mut spans = links(text);
    for s in mentions(text).into_iter().chain(tags(text)) {
        if !spans.iter().any(|o| s.start < o.end && o.start < s.end) {
            spans.push(s);
        }
    }
    spans.sort_by_key(|s| s.start);
    spans
}

/// Whether the character before byte `i` lets a link, mention or tag start there.
fn starts_word(text: &str, i: usize) -> bool {
    text[..i].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '(')
}

fn links(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let scheme = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            0
        };
        if scheme == 0 || !starts_word(text, i) {
            i += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let mut uri = &rest[..len];
        // Trailing punctuation belongs to the sentence, not the address.
        loop {
            if let Some(u) = uri.strip_suffix(['.', ',', ';', ':', '!', '?', '"', '\'']) {
                uri = u;
            } else if uri.ends_with(')') && uri.matches(')').count() > uri.matches('(').count() {
                uri = &uri[..uri.len() - 1];
            } else {
                break;
            }
        }
        let host = uri[scheme..].split(['/', '?', '#']).next().unwrap_or("");
        if host.contains('.') && !host.starts_with('.') && !host.ends_with('.') {
            out.push(Span { start: i, end: i + uri.len(), feature: Feature::Link(uri.to_string()) });
        }
        i += len.max(1);
    }
    out
}

/// A handle as the atproto handle syntax allows: labels of letters, digits and hyphens joined by
/// dots, at least two labels, the last one starting with a letter.
fn is_handle(h: &str) -> bool {
    let labels: Vec<&str> = h.split('.').collect();
    labels.len() >= 2
        && h.len() <= 253
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && labels.last().is_some_and(|l| l.as_bytes()[0].is_ascii_alphabetic())
}

fn mentions(text: &str) -> Vec<Span> {
    let mut out = vec![];
    for (i, c) in text.char_indices() {
        if c != '@' || !starts_word(text, i) {
            continue;
        }
        let rest = &text[i + 1..];
        let len =
            rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-')).unwrap_or(rest.len());
        let handle = rest[..len].trim_end_matches(['.', '-']);
        if is_handle(handle) {
            out.push(Span {
                start: i,
                end: i + 1 + handle.len(),
                feature: Feature::Mention(handle.to_ascii_lowercase()),
            });
        }
    }
    out
}

/// Punctuation that ends a sentence rather than a hashtag.
fn is_trailing_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() && c != '_'
        || matches!(c, '…' | '。' | '、' | '！' | '？' | '，' | '«' | '»' | '“' | '”' | '‘' | '’' | '¡' | '¿')
}

fn tags(text: &str) -> Vec<Span> {
    let mut out = vec![];
    for (i, c) in text.char_indices() {
        if c != '#' || !starts_word(text, i) {
            continue;
        }
        let rest = &text[i + 1..];
        let len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let tag = rest[..len].trim_end_matches(is_trailing_punctuation);
        let Some(first) = tag.chars().next() else { continue };
        if first.is_ascii_digit() || first == '#' || tag.graphemes(true).count() > TAG_MAX_GRAPHEMES {
            continue;
        }
        out.push(Span { start: i, end: i + 1 + tag.len(), feature: Feature::Tag(tag.to_string()) });
    }
    out
}
