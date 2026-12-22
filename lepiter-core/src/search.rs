//! what a content search looks at, and how it compares text.

use std::ops::Range;

use crate::model::{Node, Page};

/// The searchable text of a page, lowercased once for repeated searches.
///
/// A content search looks at each block's own text (a code block's code and
/// language, a link's text and url, a rewrite's fields, an unknown snippet's
/// type), one at a time: markdown markers are not text, and no match spans two
/// blocks. [`page_content_contains`] answers the same question for one search.
#[derive(Debug, Clone)]
pub struct PageText {
    parts: Vec<TextPart>,
}

#[derive(Debug, Clone)]
struct TextPart {
    raw: String,
    lower: String,
}

impl PageText {
    /// Collects the searchable text of `page`.
    pub fn new(page: &Page) -> Self {
        let mut parts = Vec::new();
        any_text(&page.content, &mut |raw| {
            parts.push(TextPart {
                raw: raw.to_string(),
                lower: lowercase(raw),
            });
            false
        });
        Self { parts }
    }

    /// Whether the page contains `needle`, ignoring case.
    pub fn contains(&self, needle: &str) -> bool {
        let needle = lowercase(needle);
        self.parts.iter().any(|part| part.lower.contains(&needle))
    }

    /// The first text containing `needle`, ignoring case, and where in it.
    pub fn find(&self, needle: &str) -> Option<(&str, Range<usize>)> {
        let needle = lowercase(needle);
        self.parts.iter().find_map(|part| {
            let start = part.lower.find(&needle)?;
            let range = raw_range(&part.raw, start..start + needle.len());
            Some((part.raw.as_str(), range))
        })
    }
}

/// Whether the content of `page` contains `needle`, ignoring case; see
/// [`PageText`] for what counts as content. Stops at the first match.
pub fn page_content_contains(page: &Page, needle: &str) -> bool {
    let needle = lowercase(needle);
    let mut buf = String::new();
    any_text(&page.content, &mut |raw| {
        buf.clear();
        buf.extend(raw.chars().flat_map(char::to_lowercase));
        buf.contains(&needle)
    })
}

/// The first place `text` contains `needle`, ignoring case.
pub fn find_ignore_case(text: &str, needle: &str) -> Option<Range<usize>> {
    let needle = lowercase(needle);
    let start = lowercase(text).find(&needle)?;
    Some(raw_range(text, start..start + needle.len()))
}

