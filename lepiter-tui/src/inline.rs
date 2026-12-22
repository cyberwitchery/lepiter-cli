//! shared inline markdown parser.
//!
//! both the ansi cli renderer and the ratatui tui renderer need to parse
//! inline markdown (bold, italic, code, links, wiki-links, annotations).
//! this module provides a single parser that produces [`InlineElement`]s,
//! which each renderer converts to its own output format.
//!
//! [`lepiter_core::tokenize_inline`] finds the links, code, annotations and
//! escapes, as it does for every other caller; this module only pairs the
//! asterisk runs up into emphasis.

use lepiter_core::{InlineKind, InlineToken, LinkKind, tokenize_inline, unescape};

/// a parsed fragment of inline markdown.
#[derive(Debug, Clone, PartialEq)]
pub enum InlineElement {
    /// plain or styled text segment.
    Styled {
        text: String,
        bold: bool,
        italic: bool,
        code: bool,
    },
    /// `[label](target)` url link.
    Link { label: String, target: String },
    /// `![alt](target)` image.
    Image { alt: String, target: String },
    /// `[[name]]` wiki-style link, shown as `text`, its name trimmed.
    WikiLink { text: String, name: String },
    /// `{{annotation}}` — includes the surrounding braces.
    Annotation { text: String },
}

/// a link the reader numbers and `show --open-links` lists.
#[derive(Debug, Clone)]
pub struct LinkTarget {
    pub label: String,
    /// the link target, or a wikilink's name as written.
    pub target: String,
    pub kind: LinkKind,
}

/// parse inline markdown into a sequence of elements.
///
/// handles `***bold italic***`, `**bold**`, `*italic*`, `` `code` ``,
/// `[text](url)`, `![alt](target)`, `[[wiki-link]]`, and `{{annotation}}`
/// syntax.
///
/// links, code and annotations are what [`tokenize_inline`] says they are, and
/// link targets are reported as it reports them: never blank, and trimmed unless
/// written as `<target>`. markers, links and annotations inside code are literal
/// text, and code is taken verbatim, no leading or trailing space stripped.
///
/// `***`, `**` and `*` open bold-and-italic, bold, and italic, each only when a
/// run of the same length closes it later; a run with no such closer is literal
/// text, as is any run of four or more asterisks. a run followed by whitespace
/// cannot open and one preceded by whitespace cannot close, so a lone `*` in
/// prose stays literal.
///
/// a backslash before an ascii punctuation character makes that character
/// literal and is itself dropped, in prose, a markdown link's label and an
/// image's alt. targets, wiki-link text and `{{annotation}}` bodies are reported
/// as written, so an escape inside one keeps its backslash.
pub fn parse_inline(text: &str) -> Vec<InlineElement> {
    let tokens = tokenize_inline(text).collect::<Vec<_>>();
    let closers = last_closers(text, &tokens);
    let mut emphasis = Emphasis::default();
    let mut out = Vec::new();
    let mut buf = String::new();

    for token in tokens {
        let at = token.range.start;
        let source = &text[token.range];
        let element = match token.kind {
            InlineKind::Text => {
                buf.push_str(source);
                continue;
            }
            InlineKind::Escape => {
                buf.push_str(&source[1..]);
                continue;
            }
            InlineKind::Asterisks => {
                let run = source.len();
                let delimits = if emphasis.is_open(run) {
                    can_close(text, at)
                } else {
                    can_open(text, at + run)
                        && closers
                            .get(run - 1)
                            .is_some_and(|last| last.is_some_and(|last| last > at))
                };
                if delimits {
                    emphasis.flush(&mut out, &mut buf);
                    emphasis.toggle(run);
                } else {
                    buf.push_str(source);
                }
                continue;
            }
            InlineKind::Annotation => InlineElement::Annotation {
                text: source.to_string(),
            },
            InlineKind::Code(code) => {
                emphasis.flush(&mut out, &mut buf);
                if !code.is_empty() {
                    let (bold, italic) = emphasis.styles();
                    out.push(InlineElement::Styled {
                        text: text[code].to_string(),
                        bold,
                        italic,
                        code: true,
                    });
                }
                continue;
            }
            InlineKind::Link { link, image } => match link.kind {
                LinkKind::Wiki => InlineElement::WikiLink {
                    text: link.target.to_string(),
                    name: link.name.to_string(),
                },
                LinkKind::Markdown if image => InlineElement::Image {
                    alt: unescape(link.label),
                    target: link.target.to_string(),
                },
                LinkKind::Markdown => InlineElement::Link {
                    label: unescape(link.label),
                    target: link.target.to_string(),
                },
            },
        };
        emphasis.flush(&mut out, &mut buf);
        out.push(element);
    }
    emphasis.flush(&mut out, &mut buf);
    out
}

/// which emphasis runs are open, indexed by run length minus one.
#[derive(Default)]
struct Emphasis([bool; 3]);

impl Emphasis {
    fn is_open(&self, len: usize) -> bool {
        self.0.get(len - 1) == Some(&true)
    }

    fn toggle(&mut self, len: usize) {
        self.0[len - 1] = !self.0[len - 1];
    }

    /// the bold and italic flags the open runs imply.
    fn styles(&self) -> (bool, bool) {
        let [italic, bold, both] = self.0;
        (bold || both, italic || both)
    }

