use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;

use crate::model::{Node, PageMeta};
use crate::time::Timestamp;

/// maximum number of lines kept in a word-snippet paragraph
const MAX_WORD_SNIPPET_LINES: usize = 8;

/// Maximum number of characters in a word-snippet paragraph before it is
/// truncated with an ellipsis.
const MAX_WORD_SNIPPET_CHARS: usize = 1200;

#[derive(Debug, Deserialize)]
struct RawMeta {
    #[serde(default)]
    uid: Option<RawUid>,
    #[serde(default)]
    #[serde(rename = "pageType")]
    page_type: Option<RawPageType>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    #[serde(rename = "editTime")]
    edit_time: Option<RawEditTime>,
    #[serde(default)]
    tags: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct RawUid {
    #[serde(default)]
    uuid: Option<String>,
    #[serde(default)]
    #[serde(rename = "uidString")]
    uid_string: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawPageType {
    #[serde(default)]
    title: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawEditTime {
    #[serde(default)]
    time: Option<RawTimeValue>,
}

#[derive(Debug, Deserialize)]
struct RawTimeValue {
    #[serde(default)]
    #[serde(rename = "dateAndTimeString")]
    date_and_time_string: Option<String>,
}

/// Parses a single raw snippet JSON value into a [`Node`].
///
/// This is a best-effort conversion that preserves unknown snippet types as
/// [`Node::Unknown`]. It is intended for tooling that operates on raw JSON
/// without loading a full page.
pub fn parse_node_from_raw(item: &Value) -> Node {
    parse_node(item)
}

impl PageMeta {
    /// Reads a page file's metadata, without its content. A page without an
    /// id takes its file's name, one without a title its id.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let mut meta = parse_page_meta(path)?;
        if meta.id.is_empty()
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            meta.id = stem.to_string();
            meta.id_lower = meta.id.to_lowercase();
        }
        if meta.title.is_empty() {
            meta.title = meta.id.clone();
            meta.title_lower = meta.title.to_lowercase();
        }
        Ok(meta)
    }
}

fn parse_page_meta(path: &Path) -> Result<PageMeta> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let reader = BufReader::new(file);
    let raw: RawMeta =
        serde_json::from_reader(reader).with_context(|| "failed to decode page metadata")?;

    let id = raw
        .uid
        .as_ref()
        .and_then(|u| u.uuid.clone().or_else(|| u.uid_string.clone()))
        .unwrap_or_default();
    let title = raw
        .page_type
        .and_then(|pt| pt.title)
        .or(raw.title)
        .unwrap_or_default();
    let updated_at = raw
        .edit_time
        .and_then(|e| e.time)
        .and_then(|t| t.date_and_time_string)
        .and_then(|s| Timestamp::parse_rfc3339(&s));
    let tags = parse_tags(raw.tags.as_ref());

    let id_lower = id.to_lowercase();
    let title_lower = title.to_lowercase();
    let tags_lower = tags.iter().map(|t| t.to_lowercase()).collect();
    Ok(PageMeta {
        id,
        id_lower,
        title,
        title_lower,
        path: path.to_path_buf(),
        updated_at,
        tags,
        tags_lower,
    })
}

