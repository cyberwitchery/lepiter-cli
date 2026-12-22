//! The inline grammar of a text snippet: links, code, `{{…}}` annotations,
//! backslash escapes and emphasis markers.
//!
//! [`tokenize_inline`] is the only walk over inline text. The link index, the
//! export and import link rewriters, and the tui's reader all read its tokens,
//! so they agree on what a link is.

use std::ops::Range;

/// Which inline-link syntax produced an [`InlineLink`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// `[[target]]`
    Wiki,
    /// `[label](target)`
    Markdown,
}

/// A single inline link located within a text run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineLink<'a> {
    pub kind: LinkKind,
    /// The display label. For [`LinkKind::Markdown`] this is the raw slice
    /// between `[` and its matching `]`; for [`LinkKind::Wiki`] it equals
    /// `target`.
    pub label: &'a str,
    /// The link target, exactly as written between `<` and `>` when it is
    /// bracketed and trimmed of surrounding whitespace otherwise. Never blank.
    pub target: &'a str,
    /// what the link names: for [`LinkKind::Wiki`] the text between the brackets
    /// as written, untrimmed; `target` otherwise.
    pub name: &'a str,
    /// Byte range of the whole construct within the source text.
    pub range: Range<usize>,
}

/// What an [`InlineToken`] is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineKind<'a> {
    /// Text that is none of the below.
    Text,
    /// A backslash and the ASCII punctuation it makes literal.
    Escape,
    /// `{{…}}`, up to the first `}}`.
    Annotation,
    /// A code span or code block, with the range of the code between its
    /// backticks (see [`code_span_at`] and [`code_block_at`]).
    Code(Range<usize>),
    /// `[[wikilink]]`, `[label](target)` or, as an image, `![label](target)`.
    /// An image's token starts at its `!`, which [`InlineLink::range`] leaves out.
    Link {
        /// The link itself.
        link: InlineLink<'a>,
        /// Whether a `!` makes it an image.
        image: bool,
    },
    /// A run of asterisks. Whether it opens or closes emphasis depends on the
    /// runs around it, which is left to the caller.
    Asterisks,
}

/// One piece of inline text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineToken<'a> {
    /// What it is.
    pub kind: InlineKind<'a>,
    /// Its byte range in the source text.
    pub range: Range<usize>,
}

/// Splits `text` into its inline tokens, in order and without gaps.
///
/// The token that starts first wins, as in GT's own scanner: a link inside a
/// `{{…}}` is annotation text, a `{{…}}` inside a link's label or target is
/// part of the link, and code holds neither. [`scan_inline_links`] says what a
/// link is.
pub fn tokenize_inline(text: &str) -> InlineTokens<'_> {
    InlineTokens {
        text,
        i: 0,
        peeked: None,
        delimiters: None,
        annotations: true,
    }
}

/// Iterator returned by [`tokenize_inline`].
pub struct InlineTokens<'a> {
    text: &'a str,
    i: usize,
    /// the token that ended a run of text
    peeked: Option<InlineToken<'a>>,
    delimiters: Option<Delimiters<'a>>,
    /// whether a `}}` may still follow
    annotations: bool,
}

impl<'a> InlineTokens<'a> {
    /// the token other than text starting at byte `i`, if there is one.
    fn token_at(&mut self, i: usize) -> Option<InlineToken<'a>> {
        let (text, bytes) = (self.text, self.text.as_bytes());
        let (kind, end) = match bytes[i] {
            b'\\' if bytes.get(i + 1).is_some_and(u8::is_ascii_punctuation) => {
                (InlineKind::Escape, i + 2)
            }
            b'*' => {
                let run = bytes[i..].iter().take_while(|&&b| b == b'*').count();
                (InlineKind::Asterisks, i + run)
            }
            b'{' if self.annotations && bytes[i..].starts_with(b"{{") => {
                let Some(len) = text[i + 2..].find("}}") else {
                    self.annotations = false;
                    return None;
                };
                (InlineKind::Annotation, i + len + 4)
            }
            b'`' => {
                let (code, end) = code_at(text, i)?;
                (InlineKind::Code(code), end)
            }
            b'[' => {
                let link = self.link_at(i)?;
                let end = link.range.end;
                (InlineKind::Link { link, image: false }, end)
            }
            b'!' if bytes.get(i + 1) == Some(&b'[') => {
                let link = self.link_at(i + 1)?;
                if link.kind != LinkKind::Markdown {
                    return None;
                }
                let end = link.range.end;
                (InlineKind::Link { link, image: true }, end)
            }
            _ => return None,
        };
        Some(InlineToken {
            kind,
            range: i..end,
        })
    }

    fn link_at(&mut self, i: usize) -> Option<InlineLink<'a>> {
        let text = self.text;
        self.delimiters
            .get_or_insert_with(|| Delimiters::new(text))
            .link_at(i, text.len(), false, true)
    }
}

