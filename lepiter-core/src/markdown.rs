//! The markdown `export` writes and `import` reads: frontmatter, then the page's
//! content as [`crate::render`] renders it, with block-looking prose escaped.
//!
//! [`page_to_markdown`] is the writer, [`MarkdownPage`] the reader. The reader
//! takes only what the writer produces; it is no general markdown or yaml
//! parser.

use std::fmt::Write;

use serde_json::{Value, json};
use thiserror::Error;

use crate::inline::{LinkKind, rewrite_inline_links};
use crate::model::{Node, Page, PageId};
use crate::render::{
    BlockEscaping, closes_fence, open_fence, parse_standalone_link, render_nodes_to_text_with,
    unescape_block_start,
};
use crate::snippet::SnippetType;
use crate::time::Timestamp;

/// Writes `page` as markdown, for [`MarkdownPage::parse`] to read back.
///
/// `rewrite(kind, name)` is called for every link and may return a new target,
/// as in [`crate::rewrite_inline_links`].
pub fn page_to_markdown(
    page: &Page,
    rewrite: &mut impl FnMut(LinkKind, &str) -> Option<String>,
) -> String {
    let mut out = frontmatter(page);
    out.push_str(&render_nodes_to_text_with(
        &page.content,
        rewrite,
        BlockEscaping::Escape,
    ));
    out
}

fn frontmatter(page: &Page) -> String {
    let mut out = format!("---\ntitle: {}\nid: {}\n", quote(&page.title), page.id);
    if !page.tags.is_empty() {
        let tags = page.tags.iter().map(|tag| quote(tag)).collect::<Vec<_>>();
        let _ = writeln!(out, "tags: [{}]", tags.join(", "));
    }
    if let Some(updated) = &page.updated_at {
        let _ = writeln!(out, "updated_at: {}", updated.to_rfc3339());
    }
    out.push_str("---\n\n");
    out
}

/// `s` as a yaml double-quoted scalar on one line, unprintable characters escaped.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push(c),
            '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' => {
                let _ = write!(out, "\\x{:02X}", c as u32);
            }
            '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}' => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Reads a scalar [`quote`] wrote at the start of `s`, and what follows it.
fn unquote(s: &str) -> Result<(String, &str), &'static str> {
    let mut rest = s
        .strip_prefix('"')
        .ok_or("expected a double-quoted value")?;
    let mut out = String::new();
    loop {
        let at = rest
            .find(['"', '\\'])
            .ok_or("the closing `\"` is missing")?;
        out.push_str(&rest[..at]);
        let escape = rest[at..].strip_prefix('\\');
        rest = &rest[at + 1..];
        let Some(escape) = escape else {
            return Ok((out, rest));
        };
        let (c, len) = match escape.as_bytes().first() {
            Some(b'\\') => ('\\', 1),
            Some(b'"') => ('"', 1),
            Some(b'n') => ('\n', 1),
            Some(b'x') => (hex_char(escape, 2)?, 3),
            Some(b'u') => (hex_char(escape, 4)?, 5),
            _ => return Err(BAD_ESCAPE),
        };
        out.push(c);
        rest = &rest[len..];
    }
}

const BAD_ESCAPE: &str = r#"expected one of the escapes `\\`, `\"`, `\n`, `\xHH` and `\uHHHH`"#;

/// the character that `digits` hex digits after the first byte of `escape` name.
fn hex_char(escape: &str, digits: usize) -> Result<char, &'static str> {
    escape
        .get(1..=digits)
        .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .and_then(char::from_u32)
        .ok_or(BAD_ESCAPE)
}

/// Frontmatter that `export` would not have written.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("line {line}: {reason}")]
pub struct FrontmatterError {
    /// The line it is on, counted from 1.
    pub line: usize,
    /// What is wrong with it.
    pub reason: String,
}

/// A page read from exported markdown.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownPage<'a> {
    /// The page id.
    pub id: PageId,
    /// The page title.
    pub title: String,
    /// The page's tags.
    pub tags: Vec<String>,
    /// When the page was last edited.
    pub updated_at: Option<Timestamp>,
    /// The markdown after the frontmatter.
    pub body: &'a str,
}

impl<'a> MarkdownPage<'a> {
    /// Reads the frontmatter of `content`, `None` when it does not start with a
    /// `---` line.
    ///
    /// Each line is one `key: value`, as `export` writes it: `title` in double
    /// quotes, `id` as is, `tags` as a list of double-quoted values in brackets,
    /// and `updated_at` as RFC 3339. `title` and `id` are required. A byte order
    /// mark and CRLF line ends are accepted; anything else is an error.
    pub fn parse(content: &'a str) -> Result<Option<Self>, FrontmatterError> {
        let content = content.strip_prefix('\u{feff}').unwrap_or(content);
        let Some(mut rest) = content
            .strip_prefix("---\n")
            .or_else(|| content.strip_prefix("---\r\n"))
        else {
            return Ok(None);
        };
        let error = |line, reason: &str| FrontmatterError {
            line,
            reason: reason.to_string(),
        };
        let mut fields = Fields::default();
        for number in 2.. {
            if rest.is_empty() {
                return Err(error(1, "no `---` line closes the frontmatter"));
            }
            let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
            let line = line.strip_suffix('\r').unwrap_or(line);
            rest = after;
            if line == "---" {
                break;
            }
            fields.read(line).map_err(|reason| error(number, reason))?;
        }
        Ok(Some(Self {
            id: fields.id.ok_or_else(|| error(1, "`id` is missing"))?,
            title: fields.title.ok_or_else(|| error(1, "`title` is missing"))?,
            tags: fields.tags.unwrap_or_default(),
            updated_at: fields.updated_at,
            body: rest,
        }))
    }

