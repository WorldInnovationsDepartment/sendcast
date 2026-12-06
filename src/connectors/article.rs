//! Shared handling for article platforms (WordPress, DEV, Hashnode, Medium, Listmonk, Tumblr):
//! an article has a required title and a markdown body, converted to HTML for platforms that take
//! HTML. Each connector keeps its own options type and calls these helpers from `validate` and
//! `publish`.

use pulldown_cmark::{Options, Parser, html};
use serde_json::Value;

use crate::error::Problem;

/// The markdown features articles use: tables, strikethrough, task lists and footnotes, as on
/// GitHub. Raw HTML in the markdown is passed through, as every one of these platforms accepts it.
fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
}

/// The article's body as HTML.
pub fn to_html(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len() + markdown.len() / 4);
    html::push_html(&mut out, Parser::new_ext(markdown, options()));
    out
}

/// The trimmed title from an options object, if present and not blank.
pub fn title(options: &Value, field: &str) -> Option<String> {
    options.get(field).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(String::from)
}

/// A problem when the title is missing or longer than `max` characters (`max` 0: no limit).
pub fn title_problem(options: &Value, field: &str, platform: &str, max: usize) -> Option<Problem> {
    match title(options, field) {
        None => Some(
            Problem::new("title_required", format!("A {platform} article needs a title"))
                .at(format!("options.{field}"))
                .hint(format!("Set the {field} option for this target.")),
        ),
        Some(t) if max > 0 && t.chars().count() > max => Some(
            Problem::new(
                "title_too_long",
                format!("{platform} takes titles up to {max} characters; this one has {}", t.chars().count()),
            )
            .at(format!("options.{field}")),
        ),
        Some(_) => None,
    }
}

/// A plain-text excerpt of the markdown body: the first `max` characters of its text, without
/// markup, cut at a word boundary.
pub fn excerpt(markdown: &str, max: usize) -> String {
    use pulldown_cmark::{Event, TagEnd};
    let mut text = String::new();
    for ev in Parser::new_ext(markdown, options()) {
        match ev {
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Heading(_)) => {
                text.push(' ')
            }
            _ => {}
        }
        if text.chars().count() > max + 1 {
            break;
        }
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        return text;
    }
    let cut: String = text.chars().take(max).collect();
    match cut.rfind(' ') {
        Some(i) if i > max / 2 => format!("{}…", &cut[..i]),
        _ => format!("{cut}…"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn headings() {
        assert_eq!(to_html("# Title\n\n## Part two"), "<h1>Title</h1>\n<h2>Part two</h2>\n");
    }

    #[test]
    fn lists() {
        assert_eq!(to_html("- one\n- two"), "<ul>\n<li>one</li>\n<li>two</li>\n</ul>\n");
        assert_eq!(to_html("1. first\n2. second"), "<ol>\n<li>first</li>\n<li>second</li>\n</ol>\n");
    }

    #[test]
    fn links_and_emphasis() {
        assert_eq!(
            to_html("See [the guide](https://example.com/a?b=1&c=2) *now*."),
            "<p>See <a href=\"https://example.com/a?b=1&amp;c=2\">the guide</a> <em>now</em>.</p>\n"
        );
    }

    #[test]
    fn code_blocks_are_escaped() {
        assert_eq!(
            to_html("```rust\nlet a = 1 < 2;\n```"),
            "<pre><code class=\"language-rust\">let a = 1 &lt; 2;\n</code></pre>\n"
        );
        assert_eq!(to_html("Use `<br>` here"), "<p>Use <code>&lt;br&gt;</code> here</p>\n");
    }

    #[test]
    fn tables_and_images() {
        let h = to_html("| a | b |\n|---|---|\n| 1 | 2 |\n\n![A cat](https://x/c.png)");
        assert!(h.contains("<table>") && h.contains("<td>1</td>"), "{h}");
        assert!(h.contains("<img src=\"https://x/c.png\" alt=\"A cat\" />"), "{h}");
    }

    #[test]
    fn title_is_required_and_limited() {
        assert!(title_problem(&json!({}), "title", "DEV", 0).is_some_and(|p| p.code == "title_required"));
        assert!(title_problem(&json!({"title": "  "}), "title", "DEV", 0).is_some());
        assert!(title_problem(&json!({"title": "Hello"}), "title", "DEV", 0).is_none());
        let p = title_problem(&json!({"title": "abcdef"}), "title", "DEV", 5).unwrap();
        assert_eq!(p.code, "title_too_long");
        assert_eq!(p.path.as_deref(), Some("options.title"));
    }

    #[test]
    fn excerpt_drops_markup_and_cuts_at_a_word() {
        assert_eq!(excerpt("# Hi\n\nSome **bold** text.", 100), "Hi Some bold text.");
        assert_eq!(excerpt("one two three four five", 12), "one two…");
    }
}