fn parse_tags(value: Option<&Value>) -> Vec<String> {
    let Some(value) = value else {
        return Vec::new();
    };
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .map(ToOwned::to_owned)
                    .or_else(|| {
                        item.get("name")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                    })
                    .or_else(|| {
                        item.get("title")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                    })
            })
            .collect(),
        Value::Object(obj) => obj
            .get("items")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|i| {
                        i.get("title")
                            .and_then(Value::as_str)
                            .map(ToOwned::to_owned)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub(crate) fn parse_item_recursive(item: &Value, out: &mut Vec<Node>) {
    let typ = extract_type(item);
    out.push(parse_node(item));
    if matches!(typ, Some("listSnippet")) {
        // list snippets already materialize children into Node::List items.
        return;
    }
    if let Some(children) = item
        .get("children")
        .and_then(|v| v.get("items"))
        .and_then(Value::as_array)
    {
        for child in children {
            parse_item_recursive(child, out);
        }
    }
}

fn parse_node(item: &Value) -> Node {
    let typ = extract_type(item);

    match typ {
        Some("textSnippet") => parse_text_like_node(item),
        Some("quoteSnippet") | Some("blockQuoteSnippet") | Some("commentSnippet") => Node::Quote {
            text: extract_text(item).unwrap_or_default(),
        },
        Some("listSnippet") => parse_list_node(item),
        Some("pictureSnippet") => parse_picture_node(item),
        Some("youtubeSnippet") => parse_youtube_node(item),
        Some("elementSnippet") => parse_element_node(item),
        Some("pharoRewrite") => parse_rewrite_node(item),
        Some("wordSnippet") => parse_word_node(item),
        Some("exampleSnippet") => Node::Paragraph {
            text: example_content_as_string(item),
        },
        Some("changesSnippet") => Node::Paragraph {
            text: format!(
                "{{{{gtChanges:{}}}}}",
                item.get("fileName")
                    .and_then(Value::as_str)
                    .unwrap_or("<missing>")
            ),
        },
        Some(t @ "pharoLinkSnippet") if has_link(item) => Node::Link {
            text: extract_text(item).unwrap_or_else(|| t.to_string()),
            url: extract_link(item).unwrap_or_default(),
        },
        Some(t) if is_code_snippet(t) => Node::Code {
            language: infer_language(Some(t)),
            code: extract_code(item)
                .or_else(|| extract_text(item))
                .unwrap_or_default(),
        },
        Some("linkSnippet") if has_link(item) => Node::Link {
            text: extract_text(item).unwrap_or_else(|| "link".to_string()),
            url: extract_link(item).unwrap_or_default(),
        },
        Some(t) => Node::Unknown {
            typ: t.to_string(),
            raw: item.clone(),
        },
        None => Node::Unknown {
            typ: "<missing-type>".to_string(),
            raw: item.clone(),
        },
    }
}

/// The `{{gtExample:…}}` text GT's `LeExampleSnippet>>contentAsString` gives for `item`.
fn example_content_as_string(item: &Value) -> String {
    let field = |key| item.get(key).and_then(Value::as_str);
    let class = field("exampleBehaviorName");
    let selector = field("exampleSelector");
    let mut out = format!("{{{{gtExample:{}", class.unwrap_or(""));
    if class.is_some() && selector.is_some() {
        out.push_str(" >> #");
    }
    out.push_str(selector.unwrap_or(""));
    for (key, default) in [
        ("noCode", false),
        ("codeExpanded", true),
        ("previewExpanded", false),
    ] {
        let value = item.get(key).and_then(Value::as_bool).unwrap_or(default);
        if value != default {
            out.push_str(&format!(" | {key}={value}"));
        }
    }
    if let Some(show) = field("previewShowSelector").filter(|s| *s != "gtViewsFor:") {
        out.push_str(&format!(" | previewShow=#{show}"));
    }
    if let Some(select) = field("previewSelectSelector") {
        out.push_str(&format!(" | previewSelect=#{select}"));
    }
    if let Some(Value::Number(height)) = item.get("previewHeight")
        && height.as_f64() != Some(200.0)
    {
        out.push_str(&format!(" | previewHeight={height}"));
    }
    out.push_str("}}");
    out
}

fn parse_text_like_node(item: &Value) -> Node {
    let text = extract_text(item).unwrap_or_default();
    if let Some((level, heading)) = parse_heading(&text) {
        Node::Heading {
            level,
            text: heading,
        }
    } else if let Some(stripped) = text.strip_prefix("> ") {
        Node::Quote {
            text: stripped.to_string(),
        }
    } else if text.trim().is_empty() {
        Node::Text { text }
    } else {
        Node::Paragraph { text }
    }
}

fn parse_list_node(item: &Value) -> Node {
    let mut items = Vec::new();
    if let Some(children) = item
        .get("children")
        .and_then(|v| v.get("items"))
        .and_then(Value::as_array)
    {
        for child in children {
            // Promote each item's own children (sub-bullets / continuation
            // blocks) the same way page-level parsing does.
            let mut item_nodes = Vec::new();
            parse_item_recursive(child, &mut item_nodes);
            items.push(item_nodes);
        }
    }
    Node::List { items }
}

fn parse_picture_node(item: &Value) -> Node {
    let url = item
        .get("url")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| extract_link(item))
        .unwrap_or_default();
    let text = item
        .get("caption")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| extract_text(item))
        .unwrap_or_else(|| "picture".to_string());

    if url.is_empty() {
        Node::Unknown {
            typ: "pictureSnippet".to_string(),
            raw: item.clone(),
        }
    } else {
        Node::Link { text, url }
    }
}

