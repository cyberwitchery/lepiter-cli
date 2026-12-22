//! the json `show --json` prints for a page.

use lepiter_core::{Node, Page, Timestamp};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub(super) struct PageJson<'a> {
    id: &'a str,
    title: &'a str,
    updated_at: Option<Timestamp>,
    tags: &'a [String],
    content: Vec<NodeJson<'a>>,
}

impl<'a> From<&'a Page> for PageJson<'a> {
    fn from(page: &'a Page) -> Self {
        Self {
            id: &page.id,
            title: &page.title,
            updated_at: page.updated_at,
            tags: &page.tags,
            content: nodes(&page.content),
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum NodeJson<'a> {
    Heading {
        level: u8,
        text: &'a str,
    },
    Paragraph {
        text: &'a str,
    },
    Text {
        text: &'a str,
    },
    List {
        items: Vec<Vec<NodeJson<'a>>>,
    },
    Code {
        language: Option<&'a str>,
        code: &'a str,
    },
    Link {
        text: &'a str,
        url: &'a str,
    },
    Quote {
        text: &'a str,
    },
    Rewrite {
        language: Option<&'a str>,
        search: &'a str,
        replace: &'a str,
        scope: Option<&'a str>,
        is_method_pattern: Option<bool>,
    },
    Unknown {
        source_type: &'a str,
        raw: &'a Value,
    },
}

fn nodes(nodes: &[Node]) -> Vec<NodeJson<'_>> {
    nodes.iter().map(NodeJson::from).collect()
}

impl<'a> From<&'a Node> for NodeJson<'a> {
    fn from(node: &'a Node) -> Self {
        match node {
            Node::Heading { level, text } => Self::Heading {
                level: *level,
                text,
            },
            Node::Paragraph { text } => Self::Paragraph { text },
            Node::Text { text } => Self::Text { text },
            Node::List { items } => Self::List {
                items: items.iter().map(|item| nodes(item)).collect(),
            },
            Node::Code { language, code } => Self::Code {
                language: language.as_deref(),
                code,
            },
            Node::Link { text, url } => Self::Link { text, url },
            Node::Quote { text } => Self::Quote { text },
            Node::Rewrite {
                language,
                search,
                replace,
                scope,
                is_method_pattern,
            } => Self::Rewrite {
                language: language.as_deref(),
                search,
                replace,
                scope: scope.as_deref(),
                is_method_pattern: *is_method_pattern,
            },
            Node::Unknown { typ, raw } => Self::Unknown {
                source_type: typ,
                raw,
            },
        }
    }
}