impl<'a> Iterator for InlineTokens<'a> {
    type Item = InlineToken<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(token) = self.peeked.take() {
            return Some(token);
        }
        let bytes = self.text.as_bytes();
        let start = self.i;
        while self.i < bytes.len() {
            let at = self.i;
            if let Some(token) = self.token_at(at) {
                self.i = token.range.end;
                if at == start {
                    return Some(token);
                }
                self.peeked = Some(token);
                return Some(InlineToken {
                    kind: InlineKind::Text,
                    range: start..at,
                });
            }
            // a backtick run that opens nothing is text as a whole
            self.i += backtick_run(bytes, at).max(1);
        }
        (start < bytes.len()).then_some(InlineToken {
            kind: InlineKind::Text,
            range: start..bytes.len(),
        })
    }
}

/// Walks `text` and yields each `[[wikilink]]` / `[label](target)` it contains,
/// in source order.
///
/// Links whose target is empty (or whitespace-only) are skipped, and `[[wiki]]`
/// is matched before `[label](target)` at each position. All delimiters are
/// ASCII, so multi-byte UTF-8 content in labels and targets is handled
/// correctly.
///
/// A `[label](target)` label may contain brackets and its target parentheses,
/// as long as each balances; an unbalanced `[` or `(` yields no link at that
/// position. A label may nest an image, and the outer target is the one
/// reported; a label nesting a link of its own is not a label at all, so the
/// nested link is reported instead — a link inside an image's alt text is part
/// of the image, so it does not count.
///
/// A `<target>` may hold spaces and any parentheses, but no line break or
/// unescaped `<` or `>`; a target opening with `<` that does not close so is no link.
///
/// A `[`, `]`, `(`, `)`, `<` or `>` preceded by an odd number of backslashes is
/// literal text and delimits nothing. Labels and targets are reported as raw
/// slices, so an escape inside one is still spelled with its backslash.
///
/// No link starts inside an inline code span, a code block (see
/// [`code_span_at`] and [`code_block_at`]) or a `{{…}}` annotation; a backtick or
/// brace preceded by an odd number of backslashes opens none of them.
pub fn scan_inline_links(text: &str) -> InlineLinks<'_> {
    InlineLinks {
        tokens: tokenize_inline(text),
    }
}

/// The one `[label](target)` link that is all of the trimmed `line`, blank target allowed.
pub(crate) fn whole_line_link(line: &str) -> Option<InlineLink<'_>> {
    let line = line.trim();
    if !line.starts_with('[') {
        return None;
    }
    let link = Delimiters::new(line).link_at(0, line.len(), true, true)?;
    (link.kind == LinkKind::Markdown && link.range == (0..line.len())).then_some(link)
}

/// Iterator returned by [`scan_inline_links`].
pub struct InlineLinks<'a> {
    tokens: InlineTokens<'a>,
}

impl<'a> Iterator for InlineLinks<'a> {
    type Item = InlineLink<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.tokens.find_map(|token| match token.kind {
            InlineKind::Link { link, .. } => Some(link),
            _ => None,
        })
    }
}

/// Where each delimiter of one text closes, so a link is found without re-scanning.
struct Delimiters<'a> {
    text: &'a str,
    escaped: Vec<bool>,
    /// the closing `]` or `)` of each unescaped `[` or `(`, or the text's length
    partner: Vec<usize>,
    /// the first unescaped `]]` at or after each byte, or the text's length
    wiki_close: Vec<usize>,
    /// the first `}}` at or after each byte, or the text's length
    annotation_close: Vec<usize>,
    /// the first line break, unescaped `<` or unescaped `>` at or after each byte, or the text's length
    angle_stop: Vec<usize>,
    /// the first non-whitespace char at or after each char boundary, or the text's length
    non_space: Vec<usize>,
}

impl<'a> Delimiters<'a> {
    fn new(text: &'a str) -> Self {
        let bytes = text.as_bytes();
        let n = bytes.len();
        let mut escaped = vec![false; n];
        let mut partner = vec![n; n];
        let (mut brackets, mut parens) = (Vec::new(), Vec::new());
        let mut backslashes = 0usize;
        for (i, &byte) in bytes.iter().enumerate() {
            escaped[i] = backslashes % 2 == 1;
            backslashes = if byte == b'\\' { backslashes + 1 } else { 0 };
            match byte {
                _ if escaped[i] => {}
                b'[' => brackets.push(i),
                b'(' => parens.push(i),
                b']' => {
                    if let Some(open) = brackets.pop() {
                        partner[open] = i;
                    }
                }
                b')' => {
                    if let Some(open) = parens.pop() {
                        partner[open] = i;
                    }
                }
                _ => {}
            }
        }
        let mut wiki_close = vec![n; n + 1];
        let mut annotation_close = vec![n; n + 1];
        let mut angle_stop = vec![n; n + 1];
        for i in (0..n).rev() {
            let live = !escaped[i];
            wiki_close[i] = if live && bytes[i] == b']' && bytes.get(i + 1) == Some(&b']') {
                i
            } else {
                wiki_close[i + 1]
            };
            annotation_close[i] = if bytes[i..].starts_with(b"}}") {
                i
            } else {
                annotation_close[i + 1]
            };
            angle_stop[i] = match bytes[i] {
                b'\n' | b'\r' => i,
                b'<' | b'>' if live => i,
                _ => angle_stop[i + 1],
            };
        }
        let mut non_space = vec![n; n + 1];
        for (i, c) in text.char_indices().rev() {
            non_space[i] = if c.is_whitespace() {
                non_space[i + c.len_utf8()]
            } else {
                i
            };
        }
        Self {
            text,
            escaped,
            partner,
            wiki_close,
            annotation_close,
            angle_stop,
            non_space,
        }
    }

