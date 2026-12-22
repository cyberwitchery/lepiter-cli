# architecture

this page says which module does what, and which rules hold across them. the
workspace has two crates: `lepiter-core` reads knowledge bases and knows
nothing about terminals, and `lepiter-cli` (in `lepiter-tui/`) is the binary
built on it.

## lepiter-core

- `index`: `KnowledgeBaseIndex`, the metadata of every page and the links between them
- `parse`: page json to `Page` and `Node`
- `snippet`: `SNIPPET_TYPES`, the one table of snippet types. the parser, the
  editor, import and the support matrix all read it
- `inline`: `tokenize_inline`, the only walk over inline text. it decides what a
  link, code or `{{…}}` annotation is, for the link index, the reader, export and
  import alike
- `render`: nodes to plain text
- `markdown`: the format of `export` and `import`, both directions
- `search`: the content search the reader and `search --full-text` share
- `model`, `properties`, `time`, `util`: the types above, `lepiter.properties`,
  timestamps and helpers
- `plugin`: the protocol of external snippet renderers and a macro for writing one

## lepiter-cli

- `cli/`: one file per subcommand (`info`, `list`, `ids`, `search`, `show`,
  `links`, `tags`, `check`, `export`, `import`). `cli/mod.rs` parses arguments and
  holds the list of subcommands the usage is built from. `cli/output.rs` is the
  only way to stdout, so a closed pipe ends every command quietly
- `tui/`: `state` is what is on screen and the operations on it, `input` the
  table of keys and what they do, `views` the drawing, `render` pages to styled
  lines, `edit` the editor, `plugins` the processes that render unknown snippets
- `page_file`: builds a new page's json and writes page files, for the editor and import
- `inline`, `highlight`: inline markdown and code colouring, for the reader and `show`

## the index

`KnowledgeBaseIndex::open` reads each page file's id, title, tags and time, and
`lepiter.properties`. page content is not kept: `load_page` parses one file when
asked. besides the metadata the index holds the page ids in title order, the
pages of each title, ids that more than one file claims, and what it could not
read. `build_backlinks` adds links in both directions, which takes a scan of
every page; the tui does that at start, so backlinks are there from the first page.

## the tui's caches

parsed pages, rendered pages and page text for the search are each in an lru
cache of a fixed size, so memory does not grow with the knowledge base.
[configuration.md](configuration.md) has the sizes.

## rules

- an unknown snippet type is never fatal: it becomes `Node::Unknown { typ, raw }`
- a page file that cannot be read does not stop the others. it is in
  `KnowledgeBaseIndex::index_issues`, and `check` reports it
- the editor changes only the field it edits; the rest of the page's json is
  written back as it was read
