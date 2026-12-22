//! core data model and parser for lepiter knowledge bases stored as page json files.
//!
//! # scope
//! - scans a lepiter directory and builds a metadata index keyed by page id.
//! - loads and parses individual pages lazily by id.
//! - converts page snippet trees into a stable block-oriented node model.
//! - preserves unknown node types as [`Node::Unknown`] to keep consumers resilient.
//! - provides a plugin sdk for external snippet renderers (`plugin` module).
//!
//! # example
//! ```no_run
//! use lepiter_core::KnowledgeBaseIndex;
//!
//! # fn main() -> anyhow::Result<()> {
//! let index = KnowledgeBaseIndex::open("./lepiter")?;
//! for page in index.sorted_pages() {
//!     println!("{} - {}", page.id, page.title);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # plugin sdk
//! ```no_run
//! use lepiter_core::plugin::{PluginRequest, PluginResponse};
//! use lepiter_core::lepiter_plugin_main;
//!
//! fn handle(req: PluginRequest) -> PluginResponse {
//!     if req.typ != "wardleyMap" {
//!         return PluginResponse::error("unsupported type");
//!     }
//!     PluginResponse::ok(vec!["example".to_string()])
//! }
//!
//! lepiter_plugin_main!(handle);
//! ```

mod index;
mod inline;
mod model;
mod parse;
mod properties;
mod render;
mod search;
mod snippet;
#[cfg(test)]
mod test_dir;
mod time;
mod util;

pub mod plugin;

#[allow(deprecated)]
pub use index::KnowledgeBase;
pub use index::{
    BrokenLink, DuplicateId, DuplicateTitle, KnowledgeBaseIndex, LinkAnalysisResult, LinkEdge,
    LinkGraph, MissingAttachment, PageLoadError,
};
pub use inline::{
    InlineKind, InlineLink, InlineLinks, InlineToken, InlineTokens, LinkKind, code_block_at,
    code_span_at, past_backtick_run, rewrite_inline_links, scan_inline_links, tokenize_inline,
    unescape,
};
pub use model::{
    AttachmentError, AttachmentResolver, LinkTargetKind, Node, Page, PageId, PageMeta, ParseIssue,
    ResolvedAttachment, SearchHit, SearchMatchKind, TitleResolution,
};
pub use parse::{
    collect_node_types_in_file, collect_snippet_types_in_file, extract_type, parse_heading,
    parse_node_from_raw,
};
pub use properties::KbProperties;
pub use render::{
    BlockEscaping, closes_fence, escape_block_start, is_standalone_link, normalize_line_ends,
    normalize_text, open_fence, parse_standalone_link, render_nodes_to_text,
    render_nodes_to_text_with, render_page_to_text, unescape_block_start,
};
pub use search::{PageText, find_ignore_case, page_content_contains};
pub use snippet::{
    SNIPPET_TYPES, SnippetKind, SnippetType, is_code_snippet, language_to_snippet_type,
};
pub use time::Timestamp;
pub use util::extract_link_targets;

#[macro_export]
macro_rules! lepiter_plugin_main {
    ($handler:path) => {
        fn main() -> std::io::Result<()> {
            $crate::plugin::plugin_loop($handler)
        }
    };
}