fn parse_youtube_node(item: &Value) -> Node {
    let url = item
        .get("youtubeUrl")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| extract_link(item))
        .unwrap_or_default();
    let text = extract_text(item).unwrap_or_else(|| "youtube".to_string());

    if url.is_empty() {
        Node::Unknown {
            typ: "youtubeSnippet".to_string(),
            raw: item.clone(),
        }
    } else {
        Node::Link { text, url }
    }
}

fn parse_element_node(item: &Value) -> Node {
    let code = extract_code(item).or_else(|| extract_text(item));
    if let Some(code) = code.filter(|c| !c.trim().is_empty()) {
        Node::Code {
            language: Some("element".to_string()),
            code,
        }
    } else {
        Node::Unknown {
            typ: "elementSnippet".to_string(),
            raw: item.clone(),
        }
    }
}

fn parse_rewrite_node(item: &Value) -> Node {
    let search = item
        .get("search")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_default();
    let replace = item
        .get("replace")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_default();
    let scope = item
        .get("scope")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let is_method_pattern = item.get("isMethodPattern").and_then(Value::as_bool);

    if search.is_empty() && replace.is_empty() {
        Node::Unknown {
            typ: "pharoRewrite".to_string(),
            raw: item.clone(),
        }
    } else {
        Node::Rewrite {
            language: Some("pharo".to_string()),
            search,
            replace,
            scope,
            is_method_pattern,
        }
    }
}

fn parse_word_node(item: &Value) -> Node {
    let mut lines = Vec::new();

    if let Some(word) = item
        .get("wordString")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.push(word.to_string());
    }

    if let Some(explanation) = item
        .get("explanationAttachmentNameString")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.push(format!("explanation: {explanation}"));
    }

    if lines.is_empty() {
        let mut chars_left = MAX_WORD_SNIPPET_CHARS;
        collect_text_fragments(item, &mut lines, 0, MAX_WORD_SNIPPET_LINES, &mut chars_left);
    }

    lines.retain(|s| !s.trim().is_empty());
    lines.truncate(MAX_WORD_SNIPPET_LINES);

    if lines.is_empty() {
        return Node::Unknown {
            typ: "wordSnippet".to_string(),
            raw: item.clone(),
        };
    }

    let mut text = lines.join("\n");
    let mut char_iter = text.char_indices();
    if let Some((trunc_at, _)) = char_iter.nth(MAX_WORD_SNIPPET_CHARS - 1)
        && char_iter.next().is_some()
    {
        text.truncate(trunc_at);
        text.push('…');
    }

    Node::Paragraph { text }
}

fn collect_text_fragments(
    value: &Value,
    out: &mut Vec<String>,
    depth: usize,
    max_lines: usize,
    chars_left: &mut usize,
) {
    if *chars_left == 0 || out.len() >= max_lines || depth > 4 {
        return;
    }

    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
                *chars_left = chars_left.saturating_sub(trimmed.len());
            }
        }
        Value::Array(items) => {
            for item in items {
                if out.len() >= max_lines || *chars_left == 0 {
                    break;
                }
                collect_text_fragments(item, out, depth + 1, max_lines, chars_left);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                if matches!(
                    key.as_str(),
                    "__type"
                        | "children"
                        | "uid"
                        | "createEmail"
                        | "createTime"
                        | "editEmail"
                        | "editTime"
                        | "paragraphStyle"
                ) {
                    continue;
                }
                if out.len() >= max_lines || *chars_left == 0 {
                    break;
                }
                collect_text_fragments(item, out, depth + 1, max_lines, chars_left);
            }
        }
        _ => {}
    }
}

