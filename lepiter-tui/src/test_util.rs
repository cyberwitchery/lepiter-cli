//! helpers shared by the unit tests.

#[path = "../tests/common/mod.rs"]
mod common;

use std::io;

use lepiter_core::{KnowledgeBase, KnowledgeBaseIndex};
use serde_json::{Value, json};

pub(crate) use common::TestDir;

/// writes a page holding `items` into the knowledge base at `dir`.
pub(crate) fn write_page(dir: &TestDir, id: &str, title: &str, tags: &[&str], items: Value) {
    let page = json!({
        "uid": {"uuid": id},
        "pageType": {"title": title},
        "tags": tags,
        "children": {"items": items}
    });
    std::fs::write(
        dir.join(format!("{id}.lepiter")),
        serde_json::to_vec(&page).unwrap(),
    )
    .unwrap();
}

/// a knowledge base with one page per `(id, title, body)`, each a single text snippet.
pub(crate) fn make_test_kb(pages: &[(&str, &str, &str)]) -> (TestDir, KnowledgeBaseIndex) {
    let dir = TestDir::new();
    for (id, title, body) in pages {
        let items = json!([{"__type": "textSnippet", "string": body}]);
        write_page(&dir, id, title, &[], items);
    }
    let index = KnowledgeBase::open(&dir).unwrap();
    (dir, index)
}

/// what `write` writes.
pub(crate) fn output_string(write: impl FnOnce(&mut Vec<u8>) -> io::Result<()>) -> String {
    let mut buf = Vec::new();
    write(&mut buf).unwrap();
    String::from_utf8(buf).unwrap()
}