    /// moves the text gathered in `buf` to `out`, in the current style.
    fn flush(&self, out: &mut Vec<InlineElement>, buf: &mut String) {
        if !buf.is_empty() {
            let (bold, italic) = self.styles();
            out.push(InlineElement::Styled {
                text: std::mem::take(buf),
                bold,
                italic,
                code: false,
            });
        }
    }
}

/// whether the marker ending at byte `end` is followed by text, so it can open.
fn can_open(text: &str, end: usize) -> bool {
    text[end..]
        .chars()
        .next()
        .is_some_and(|c| !c.is_whitespace())
}

/// whether the marker at byte `start` is preceded by text, so it can close.
fn can_close(text: &str, start: usize) -> bool {
    text[..start]
        .chars()
        .next_back()
        .is_some_and(|c| !c.is_whitespace())
}

/// start of the last run of one, two and three asterisks that can close emphasis.
fn last_closers(text: &str, tokens: &[InlineToken<'_>]) -> [Option<usize>; 3] {
    let mut last = [None; 3];
    for token in tokens {
        if token.kind == InlineKind::Asterisks
            && let Some(slot) = last.get_mut(token.range.len() - 1)
            && can_close(text, token.range.start)
        {
            *slot = Some(token.range.start);
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;
    use lepiter_core::scan_inline_links;

    #[test]
    fn plain_text() {
        assert_eq!(
            parse_inline("hello world"),
            vec![InlineElement::Styled {
                text: "hello world".into(),
                bold: false,
                italic: false,
                code: false,
            }]
        );
    }

    #[test]
    fn empty_string() {
        assert_eq!(parse_inline(""), vec![]);
    }

    #[test]
    fn each_element_kind_parses_between_prose() {
        let cases = [
            (
                "before **bold** after",
                "before ",
                InlineElement::Styled {
                    text: "bold".into(),
                    bold: true,
                    italic: false,
                    code: false,
                },
                " after",
            ),
            (
                "some *italic* text",
                "some ",
                InlineElement::Styled {
                    text: "italic".into(),
                    bold: false,
                    italic: true,
                    code: false,
                },
                " text",
            ),
            (
                "run `cargo test` now",
                "run ",
                InlineElement::Styled {
                    text: "cargo test".into(),
                    bold: false,
                    italic: false,
                    code: true,
                },
                " now",
            ),
            (
                "see [[My Page]] here",
                "see ",
                InlineElement::WikiLink {
                    text: "My Page".into(),
                    name: "My Page".into(),
                },
                " here",
            ),
            (
                "click [here](https://example.com) done",
                "click ",
                InlineElement::Link {
                    label: "here".into(),
                    target: "https://example.com".into(),
                },
                " done",
            ),
            (
                "text {{gtView}} more",
                "text ",
                InlineElement::Annotation {
                    text: "{{gtView}}".into(),
                },
                " more",
            ),
            (
                "text {{a}b}} more",
                "text ",
                InlineElement::Annotation {
                    text: "{{a}b}}".into(),
                },
                " more",
            ),
        ];
        for (text, before, element, after) in cases {
            let mut expected = plain(before);
            expected.push(element);
            expected.extend(plain(after));
            assert_eq!(parse_inline(text), expected, "{text:?}");
        }
    }

    #[test]
    fn code_span_keeps_double_asterisks() {
        assert_eq!(
            parse_inline("call `f(**kwargs)` now"),
            vec![
                InlineElement::Styled {
                    text: "call ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "f(**kwargs)".into(),
                    bold: false,
                    italic: false,
                    code: true,
                },
                InlineElement::Styled {
                    text: " now".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn code_span_keeps_single_asterisk() {
        assert_eq!(
            parse_inline("`a * b` and *italic*"),
            vec![
                InlineElement::Styled {
                    text: "a * b".into(),
                    bold: false,
                    italic: false,
                    code: true,
                },
                InlineElement::Styled {
                    text: " and ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "italic".into(),
                    bold: false,
                    italic: true,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn bold_and_italic() {
        assert_eq!(
            parse_inline("**bold *and italic* still bold**"),
            vec![
                InlineElement::Styled {
                    text: "bold ".into(),
                    bold: true,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "and italic".into(),
                    bold: true,
                    italic: true,
                    code: false,
                },
                InlineElement::Styled {
                    text: " still bold".into(),
                    bold: true,
                    italic: false,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn url_link_keeps_balanced_parens() {
        let elems = parse_inline(
            "see [Ruby](https://en.wikipedia.org/wiki/Ruby_(programming_language)) here",
        );
        assert_eq!(
            elems[1],
            InlineElement::Link {
                label: "Ruby".into(),
                target: "https://en.wikipedia.org/wiki/Ruby_(programming_language)".into(),
            }
        );
        assert_eq!(
            elems[2],
            InlineElement::Styled {
                text: " here".into(),
                bold: false,
                italic: false,
                code: false,
            }
        );
    }

    #[test]
    fn url_link_keeps_nested_parens() {
        assert_eq!(
            parse_inline("[x](a(b(c)d)e)"),
            vec![InlineElement::Link {
                label: "x".into(),
                target: "a(b(c)d)e".into(),
            }]
        );
    }

    #[test]
    fn an_image_consumes_its_bang() {
        assert_eq!(
            parse_inline("here is ![alt](x.png) inline"),
            vec![
                InlineElement::Styled {
                    text: "here is ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Image {
                    alt: "alt".into(),
                    target: "x.png".into(),
                },
                InlineElement::Styled {
                    text: " inline".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn an_images_alt_keeps_brackets_and_emphasis_markers() {
        assert_eq!(
            parse_inline("![a [b] *c*](t)"),
            vec![InlineElement::Image {
                alt: "a [b] *c*".into(),
                target: "t".into(),
            }]
        );
    }

    /// an alt is display text, so it resolves escapes exactly as a link's
    /// label does — see `a_link_label_resolves_its_escapes`.
    #[test]
    fn an_images_alt_resolves_its_escapes() {
        assert_eq!(
            parse_inline(r"![a\*b](t)"),
            vec![InlineElement::Image {
                alt: "a*b".into(),
                target: "t".into(),
            }]
        );
        assert_eq!(
            parse_inline(r"![a\](b)](c)"),
            vec![InlineElement::Image {
                alt: "a](b)".into(),
                target: "c".into(),
            }]
        );
    }

    #[test]
    fn a_linked_image_keeps_the_outer_target() {
        let text = "[![alt](img.png)](page:t)";
        assert_eq!(
            parse_inline(text),
            vec![InlineElement::Link {
                label: "![alt](img.png)".into(),
                target: "page:t".into(),
            }]
        );
        assert_eq!(reader_targets(text), scanner_targets(text));
    }

    #[test]
    fn an_escaped_bang_leaves_a_link() {
        assert_eq!(
            parse_inline("\\![a](b.png)"),
            vec![
                InlineElement::Styled {
                    text: "!".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Link {
                    label: "a".into(),
                    target: "b.png".into(),
                },
            ]
        );
    }

    #[test]
    fn a_backslash_run_pairs_off_before_a_bang() {
        assert_eq!(
            parse_inline("\\\\![a](b.png)"),
            vec![
                InlineElement::Styled {
                    text: "\\".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Image {
                    alt: "a".into(),
                    target: "b.png".into(),
                },
            ]
        );
    }

    #[test]
    fn a_bang_before_a_wiki_link_is_literal() {
        assert_eq!(
            parse_inline("![[Page]]"),
            vec![
                InlineElement::Styled {
                    text: "!".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::WikiLink {
                    text: "Page".into(),
                    name: "Page".into(),
                },
            ]
        );
    }

    #[test]
    fn non_links_are_literal_text() {
        for text in [
            "![a](b",
            "![a]()",
            "[x](a(b)",
            "[a]() and [[ ]]",
            "array[0] done",
            "a lone ` in prose",
        ] {
            assert_eq!(parse_inline(text), plain(text), "{text:?}");
        }
    }

    #[test]
    fn an_image_inside_an_annotation_stays_annotation_text() {
        assert_eq!(
            parse_inline("{{note ![a](b.png) here}}"),
            vec![InlineElement::Annotation {
                text: "{{note ![a](b.png) here}}".into(),
            }]
        );
    }

    #[test]
    fn a_code_span_yields_no_image_as_it_yields_no_link() {
        assert_eq!(
            parse_inline("`![a](b.png)`"),
            vec![InlineElement::Styled {
                text: "![a](b.png)".into(),
                bold: false,
                italic: false,
                code: true,
            }]
        );
        assert_eq!(
            reader_targets("`![a](b.png)`"),
            reader_targets("`[a](b.png)`")
        );
    }

    #[test]
    fn emphasis_reaches_across_an_image() {
        assert_eq!(
            parse_inline("*a ![b](c.png) d*"),
            vec![
                InlineElement::Styled {
                    text: "a ".into(),
                    bold: false,
                    italic: true,
                    code: false,
                },
                InlineElement::Image {
                    alt: "b".into(),
                    target: "c.png".into(),
                },
                InlineElement::Styled {
                    text: " d".into(),
                    bold: false,
                    italic: true,
                    code: false,
                },
            ]
        );
    }

    fn images(text: &str) -> Vec<(String, String)> {
        parse_inline(text)
            .into_iter()
            .filter_map(|element| match element {
                InlineElement::Image { alt, target } => Some((alt, target)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn images_agree_with_commonmark() {
        // expected values from markdown-it-py 4.2.0, commonmark preset
        let cases: [(&str, &[(&str, &str)]); 16] = [
            ("![alt](x.png)", &[("alt", "x.png")]),
            ("here is ![a](b) inline", &[("a", "b")]),
            ("a![b](c)", &[("b", "c")]),
            ("!![a](b)", &[("a", "b")]),
            ("![a](b) and ![c](d)", &[("a", "b"), ("c", "d")]),
            ("![a](b", &[]),
            ("![[Page]]", &[]),
            ("![x](a(b)c)", &[("x", "a(b)c")]),
            ("![x](  t  )", &[("x", "t")]),
            ("*a ![b](c) d*", &[("b", "c")]),
            ("\\![a](b)", &[]),
            ("\\\\![a](b)", &[("a", "b")]),
            ("![](x.png)", &[("", "x.png")]),
            ("! [a](b)", &[]),
            ("![a] (b)", &[]),
            ("![a [b] c](t)", &[("a [b] c", "t")]),
        ];
        for (text, expected) in cases {
            let expected = expected
                .iter()
                .map(|(alt, target)| ((*alt).to_string(), (*target).to_string()))
                .collect::<Vec<_>>();
            assert_eq!(images(text), expected, "{text:?}");
        }
    }

    #[test]
    fn an_image_after_an_annotation_containing_one_is_still_an_image() {
        assert_eq!(
            parse_inline("{{note ![a](b.png)}} then ![c](d.png)"),
            vec![
                InlineElement::Annotation {
                    text: "{{note ![a](b.png)}}".into(),
                },
                InlineElement::Styled {
                    text: " then ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Image {
                    alt: "c".into(),
                    target: "d.png".into(),
                },
            ]
        );
    }

    #[test]
    fn unbalanced_target_does_not_swallow_a_later_link() {
        let mut expected = plain("[a](un(closed and ");
        expected.push(InlineElement::Link {
            label: "b".into(),
            target: "ok".into(),
        });
        assert_eq!(parse_inline("[a](un(closed and [b](ok)"), expected);
    }

    #[test]
    fn markdown_targets_match_the_core_scanner() {
        let cases = [
            "see [Ruby](https://en.wikipedia.org/wiki/Ruby_(programming_language)) here",
            "[x](a(b(c)d)e)",
            "[x](a(b)",
            "[a](un(closed and [b](ok)",
            "(see [a](b) too)",
            "[[wiki]] and [md](target)",
            "`[a](b)` inside a code span",
            "click [here](https://example.com) done",
        ];
        for text in cases {
            let core = scan_inline_links(text)
                .filter(|link| link.kind == LinkKind::Markdown)
                .map(|link| link.target.to_string())
                .collect::<Vec<_>>();
            let tui = parse_inline(text)
                .into_iter()
                .filter_map(|element| match element {
                    InlineElement::Link { target, .. } => Some(target),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(core, tui, "{text}");
        }
    }

    fn scanner_targets(text: &str) -> Vec<(LinkKind, String)> {
        scan_inline_links(text)
            .map(|link| (link.kind, link.target.to_string()))
            .collect()
    }

    fn reader_targets(text: &str) -> Vec<(LinkKind, String)> {
        reader_targets_of(parse_inline(text))
    }

    fn reader_targets_of(elements: Vec<InlineElement>) -> Vec<(LinkKind, String)> {
        elements
            .into_iter()
            .filter_map(|element| match element {
                InlineElement::Link { target, .. } | InlineElement::Image { target, .. } => {
                    Some((LinkKind::Markdown, target))
                }
                InlineElement::WikiLink { text, .. } => Some((LinkKind::Wiki, text)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn issue_153_table_rows_open_the_scanner_target() {
        for text in [
            "[a [b] c](t)",
            "[text with [inner] brackets](url)",
            "[![alt](img.png)](href)",
            "[![[x](y)](z)](t)",
        ] {
            assert_eq!(reader_targets(text), scanner_targets(text), "{text}");
        }
    }

    #[test]
    fn balanced_bracket_label_reaches_the_reader() {
        assert_eq!(
            parse_inline("[a [b] c](t)"),
            vec![InlineElement::Link {
                label: "a [b] c".into(),
                target: "t".into(),
            }]
        );
    }

    #[test]
    fn link_target_is_trimmed() {
        assert_eq!(
            parse_inline("[a]( t )"),
            vec![InlineElement::Link {
                label: "a".into(),
                target: "t".into(),
            }]
        );
    }

    #[test]
    fn wiki_target_is_trimmed() {
        assert_eq!(
            parse_inline("[[ a ]]"),
            vec![InlineElement::WikiLink {
                text: "a".into(),
                name: " a ".into(),
            }]
        );
    }

    #[test]
    fn a_link_inside_an_annotation_stays_annotation_text() {
        assert_eq!(
            parse_inline("{{see [a](b)}}"),
            vec![InlineElement::Annotation {
                text: "{{see [a](b)}}".into(),
            }]
        );
        assert_eq!(scanner_targets("{{see [a](b)}}"), []);
    }

    #[test]
    fn a_link_after_an_annotation_containing_a_link_is_still_a_link() {
        assert_eq!(
            parse_inline("{{see [a](b)}} and [c](d)"),
            vec![
                InlineElement::Annotation {
                    text: "{{see [a](b)}}".into(),
                },
                InlineElement::Styled {
                    text: " and ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Link {
                    label: "c".into(),
                    target: "d".into(),
                },
            ]
        );
    }

    /// whether emphasis outlives `text`: a sentinel carrying no delimiter can
    /// only be styled by a marker the text never closed.
    fn styles_past_its_end(text: &str) -> bool {
        match parse_inline(&format!("{text} z")).pop() {
            Some(InlineElement::Styled { bold, italic, .. }) => bold || italic,
            other => panic!("{text:?} swallowed the sentinel into {other:?}"),
        }
    }

    /// every character the reader would show, with all markup flattened away.
    fn visible_text(text: &str) -> String {
        parse_inline(text)
            .into_iter()
            .map(|element| match element {
                InlineElement::Styled { text, .. } | InlineElement::Annotation { text } => text,
                InlineElement::Link { label, .. } => label,
                InlineElement::Image { alt, .. } => alt,
                InlineElement::WikiLink { text, .. } => format!("[[{text}]]"),
            })
            .collect()
    }

    fn plain(text: &str) -> Vec<InlineElement> {
        vec![InlineElement::Styled {
            text: text.into(),
            bold: false,
            italic: false,
            code: false,
        }]
    }

    #[test]
    fn escaped_punctuation_is_literal_and_loses_its_backslash() {
        assert_eq!(parse_inline(r"\*not emphasis\*"), plain("*not emphasis*"));
        assert_eq!(parse_inline(r"\[not a link](x)"), plain("[not a link](x)"));
        assert_eq!(parse_inline(r"\[\[wiki\]\]"), plain("[[wiki]]"));
        assert_eq!(parse_inline(r"\[[wiki]]"), plain("[[wiki]]"));
        assert_eq!(parse_inline(r"\{{gtView}}"), plain("{{gtView}}"));
        assert_eq!(parse_inline(r"\`not code`"), plain("`not code`"));
        assert!(reader_targets(r"\[not a link](x)").is_empty());
    }

    #[test]
    fn a_backslash_before_anything_else_is_ordinary_prose() {
        for text in [
            r"C:\Users\foo",
            r"\n and \d",
            r"a \ b",
            "\\\u{e9} and \\\u{2603}",
            "tail\\",
            "\\",
        ] {
            assert_eq!(parse_inline(text), plain(text), "{text:?}");
        }
    }

    #[test]
    fn a_backslash_run_pairs_off_left_to_right() {
        assert_eq!(
            parse_inline(r"\\*emphasis*"),
            vec![
                InlineElement::Styled {
                    text: "\\".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "emphasis".into(),
                    bold: false,
                    italic: true,
                    code: false,
                },
            ]
        );
        assert_eq!(
            parse_inline(r"\\\*not emphasis\*"),
            plain(r"\*not emphasis*")
        );
        assert_eq!(reader_targets(r"\\[a](b)"), scanner_targets(r"\\[a](b)"));
    }

    #[test]
    fn escapes_are_inert_inside_a_code_span() {
        assert_eq!(code_spans(r"`\*`"), vec![r"\*"]);
        assert_eq!(code_spans(r"``\[\` ``"), vec![r"\[\` "]);
        assert_eq!(code_spans(r"`a\`b`"), vec![r"a\"]);
        assert_eq!(parse_inline(r"`\*`").len(), 1);
    }

    #[test]
    fn an_escaped_marker_neither_opens_nor_closes_emphasis() {
        assert_eq!(
            parse_inline(r"*foo\*bar*"),
            vec![InlineElement::Styled {
                text: "foo*bar".into(),
                bold: false,
                italic: true,
                code: false,
            }]
        );
        assert_eq!(
            parse_inline(r"*\**"),
            vec![InlineElement::Styled {
                text: "*".into(),
                bold: false,
                italic: true,
                code: false,
            }]
        );
        assert_eq!(parse_inline(r"\*a\*"), plain("*a*"));
    }

    #[test]
    fn an_escaped_brace_opens_no_annotation() {
        assert_eq!(
            parse_inline(r"\{{a}} {{b}}"),
            vec![
                InlineElement::Styled {
                    text: "{{a}} ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Annotation {
                    text: "{{b}}".into(),
                },
            ]
        );
    }

    #[test]
    fn an_annotation_a_target_and_wiki_text_keep_their_escapes() {
        assert_eq!(
            parse_inline(r"{{a\}}"),
            vec![InlineElement::Annotation {
                text: r"{{a\}}".into(),
            }]
        );
        assert_eq!(
            parse_inline(r"[a](b\*c)"),
            vec![InlineElement::Link {
                label: "a".into(),
                target: r"b\*c".into(),
            }]
        );
        assert_eq!(
            parse_inline(r"[[a\*b]]"),
            vec![InlineElement::WikiLink {
                text: r"a\*b".into(),
                name: r"a\*b".into(),
            }]
        );
    }

    #[test]
    fn a_link_label_resolves_its_escapes() {
        assert_eq!(
            parse_inline(r"[a\*b](page:t)"),
            vec![InlineElement::Link {
                label: "a*b".into(),
                target: "page:t".into(),
            }]
        );
        assert_eq!(
            parse_inline(r"[a\](b)](c)"),
            vec![InlineElement::Link {
                label: "a](b)".into(),
                target: "c".into(),
            }]
        );
        assert_eq!(
            parse_inline(r"[a\\b](c)"),
            vec![InlineElement::Link {
                label: r"a\b".into(),
                target: "c".into(),
            }]
        );
        assert_eq!(
            parse_inline(r"[a\\\*b](c)"),
            vec![InlineElement::Link {
                label: r"a\*b".into(),
                target: "c".into(),
            }]
        );
    }

    #[test]
    fn a_label_keeps_a_backslash_before_anything_else() {
        for label in [r"C:\Users\foo", r"\n and \d", r"a \ b", "\\\u{e9}"] {
            assert_eq!(
                parse_inline(&format!("[{label}](page:t)")),
                vec![InlineElement::Link {
                    label: label.into(),
                    target: "page:t".into(),
                }],
                "{label:?}"
            );
        }
    }

    #[test]
    fn escapes_agree_with_commonmark() {
        // expected values from markdown-it-py 4.2.0, commonmark preset
        let cases: [(&str, &str); 18] = [
            (r"\*not emphasis\*", "*not emphasis*"),
            (r"\\*emphasis*", r"\emphasis"),
            (r"\\\*not emphasis\*", r"\*not emphasis*"),
            (r"\[not a link](x)", "[not a link](x)"),
            (r"\!\[a](b)", "![a](b)"),
            (r"\[\[wiki\]\]", "[[wiki]]"),
            (r"\_not em\_", "_not em_"),
            (r"\-\#\;", "-#;"),
            (r"a\\b", r"a\b"),
            (r"C:\Users\foo", r"C:\Users\foo"),
            (r"\n and \d", r"\n and \d"),
            (r"a \ b", r"a \ b"),
            ("tail\\", "tail\\"),
            ("\\\u{e9}", "\\\u{e9}"),
            (r"*foo\*bar*", "foo*bar"),
            (r"*\**", "*"),
            (r"\`not code`", "`not code`"),
            (r"`a\`b`", r"a\b`"),
        ];
        for (text, visible) in cases {
            assert_eq!(visible_text(text), visible, "{text:?}");
        }
    }

    #[test]
    fn corpus_targets_match_the_core_scanner() {
        let alphabet = [
            "[", "]", "(", ")", "!", "a", " ", "*", "`", "b", "\u{e9}", "\\", "{{", "}}",
        ];
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut link_bearing = 0usize;
        let mut span_bearing = 0usize;
        let mut escape_bearing = 0usize;
        let mut annotation_bearing = 0usize;
        for _ in 0..80_000 {
            let len = 3 + (next() % 16) as usize;
            let text = (0..len)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect::<String>();
            if tokenize_inline(&text).any(|token| token.kind == InlineKind::Escape) {
                escape_bearing += 1;
            }
            let scanner = scanner_targets(&text);
            if !scanner.is_empty() {
                link_bearing += 1;
            }
            let elements = parse_inline(&text);
            if elements
                .iter()
                .any(|element| matches!(element, InlineElement::Annotation { .. }))
            {
                annotation_bearing += 1;
            }
            if elements
                .iter()
                .any(|element| matches!(element, InlineElement::Styled { code: true, .. }))
            {
                span_bearing += 1;
            }
            assert_eq!(reader_targets_of(elements), scanner, "{text:?}");
            assert!(
                !styles_past_its_end(&text),
                "{text:?} left emphasis open at the end"
            );
        }
        assert!(
            link_bearing > 100,
            "corpus grew too few links: {link_bearing}"
        );
        assert!(
            span_bearing > 100,
            "corpus grew too few code spans: {span_bearing}"
        );
        assert!(
            escape_bearing > 1_000,
            "corpus grew too few escapes: {escape_bearing}"
        );
        assert!(
            annotation_bearing > 1_000,
            "corpus grew too few annotations: {annotation_bearing}"
        );
    }

    #[test]
    fn a_code_span_keeps_links_and_annotations_literal() {
        assert_eq!(
            parse_inline("`[a](b) {{note}}`"),
            vec![InlineElement::Styled {
                text: "[a](b) {{note}}".into(),
                bold: false,
                italic: false,
                code: true,
            }]
        );
    }

    #[test]
    fn code_span_keeps_emphasis_and_links_literal() {
        assert_eq!(
            parse_inline("`a * [b [c] d](t)`"),
            vec![InlineElement::Styled {
                text: "a * [b [c] d](t)".into(),
                bold: false,
                italic: false,
                code: true,
            }]
        );
    }

    #[test]
    fn multiple_links() {
        assert_eq!(
            parse_inline("[[First]] and [second](url2)"),
            vec![
                InlineElement::WikiLink {
                    text: "First".into(),
                    name: "First".into(),
                },
                InlineElement::Styled {
                    text: " and ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Link {
                    label: "second".into(),
                    target: "url2".into(),
                },
            ]
        );
    }

    #[test]
    fn unmatched_asterisks_are_literal_text() {
        for text in [
            "before **unclosed",
            "before *unclosed",
            "we shipped 3 * 4 configs",
            "see the note marked *",
            "***a**",
            "before ***unclosed",
            "****x**** and *****y*****",
        ] {
            assert_eq!(parse_inline(text), plain(text), "{text:?}");
        }
    }

    #[test]
    fn an_unmatched_asterisk_leaves_the_rest_of_the_line_alone() {
        assert_eq!(
            parse_inline("a * then *italic*"),
            vec![
                InlineElement::Styled {
                    text: "a * then ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "italic".into(),
                    bold: false,
                    italic: true,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn a_marker_preceded_by_a_space_does_not_close() {
        assert_eq!(
            parse_inline("*a * b*"),
            vec![InlineElement::Styled {
                text: "a * b".into(),
                bold: false,
                italic: true,
                code: false,
            }]
        );
    }

    #[test]
    fn a_marker_inside_a_code_span_does_not_close_emphasis() {
        assert_eq!(
            parse_inline("*a `b* c`"),
            vec![
                InlineElement::Styled {
                    text: "*a ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "b* c".into(),
                    bold: false,
                    italic: false,
                    code: true,
                },
            ]
        );
    }

    #[test]
    fn a_marker_inside_a_link_does_not_close_emphasis() {
        assert_eq!(
            parse_inline("*a [b*c](d)"),
            vec![
                InlineElement::Styled {
                    text: "*a ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Link {
                    label: "b*c".into(),
                    target: "d".into(),
                },
            ]
        );
        assert_eq!(
            parse_inline("[x](y) *a [b*c](d)"),
            vec![
                InlineElement::Link {
                    label: "x".into(),
                    target: "y".into(),
                },
                InlineElement::Styled {
                    text: " *a ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Link {
                    label: "b*c".into(),
                    target: "d".into(),
                },
            ]
        );
    }

    #[test]
    fn a_marker_inside_an_annotation_does_not_close_emphasis() {
        assert_eq!(
            parse_inline("*a {{b*c}}"),
            vec![
                InlineElement::Styled {
                    text: "*a ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Annotation {
                    text: "{{b*c}}".into(),
                },
            ]
        );
    }

    #[test]
    fn a_three_run_opens_bold_and_italic_together() {
        assert_eq!(
            parse_inline("say ***loudly*** now"),
            vec![
                InlineElement::Styled {
                    text: "say ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "loudly".into(),
                    bold: true,
                    italic: true,
                    code: false,
                },
                InlineElement::Styled {
                    text: " now".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn a_three_run_does_not_borrow_a_later_bold_marker() {
        assert_eq!(
            parse_inline("***x*** and **y**"),
            vec![
                InlineElement::Styled {
                    text: "x".into(),
                    bold: true,
                    italic: true,
                    code: false,
                },
                InlineElement::Styled {
                    text: " and ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "y".into(),
                    bold: true,
                    italic: false,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn a_three_run_nests_inside_bold() {
        assert_eq!(
            parse_inline("**a ***b*** c**"),
            vec![
                InlineElement::Styled {
                    text: "a ".into(),
                    bold: true,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "b".into(),
                    bold: true,
                    italic: true,
                    code: false,
                },
                InlineElement::Styled {
                    text: " c".into(),
                    bold: true,
                    italic: false,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn a_code_span_keeps_a_three_run_literal() {
        assert_eq!(
            parse_inline("see `***x***` here"),
            vec![
                InlineElement::Styled {
                    text: "see ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "***x***".into(),
                    bold: false,
                    italic: false,
                    code: true,
                },
                InlineElement::Styled {
                    text: " here".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn a_three_run_can_wrap_a_link() {
        assert_eq!(
            parse_inline("***see [a](b) now***"),
            vec![
                InlineElement::Styled {
                    text: "see ".into(),
                    bold: true,
                    italic: true,
                    code: false,
                },
                InlineElement::Link {
                    label: "a".into(),
                    target: "b".into(),
                },
                InlineElement::Styled {
                    text: " now".into(),
                    bold: true,
                    italic: true,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn corpus_of_asterisk_runs_never_leaves_emphasis_open() {
        let alphabet = ['*', '*', '*', 'a', ' ', '`', '[', ']', '(', ')'];
        let mut state = 0x1234_5678_9abc_def1_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut triple_bearing = 0usize;
        for _ in 0..20_000 {
            let len = 3 + (next() % 16) as usize;
            let text = (0..len)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect::<String>();
            if text.contains("***") {
                triple_bearing += 1;
            }
            assert!(
                !styles_past_its_end(&text),
                "{text:?} left emphasis open at the end"
            );
        }
        assert!(
            triple_bearing > 100,
            "corpus grew too few three-runs: {triple_bearing}"
        );
    }

    fn code_spans(text: &str) -> Vec<String> {
        parse_inline(text)
            .into_iter()
            .filter_map(|element| match element {
                InlineElement::Styled {
                    text, code: true, ..
                } => Some(text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn unmatched_backtick_leaves_the_rest_of_the_line_alone() {
        assert_eq!(
            parse_inline("a ` then *italic*"),
            vec![
                InlineElement::Styled {
                    text: "a ` then ".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
                InlineElement::Styled {
                    text: "italic".into(),
                    bold: false,
                    italic: true,
                    code: false,
                },
            ]
        );
    }

    #[test]
    fn code_span_extents_agree_with_commonmark() {
        // expected values from markdown-it-py 4.2.0, commonmark preset
        let cases: [(&str, &[&str]); 13] = [
            ("a ` b", &[]),
            ("unmatched ` tail is prose", &[]),
            ("a ``b` c", &[]),
            ("``a ` b``", &["a ` b"]),
            ("``x``", &["x"]),
            ("```x```", &["x"]),
            ("``a`b``", &["a`b"]),
            ("`a``b`", &["a``b"]),
            ("a `b`` c` d", &["b`` c"]),
            ("`a` and `b`", &["a", "b"]),
            ("`a\u{e9}b`", &["a\u{e9}b"]),
            ("`a * b` and *italic*", &["a * b"]),
            ("call `f(**kwargs)` now", &["f(**kwargs)"]),
        ];
        for (text, spans) in cases {
            assert_eq!(code_spans(text), spans, "{text:?}");
        }
    }

    #[test]
    fn a_code_block_is_code_up_to_its_closing_fence_or_the_end() {
        assert_eq!(code_spans("a\n```sh\n[[b]]\n``` [[c]]"), ["sh\n[[b]]\n"]);
        assert_eq!(
            reader_targets("```sh\n[[b]]\n``` [[c]]"),
            [(LinkKind::Wiki, "c".into())]
        );
        assert_eq!(code_spans("a ```\n[[b]]"), ["\n[[b]]"]);
    }

    #[test]
    fn code_span_content_is_not_space_stripped() {
        assert_eq!(code_spans("` a `"), vec![" a "]);
        assert_eq!(code_spans("`` ` ``"), vec![" ` "]);
    }

    #[test]
    fn a_code_span_opening_before_a_link_hides_it() {
        assert_eq!(
            parse_inline("`[a`](b)"),
            vec![
                InlineElement::Styled {
                    text: "[a".into(),
                    bold: false,
                    italic: false,
                    code: true,
                },
                InlineElement::Styled {
                    text: "](b)".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
            ]
        );
        assert_eq!(reader_targets("`[a`](b)"), scanner_targets("`[a`](b)"));
    }

    #[test]
    fn a_span_holding_a_link_still_ends_at_its_closing_run() {
        for text in ["`[a](b) {{note}}` tail", "`a * [b [c] d](t)` tail"] {
            assert_eq!(
                parse_inline(text).last(),
                Some(&InlineElement::Styled {
                    text: " tail".into(),
                    bold: false,
                    italic: false,
                    code: false,
                }),
                "{text:?}"
            );
        }
    }

    #[test]
    fn an_annotation_does_not_reach_past_the_closing_run() {
        assert_eq!(
            parse_inline("`a {{b`c}} d`"),
            vec![
                InlineElement::Styled {
                    text: "a {{b".into(),
                    bold: false,
                    italic: false,
                    code: true,
                },
                InlineElement::Styled {
                    text: "c}} d`".into(),
                    bold: false,
                    italic: false,
                    code: false,
                },
            ]
        );
    }

    fn run_len(chars: &[char], start: usize) -> usize {
        let mut n = 0;
        while start + n < chars.len() && chars[start + n] == '`' {
            n += 1;
        }
        n
    }

    /// per char: `None` where a delimiter or escape is consumed, `Some(code)`
    /// otherwise.
    fn expected_flags(chars: &[char]) -> Vec<Option<bool>> {
        let mut flags = vec![Some(false); chars.len()];
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '\\' && chars.get(i + 1).is_some_and(char::is_ascii_punctuation) {
                flags[i] = None;
                i += 2;
                continue;
            }
            if chars[i] != '`' {
                i += 1;
                continue;
            }
            let run = run_len(chars, i);
            let line = chars[i + run..]
                .split(|c| *c == '\n')
                .next()
                .unwrap_or_default();
            let inline = line
                .get(1..)
                .is_some_and(|rest| rest.windows(2).any(|pair| pair == ['`'; 2]));
            if run > 3 || (run == 3 && !inline) {
                let close = (i + 3..chars.len().saturating_sub(2))
                    .find(|&j| chars[j..j + 3] == ['`'; 3])
                    .unwrap_or(chars.len());
                let end = (close + 3).min(chars.len());
                flags[i..i + 3].fill(None);
                flags[i + 3..close].fill(Some(true));
                flags[close..end].fill(None);
                i = end;
                continue;
            }
            let mut j = i + run;
            let mut close = None;
            while j < chars.len() && chars[j] != '\n' {
                if chars[j] != '`' {
                    j += 1;
                    continue;
                }
                let candidate = run_len(chars, j);
                if candidate == run {
                    close = Some(j);
                    break;
                }
                j += candidate;
            }
            let Some(close) = close else {
                i += run;
                continue;
            };
            flags[i..i + run].fill(None);
            flags[close..close + run].fill(None);
            flags[i + run..close].fill(Some(true));
            i = close + run;
        }
        flags
    }

    #[test]
    fn corpus_keeps_every_character_a_delimiter_or_escape_does_not_consume() {
        let alphabet = ['`', 'a', 'b', ' ', '\u{e9}', '\\', '-', '\n'];
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut span_bearing = 0usize;
        for _ in 0..20_000 {
            let len = 3 + (next() % 16) as usize;
            let source = (0..len)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect::<String>();
            let chars = source.chars().collect::<Vec<_>>();
            let flags = expected_flags(&chars);
            if flags.contains(&Some(true)) {
                span_bearing += 1;
            }
            let expected = chars
                .iter()
                .zip(&flags)
                .filter_map(|(c, flag)| flag.map(|code| (*c, code)))
                .collect::<Vec<_>>();
            let actual = parse_inline(&source)
                .into_iter()
                .flat_map(|element| match element {
                    InlineElement::Styled { text, code, .. } => {
                        text.chars().map(|c| (c, code)).collect::<Vec<_>>()
                    }
                    other => panic!("{source:?} yielded {other:?}"),
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "{source:?}");
        }
        assert!(
            span_bearing > 100,
            "corpus grew too few code spans: {span_bearing}"
        );
    }
}