const LINE_ENDS: [char; 3] = ['\n', '\r', '\u{85}'];

/// Parses a heading line, one starting with `#`, returning the level (1–6) and text.
pub fn parse_heading(input: &str) -> Option<(u8, String)> {
    let trimmed = input.trim_end();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if hashes == 0 {
        return None;
    }
    let rest = trimmed[hashes..]
        .trim_start_matches(|c: char| c.is_whitespace() && !LINE_ENDS.contains(&c));
    if rest.is_empty() || rest.starts_with(LINE_ENDS) {
        return None;
    }
    Some((hashes.min(6) as u8, rest.to_string()))
}

/// Extracts the snippet type from a JSON value, checking `"type"` then `"__type"`.
pub fn extract_type(item: &Value) -> Option<&str> {
    item.get("type")
        .and_then(Value::as_str)
        .or_else(|| item.get("__type").and_then(Value::as_str))
}

/// Canonical snippet `__type` ↔ code-fence language mapping. Single source of
/// truth behind [`is_code_snippet`], [`infer_language`], and
/// [`language_to_snippet_type`]; each language equals what `infer_language`
/// derives for the type, so export→import round-trips. Languages must stay
/// unique so the reverse lookup is unambiguous.
const CODE_SNIPPET_LANGUAGES: &[(&str, &str)] = &[
    ("pharoSnippet", "pharo"),
    ("pythonSnippet", "python"),
    ("javascriptSnippet", "javascript"),
    ("jsonSnippet", "json"),
    ("yamlSnippet", "yaml"),
    ("shellCommandSnippet", "shellcommand"),
    ("gemstoneSnippet", "gemstone"),
    ("pharoLinkSnippet", "pharolink"),
    ("robocoderMetamodelSnippet", "robocodermetamodel"),
];

/// Returns `true` if the given snippet type name is a code snippet.
pub fn is_code_snippet(typ: &str) -> bool {
    CODE_SNIPPET_LANGUAGES.iter().any(|(t, _)| *t == typ)
}