    /// The page's snippets as the json a page file holds under `children.items`.
    ///
    /// `rewrite(kind, name)` is called for every link and may return a new
    /// target, as in [`crate::rewrite_inline_links`].
    pub fn snippets(
        &self,
        rewrite: &mut impl FnMut(LinkKind, &str) -> Option<String>,
    ) -> Vec<Value> {
        parse_blocks(self.body, rewrite, 0)
            .iter()
            .map(snippet_json)
            .collect()
    }
}

#[derive(Default)]
struct Fields {
    title: Option<String>,
    id: Option<String>,
    tags: Option<Vec<String>>,
    updated_at: Option<Timestamp>,
}

impl Fields {
    fn read(&mut self, line: &str) -> Result<(), &'static str> {
        let (key, value) = line.split_once(": ").ok_or("expected `key: value`")?;
        match key {
            "title" => {
                let (title, rest) = unquote(value)?;
                if !rest.is_empty() {
                    return Err("unexpected text after the title");
                }
                set(&mut self.title, title)
            }
            "id" if value.trim().is_empty() => Err("`id` is empty"),
            "id" => set(&mut self.id, value.to_string()),
            "tags" => set(&mut self.tags, unquote_list(value)?),
            "updated_at" => {
                let updated_at =
                    Timestamp::parse_rfc3339(value).ok_or("expected an RFC 3339 timestamp")?;
                set(&mut self.updated_at, updated_at)
            }
            _ => Err("the key is none of `title`, `id`, `tags` and `updated_at`"),
        }
    }
}

fn set<T>(field: &mut Option<T>, value: T) -> Result<(), &'static str> {
    match field.replace(value) {
        Some(_) => Err("the key is repeated"),
        None => Ok(()),
    }
}

/// `["a", "b"]`
fn unquote_list(value: &str) -> Result<Vec<String>, &'static str> {
    let mut rest = value
        .strip_prefix('[')
        .ok_or("expected a list like `[\"a\", \"b\"]`")?;
    let mut items = Vec::new();
    loop {
        let (item, after) = unquote(rest)?;
        items.push(item);
        if after == "]" {
            return Ok(items);
        }
        rest = after
            .strip_prefix(", ")
            .ok_or("expected `, ` or a closing `]` after a list item")?;
    }
}

/// deeper list nesting is read as text, keeping the page under `serde_json`'s nesting limit.
const MAX_LIST_DEPTH: usize = 16;

fn parse_blocks<R: FnMut(LinkKind, &str) -> Option<String>>(
    body: &str,
    rewrite: &mut R,
    depth: usize,
) -> Vec<Node> {
    let mut snippets = Vec::new();
    let mut lines = body.lines().peekable();
    // no fence this long or longer closes anywhere in the rest of `body`
    let mut unclosable_fence = usize::MAX;

    while let Some(line) = lines.next() {
        // blank lines between blocks
        if line.trim().is_empty() {
            continue;
        }

        // code block
        if let Some((fence_len, info)) = open_fence(line) {
            let (snipps, consumed) = if fence_len < unclosable_fence {
                parse_code_block(fence_len, info, &mut lines)
            } else {
                (Vec::new(), false)
            };
            snippets.extend(snipps);
            if !consumed {
                unclosable_fence = unclosable_fence.min(fence_len);
                // unterminated code block — treat opening as text
                snippets.push(Node::Text {
                    text: rewrite_inline_links(line, &mut *rewrite),
                });
            }
            continue;
        }

        // blockquote
        if is_quote_line(line) {
            let mut quoted = vec![quote_body(line)];
            while let Some(&next) = lines.peek() {
                if !is_quote_line(next) {
                    break;
                }
                quoted.push(quote_body(next));
                lines.next();
            }
            let text = format!("> {}", quoted.join("\n"));
            snippets.push(Node::Text {
                text: rewrite_inline_links(&text, &mut *rewrite),
            });
            continue;
        }

        // list
        if let Some(first_item) = line.strip_prefix("- ") {
            let mut items = vec![first_item.to_string()];
            while let Some(&next) = lines.peek() {
                if let Some(item) = next.strip_prefix("- ") {
                    items.push(item.to_string());
                    lines.next();
                } else if let Some(continuation) = next.strip_prefix("  ") {
                    // continuation of previous item
                    if let Some(last) = items.last_mut() {
                        last.push('\n');
                        last.push_str(continuation);
                    }
                    lines.next();
                } else {
                    break;
                }
            }
            let items = items
                .iter()
                .map(|item| {
                    if depth < MAX_LIST_DEPTH {
                        parse_blocks(item, rewrite, depth + 1)
                    } else {
                        let text = rewrite_inline_links(&unescape_lines(item), &mut *rewrite);
                        vec![Node::Text { text }]
                    }
                })
                .collect();
            snippets.push(Node::List { items });
            continue;
        }

        // paragraph
        let mut run = vec![line];
        while let Some(&next) = lines.peek() {
            if next.trim().is_empty()
                || open_fence(next).is_some()
                || is_quote_line(next)
                || next.starts_with("- ")
            {
                break;
            }
            run.push(next);
            lines.next();
        }

        // a lone line may be a whole-snippet form instead
        if let [only] = run[..] {
            // unknown snippet type marker from export: [[unknown: TYPE]]
            if let Some(typ) = only
                .trim()
                .strip_prefix("[[unknown: ")
                .and_then(|rest| rest.strip_suffix("]]"))
            {
                snippets.push(Node::Unknown {
                    typ: typ.to_string(),
                    raw: Value::Null,
                });
                continue;
            }

            // standalone link line: [text](url) with nothing else on the line
            if let Some((text, url)) = parse_standalone_link(only) {
                let url = rewrite(LinkKind::Markdown, &url).unwrap_or(url);
                snippets.push(Node::Link { text, url });
                continue;
            }
        }

        let text = unescape_lines(&run.join("\n"));
        snippets.push(Node::Text {
            text: rewrite_inline_links(&text, &mut *rewrite),
        });
    }

    snippets
}