/// lowercases per character, for texts and needles alike: `str::to_lowercase`
/// maps a word-final sigma differently, so mixing the two loses matches.
fn lowercase(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// maps a range of `lowercase(raw)` to the characters of `raw` it touches.
/// lowercasing can change a character's length, so the offsets differ.
fn raw_range(raw: &str, lower: Range<usize>) -> Range<usize> {
    let (mut start, mut lower_pos) = (raw.len(), 0);
    for (pos, c) in raw.char_indices() {
        if lower_pos >= lower.end {
            return start.min(pos)..pos;
        }
        lower_pos += c.to_lowercase().map(char::len_utf8).sum::<usize>();
        if lower_pos > lower.start {
            start = start.min(pos);
        }
    }
    start..raw.len()
}

/// calls `test` on each searchable text in `nodes` until it returns true.
fn any_text(nodes: &[Node], test: &mut impl FnMut(&str) -> bool) -> bool {
    nodes.iter().any(|node| match node {
        Node::Heading { text, .. }
        | Node::Paragraph { text }
        | Node::Text { text }
        | Node::Quote { text } => test(text),
        Node::Code { language, code } => test(code) || language.as_deref().is_some_and(&mut *test),
        Node::Link { text, url } => test(text) || test(url),
        Node::List { items } => items.iter().any(|item| any_text(item, test)),
        Node::Rewrite {
            language,
            search,
            replace,
            scope,
            ..
        } => {
            test(search)
                || test(replace)
                || language.as_deref().is_some_and(&mut *test)
                || scope.as_deref().is_some_and(&mut *test)
        }
        Node::Unknown { typ, .. } => test(typ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn find_ignore_case_maps_back_to_the_text_as_written() {
        let cases = [
            ("the quick FOX", "fox", Some("FOX")),
            // the kelvin sign shrinks from three bytes to one when lowercased
            ("\u{212A}elvin needle", "NEEDLE", Some("needle")),
            ("\u{212A}elvin", "kel", Some("\u{212A}el")),
            // İ becomes two characters, and a match on the second still covers it
            ("aİb", "\u{307}", Some("İ")),
            ("aİb", "b", Some("b")),
            ("ΟΔΟΣ", "ΟΔΟΣ", Some("ΟΔΟΣ")),
            ("café", "zzz", None),
        ];
        for (text, needle, want) in cases {
            let got = find_ignore_case(text, needle).map(|range| &text[range]);
            assert_eq!(got, want, "{needle:?} in {text:?}");
        }
    }

    /// both ways to ask, which must agree.
    fn content_contains(page: &Page, needle: &str) -> bool {
        let text = PageText::new(page);
        let contains = page_content_contains(page, needle);
        assert_eq!(text.contains(needle), contains, "{needle:?}");
        assert_eq!(text.find(needle).is_some(), contains, "{needle:?}");
        contains
    }

    fn make_page(nodes: Vec<Node>) -> Page {
        Page {
            id: "test".to_string(),
            title: "Test".to_string(),
            updated_at: None,
            tags: Vec::new(),
            content: nodes,
        }
    }

    #[test]
    fn page_content_contains_searches_every_node_kind() {
        let paragraph = |text: &str| Node::Paragraph {
            text: text.to_string(),
        };
        let cases: Vec<(Vec<Node>, &[&str], &[&str])> = vec![
            (
                vec![paragraph("the quick brown fox")],
                &["quick"],
                &["lazy"],
            ),
            (
                vec![Node::Heading {
                    level: 2,
                    text: "Important Section".to_string(),
                }],
                &["important"],
                &[],
            ),
            (
                vec![Node::Code {
                    language: Some("rust".to_string()),
                    code: "fn main() {}".to_string(),
                }],
                &["fn main", "rust"],
                &[],
            ),
            (
                vec![Node::Link {
                    text: "click here".to_string(),
                    url: "https://example.com".to_string(),
                }],
                &["click", "example.com"],
                &[],
            ),
            (
                vec![Node::Quote {
                    text: "to be or not to be".to_string(),
                }],
                &["not to be"],
                &[],
            ),
            (
                vec![Node::List {
                    items: vec![
                        vec![paragraph("first item")],
                        vec![paragraph("second item")],
                    ],
                }],
                &["second"],
                &["third"],
            ),
            (
                vec![Node::Rewrite {
                    language: Some("pharo".to_string()),
                    search: "oldMethod".to_string(),
                    replace: "newMethod".to_string(),
                    scope: Some("MyClass".to_string()),
                    is_method_pattern: None,
                }],
                &["oldmethod", "newmethod", "pharo", "myclass"],
                &[],
            ),
            (
                vec![Node::Unknown {
                    typ: "wardleyMap".to_string(),
                    raw: json!({}),
                }],
                &["wardley"],
                &[],
            ),
            (
                vec![Node::Text {
                    text: "plain text line".to_string(),
                }],
                &["plain text"],
                &[],
            ),
            // markdown markers are not content, and a match stays in one block
            (
                vec![
                    Node::Heading {
                        level: 2,
                        text: "one".to_string(),
                    },
                    paragraph("two"),
                ],
                &["one", "two"],
                &["# ", "one\n", "two\n"],
            ),
            // the first of several nodes matches
            (
                vec![paragraph("match here"), paragraph("no match")],
                &["match here"],
                &[],
            ),
        ];
        for (nodes, hits, misses) in cases {
            let page = make_page(nodes);
            for needle in hits {
                assert!(content_contains(&page, needle), "{needle:?} {page:?}");
            }
            for needle in misses {
                assert!(!content_contains(&page, needle), "{needle:?} {page:?}");
            }
        }
    }

    #[test]
    fn page_content_contains_case_insensitive() {
        let page = make_page(vec![Node::Paragraph {
            text: "Hello World".to_string(),
        }]);
        assert!(content_contains(&page, "hello world"));
        assert!(content_contains(&page, "hello"));
        assert!(content_contains(&page, "Hello"));
        assert!(content_contains(&page, "WORLD"));
        assert!(content_contains(&page, "HeLLo WoRLd"));
        assert!(!content_contains(&page, "GOODBYE"));
    }

    #[test]
    fn page_content_contains_case_insensitive_non_ascii() {
        let page = make_page(vec![Node::Paragraph {
            text: "Über Café".to_string(),
        }]);
        assert!(content_contains(&page, "über"));
        assert!(content_contains(&page, "ÜBER"));
        assert!(content_contains(&page, "CAFÉ"));
    }

    /// Haystack and needle must be lowercased identically. `str::to_lowercase`
    /// maps a word-final sigma to `ς` where `char::to_lowercase` yields `σ`, so
    /// using it for the needle here would break the match.
    #[test]
    fn page_content_contains_lowercases_needle_per_char() {
        let page = make_page(vec![Node::Paragraph {
            text: "ΟΔΟΣ".to_string(),
        }]);
        assert!(content_contains(&page, "ΟΔΟΣ"));
        assert!(content_contains(&page, "οδοσ"));
    }

    #[test]
    fn page_content_contains_empty_content() {
        let page = make_page(vec![]);
        assert!(!content_contains(&page, "anything"));
    }
}