fn extract_text(item: &Value) -> Option<String> {
    item.get("string")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| {
            item.get("text")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .or_else(|| {
            item.get("content")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
}

fn extract_code(item: &Value) -> Option<String> {
    item.get("code")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| {
            item.get("source")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
}

fn extract_link(item: &Value) -> Option<String> {
    item.get("url")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .or_else(|| {
            item.get("href")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
}

fn has_link(item: &Value) -> bool {
    item.get("url").and_then(Value::as_str).is_some()
        || item.get("href").and_then(Value::as_str).is_some()
}

fn infer_language(typ: Option<&str>) -> Option<String> {
    let typ = typ?;
    if let Some((_, lang)) = CODE_SNIPPET_LANGUAGES.iter().find(|(t, _)| *t == typ) {
        return Some((*lang).to_string());
    }
    if typ.ends_with("Snippet") {
        Some(typ.trim_end_matches("Snippet").to_lowercase())
    } else {
        None
    }
}

/// Maps a code-fence language back to its snippet `__type`, inverting
/// `infer_language` over the canonical table. Returns `None` when no code
/// snippet type produces that language.
pub fn language_to_snippet_type(lang: &str) -> Option<&'static str> {
    CODE_SNIPPET_LANGUAGES
        .iter()
        .find(|(_, l)| *l == lang)
        .map(|(t, _)| *t)
}

/// Collects all observed `type`/`__type` values and their counts in one page file.
pub fn collect_node_types_in_file(path: &Path) -> Result<HashMap<String, usize>> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let reader = BufReader::new(file);
    let raw: Value = serde_json::from_reader(reader).with_context(|| "failed to decode JSON")?;

    let mut out = HashMap::new();
    collect_node_types_value(&raw, &mut out);
    Ok(out)
}

fn collect_node_types_value(value: &Value, out: &mut HashMap<String, usize>) {
    match value {
        Value::Object(map) => {
            if let Some(typ) = extract_type(value) {
                *out.entry(typ.to_string()).or_insert(0) += 1;
            }
            for v in map.values() {
                collect_node_types_value(v, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_node_types_value(item, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use anyhow::Result;
    use serde_json::json;
    use std::fs;

    #[test]
    fn parse_heading_detects_markdown_style() {
        assert_eq!(
            parse_heading("## Heading"),
            Some((2, "Heading".to_string()))
        );
        assert_eq!(parse_heading("No heading"), None);
        assert_eq!(parse_heading("    # indented"), None);
        assert_eq!(parse_heading("#\n# b"), None);
        assert_eq!(parse_heading("## \nfoo"), None);
        assert_eq!(parse_heading("#\r\nfoo"), None);
        assert_eq!(parse_heading("#\r# b"), None);
        assert_eq!(parse_heading("#\rfoo"), None);
        assert_eq!(parse_heading("#\u{85}foo"), None);
        assert_eq!(parse_heading("# a\r# b"), Some((1, "a\r# b".to_string())));
    }

    #[test]
    fn parse_tags_supports_array_and_object_items() {
        let arr = json!(["a", {"name": "b"}, {"title": "c"}]);
        assert_eq!(parse_tags(Some(&arr)), vec!["a", "b", "c"]);

        let obj = json!({"items": [{"title":"x"}, {"title":"y"}]});
        assert_eq!(parse_tags(Some(&obj)), vec!["x", "y"]);
    }

    #[test]
    fn parse_node_covers_known_and_unknown_types() {
        let cases = [
            (
                json!({"__type":"textSnippet","string":"# Title"}),
                json!({"type":"heading","level":1,"text":"Title"}),
            ),
            (
                json!({"__type":"blockQuoteSnippet","string":"quoted"}),
                json!({"type":"quote","text":"quoted"}),
            ),
            (
                json!({"__type":"pythonSnippet","code":"print(1)"}),
                json!({"type":"code","language":"python","code":"print(1)"}),
            ),
            (
                json!({"__type":"jsonSnippet","code":"{\"key\": 1}"}),
                json!({"type":"code","language":"json","code":"{\"key\": 1}"}),
            ),
            (
                json!({"__type":"yamlSnippet","code":"key: value"}),
                json!({"type":"code","language":"yaml","code":"key: value"}),
            ),
            (
                json!({"__type":"pharoLinkSnippet","string":"link","url":"page:abc"}),
                json!({"type":"link","text":"link","url":"page:abc"}),
            ),
            (
                json!({"__type":"pharoLinkSnippet","code":"1 + 2"}),
                json!({"type":"code","language":"pharolink","code":"1 + 2"}),
            ),
            (
                json!({"__type":"changesSnippet","fileName":"a.ombu","previewHeight":300}),
                json!({"type":"paragraph","text":"{{gtChanges:a.ombu}}"}),
            ),
            (
                json!({"__type":"changesSnippet","previewHeight":200}),
                json!({"type":"paragraph","text":"{{gtChanges:<missing>}}"}),
            ),
            (
                json!({"__type":"pictureSnippet","url":"attachments/x.png","caption":"img"}),
                json!({"type":"link","text":"img","url":"attachments/x.png"}),
            ),
            (
                json!({"__type":"youtubeSnippet","youtubeUrl":"https://youtu.be/abc"}),
                json!({"type":"link","text":"youtube","url":"https://youtu.be/abc"}),
            ),
            (
                json!({"__type":"elementSnippet","code":"GtInspector newOn: 42"}),
                json!({"type":"code","language":"element","code":"GtInspector newOn: 42"}),
            ),
            (
                json!({"__type":"pharoRewrite","search":"a","replace":"b","isMethodPattern":true}),
                json!({"type":"rewrite","language":"pharo","search":"a","replace":"b","scope":null,"is_method_pattern":true}),
            ),
            (
                json!({"__type":"wordSnippet","wordString":"refactoring"}),
                json!({"type":"paragraph","text":"refactoring"}),
            ),
            (
                json!({
                    "__type":"listSnippet",
                    "children":{"items":[{"__type":"textSnippet","string":"item"}]}
                }),
                json!({"type":"list","items":[[{"type":"paragraph","text":"item"}]]}),
            ),
            (
                json!({"__type":"mysterySnippet","x":1}),
                json!({"type":"unknown","source_type":"mysterySnippet","raw":{"__type":"mysterySnippet","x":1}}),
            ),
            (
                json!({"x":1}),
                json!({"type":"unknown","source_type":"<missing-type>","raw":{"x":1}}),
            ),
        ];
        for (input, expected) in cases {
            let node = serde_json::to_value(parse_node(&input)).unwrap();
            assert_eq!(node, expected, "{input}");
        }
    }

    #[test]
    fn example_snippet_reads_as_its_gt_example_annotation() {
        let defaults = json!({
            "__type": "exampleSnippet",
            "exampleBehaviorName": "A class",
            "exampleSelector": "b",
            "noCode": false,
            "codeExpanded": true,
            "previewExpanded": false,
            "previewShowSelector": "gtViewsFor:",
            "previewHeight": 200
        });
        let all = json!({
            "noCode": true,
            "codeExpanded": false,
            "previewExpanded": true,
            "previewShowSelector": "gtLiveFor:",
            "previewSelectSelector": "c",
            "previewHeight": 400
        });
        let absent = json!({
            "noCode": null,
            "codeExpanded": null,
            "previewExpanded": null,
            "previewShowSelector": null,
            "previewHeight": null
        });
        let cases = [
            (json!({}), "A class >> #b"),
            (absent, "A class >> #b"),
            (json!({"noCode": true}), "A class >> #b | noCode=true"),
            (
                json!({"codeExpanded": false}),
                "A class >> #b | codeExpanded=false",
            ),
            (
                json!({"previewExpanded": true}),
                "A class >> #b | previewExpanded=true",
            ),
            (
                json!({"previewShowSelector": "gtLiveFor:"}),
                "A class >> #b | previewShow=#gtLiveFor:",
            ),
            (
                json!({"previewSelectSelector": "c"}),
                "A class >> #b | previewSelect=#c",
            ),
            (
                json!({"previewHeight": 400}),
                "A class >> #b | previewHeight=400",
            ),
            (
                all,
                "A class >> #b | noCode=true | codeExpanded=false | previewExpanded=true \
                 | previewShow=#gtLiveFor: | previewSelect=#c | previewHeight=400",
            ),
            (json!({"exampleSelector": null}), "A class"),
            (json!({"exampleBehaviorName": null}), "b"),
        ];
        for (changes, annotation) in cases {
            let mut item = defaults.clone();
            let fields = item.as_object_mut().unwrap();
            for (key, value) in changes.as_object().unwrap() {
                if value.is_null() {
                    fields.remove(key);
                } else {
                    fields.insert(key.clone(), value.clone());
                }
            }
            let text = format!("{{{{gtExample:{annotation}}}}}");
            assert_eq!(
                serde_json::to_value(parse_node(&item)).unwrap(),
                json!({"type": "paragraph", "text": text}),
                "{changes}"
            );
        }
    }

    #[test]
    fn code_snippet_table_round_trips() {
        for &(typ, lang) in CODE_SNIPPET_LANGUAGES {
            assert!(is_code_snippet(typ), "{typ} should be a code snippet");
            assert_eq!(
                infer_language(Some(typ)).as_deref(),
                Some(lang),
                "{typ} infers wrong language"
            );
            assert_eq!(
                language_to_snippet_type(lang),
                Some(typ),
                "{lang} maps back to wrong type"
            );
        }
        // unknown `*Snippet` types still infer via the strip-suffix fallback.
        assert_eq!(infer_language(Some("fooSnippet")).as_deref(), Some("foo"));
        assert_eq!(infer_language(None), None);
        assert_eq!(language_to_snippet_type("foo"), None);
        assert!(!is_code_snippet("textSnippet"));
    }

    #[test]
    fn parse_item_recursive_includes_children() {
        let root = json!({
            "__type":"textSnippet",
            "string":"parent",
            "children":{"items":[
                {"__type":"textSnippet","string":"child"}
            ]}
        });
        let mut out = Vec::new();
        parse_item_recursive(&root, &mut out);
        assert_eq!(
            serde_json::to_value(&out).unwrap(),
            json!([
                {"type":"paragraph","text":"parent"},
                {"type":"paragraph","text":"child"}
            ])
        );
    }

    #[test]
    fn parse_list_node_promotes_nested_item_children() {
        // A list whose single item (a textSnippet) has its own sub-bullet child.
        let list = json!({
            "__type": "listSnippet",
            "children": {"items": [
                {
                    "__type": "textSnippet",
                    "string": "parent bullet",
                    "children": {"items": [
                        {"__type": "textSnippet", "string": "nested bullet"}
                    ]}
                }
            ]}
        });
        match parse_node(&list) {
            Node::List { items } => {
                assert_eq!(items.len(), 1, "one top-level item expected");
                let item = &items[0];
                assert_eq!(item.len(), 2, "item holds {item:?}");
                assert!(matches!(&item[0], Node::Paragraph { text } if text == "parent bullet"));
                assert!(matches!(&item[1], Node::Paragraph { text } if text == "nested bullet"));
            }
            other => panic!("expected list, got {other:?}"),
        }
    }

    #[test]
    fn parse_list_node_flat_items_unchanged() {
        // a flat list (childless text snippets) parses to exactly one node per item
        let list = json!({
            "__type": "listSnippet",
            "children": {"items": [
                {"__type": "textSnippet", "string": "first"},
                {"__type": "textSnippet", "string": "second"}
            ]}
        });
        match parse_node(&list) {
            Node::List { items } => {
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].len(), 1, "flat item should hold a single node");
                assert_eq!(items[1].len(), 1, "flat item should hold a single node");
                assert!(matches!(&items[0][0], Node::Paragraph { text } if text == "first"));
                assert!(matches!(&items[1][0], Node::Paragraph { text } if text == "second"));
            }
            other => panic!("expected list, got {other:?}"),
        }
    }

    #[test]
    fn parse_list_node_composes_nested_list_child() {
        // A bullet whose child is itself a listSnippet: the nested list must be
        // promoted as its own Node::List with its items fully parsed, exercising
        // the listSnippet early-return in parse_item_recursive.
        let list = json!({
            "__type": "listSnippet",
            "children": {"items": [
                {
                    "__type": "textSnippet",
                    "string": "outer",
                    "children": {"items": [
                        {
                            "__type": "listSnippet",
                            "children": {"items": [
                                {"__type": "textSnippet", "string": "inner"}
                            ]}
                        }
                    ]}
                }
            ]}
        });
        match parse_node(&list) {
            Node::List { items } => {
                assert_eq!(items.len(), 1);
                let item = &items[0];
                let nested = item
                    .iter()
                    .find_map(|n| match n {
                        Node::List { items } => Some(items),
                        _ => None,
                    })
                    .expect("nested list not promoted");
                assert_eq!(nested.len(), 1);
                assert!(matches!(&nested[0][0], Node::Paragraph { text } if text == "inner"));
            }
            other => panic!("expected list, got {other:?}"),
        }
    }

    #[test]
    fn collect_node_types_counts_nested_values() -> Result<()> {
        let dir = TestDir::new();
        let path = dir.join("page.lepiter");
        let content = json!({
            "__type":"page",
            "children":{"__type":"snippets","items":[
                {"__type":"textSnippet","children":{"__type":"snippets","items":[]}},
                {"__type":"pythonSnippet","code":"print(1)"}
            ]}
        });
        fs::write(&path, serde_json::to_vec(&content)?)?;
        let counts = collect_node_types_in_file(&path)?;

        assert_eq!(counts.get("page"), Some(&1));
        assert_eq!(counts.get("textSnippet"), Some(&1));
        assert_eq!(counts.get("pythonSnippet"), Some(&1));
        Ok(())
    }

    #[test]
    fn parse_page_meta_extracts_core_fields() -> Result<()> {
        let dir = TestDir::new();
        let path = dir.join("page.lepiter");
        let content = json!({
            "uid":{"uuid":"id-123"},
            "pageType":{"title":"Title"},
            "editTime":{"time":{"dateAndTimeString":"2024-01-01T00:00:00+00:00"}},
            "tags":["t1","t2"]
        });
        fs::write(&path, serde_json::to_vec(&content)?)?;
        let meta = parse_page_meta(&path)?;

        assert_eq!(meta.id, "id-123");
        assert_eq!(meta.title, "Title");
        assert_eq!(meta.tags, vec!["t1", "t2"]);
        assert_eq!(
            meta.updated_at.map(|t| t.to_rfc3339()).as_deref(),
            Some("2024-01-01T00:00:00+00:00")
        );
        Ok(())
    }

    #[test]
    fn parse_page_meta_missing_uid_uses_empty_id() -> Result<()> {
        let dir = TestDir::new();
        let path = dir.join("page.lepiter");
        let content = json!({"pageType": {"title": "Some Title"}});
        fs::write(&path, serde_json::to_vec(&content)?)?;
        let meta = parse_page_meta(&path)?;

        assert!(meta.id.is_empty());
        assert_eq!(meta.title, "Some Title");
        Ok(())
    }

    #[test]
    fn parse_page_meta_missing_page_type_uses_empty_title() -> Result<()> {
        let dir = TestDir::new();
        let path = dir.join("page.lepiter");
        let content = json!({"uid": {"uuid": "abc-123"}});
        fs::write(&path, serde_json::to_vec(&content)?)?;
        let meta = parse_page_meta(&path)?;

        assert_eq!(meta.id, "abc-123");
        assert!(meta.title.is_empty());
        Ok(())
    }

    #[test]
    fn parse_page_meta_invalid_date_string_yields_none() -> Result<()> {
        let dir = TestDir::new();
        let path = dir.join("page.lepiter");
        let content = json!({
            "uid": {"uuid": "id-1"},
            "editTime": {"time": {"dateAndTimeString": "not-a-date"}}
        });
        fs::write(&path, serde_json::to_vec(&content)?)?;
        let meta = parse_page_meta(&path)?;

        assert!(meta.updated_at.is_none());
        Ok(())
    }

    #[test]
    fn parse_word_node_extracts_primary_fields() {
        let item = json!({
            "__type":"wordSnippet",
            "wordString":"refactoring",
            "explanationAttachmentNameString":"attachments/x/explanation.json"
        });
        let node = parse_node(&item);
        match node {
            Node::Paragraph { text } => {
                assert_eq!(
                    text,
                    "refactoring\nexplanation: attachments/x/explanation.json"
                );
            }
            other => panic!("expected paragraph, got {other:?}"),
        }
    }

    #[test]
    fn collect_text_fragments_stops_at_char_budget() {
        let frag = "x".repeat(100);
        let value = json!(["ignore", frag, frag, frag, frag, frag]);
        let mut out = Vec::new();
        let mut chars_left: usize = 250;
        collect_text_fragments(&value, &mut out, 0, MAX_WORD_SNIPPET_LINES, &mut chars_left);
        // "ignore" (6) + three 100-char fragments: pushed then budget
        // saturates to 0, stopping further collection → exactly 4.
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn collect_text_fragments_stops_at_line_limit() {
        let value = json!(["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]);
        let mut out = Vec::new();
        let mut chars_left = usize::MAX;
        collect_text_fragments(&value, &mut out, 0, 4, &mut chars_left);
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn word_node_fallback_respects_char_budget() {
        // Build a word snippet without wordString/explanationAttachmentNameString
        // so it falls through to collect_text_fragments, with fragments large
        // enough that the char budget kicks in.
        let big = "a".repeat(500);
        let item = json!({
            "__type": "wordSnippet",
            "field1": big,
            "field2": big,
            "field3": big,
            "field4": big,
        });
        let node = parse_node(&item);
        match node {
            Node::Paragraph { text } => {
                // cut to the budget (plus at most the ellipsis), and marked as cut
                assert!(
                    text.chars().count() <= MAX_WORD_SNIPPET_CHARS + 1,
                    "text too long: {} chars",
                    text.chars().count()
                );
                assert!(text.ends_with('…'), "{text}");
            }
            other => panic!("expected paragraph, got {other:?}"),
        }
    }
}
