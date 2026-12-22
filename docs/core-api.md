# core api

## entry point

```rust
let index = lepiter_core::KnowledgeBaseIndex::open("./lepiter")?;
```

this reads the metadata of every page and no content. on the index:

- `page(id)`, `sorted_pages()`, `sorted_ids()`, `page_count()`: the pages
- `load_page(id)`: parses one page, and only that file
- `resolve_page_id_by_title(title)`: the page with a title, or that it is missing or ambiguous
- `search_hits(query, include_content)`: search, best match first
- `classify_link(kind, name)`: what a link points to: a page, an attachment, a url or nothing known
- `build_backlinks()`, then `backlinks_for(id)`: the pages linking to one
- `build_link_graph()`: every link between pages
- `scan_all_pages()`: links, broken links and unreadable pages from one pass over the content
- `orphan_ids`, `find_duplicate_titles`, `duplicate_ids`, `find_missing_attachments`: what `check` reports
- `attachment_resolver()`: attachment targets to paths inside the knowledge base
- `properties()`: what `lepiter.properties` says
- `index_issues()`: files that could not be read

## page keys

use `PageId` as the canonical key.
filenames are treated as storage detail/fallback.

## node model

the block-oriented model includes:

- `Heading`
- `Paragraph`
- `Text`
- `List`
- `Code`
- `Link`
- `Quote`
- `Rewrite`
- `Unknown`

`Unknown` preserves unsupported schema variants without crashing consumers.

## text and links

- `render_page_to_text(&Page)`, `render_nodes_to_text(&[Node])`: plain text for display
- `tokenize_inline(&str)`: the links, code, annotations, escapes and emphasis markers of a snippet's text
- `scan_inline_links(&str)`, `rewrite_inline_links(&str, f)`: only the links, to read or to replace
- `extract_link_targets(&[Node])`: every link target in a page's nodes
- `PageText::new(&Page)`: a page's text for searching. `contains` says whether it matches and `find` where
- `page_content_contains(&Page, needle)`: the same answer for a single search

## snippets

- `SNIPPET_TYPES`, `SnippetType::of(name)`: how each type is read, which fields hold its text, whether it can be edited
- `language_to_snippet_type(lang)`: the snippet type of a code fence's language
- `parse_node_from_raw(&Value)`: one snippet's json to a `Node`
- `collect_snippet_types_in_file(path)`, `collect_node_types_in_file(path)`: counts by type

## markdown

- `page_to_markdown(&Page, rewrite)`: a page as `export` writes it
- `MarkdownPage::parse(&str)`: reads that back; `snippets(rewrite)` gives the page's snippet json

[markdown.md](markdown.md) describes the format.

the rest is in the api docs (`cargo doc --no-deps --open`), and plugins are in
[plugins.md](plugins.md).

## probe example

```bash
cargo run -p lepiter-core --example probe -- ./lepiter
```

the probe prints:

- page ids and titles (sorted)
- observed node types with counts
- parse/index failures
