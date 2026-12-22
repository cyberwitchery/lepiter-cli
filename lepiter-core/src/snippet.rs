//! the snippet types lepiter-core handles, one description each.

use serde_json::Value;

/// How a snippet is read, and so which [`Node`](crate::Node) it becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnippetKind {
    /// `Paragraph`, `Heading`, `Quote` or, when blank, `Text`.
    Text,
    /// `Quote`.
    Quote,
    /// `List`, one item per child.
    List,
    /// `Code` in the type's language.
    Code,
    /// `Link` with a url, `Code` without one.
    PharoLink,
    /// `Code`, or `Unknown` without any code.
    Element,
    /// `Link`, or `Unknown` without a url.
    Link,
    /// `Link` to the picture, or `Unknown` without a url.
    Picture,
    /// `Link` to the video, or `Unknown` without a url.
    Youtube,
    /// `Rewrite`, or `Unknown` with nothing to search for or replace.
    Rewrite,
    /// `Paragraph` of the word and its explanation, or `Unknown` without text.
    Word,
    /// `Paragraph` holding the `{{gtExample:…}}` annotation GT gives for it.
    Example,
    /// `Paragraph` holding the `{{gtChanges:…}}` annotation GT gives for it.
    Changes,
}

/// What lepiter-core knows about one snippet type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetType {
    /// The snippet's `__type`.
    pub name: &'static str,
    /// How it is read.
    pub kind: SnippetKind,
    /// The fields that may hold its text or code, in order of preference; a
    /// new snippet uses the first. Empty for a snippet without such a field.
    pub fields: &'static [&'static str],
    /// The language its code has, and its markdown code fence names.
    pub language: Option<&'static str>,
}

const TEXT_FIELDS: &[&str] = &["string", "text", "content"];
const CODE_FIELDS: &[&str] = &["code", "source", "string", "text", "content"];

/// Every snippet type lepiter-core handles. The parser, the editor, import and
/// the support matrix all read this table. Languages are unique, so a code
/// fence names one type.
pub const SNIPPET_TYPES: &[SnippetType] = &[
    text("textSnippet", SnippetKind::Text),
    text("quoteSnippet", SnippetKind::Quote),
    text("blockQuoteSnippet", SnippetKind::Quote),
    text("commentSnippet", SnippetKind::Quote),
    other("listSnippet", SnippetKind::List),
    code("pharoSnippet", SnippetKind::Code, "pharo"),
    code("pythonSnippet", SnippetKind::Code, "python"),
    code("javascriptSnippet", SnippetKind::Code, "javascript"),
    code("jsonSnippet", SnippetKind::Code, "json"),
    code("yamlSnippet", SnippetKind::Code, "yaml"),
    code("shellCommandSnippet", SnippetKind::Code, "shellcommand"),
    code("gemstoneSnippet", SnippetKind::Code, "gemstone"),
    code(
        "robocoderMetamodelSnippet",
        SnippetKind::Code,
        "robocodermetamodel",
    ),
    code("pharoLinkSnippet", SnippetKind::PharoLink, "pharolink"),
    code("elementSnippet", SnippetKind::Element, "element"),
    text("linkSnippet", SnippetKind::Link),
    other("pictureSnippet", SnippetKind::Picture),
    other("youtubeSnippet", SnippetKind::Youtube),
    other("pharoRewrite", SnippetKind::Rewrite),
    other("wordSnippet", SnippetKind::Word),
    other("exampleSnippet", SnippetKind::Example),
    other("changesSnippet", SnippetKind::Changes),
];

const fn text(name: &'static str, kind: SnippetKind) -> SnippetType {
    SnippetType {
        name,
        kind,
        fields: TEXT_FIELDS,
        language: None,
    }
}

const fn code(name: &'static str, kind: SnippetKind, language: &'static str) -> SnippetType {
    SnippetType {
        name,
        kind,
        fields: CODE_FIELDS,
        language: Some(language),
    }
}

const fn other(name: &'static str, kind: SnippetKind) -> SnippetType {
    SnippetType {
        name,
        kind,
        fields: &[],
        language: None,
    }
}

impl SnippetType {
    /// The description of the snippet type `name`, or `None` for one lepiter-core
    /// does not handle.
    pub fn of(name: &str) -> Option<&'static Self> {
        SNIPPET_TYPES.iter().find(|typ| typ.name == name)
    }

    /// The type whose code fence names `language`.
    pub fn for_language(language: &str) -> Option<&'static Self> {
        SNIPPET_TYPES
            .iter()
            .find(|typ| typ.language == Some(language))
    }

    /// Whether the snippet is code in the type's language, and nothing else.
    pub fn is_code(&self) -> bool {
        matches!(self.kind, SnippetKind::Code | SnippetKind::PharoLink)
    }

    /// Whether editing the snippet's text gives a snippet that reads back the same way.
    pub fn is_editable(&self) -> bool {
        self.is_code() || self.kind == SnippetKind::Text
    }

    /// The field of `item` that holds its text or code, if it has one.
    pub fn text_field(&self, item: &Value) -> Option<&'static str> {
        self.fields
            .iter()
            .copied()
            .find(|field| item.get(field).is_some_and(Value::is_string))
    }

    /// The text or code of `item`, if it has any.
    pub fn text<'a>(&self, item: &'a Value) -> Option<&'a str> {
        item.get(self.text_field(item)?)?.as_str()
    }
}

/// Returns `true` if the given snippet type name is a code snippet.
pub fn is_code_snippet(typ: &str) -> bool {
    SnippetType::of(typ).is_some_and(SnippetType::is_code)
}

/// The snippet `__type` whose code fence names `lang`, or `None` when no
/// snippet type has that language.
pub fn language_to_snippet_type(lang: &str) -> Option<&'static str> {
    SnippetType::for_language(lang).map(|typ| typ.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn names_and_languages_are_unique() {
        let names: HashSet<_> = SNIPPET_TYPES.iter().map(|typ| typ.name).collect();
        assert_eq!(names.len(), SNIPPET_TYPES.len());
        for typ in SNIPPET_TYPES {
            assert_eq!(SnippetType::of(typ.name), Some(typ));
            if let Some(language) = typ.language {
                assert_eq!(language_to_snippet_type(language), Some(typ.name));
            }
        }
    }

    #[test]
    fn every_type_that_can_be_edited_has_a_field_to_edit() {
        for typ in SNIPPET_TYPES.iter().filter(|typ| typ.is_editable()) {
            assert!(!typ.fields.is_empty(), "{}", typ.name);
        }
    }
}