    /// The link starting at byte `i` that ends by byte `hi`, `[[wiki]]` before `[label](target)`.
    fn link_at(
        &self,
        i: usize,
        hi: usize,
        keep_blank: bool,
        guard_nesting: bool,
    ) -> Option<InlineLink<'a>> {
        let (text, bytes) = (self.text, self.text.as_bytes());
        if bytes[i] != b'[' || self.escaped[i] {
            return None;
        }
        if i + 1 < hi && bytes[i + 1] == b'[' {
            let end = self.wiki_close[i + 2];
            if end + 1 < hi && self.non_space[i + 2] < end {
                let name = &text[i + 2..end];
                let target = name.trim();
                return Some(InlineLink {
                    kind: LinkKind::Wiki,
                    label: target,
                    target,
                    name,
                    range: i..end + 2,
                });
            }
        }
        let label_end = self.partner[i];
        if label_end + 1 >= hi || bytes[label_end + 1] != b'(' {
            return None;
        }
        let (target, blank, target_end) = self.destination(label_end + 2, hi)?;
        if (blank && !keep_blank) || (guard_nesting && self.nests_a_link(i + 1..label_end)) {
            return None;
        }
        Some(InlineLink {
            kind: LinkKind::Markdown,
            label: &text[i + 1..label_end],
            target,
            name: target,
            range: i..target_end + 1,
        })
    }

    /// The target of the link whose `(` precedes `start`, whether it is blank, and its closing `)` before `hi`.
    fn destination(&self, start: usize, hi: usize) -> Option<(&'a str, bool, usize)> {
        let (text, bytes) = (self.text, self.text.as_bytes());
        let open = self.non_space[start];
        if open >= hi || bytes[open] != b'<' {
            let end = self.partner[start - 1];
            return (end < hi).then(|| (text[start..end].trim(), open >= end, end));
        }
        let close = self.angle_stop[open + 1];
        if close >= hi || bytes[close] != b'>' {
            return None;
        }
        let end = self.non_space[close + 1];
        (end < hi && bytes[end] == b')').then(|| {
            (
                &text[open + 1..close],
                self.non_space[open + 1] >= close,
                end,
            )
        })
    }

    /// Reports whether `label` holds a link other than an image, reading its outermost links only.
    fn nests_a_link(&self, label: Range<usize>) -> bool {
        let bytes = self.text.as_bytes();
        let mut i = label.start;
        while i < label.end {
            if let Some(next) = past_backtick_run(&self.text[..label.end], i) {
                i = next;
                continue;
            }
            if bytes[i..label.end].starts_with(b"{{") && !self.escaped[i] {
                let close = self.annotation_close[i + 2];
                if close + 2 <= label.end {
                    i = close + 2;
                    continue;
                }
            }
            match self.link_at(i, label.end, false, false) {
                Some(link)
                    if link.kind == LinkKind::Markdown
                        && i > label.start
                        && bytes[i - 1] == b'!'
                        && !self.escaped[i - 1] =>
                {
                    i = link.range.end;
                }
                Some(_) => return true,
                None => i += 1,
            }
        }
        false
    }
}

/// the byte range of the inline code span whose backtick run starts at byte
/// `start`, if it closes: a run of n backticks closes at the next run of exactly n
/// on the same line.
pub fn code_span_at(text: &str, start: usize) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let run = backtick_run(bytes, start);
    let mut i = start + run;
    while run > 0 && i < bytes.len() && !matches!(bytes[i], b'\n' | b'\r') {
        let len = backtick_run(bytes, i);
        if len == run {
            return Some(start..i + len);
        }
        i += len.max(1);
    }
    None
}