fn unescape_lines(text: &str) -> String {
    text.lines()
        .map(unescape_block_start)
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_quote_line(line: &str) -> bool {
    line.starts_with("> ") || line == ">"
}

fn quote_body(line: &str) -> &str {
    line.strip_prefix("> ").unwrap_or("")
}

fn parse_code_block(
    fence_len: usize,
    info: &str,
    lines: &mut std::iter::Peekable<std::str::Lines<'_>>,
) -> (Vec<Node>, bool) {
    let mut body = Vec::new();
    let mut found_end = false;
    let mut rest = lines.clone();

    for line in rest.by_ref() {
        if closes_fence(line, fence_len) {
            found_end = true;
            break;
        }
        body.push(line);
    }

    if !found_end {
        return (Vec::new(), false);
    }
    *lines = rest;

    // diff rewrite block: ```diff <lang>
    if info.starts_with("diff ")
        && let Some(snippet) = try_parse_rewrite_block(&body)
    {
        return (vec![snippet], true);
    }

    let language = if info.is_empty() {
        None
    } else {
        Some(info.to_string())
    };

    (
        vec![Node::Code {
            language,
            code: body.join("\n"),
        }],
        true,
    )
}

/// reads the body of a `diff` fence. its language is not kept: every rewrite is a pharoRewrite.
fn try_parse_rewrite_block(all_lines: &[&str]) -> Option<Node> {
    let mut scope = None;
    let mut is_method_pattern = None;
    let mut search_lines = Vec::new();
    let mut replace_lines = Vec::new();

    for line in all_lines {
        if let Some(rest) = line.strip_prefix("# scope: ") {
            scope = Some(rest.to_string());
        } else if let Some(rest) = line.strip_prefix("# method_pattern: ") {
            is_method_pattern = rest.parse::<bool>().ok();
        } else if let Some(rest) = line.strip_prefix('-') {
            search_lines.push(rest.to_string());
        } else if let Some(rest) = line.strip_prefix('+') {
            replace_lines.push(rest.to_string());
        }
    }

    // if no search/replace lines found, this isn't a rewrite block
    if search_lines.is_empty() && replace_lines.is_empty() {
        return None;
    }

    Some(Node::Rewrite {
        language: None,
        search: search_lines.join("\n"),
        replace: replace_lines.join("\n"),
        scope,
        is_method_pattern,
    })
}

fn build_code_snippet_json(language: &Option<String>, code: &str) -> Value {
    let lang = language.as_deref().unwrap_or("");
    match SnippetType::for_language(lang) {
        Some(typ) => {
            let mut snippet = json!({ "__type": typ.name });
            snippet[typ.fields[0]] = json!(code);
            snippet
        }
        // an unrecognized language is stored as text with its code fence markers
        None => json!({ "__type": "textSnippet", "string": format!("```{lang}\n{code}\n```") }),
    }
}

/// the json of the snippet `node` was read from.
fn snippet_json(node: &Node) -> Value {
    match node {
        Node::Text { text } | Node::Paragraph { text } => {
            json!({ "__type": "textSnippet", "string": text })
        }
        Node::Heading { level, text } => {
            let marker = "#".repeat((*level).max(1) as usize);
            json!({ "__type": "textSnippet", "string": format!("{marker} {text}") })
        }
        Node::Quote { text } => json!({ "__type": "textSnippet", "string": format!("> {text}") }),
        Node::Code { language, code } => build_code_snippet_json(language, code),
        Node::List { items: list_items } => {
            let children: Vec<Value> = list_items.iter().map(|item| list_item_json(item)).collect();
            json!({
                "__type": "listSnippet",
                "children": { "items": children }
            })
        }
        Node::Link { text, url } => json!({
            "__type": "linkSnippet",
            "string": text,
            "url": url
        }),
        Node::Rewrite {
            search,
            replace,
            scope,
            is_method_pattern,
            ..
        } => {
            let mut obj = json!({
                "__type": "pharoRewrite",
                "search": search,
                "replace": replace,
            });
            if let Some(scope) = scope {
                obj["scope"] = json!(scope);
            }
            if let Some(is_method) = is_method_pattern {
                obj["isMethodPattern"] = json!(is_method);
            }
            obj
        }
        Node::Unknown { typ, .. } => json!({ "__type": typ }),
    }
}

/// the list child for one item: its first block, holding the item's other blocks as children.
fn list_item_json(blocks: &[Node]) -> Value {
    let holder = Node::Text {
        text: String::new(),
    };
    let (first, rest) = match blocks {
        // a list's children are its items, so blocks after a leading list need a holder
        [] | [Node::List { .. }, _, ..] => (&holder, blocks),
        [first, rest @ ..] => (first, rest),
    };
    let mut item = snippet_json(first);
    if !rest.is_empty() {
        let children: Vec<Value> = rest.iter().map(snippet_json).collect();
        item["children"] = json!({ "items": children });
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_node_from_raw;

    const NASTY_LINKS: &[(&str, &str)] = &[
        ("plain", "https://example.com/path?q=1#frag"),
        ("Foo", "https://en.wikipedia.org/wiki/Foo_(bar)"),
        ("nested", "a(b(c)d)e"),
        ("spaces", "my notes/first draft.md"),
        ("open", "https://example.com/a(b"),
        ("close", "https://example.com/a)b"),
        ("both", "a b)c(d"),
        ("angles", "https://example.com/?q=<a>&r=b>c"),
        ("leading angle", "<https://example.com>"),
        ("windows", r"C:\Users\foo"),
        ("escapes", r"a\*b\(c\"),
        ("tab", "a\tb"),
        ("carriage return", "a\rb"),
        ("carriage return and space", "a b\rc"),
        ("carriage return and paren", "a(\rb"),
        ("carriage return and leading angle", "<a\rb"),
        ("blank", ""),
        ("padded", " x "),
        ("nbsp before", "\u{a0}x"),
        ("nbsp after", "x\u{a0}"),
        ("[draft] notes", "u"),
        ("a ] b [ c", "u"),
        ("x](y", "u"),
        ("[[wiki]]", "u"),
        (r"back\slash\", "u"),
        (r"\[not\]", "u"),
        ("日本語 ✓", "https://例え.jp/パス (1)"),
    ];

    fn export(node: Node) -> String {
        render_nodes_to_text_with(&[node], &mut |_, _| None, BlockEscaping::Escape)
    }

    fn blocks(body: &str) -> Vec<Node> {
        parse_blocks(body, &mut |_, _| None, 0)
    }

    fn page(title: &str, tags: &[&str]) -> Page {
        Page {
            id: "p1".to_string(),
            title: title.to_string(),
            updated_at: None,
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            content: Vec::new(),
        }
    }

    #[test]
    fn frontmatter_is_written_one_field_a_line() {
        let cases = [
            ("Test Page", r#""Test Page""#),
            (r#"a "quote" \"#, r#""a \"quote\" \\""#),
            ("a\nb", r#""a\nb""#),
            ("x\n---\ny", r#""x\n---\ny""#),
            ("a\rb", r#""a\x0Db""#),
            ("bel\u{7}\u{0}", r#""bel\x07\x00""#),
            ("\u{7f}\u{85}\u{9f}", r#""\x7F\x85\x9F""#),
            ("\u{2028}\u{2029}", r#""\u2028\u2029""#),
            ("\u{feff}\u{fffe}\u{ffff}", r#""\uFEFF\uFFFE\uFFFF""#),
        ];
        for (title, quoted) in cases {
            assert_eq!(
                frontmatter(&page(title, &[title, "b"])),
                format!("---\ntitle: {quoted}\nid: p1\ntags: [{quoted}, \"b\"]\n---\n\n"),
            );
        }
        let mut dated = page("t", &[]);
        dated.updated_at = Timestamp::parse_rfc3339("2024-01-01T00:00:00+02:00");
        assert_eq!(
            frontmatter(&dated),
            "---\ntitle: \"t\"\nid: p1\nupdated_at: 2024-01-01T00:00:00+02:00\n---\n\n"
        );
    }

    #[test]
    fn frontmatter_round_trips_hostile_titles_and_tags() {
        let hostile = [
            "Line1\nLine2",
            "Injected\ntags: [evil]",
            "x\n---\nbody-break",
            "cr\rcrlf\r\n",
            "bell\u{7}\u{0}\u{1b}\u{7f}",
            "\u{85}\u{9f}\u{a0}\u{2028}\u{2029}",
            "\u{feff}\u{fffe}\u{ffff}",
            "key: value # not a comment",
            "[a, b], c",
            "'it''s' \"q\" \\ \\n",
            "\", \"",
            "  padded\t ",
            "",
            "😀 日本",
        ];
        for title in hostile {
            let page = page(title, &hostile);
            let markdown = page_to_markdown(&page, &mut |_, _| None);
            let read = MarkdownPage::parse(&markdown).unwrap().unwrap();
            assert_eq!(
                (read.id, read.title, read.tags),
                (page.id, page.title, page.tags)
            );
        }
    }

    #[test]
    fn a_page_is_read_with_its_body() {
        let content =
            "---\ntitle: \"T\"\nid: p1\nupdated_at: 2024-01-01T00:00:00+02:00\n---\n\nBody\n";
        for content in [
            content.to_string(),
            format!("\u{feff}{content}"),
            content.replace('\n', "\r\n"),
        ] {
            let page = MarkdownPage::parse(&content).unwrap().unwrap();
            assert_eq!((page.id.as_str(), page.title.as_str()), ("p1", "T"));
            assert!(page.tags.is_empty());
            assert_eq!(
                page.updated_at.map(|at| at.to_rfc3339()).as_deref(),
                Some("2024-01-01T00:00:00+02:00")
            );
            assert_eq!(page.body.trim(), "Body");
            assert_eq!(
                page.snippets(&mut |_, _| None),
                [json!({"__type": "textSnippet", "string": "Body"})]
            );
        }
        let unended = MarkdownPage::parse("---\ntitle: \"\"\nid: x\n---")
            .unwrap()
            .unwrap();
        assert_eq!(unended.body, "");
        assert_eq!(MarkdownPage::parse("no frontmatter here"), Ok(None));
        assert_eq!(MarkdownPage::parse(""), Ok(None));
    }

    #[test]
    fn frontmatter_export_does_not_write_is_an_error() {
        let ok = "title: \"t\"\nid: p1";
        let cases = [
            (format!("{ok}\ntitle: \"b\""), 4, "repeated"),
            (format!("{ok}\ntags: \"a\""), 4, "expected a list"),
            (format!("{ok}\ntags: [a, b]"), 4, "double-quoted"),
            (format!("{ok}\ntags: [\"a\""), 4, "closing `]`"),
            (format!("{ok}\ntags:\n  - a"), 4, "`key: value`"),
            (format!("{ok}\nupdated_at: today"), 4, "RFC 3339"),
            (format!("{ok}\naliases: x"), 4, "none of"),
            (format!("{ok}\n# comment"), 4, "`key: value`"),
            (format!("{ok}\n"), 4, "`key: value`"),
            ("title: plain\nid: p1".to_string(), 2, "double-quoted"),
            ("title: \"a\" b\nid: p1".to_string(), 2, "after the title"),
            ("title: \"a\nid: p1".to_string(), 2, "missing"),
            ("title: \"a\\\nid: p1".to_string(), 2, "escapes"),
            (r#"title: "\q""#.to_string(), 2, "escapes"),
            (r#"title: "\x+1""#.to_string(), 2, "escapes"),
            (r#"title: "\xé""#.to_string(), 2, "escapes"),
            (r#"title: "\uD800""#.to_string(), 2, "escapes"),
            ("title: \"t\"\nid:  ".to_string(), 3, "empty"),
            ("title: \"t\"".to_string(), 1, "`id` is missing"),
            ("id: p1".to_string(), 1, "`title` is missing"),
        ];
        for (yaml, line, reason) in cases {
            let error = MarkdownPage::parse(&format!("---\n{yaml}\n---\n")).unwrap_err();
            assert_eq!(error.line, line, "{yaml:?}: {error}");
            assert!(error.reason.contains(reason), "{yaml:?}: {error}");
        }
        let unclosed = MarkdownPage::parse("---\ntitle: \"t\"\nid: p1\n").unwrap_err();
        assert_eq!(
            unclosed.to_string(),
            "line 1: no `---` line closes the frontmatter"
        );
    }

    #[test]
    fn a_link_snippet_survives_export_and_import() {
        for &(text, url) in NASTY_LINKS {
            let markdown = export(Node::Link {
                text: text.to_string(),
                url: url.to_string(),
            });
            let snippets = blocks(&markdown);
            assert!(
                matches!(&snippets[..], [Node::Link { text: t, url: u }] if t == text && u == url),
                "{text:?} {url:?} exported as {markdown:?} imported as {snippets:?}"
            );
        }
    }

    #[test]
    fn gt_example_changes_and_pharo_link_snippets_survive_export_and_import() {
        let example = "{{gtExample:A >> #b | noCode=true}}";
        for (raw, markdown, imported) in [
            (
                json!({"__type": "exampleSnippet", "exampleBehaviorName": "A", "exampleSelector": "b", "noCode": true}),
                format!("{example}\n\n"),
                json!({"__type": "textSnippet", "string": example}),
            ),
            (
                json!({"__type": "changesSnippet", "fileName": "x.ombu"}),
                "{{gtChanges:x.ombu}}\n\n".to_string(),
                json!({"__type": "textSnippet", "string": "{{gtChanges:x.ombu}}"}),
            ),
            (
                json!({"__type": "pharoLinkSnippet", "code": "1 + 2"}),
                "```pharolink\n1 + 2\n```\n\n".to_string(),
                json!({"__type": "pharoLinkSnippet", "code": "1 + 2"}),
            ),
        ] {
            let exported = export(parse_node_from_raw(&raw));
            assert_eq!(exported, markdown, "{raw}");
            let snippets = blocks(&exported);
            let snippets: Vec<_> = snippets.iter().map(snippet_json).collect();
            assert_eq!(snippets, [imported], "{raw}");
        }
    }

    #[test]
    fn a_text_snippet_spelling_a_link_survives_export_and_import() {
        for &(text, url) in NASTY_LINKS {
            let line = export(Node::Link {
                text: text.to_string(),
                url: url.to_string(),
            });
            let line = line.trim_end();
            let markdown = export(Node::Text {
                text: line.to_string(),
            });
            let snippets = blocks(&markdown);
            assert!(
                matches!(&snippets[..], [Node::Text { text: t }] if t == line),
                "{line:?} exported as {markdown:?} imported as {snippets:?}"
            );
        }
    }

    #[test]
    fn a_url_with_a_line_ending_and_whitespace_at_an_edge_comes_back_as_text() {
        for (url, line) in [
            (" a\rb", "[x](< a\rb>)"),
            ("a\rb ", "[x](<a\rb >)"),
            ("\rab", "[x](<\rab>)"),
            ("ab\r", "[x](<ab\r>)"),
            ("a\rb\u{a0}", "[x](<a\rb\u{a0}>)"),
        ] {
            let markdown = export(Node::Link {
                text: "x".to_string(),
                url: url.to_string(),
            });
            let snippets = blocks(&markdown);
            assert!(
                matches!(&snippets[..], [Node::Text { text: t }] if t == line),
                "{url:?} exported as {markdown:?} imported as {snippets:?}"
            );
        }
    }

    #[test]
    fn parse_code_block_no_language() {
        let input = "```\nsome code\n```\n\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 1);
        match &snippets[0] {
            Node::Code { language, code } => {
                assert!(language.is_none());
                assert_eq!(code, "some code");
            }
            other => panic!("expected Code, got {other:?}"),
        }
    }

    #[test]
    fn parse_code_block_with_a_longer_fence() {
        let input = "````python\ndoc = '''\n```\nnested\n```\n'''\n````\n\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 1);
        match &snippets[0] {
            Node::Code { language, code } => {
                assert_eq!(language.as_deref(), Some("python"));
                assert_eq!(code, "doc = '''\n```\nnested\n```\n'''");
            }
            other => panic!("expected Code, got {other:?}"),
        }
    }

    #[test]
    fn closing_fence_may_be_indented_by_up_to_three_spaces() {
        let snippets = blocks("```\ncode\n   ```\n\n");
        assert_eq!(snippets.len(), 1);
        assert!(matches!(&snippets[0], Node::Code { code, .. } if code == "code"));

        // four spaces is an indented code line, not a fence
        let snippets = blocks("```\ncode\n    ```\n```\n\n");
        assert!(matches!(&snippets[0], Node::Code { code, .. } if code == "code\n    ```"));
    }

    #[test]
    fn a_shorter_backtick_run_does_not_close_a_longer_fence() {
        assert!(!closes_fence("```", 4));
        assert!(closes_fence("````", 4));
        assert!(closes_fence("`````", 4));
        assert!(!closes_fence("``` text", 3));
    }

    #[test]
    fn open_fence_rejects_a_backtick_in_the_info_string() {
        assert_eq!(open_fence("```python"), Some((3, "python")));
        assert_eq!(open_fence("````python"), Some((4, "python")));
        assert_eq!(open_fence("``"), None);
        assert_eq!(open_fence("```a`b"), None);
    }

    #[test]
    fn an_unterminated_fence_keeps_the_lines_after_it() {
        let input = "before\n\n```python\ncode line\n\n- ```python\n  item code\n- next\n";
        let snippets = blocks(input);
        let [
            Node::Text { text: before },
            Node::Text { text: fence },
            Node::Text { text: code },
            Node::List { items },
        ] = &snippets[..]
        else {
            panic!("expected three texts and a list, got {snippets:?}");
        };
        assert_eq!([before, fence, code], ["before", "```python", "code line"]);
        assert!(matches!(
            &items[0][..],
            [Node::Text { text: f }, Node::Text { text: c }] if f == "```python" && c == "item code"
        ));
        assert!(matches!(&items[1][..], [Node::Text { text: t }] if t == "next"));

        let snippets = blocks("````a\n```b\nx\n```\n");
        assert!(matches!(
            &snippets[..],
            [Node::Text { text: t }, Node::Code { language: Some(l), code }]
                if t == "````a" && l == "b" && code == "x"
        ));
    }

    #[test]
    fn diff_block_without_change_lines_stays_text() {
        let input = "```diff pharo\njust a note\n```\n\nafter\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 2);
        assert!(matches!(
            &snippets[0],
            Node::Code { language: Some(l), code } if l == "diff pharo" && code == "just a note"
        ));
        assert!(matches!(&snippets[1], Node::Text { text: t } if t == "after"));
        assert_eq!(
            snippet_json(&snippets[0]),
            json!({"__type": "textSnippet", "string": "```diff pharo\njust a note\n```"})
        );
    }

    #[test]
    fn consecutive_lines_become_one_text_snippet() {
        let input = "para line one\npara line two\n\nsecond snippet\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 2);
        assert!(
            matches!(&snippets[0], Node::Text { text: t } if t == "para line one\npara line two")
        );
        assert!(matches!(&snippets[1], Node::Text { text: t } if t == "second snippet"));
    }

    #[test]
    fn consecutive_quote_lines_become_one_snippet() {
        for (input, text) in [
            ("> quoted text\n\n", "> quoted text"),
            ("> first\n>\n> third\n\n", "> first\n\nthird"),
        ] {
            let snippets = blocks(input);
            assert!(
                matches!(&snippets[..], [Node::Text { text: t }] if t == text),
                "{input:?} read as {snippets:?}"
            );
        }
    }

    #[test]
    fn escaped_block_starts_come_back_as_prose() {
        let input = "\\- not a list\n\n\\[[unknown: x]]\n\n\\```rust\n\n\\\\already\n";
        let snippets = blocks(input);
        let texts: Vec<&str> = snippets
            .iter()
            .map(|s| match s {
                Node::Text { text: t } => t.as_str(),
                other => panic!("expected Text, got {other:?}"),
            })
            .collect();
        assert_eq!(
            texts,
            ["- not a list", "[[unknown: x]]", "```rust", "\\already"]
        );
    }

    #[test]
    fn an_escaped_blank_line_stays_inside_the_paragraph() {
        let input = "para one\n\\\npara two\n\nsecond snippet\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 2);
        assert!(matches!(&snippets[0], Node::Text { text: t } if t == "para one\n\npara two"));
        assert!(matches!(&snippets[1], Node::Text { text: t } if t == "second snippet"));
    }

    #[test]
    fn escaped_blank_snippets_stay_separate_snippets() {
        let input = "before\n\n\\\n\n\\  \n\nafter\n";
        let snippets = blocks(input);
        let texts: Vec<&str> = snippets
            .iter()
            .map(|s| match s {
                Node::Text { text: t } => t.as_str(),
                other => panic!("expected Text, got {other:?}"),
            })
            .collect();
        assert_eq!(texts, ["before", "", "  ", "after"]);
    }

    #[test]
    fn a_link_line_inside_a_paragraph_stays_paragraph_text() {
        for text in [
            "intro\n[click](https://example.com)",
            "see [docs](https://example.com) here",
        ] {
            let snippets = blocks(&format!("{text}\n\n"));
            assert!(
                matches!(&snippets[..], [Node::Text { text: t }] if t == text),
                "{text:?} read as {snippets:?}"
            );
        }
    }

    #[test]
    fn parse_list() {
        let input = "- first\n- second\n- third\n\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 1);
        match &snippets[0] {
            Node::List { items } => {
                let texts: Vec<_> = items
                    .iter()
                    .map(|item| match &item[..] {
                        [Node::Text { text: t }] => t.as_str(),
                        other => panic!("expected one Text, got {other:?}"),
                    })
                    .collect();
                assert_eq!(texts, ["first", "second", "third"]);
            }
            other => panic!("expected List, got {other:?}"),
        }
    }

    #[test]
    fn parse_list_continuation() {
        let input = "- first\n  continued\n- second\n\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 1);
        match &snippets[0] {
            Node::List { items } => {
                assert!(
                    matches!(&items[0][..], [Node::Text { text: t }] if t == "first\ncontinued")
                );
                assert!(matches!(&items[1][..], [Node::Text { text: t }] if t == "second"));
            }
            other => panic!("expected List, got {other:?}"),
        }
    }

    #[test]
    fn list_item_blocks_are_read_like_page_blocks() {
        let input = "- intro [two](two.md)\n  \n  ```python\n  \\d [x](two.md)\n  ```\n- [two](two.md)\n- \\[two](two.md)\n\n";
        let snippets = parse_blocks(
            input,
            &mut |_, target| (target == "two.md").then(|| "page:id-two".to_string()),
            0,
        );
        let [Node::List { items }] = &snippets[..] else {
            panic!("expected one List, got {snippets:?}");
        };
        assert!(matches!(
            &items[0][..],
            [Node::Text { text: t }, Node::Code { language: Some(l), code }]
                if t == "intro [two](page:id-two)" && l == "python" && code == "\\d [x](two.md)"
        ));
        assert!(matches!(
            &items[1][..],
            [Node::Link { text, url }] if text == "two" && url == "page:id-two"
        ));
        assert!(matches!(&items[2][..], [Node::Text { text: t }] if t == "[two](page:id-two)"));
    }

    #[test]
    fn list_nesting_past_the_depth_limit_is_read_back_as_text() {
        let lists_in_items = format!("{}x\n", "- ".repeat(100_000));
        let lists_under_text: String = (0..100)
            .map(|level| format!("{}- level {level}\n", "  ".repeat(level)))
            .collect();
        // the list at depth MAX_LIST_DEPTH keeps the rest of its item as text.
        let snippets = blocks(&lists_in_items);
        let mut level = &snippets[..];
        for _ in 0..MAX_LIST_DEPTH {
            let [Node::List { items }] = level else {
                panic!("expected one nested list, got {level:?}");
            };
            level = &items[0][..];
        }
        let rest = format!("{}x", "- ".repeat(100_000 - MAX_LIST_DEPTH - 1));
        assert!(
            matches!(level, [Node::List { items }] if matches!(&items[0][..], [Node::Text { text: t }] if *t == rest))
        );
        for input in [lists_in_items, lists_under_text] {
            let snippets = blocks(&input);
            let bytes = serde_json::to_vec(&json!({"children": {"items": snippets.iter().map(snippet_json).collect::<Vec<_>>()}})).unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes).expect("page reads back");
        }
    }

    #[test]
    fn an_indented_list_inside_an_item_is_a_nested_list() {
        let snippets = blocks("- outer\n  - inner\n- next\n");
        let [Node::List { items }] = &snippets[..] else {
            panic!("expected one List, got {snippets:?}");
        };
        let [Node::Text { text: outer }, Node::List { items: inner }] = &items[0][..] else {
            panic!("expected text and a nested list, got {:?}", items[0]);
        };
        assert_eq!(outer, "outer");
        assert_eq!(inner.len(), 1);
        assert!(matches!(&inner[0][..], [Node::Text { text: t }] if t == "inner"));
        assert!(matches!(&items[1][..], [Node::Text { text: t }] if t == "next"));
    }

    #[test]
    fn parse_rewrite_block() {
        let input = "```diff pharo\n# scope: MyClass\n# method_pattern: true\n-oldMethod\n+newMethod\n```\n\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 1);
        match &snippets[0] {
            Node::Rewrite {
                search,
                replace,
                scope,
                is_method_pattern,
                ..
            } => {
                assert_eq!(search, "oldMethod");
                assert_eq!(replace, "newMethod");
                assert_eq!(scope.as_deref(), Some("MyClass"));
                assert_eq!(*is_method_pattern, Some(true));
                assert_eq!(
                    snippet_json(&snippets[0]),
                    json!({
                        "__type": "pharoRewrite",
                        "search": "oldMethod",
                        "replace": "newMethod",
                        "scope": "MyClass",
                        "isMethodPattern": true,
                    })
                );
            }
            other => panic!("expected Rewrite, got {other:?}"),
        }
    }

    #[test]
    fn list_item_json_nests_later_blocks_under_the_first() {
        let item = list_item_json(&[
            Node::Text {
                text: "intro".to_string(),
            },
            Node::Code {
                language: Some("python".to_string()),
                code: "x".to_string(),
            },
            Node::Unknown {
                raw: Value::Null,
                typ: "wardleyMap".to_string(),
            },
        ]);
        assert_eq!(
            item,
            json!({
                "__type": "textSnippet",
                "string": "intro",
                "children": { "items": [
                    { "__type": "pythonSnippet", "code": "x" },
                    { "__type": "wardleyMap" },
                ] }
            })
        );
    }

    #[test]
    fn list_item_json_holds_blocks_after_a_leading_list_in_an_empty_text() {
        let nested = Node::List {
            items: vec![vec![Node::Text {
                text: "a".to_string(),
            }]],
        };
        let item = list_item_json(&[
            nested.clone(),
            Node::Text {
                text: "after".to_string(),
            },
        ]);
        assert_eq!(
            item,
            json!({
                "__type": "textSnippet",
                "string": "",
                "children": { "items": [snippet_json(&nested), { "__type": "textSnippet", "string": "after" }] }
            })
        );
        assert_eq!(
            list_item_json(std::slice::from_ref(&nested)),
            snippet_json(&nested)
        );
        assert_eq!(
            list_item_json(&[]),
            json!({ "__type": "textSnippet", "string": "" })
        );
    }

    #[test]
    fn parse_unknown_marker() {
        let input = "[[unknown: wardleyMap]]\n\n";
        let snippets = blocks(input);
        assert_eq!(snippets.len(), 1);
        match &snippets[0] {
            Node::Unknown { typ, .. } => assert_eq!(typ, "wardleyMap"),
            other => panic!("expected Unknown, got {other:?}"),
        }
    }

    #[test]
    fn each_block_becomes_its_snippet() {
        let body = "[l](u)\n\n```python\nx\n```\n\n```bash\ny\n```\n\n- a\n- b\n";
        let snippets = blocks(body).iter().map(snippet_json).collect::<Vec<_>>();
        assert_eq!(
            snippets,
            [
                json!({"__type": "linkSnippet", "string": "l", "url": "u"}),
                json!({"__type": "pythonSnippet", "code": "x"}),
                json!({"__type": "textSnippet", "string": "```bash\ny\n```"}),
                json!({"__type": "listSnippet", "children": {"items": [
                    {"__type": "textSnippet", "string": "a"},
                    {"__type": "textSnippet", "string": "b"},
                ]}}),
            ]
        );
        assert_eq!(
            [
                snippet_json(&Node::Heading {
                    level: 2,
                    text: "h".into()
                }),
                snippet_json(&Node::Quote { text: "q".into() }),
            ],
            [
                json!({"__type": "textSnippet", "string": "## h"}),
                json!({"__type": "textSnippet", "string": "> q"}),
            ]
        );
    }
}