/// the byte range of the code block whose ` ``` ` opens at byte `start`: through
/// the next ` ``` ` anywhere after it, or to the end of `text` when none follows.
/// a ` ``` ` followed by text and then ` `` ` on the same line opens inline code
/// instead.
pub fn code_block_at(text: &str, start: usize) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let opens = bytes[start..].starts_with(b"```")
        && match bytes.get(start + 3) {
            None | Some(b'`' | b'\n' | b'\r') => true,
            Some(_) => !bytes[start + 4..]
                .windows(2)
                .take_while(|pair| !matches!(pair[0], b'\n' | b'\r'))
                .any(|pair| pair == b"``"),
        };
    if !opens {
        return None;
    }
    let body = start + 3;
    let end = text[body..]
        .find("```")
        .map_or(text.len(), |at| body + at + 3);
    Some(start..end)
}

/// the code whose backticks open at byte `start`: the range between them, and
/// where the closing ones end.
fn code_at(text: &str, start: usize) -> Option<(Range<usize>, usize)> {
    if let Some(block) = code_block_at(text, start) {
        let body = start + 3..block.end;
        let closed = text[body.clone()].ends_with("```");
        let code_end = if closed { block.end - 3 } else { block.end };
        return Some((body.start..code_end, block.end));
    }
    let span = code_span_at(text, start)?;
    let run = backtick_run(text.as_bytes(), start);
    Some((start + run..span.end - run, span.end))
}

/// where a walk resumes from an unescaped backtick run at byte `i`: past its
/// code block or code span, or past the run when it opens neither.
pub fn past_backtick_run(text: &str, i: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    (bytes.get(i) == Some(&b'`') && !is_escaped(bytes, i)).then(|| {
        code_block_at(text, i)
            .or_else(|| code_span_at(text, i))
            .map_or_else(|| i + backtick_run(bytes, i), |code| code.end)
    })
}

fn backtick_run(bytes: &[u8], start: usize) -> usize {
    bytes[start..].iter().take_while(|&&b| b == b'`').count()
}

/// Rewrites the inline links in `text`, leaving everything else byte-for-byte
/// intact.
///
/// For each link, `rewrite(kind, name)` may return `Some(new_target)` to
/// replace it — rendered as `[label](new_target)`, where wiki links use their
/// target as the label — or `None` to leave the original span verbatim
/// (preserving any internal whitespace). `name` is [`InlineLink::name`].
pub fn rewrite_inline_links(
    text: &str,
    mut rewrite: impl FnMut(LinkKind, &str) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for link in scan_inline_links(text) {
        out.push_str(&text[cursor..link.range.start]);
        match rewrite(link.kind, link.name) {
            Some(new_target) => push_link(&mut out, link.label, &new_target),
            None => out.push_str(&text[link.range.clone()]),
        }
        cursor = link.range.end;
    }
    out.push_str(&text[cursor..]);
    out
}

/// Writes `[label](target)`, bracketing or escaping a target that would not read back bare.
pub(crate) fn push_link(out: &mut String, label: &str, target: &str) {
    out.push('[');
    out.push_str(label);
    out.push_str("](");
    if needs_angle_brackets(target) {
        out.push('<');
        push_escaped(out, target, |_, c| matches!(c, '<' | '>'));
        out.push('>');
    } else if target.contains(['\r', '\n']) {
        let balanced = parens_balance(target.as_bytes());
        push_escaped(out, target, |i, c| {
            (i == 0 && c == '<') || (!balanced && matches!(c, '(' | ')'))
        });
    } else {
        out.push_str(target);
    }
    out.push(')');
}

/// Pushes `text`, backslash-escaping each unescaped char at `i` for which `special(i, c)` holds.
fn push_escaped(out: &mut String, text: &str, special: impl Fn(usize, char) -> bool) {
    let bytes = text.as_bytes();
    for (i, c) in text.char_indices() {
        if special(i, c) && !is_escaped(bytes, i) {
            out.push('\\');
        }
        out.push(c);
    }
}

fn needs_angle_brackets(target: &str) -> bool {
    target.starts_with(char::is_whitespace)
        || target.ends_with(char::is_whitespace)
        // `<…>` can't hold a line ending
        || (!target.contains(['\r', '\n'])
            && (target.starts_with('<')
                || target.contains(|c: char| c == ' ' || c.is_ascii_control())
                || !parens_balance(target.as_bytes())))
}

fn parens_balance(bytes: &[u8]) -> bool {
    let mut depth = 0usize;
    for (i, &byte) in bytes.iter().enumerate() {
        if !matches!(byte, b'(' | b')') || is_escaped(bytes, i) {
            continue;
        }
        match byte {
            b'(' => depth += 1,
            _ if depth == 0 => return false,
            _ => depth -= 1,
        }
    }
    depth == 0
}

/// Backslash-escapes each of `special`, and each backslash that would escape what follows it.
pub(crate) fn escape(text: &str, special: &[char]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let escapes_next = c == '\\' && chars.peek().is_none_or(char::is_ascii_punctuation);
        if escapes_next || special.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Drops each backslash that escapes ASCII punctuation.
pub fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(&next) if c == '\\' && next.is_ascii_punctuation() => {
                out.push(next);
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// Whether the byte at `at` is preceded by an odd number of backslashes.
pub(crate) fn is_escaped(bytes: &[u8], at: usize) -> bool {
    bytes[..at]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// each token of `text` as a tag and its source.
    fn tokens(text: &str) -> Vec<(&'static str, &str)> {
        tokenize_inline(text)
            .map(|token| {
                let tag = match token.kind {
                    InlineKind::Text => "text",
                    InlineKind::Escape => "escape",
                    InlineKind::Annotation => "annotation",
                    InlineKind::Code(_) => "code",
                    InlineKind::Link { image: true, .. } => "image",
                    InlineKind::Link { .. } => "link",
                    InlineKind::Asterisks => "asterisks",
                };
                (tag, &text[token.range])
            })
            .collect()
    }

    #[test]
    fn the_token_that_starts_first_wins() {
        let cases: &[(&str, &[(&str, &str)])] = &[
            (
                "x {{gtPage:T [[Page B]] }} y",
                &[
                    ("text", "x "),
                    ("annotation", "{{gtPage:T [[Page B]] }}"),
                    ("text", " y"),
                ],
            ),
            ("`{{gtPage:Page B}}`", &[("code", "`{{gtPage:Page B}}`")]),
            ("[{{a}}](b)", &[("link", "[{{a}}](b)")]),
            (
                "{{a `b}} c`",
                &[("annotation", "{{a `b}}"), ("text", " c`")],
            ),
            (
                r"\{{a}} \`b\`",
                &[
                    ("escape", r"\{"),
                    ("text", "{a}} "),
                    ("escape", r"\`"),
                    ("text", "b"),
                    ("escape", r"\`"),
                ],
            ),
            (
                "**é** ![i](j)",
                &[
                    ("asterisks", "**"),
                    ("text", "é"),
                    ("asterisks", "**"),
                    ("text", " "),
                    ("image", "![i](j)"),
                ],
            ),
            ("![[w]]", &[("text", "!"), ("link", "[[w]]")]),
            ("{{ [[a]]", &[("text", "{{ "), ("link", "[[a]]")]),
            ("``` a", &[("code", "``` a")]),
            ("", &[]),
        ];
        for (text, expected) in cases {
            assert_eq!(&tokens(text), expected, "{text:?}");
        }
    }

    #[test]
    fn tokens_cover_the_text_without_gaps() {
        let pieces = [
            "a", "é", "*", "`", "``", "[", "]", "(b)", "{{", "}}", "\\", "!", "\n",
        ];
        for n in 0..pieces.len().pow(4) {
            let text = (0..4)
                .map(|digit| pieces[n / pieces.len().pow(digit) % pieces.len()])
                .collect::<String>();
            let sources = tokens(&text);
            let joined = sources
                .iter()
                .map(|(_, source)| *source)
                .collect::<String>();
            assert_eq!(joined, text);
            assert!(
                sources.iter().all(|(_, source)| !source.is_empty()),
                "{text:?}"
            );
        }
    }

    fn scan(text: &str) -> Vec<InlineLink<'_>> {
        scan_inline_links(text).collect()
    }

    #[test]
    fn scans_wiki_kind_label_target_range() {
        let links = scan("see [[My Page]] here");
        assert_eq!(links.len(), 1);
        let link = &links[0];
        assert_eq!(link.kind, LinkKind::Wiki);
        assert_eq!(link.label, "My Page");
        assert_eq!(link.target, "My Page");
        // "see " is 4 bytes; "[[My Page]]" is 11 bytes
        assert_eq!(link.range, 4..15);
        assert_eq!(&"see [[My Page]] here"[link.range.clone()], "[[My Page]]");
    }

    #[test]
    fn scans_markdown_kind_label_target_range() {
        let links = scan("a [label](page:abc) b");
        assert_eq!(links.len(), 1);
        let link = &links[0];
        assert_eq!(link.kind, LinkKind::Markdown);
        assert_eq!(link.label, "label");
        assert_eq!(link.target, "page:abc");
        assert_eq!(link.range, 2..19);
        assert_eq!(
            &"a [label](page:abc) b"[link.range.clone()],
            "[label](page:abc)"
        );
    }

    #[test]
    fn an_escaped_bracket_opens_no_link() {
        assert!(scan(r"\[not a link](x)").is_empty());
        assert!(scan(r"\[\[not a wiki]]").is_empty());
        assert!(scan(r"\[[not a wiki]]").is_empty());
        assert!(scan(r"\!\[a](b)").is_empty());
    }

    #[test]
    fn an_escaped_delimiter_does_not_close_a_link() {
        let links = scan(r"[a\](b)](c)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, r"a\](b)");
        assert_eq!(links[0].target, "c");

        let links = scan(r"[a](b\)c)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, r"b\)c");

        let links = scan(r"[a](b\(c\)d)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, r"b\(c\)d");
    }

    #[test]
    fn an_escaped_close_does_not_end_a_wiki_link() {
        let links = scan(r"[[a\]]b]]");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].kind, LinkKind::Wiki);
        assert_eq!(links[0].target, r"a\]]b");
    }

    #[test]
    fn a_doubled_backslash_leaves_the_delimiter_live() {
        let links = scan(r"\\[a](b)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "b");
        assert_eq!(links[0].range, 2..8);

        let links = scan(r"[a](b\\)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, r"b\\");
    }

    #[test]
    fn an_escaped_bang_leaves_a_nested_link_nesting() {
        let links = scan(r"[\![a](b)](c)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "b");

        let links = scan(r"[![a](b)](c)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "c");
    }

    #[test]
    fn a_backslash_before_ordinary_text_delimits_nothing() {
        let links = scan(r"C:\Users\foo [a](b)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "b");

        let links = scan("[a](b) tail\\");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "b");
    }

    #[test]
    fn rewriting_leaves_an_escaped_link_verbatim() {
        let out = rewrite_inline_links(r"\[a](b) and [c](d)", |_, target| {
            Some(format!("{target}!"))
        });
        assert_eq!(out, r"\[a](b) and [c](d!)");
    }

    #[test]
    fn scans_mixed_in_source_order() {
        let links = scan("see [[wiki]] and [md](target) done");
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].kind, LinkKind::Wiki);
        assert_eq!(links[0].target, "wiki");
        assert_eq!(links[1].kind, LinkKind::Markdown);
        assert_eq!(links[1].label, "md");
        assert_eq!(links[1].target, "target");
    }

    #[test]
    fn target_is_trimmed_but_range_covers_whitespace() {
        let links = scan("[label](  url  )");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "url");
        assert_eq!(links[0].range, 0..16);
    }

    #[test]
    fn empty_targets_are_skipped() {
        assert!(scan("[]()").is_empty());
        assert!(scan("[[]]").is_empty());
        assert!(scan("[label](   )").is_empty());
        assert!(scan("[[   ]]").is_empty());
    }

    #[test]
    fn wiki_takes_precedence_over_markdown() {
        // the `[[…]]` body itself contains `](`
        let links = scan("[[x](y)]]");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].kind, LinkKind::Wiki);
        assert_eq!(links[0].target, "x](y)");
    }

    #[test]
    fn unclosed_wiki_falls_through_to_markdown() {
        let links = scan("[[text](url)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].kind, LinkKind::Markdown);
        assert_eq!(links[0].label, "text");
        assert_eq!(links[0].target, "url");
        assert_eq!(links[0].range, 1..12);
    }

    #[test]
    fn markdown_label_keeps_balanced_brackets() {
        let text = "[a [b] c](t)";
        let links = scan(text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "a [b] c");
        assert_eq!(links[0].target, "t");
        assert_eq!(links[0].range, 0..text.len());
    }

    #[test]
    fn markdown_label_keeps_nested_brackets() {
        let text = "[a [b [c] d] e](t)";
        let links = scan(text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "a [b [c] d] e");
        assert_eq!(links[0].target, "t");
        assert_eq!(links[0].range, 0..text.len());
    }

    #[test]
    fn a_construct_in_a_label_ends_inside_it() {
        for (text, targets) in [
            ("[ [ ](x)", vec!["x"]),
            ("[a[[x]y]](z)", vec!["z"]),
            ("[x `y [a](b)](c) `", vec![]),
        ] {
            let found: Vec<_> = scan(text).iter().map(|link| link.target).collect();
            assert_eq!(found, targets, "{text:?}");
        }
    }

    #[test]
    fn linked_image_yields_the_outer_target() {
        let text = "[![img](a.png)](target)";
        let links = scan(text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].kind, LinkKind::Markdown);
        assert_eq!(links[0].label, "![img](a.png)");
        assert_eq!(links[0].target, "target");
        assert_eq!(links[0].range, 0..text.len());
    }

    #[test]
    fn unbalanced_open_bracket_yields_no_link() {
        assert!(scan("[a [b] c(t)").is_empty());
        assert!(scan("[a [b(t)").is_empty());
    }

    #[test]
    fn unbalanced_close_bracket_yields_no_link() {
        assert!(scan("[a]](t)").is_empty());
        assert!(scan("a] b](t)").is_empty());
    }

    #[test]
    fn unbalanced_label_does_not_swallow_a_later_link() {
        let links = scan("[a [unclosed and [b](ok)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "b");
        assert_eq!(links[0].target, "ok");
    }

    #[test]
    fn bracket_label_link_beside_a_plain_one() {
        let links = scan("[a [b] c](t) and [d](e)");
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].label, "a [b] c");
        assert_eq!(links[0].target, "t");
        assert_eq!(links[1].label, "d");
        assert_eq!(links[1].target, "e");
    }

    #[test]
    fn wiki_nested_in_a_label_still_wins() {
        let links = scan("[label [[wiki]] more](t)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].kind, LinkKind::Wiki);
        assert_eq!(links[0].target, "wiki");
    }

    #[test]
    fn markdown_link_nested_in_a_label_wins_over_the_outer() {
        let links = scan("[a [b](ok) c](t)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "b");
        assert_eq!(links[0].target, "ok");
    }

    #[test]
    fn a_link_in_an_images_alt_text_leaves_the_outer_target() {
        let text = "[![[x](y)](z)](t)";
        let links = scan(text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "![[x](y)](z)");
        assert_eq!(links[0].target, "t");
        assert_eq!(links[0].range, 0..text.len());
    }

    #[test]
    fn deeply_nested_links_do_not_blow_up_the_scan() {
        for innermost in ["![a](p)", "[x](y)"] {
            let mut text = innermost.to_string();
            for _ in 0..24 {
                text = format!("[{text}](t)");
            }
            let started = std::time::Instant::now();
            let links = scan(&text);
            let elapsed = started.elapsed();
            assert_eq!(links.len(), 1);
            assert!(
                elapsed < std::time::Duration::from_secs(2),
                "scanning {} bytes of nesting took {elapsed:?}",
                text.len()
            );
        }
    }

    #[test]
    fn rewrite_a_linked_image_touches_only_the_outer_target() {
        let mut seen = Vec::new();
        let out = rewrite_inline_links("see [![img](a.png)](page:abc) here", |_, target| {
            seen.push(target.to_string());
            Some(format!("{target}.md"))
        });
        assert_eq!(seen, vec!["page:abc"]);
        assert_eq!(out, "see [![img](a.png)](page:abc.md) here");
    }

    #[test]
    fn rewrite_none_leaves_a_bracket_label_verbatim() {
        let text = "[a [b] c](  t  ) and [![img](a.png)](u)";
        assert_eq!(rewrite_inline_links(text, |_, _| None), text);
    }

    #[test]
    fn markdown_target_keeps_balanced_parens() {
        let text = "see [Ruby](https://en.wikipedia.org/wiki/Ruby_(programming_language)) here";
        let links = scan(text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "Ruby");
        assert_eq!(
            links[0].target,
            "https://en.wikipedia.org/wiki/Ruby_(programming_language)"
        );
        assert_eq!(
            &text[links[0].range.clone()],
            "[Ruby](https://en.wikipedia.org/wiki/Ruby_(programming_language))"
        );
    }

    #[test]
    fn markdown_target_keeps_nested_parens() {
        let text = "[x](a(b(c)d)e)";
        let links = scan(text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "a(b(c)d)e");
        assert_eq!(links[0].range, 0..text.len());
    }

    #[test]
    fn unbalanced_open_paren_yields_no_link() {
        assert!(scan("[x](a(b)").is_empty());
        assert!(scan("[x](a(b").is_empty());
    }

    #[test]
    fn unbalanced_target_does_not_swallow_a_later_link() {
        let links = scan("[a](un(closed and [b](ok)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "b");
        assert_eq!(links[0].target, "ok");
    }

    #[test]
    fn close_paren_after_a_link_is_not_part_of_the_target() {
        let links = scan("(see [a](b) too)");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "b");
        assert_eq!(links[0].range, 5..11);
    }

    #[test]
    fn unicode_content_in_labels_and_targets() {
        let links = scan("[名前](ページ) [[日本語]]");
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].target, "ページ");
        assert_eq!(links[1].target, "日本語");
    }

    #[test]
    fn rewrite_replaces_with_callback_target() {
        let out = rewrite_inline_links("see [a](b) and [[c]]", |kind, target| match kind {
            LinkKind::Markdown => Some(format!("md:{target}")),
            LinkKind::Wiki => Some(format!("wiki:{target}")),
        });
        assert_eq!(out, "see [a](md:b) and [c](wiki:c)");
    }

    #[test]
    fn rewrite_none_leaves_span_verbatim() {
        // Whitespace inside an untouched span is preserved exactly.
        let out = rewrite_inline_links("[a](  keep  ) and [[ keep ]]", |_, _| None);
        assert_eq!(out, "[a](  keep  ) and [[ keep ]]");
    }

    #[test]
    fn rewrite_callback_sees_kind_and_name() {
        let mut seen = Vec::new();
        let _ = rewrite_inline_links("[a]( b ) [[ c ]]", |kind, name| {
            seen.push((kind, name.to_string()));
            None
        });
        assert_eq!(
            seen,
            vec![
                (LinkKind::Markdown, "b".to_string()),
                (LinkKind::Wiki, " c ".to_string()),
            ]
        );
    }

    #[test]
    fn rewrite_replaces_a_paren_url_without_orphaning_a_tail() {
        let text = "see [Ruby](https://en.wikipedia.org/wiki/Ruby_(programming_language)) here";
        let mut seen = Vec::new();
        let out = rewrite_inline_links(text, |_, target| {
            seen.push(target.to_string());
            Some("page:abc".to_string())
        });
        assert_eq!(
            seen,
            vec!["https://en.wikipedia.org/wiki/Ruby_(programming_language)"]
        );
        assert_eq!(out, "see [Ruby](page:abc) here");
    }

    #[test]
    fn an_angle_bracket_target_is_reported_without_its_brackets() {
        let text = "[a](<my file (1).md>) b";
        let links = scan(text);
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "a");
        assert_eq!(links[0].target, "my file (1).md");
        assert_eq!(&text[links[0].range.clone()], "[a](<my file (1).md>)");
    }

    #[test]
    fn an_angle_bracket_target_may_hold_unbalanced_parens() {
        assert_eq!(scan("[a](<x(y>)")[0].target, "x(y");
        assert_eq!(scan("[a](<x)y>)")[0].target, "x)y");
    }

    #[test]
    fn an_angle_bracket_target_keeps_inner_whitespace_and_escapes() {
        assert_eq!(scan("[a]( < x > )")[0].target, " x ");
        assert_eq!(scan(r"[a](<\<x\>>)")[0].target, r"\<x\>");
    }

    #[test]
    fn an_angle_bracket_target_that_does_not_close_cleanly_yields_no_link() {
        for text in [
            "[a](<b)",
            "[a](<b<c>)",
            "[a](<b\nc>)",
            "[a](<b\rc>)",
            "[a](<b> c)",
            "[a](<b>c)",
            "[a](<>)",
            "[a](< >)",
        ] {
            assert!(scan(text).is_empty(), "{text:?}");
        }
    }

    #[test]
    fn a_bare_target_may_hold_angle_brackets_after_its_start() {
        assert_eq!(scan("[a](x<y>)")[0].target, "x<y>");
    }

    #[test]
    fn rewrite_brackets_a_target_that_cannot_be_written_bare() {
        for (new_target, written) in [
            ("my file.md", "[a](<my file.md>)"),
            ("x(y", "[a](<x(y>)"),
            ("x)y", "[a](<x)y>)"),
            ("<x>", r"[a](<\<x\>>)"),
            ("Foo_(bar)", "[a](Foo_(bar))"),
            (r"x\(y", r"[a](x\(y)"),
            (r"x y\<z", r"[a](<x y\<z>)"),
            ("x y\rz", "[a](x y\rz)"),
            ("x\ny", "[a](x\ny)"),
            ("x(\ry", "[a](x\\(\ry)"),
            ("<x\ry", "[a](\\<x\ry)"),
            ("(x)\r<y>", "[a]((x)\r<y>)"),
            ("x\\((\ry", "[a](x\\(\\(\ry)"),
        ] {
            let out = rewrite_inline_links("[a](b)", |_, _| Some(new_target.to_string()));
            assert_eq!(out, written);
            assert_eq!(unescape(scan(&out)[0].target), unescape(new_target));
        }
    }

    #[test]
    fn rewrite_sees_an_angle_bracket_target_unbracketed() {
        let mut seen = Vec::new();
        let out = rewrite_inline_links("[a](<b c>) [d](<e f>)", |_, target| {
            seen.push(target.to_string());
            (target == "b c").then(|| "page:x".to_string())
        });
        assert_eq!(seen, ["b c", "e f"]);
        assert_eq!(out, "[a](page:x) [d](<e f>)");
    }

    #[test]
    fn whole_line_link_is_one_markdown_link_spanning_the_trimmed_line() {
        assert_eq!(whole_line_link("  [a](b)  ").map(|l| l.target), Some("b"));
        assert_eq!(whole_line_link("[a]()").map(|l| l.target), Some(""));
        for line in [
            "[a](b) c",
            "c [a](b)",
            "[a](b)(c)",
            "[[a]]",
            "[a [b](c) d](e)",
        ] {
            assert!(whole_line_link(line).is_none(), "{line:?}");
        }
    }

    #[test]
    fn a_link_inside_inline_code_or_a_code_block_is_code() {
        for text in [
            "`[[a]]` ``[b](c)``",
            "```sh\nif [[ -f x ]]; then\n```",
            "````\n[[a]]\n````",
            "x ```\n[[a]]",
            "```x\r[[a]] ``",
        ] {
            assert!(scan(text).is_empty(), "{text:?}");
        }
        for text in [
            "`[[a]]` [[a]]",
            r"\`[[a]]` x",
            "``[[a]]`",
            "`\n[[a]]\n`",
            "`\r[[a]]\r`",
            "```\n[[b]] ``` [[a]]",
            "```x`` [[a]]\n```",
        ] {
            let targets: Vec<_> = scan(text).iter().map(|link| link.target).collect();
            assert_eq!(targets, ["a"], "{text:?}");
        }
    }

    #[test]
    fn rewrite_is_identity_on_plain_text() {
        let out = rewrite_inline_links("no links here at all", |_, _| Some("x".to_string()));
        assert_eq!(out, "no links here at all");
    }
}
