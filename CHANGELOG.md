# changelog

all notable changes to this project are documented in this file.

## 0.13.0 - 2026-12-22

### added
- `lepiter-core`: `KnowledgeBaseIndex::open`, `KnowledgeBaseIndex::properties`
  (what `lepiter.properties` says, as `KbProperties`) and `PageMeta::from_file`
- `lepiter-core`: `PageText`, the searchable text of a page, and
  `find_ignore_case`
- `lepiter-core`: `SNIPPET_TYPES` describes each snippet type once (how it is
  read, which fields hold its text, its fence language), and
  `collect_snippet_types_in_file` counts a page's snippets by type
- `lepiter-core`: `tokenize_inline` splits a snippet's text into links, code,
  `{{…}}` annotations, escapes and emphasis markers; `unescape` is public
- `lepiter-core`: `page_to_markdown` and `MarkdownPage` write and read the
  markdown of `export` and `import`
- `docs/markdown.md` describes the format of `export` and `import`, and
  `docs/configuration.md` every environment variable

### deprecated
- `lepiter-core`: `KnowledgeBase` (use `KnowledgeBaseIndex::open`),
  `analyze_all` and `analyze_links` (use `scan_all_pages`), and
  `find_duplicate_ids` (use `duplicate_ids`)

### changed
- the reader's search and `search --full-text` match page content the same way:
  each block's own text, without markdown markers, and never across two blocks.
  a match's snippet comes from the block it is in, so every content hit has one
- `info --detail` counts a page's snippets by where they are rather than by name,
  so it lists types such as `wardleyMap` and `GraphQL` too
- `lepiter-core`: `language_to_snippet_type("element")` is `elementSnippet`
- **breaking**, `lepiter-core`: `KnowledgeBaseIndex`'s `pages`, `sorted_ids`,
  `index_issues` and `duplicate_ids` fields are private; read them with
  `page`, `page_count`, `sorted_pages`, `sorted_ids`, `index_issues` and
  `duplicate_ids`
- a corrupt or unreadable `lepiter.properties` is an index issue, so `check`
  lists it and exits with 1. a corrupt one was only a warning, and an
  unreadable one stopped `check` and `info`
- `info` reports index issues on stderr, as `check` does
- `import` reads only the frontmatter `export` writes: one `key: value` a line,
  `title` and `tags` in double quotes. it used to read more of yaml, and to drop
  what it could not read with a warning; now such a file is an error naming the
  line. the other files are still imported, and `import` exits with 1
- **breaking**, `lepiter-core`: `render_nodes_to_text_with`, `BlockEscaping`,
  `escape_block_start`, `unescape_block_start`, `is_standalone_link` and
  `parse_standalone_link` are private; use `page_to_markdown` and `MarkdownPage`
- the top-level usage lists each subcommand with its arguments and what it does;
  the flags are in `lepiter-cli <subcommand> --help`. the help overlay lists a
  mode's keys before the global ones
- help goes to stdout, so `lepiter-cli help | less` works
- `import` says how many of the pages it wrote replaced an existing file

### fixed
- `tui --help` prints the usage and an unknown flag exits with 2, as with every
  other subcommand; both were taken as the knowledge base path
- the editor shows the text snippet being edited as its source. it hid the
  markdown markers, so the cursor marked the wrong character after one
- `links`, `check`, backlinks, `export`, `show --open-links` and the reader agree
  on what is a link: one inside a `{{…}}` annotation is annotation text
  everywhere, and an annotation inside inline code is code
- `import` writes each page atomically, as the editor does, so an interrupted
  run leaves no half-written page
- the editor edits the field a code snippet's code is read from when that is
  `string`, `text` or `content`, instead of adding an empty `code`
- saving from the editor keeps the page file's permissions, and a new page gets
  the default ones; both used to end up readable by the owner only
- `info`, `ids`, `links`, `show` and `tags` stop quietly when the reader closes
  the pipe, as in `lepiter-cli links | head`, instead of panicking
- a command whose output cannot be written, say on a full disk, exits with an
  error
- `serde_json` is updated to 1.0.157, for RUSTSEC-2026-0649 and
  RUSTSEC-2026-0650

## 0.12.4 - 2026-12-05

### changed
- `lepiter-core`: `PageMeta::updated_at` and `Page::updated_at` are a
  `lepiter_core::Timestamp` instead of a chrono `DateTime<FixedOffset>`; chrono
  is unmaintained (RUSTSEC-2026-0543) and no longer a dependency

### fixed
- the editor reads a snippet's type from `type` as well as `__type`, as the
  reader does, so a snippet with only `type` is editable
- saving from the editor sets the page's `editTime`
- an escaped `\{{` in a heading no longer pulls the following lines into it

## 0.12.3 - 2026-11-04

### changed
- re-importing a markdown export written by 0.12.2 or earlier turns a carriage
  return in a title or tag into a space, as yaml reads it; export the page again
  to keep it
- `lepiter-core`: `past_backtick_run` is now public, and `parse_heading` no
  longer trims leading whitespace: `parse_heading("    # x")` is `None` where it
  was `Some((1, "x"))`
- the reader edits a pharoLink snippet's code and no longer offers example or
  changes snippets for editing as code, which wrote a `code` field Glamorous
  Toolkit does not read. `import` reads a ` ```example ` or ` ```changes `
  fence as a text snippet, like any fence language it does not know.
  `lepiter-core`: `is_code_snippet` and `language_to_snippet_type` follow suit,
  with `pharolink` as the pharoLink snippet's fence language

### fixed
- Glamorous Toolkit example and changes snippets are read as the
  `{{gtExample:…}}` or `{{gtChanges:…}}` text GT gives for them, naming the
  example, its options or the changes file: `show`, `show --json`, `search
  --full-text`, `export` and the reader showed an empty code block, and
  export→import turned each example into one GT cannot run. `import` brings
  them back as text snippets holding that annotation, which GT renders as the
  same example or changes view. a pharoLink snippet's code is shown as a
  ` ```pharolink ` code block where it was an unknown snippet, and comes back
  from `import` as a pharoLink snippet
- `export` writes every title and tag as a yaml string that `import` and any
  other yaml reader read back exactly: a line break, a control character or a
  `---` line in a title no longer adds keys, makes the file invalid yaml or
  loses the page on import
- `import` reads frontmatter as yaml does: single-quoted and escaped
  double-quoted strings, values folded over several lines, `#` comments, block
  sequences of tags, a comma inside a quoted tag and a quoted `id`. a key
  nested under another key is no longer read, and a value it cannot read (a
  block scalar, an anchor, a `!!` tag, a repeated key) is skipped with a
  warning naming the file and key. a malformed value, such as an unclosed
  quote, is skipped the same way and, when it is the only one, costs only its
  own line
- the reader reads a text snippet's headings line by line, as Glamorous Toolkit
  does: a line starting with `#` is a heading, and the lines below it are text
  again. a ` ``` ` code block, link or `{{…}}` annotation that spans lines stays
  whole: a `#` line inside one is not a heading, and one that opens on a
  heading's line belongs to that heading. links, emphasis and code are drawn on
  every line, a heading's own included, so a link on any of them is numbered. a
  `#` after leading spaces is text everywhere, and `export` keeps the spaces
- a large text snippet no longer stalls `show`, `check`, `export` or the
  reader while its links are found: unclosed `[[`, `[` or `(` and deeply
  nested link labels cost time in proportion to the snippet's length, where
  50 KB of unclosed `[[` took 2 s to `show`
- a large text snippet no longer stalls the reader or `show` while its emphasis
  and `{{…}}` annotations are found: unclosed `*`, `**`, `***` and `{{` cost
  time in proportion to the snippet's length, where 10 KB of `*a {{b ` took 5 s
- a text snippet whose first line is a bare `#` is no longer read as a heading
  of the lines below it: `show` and the reader keep it as written, and
  export→import no longer turns a `#` line above `# b` into `# # b`.
  `lepiter-core`'s `parse_heading` returns `None` for it
- a carriage return on its own or a NEL (U+0085) ends a text snippet's line,
  as in Glamorous Toolkit: `show` and the reader break the line there instead
  of printing the character raw or as a space, so a `#` line after one is a
  heading and a terminal no longer draws it over the line before. a bare `#`
  line that one ends no longer exports with the next line as `# # b`.
  `lepiter-core`'s `parse_heading` returns `None` for such a `#` line, and the
  new `normalize_line_ends` breaks lines the same way
- `show` breaks a code snippet's lines at a carriage return, on its own or
  before a line feed, as the reader does: it printed the character raw, so on
  a terminal the text after a lone one was drawn over the start of its line

## 0.12.2 - 2026-10-25

### changed
- re-importing a markdown export written by 0.12.1 or earlier keeps a link
  inside inline code or a ` ``` ` code block pointing at the exported `.md`
  file: those versions rewrote it on export, and `import` now leaves code as
  written
- a `[[…]]` link whose text is a page's title now reaches that page even when
  the text also reads as a page id, a `page:` target, a url or an attachment
  path, as in Glamorous Toolkit. `check`, `links`, backlinks, `export`, `show`
  and the reader used to take the other reading
- `lepiter-core`: `InlineLink` has a new public field, `name`: a wikilink's
  text as written between the brackets, untrimmed, or a markdown link's
  `target`. the struct is not `#[non_exhaustive]`, so code that builds an
  `InlineLink` or matches one without `..` has to name the new field.
  `rewrite_inline_links` now passes its callback that untrimmed text, `" c "`
  for `[[ c ]]` where it passed `"c"`

### fixed
- pages that share a title, ignoring case, now come in page id order, so
  `ids`, `list`, `search`, `links`, `check`, `show`, `export` and the reader
  give the same output on every run, and `export` writes each page to the same
  file every time
- a `[[…]]` or `[label](target)` inside inline code is code, as in Glamorous
  Toolkit: `check`, `links` and backlinks no longer count it, the reader shows
  it as code, and `export` and `import` leave it as written
- a ` ``` ` code block in a text snippet is code up to the next ` ``` `, or to
  the end of the snippet when none follows, as in Glamorous Toolkit: `check`,
  `links` and backlinks no longer count a `[[…]]`, `[label](target)` or
  `{{gtPage:…}}` inside it, the reader shows it as code, and `export` and
  `import` leave it as written
- inline code ends at a line break, as in Glamorous Toolkit, so the reader no
  longer shows the lines between a backtick and a matching one on a later line
  as code
- `check`, `links` and backlinks count a `{{gtPage:…}}` annotation as a link to
  the page it names, unless its `db=` names another knowledge base, so a page
  reached only that way is no longer an orphan
- a `[[…]]` link names the page titled exactly as written between the
  brackets, as in Glamorous Toolkit, so `[[Title ]]` reaches a page titled
  `Title ` instead of counting as broken and leaving that page an orphan
- `G` in the page view scrolls so the page's last line sits at the bottom of
  the view; it used to scroll past the end and leave the view blank

## 0.12.1 - 2026-10-14

### changed
- re-importing a markdown export written by 0.12.0 or earlier can change some
  link snippets, since `import` now reads them with the page's link grammar
  (backslash escapes, balanced brackets, `[[…]]` first). a backslash before
  punctuation in a url is read as an escape, so `\\server\share\file.txt`,
  `..\..\docs\a.md` and `C:\Users\foo\.config\x.json` each lose one, and a url
  loses any whitespace at either end. a label with an unbalanced bracket, a
  leading `[` that pairs into `[[…]]` or a trailing backslash, or a url with an
  unbalanced `(`, comes back as a text snippet, and a text snippet that is
  exactly one link whose url balances its parentheses comes back as a link
- `export` now writes a text snippet inside a list item that is exactly one
  link with a leading backslash, `- \[label](url)`, as it already did outside
  a list, so `import` can tell it from a link snippet; a markdown viewer shows
  it as literal text. earlier versions wrote both as `- [label](url)`, which
  `import` now reads as a link snippet where it used to read both as text

### fixed
- a link snippet now survives `export` and `import`, unless its text or url
  holds a newline, or its url holds a carriage return and starts or ends with
  whitespace. `export` wrote `[text](url)` as it came, so a `[` or `]` in the
  text, or a space, a tab or an unbalanced parenthesis in the url, gave a line
  no markdown reader takes for that link, and `import` turned the snippet into
  text or cut its url short. brackets and backslashes in the text are now
  escaped, and a url that can't be written bare, such as one with a space or
  an unbalanced parenthesis, is written as `<url>`. `<url>` can't hold a line
  ending, so a url with one is written bare unless it starts or ends with
  whitespace, with a leading `<` and unbalanced parentheses backslash-escaped.
  a backslash in a url that comes before punctuation or ends it is doubled
  (`C:\Users\foo\.config` is written `C:\Users\foo\\.config`); any other url
  is written exactly as before. `import` reads the line with the same link
  grammar as the rest of the page, so a link whose url balances its
  parentheses, like `https://en.wikipedia.org/wiki/Foo_(bar)`, comes back as a
  link snippet instead of text
- `import` reads a list item back as the snippets `export` wrote for it. it
  used to join the item's lines into one text snippet, so a code snippet in a
  list item came back as text, with a leading backslash dropped from each line
  and links to exported pages rewritten inside the code. the code blocks,
  quotes, nested lists, link snippets and unknown snippets in a list item now
  come back as those snippets, the item's first snippet holding the rest as
  its children, and code is read exactly as written. a list nested inside an
  item, such as `- a` followed by `  - b`, comes back as a nested list, and a
  list nested more than 16 levels deep is read as text below that depth
- `import` no longer drops the rest of a page after a code fence that is never
  closed. the fence line comes back as a text snippet and the lines after it
  are read as usual
- `[label](<target>)` is now read as a link to `target`, with any spaces and
  parentheses the brackets hold. it used to keep the brackets as part of the
  target, or was no link at all when they held an unbalanced parenthesis.
  affects both the `show` output and the interactive reader
- code highlighting in the reader and in `show` now follows comments and
  strings across lines, so a multi-line pharo comment, javascript `/* … */`
  comment or template string, python docstring or shell heredoc is coloured
  as a whole, not just its first line. in smalltalk, yaml and shell
  single-quoted strings a backslash is a plain character, so `'C:\'` no
  longer runs to the end of the line, and smalltalk and yaml read `''` as a
  quote. a javascript regex literal is coloured as a string, so a backtick or
  `/*` inside one no longer starts a template or a comment
- the reader shows each line of a multi-line text snippet, quote or heading
  on a row of its own instead of running them together, and gives every
  quote line its own `>` marker
- `show` in a terminal reads code blocks the way they are written: a snippet
  holding a line of three backticks no longer ends its block early and
  colours the rest of the page as code, and code inside a list item is
  highlighted. the output no longer ends with an extra blank line
- code highlighting in the reader and in `show` starts a shell comment only
  at a `#` that begins a word, and a yaml comment only at a `#` that follows
  a space or a tab or starts the line, so `$#`, `${#arr[@]}`, `${path##*/}`
  or `a#b` in shell, or `http://x/#frag` in yaml, no longer colours the rest
  of the line as a comment
- shell highlighting in the reader and in `show` follows quotes nested in
  `$(…)`, `${…}` and backquotes, so `x="$(echo "a b")"` no longer ends its
  string early and recolours the rest of the snippet, and the `#` in
  `x=$(date)#tag` no longer starts a comment
- yaml highlighting in the reader and in `show` reads strings as yaml does:
  a quote inside a plain value, as in `don't`, `5"` or `O'Brien`, no longer
  colours the rest of the line as a string and hides the comment after it, a
  quoted string can run across lines but not past a `---` or `...` document
  marker, and the indented body of a `|` or `>`
  block scalar is coloured as a string, so a `#` or a quote in it no longer
  starts a comment or a string

## 0.12.0 - 2026-09-12

### added
- backslash escapes in page prose, so markup can be told to stop: `\*` `` \` ``
  `\[` `\]` `\(` `\)` `\{` `\}` and the rest of ascii punctuation now render as
  the bare character with no backslash shown. writing `\*not emphasis\*` used to
  italicise the phrase *and* leave both backslashes in the line, and
  `\[not a link](x)` still became a link; a code span was the only way to write a
  literal asterisk or bracket. a backslash before anything else — a letter, a
  digit, whitespace, a non-ascii character, or the end of the line — is still
  ordinary prose, so windows paths and `\n` in a sentence read exactly as
  before, and a backslash inside a code span stays literal, as does one inside a
  `{{annotation}}`, a link's target or a `[[wiki link]]`. a markdown link's
  label is display text and follows the same rule as prose, so `[a\*b](x)` and
  the `a\*b` beside it both render `a*b`. affects both the `show` output and the
  interactive reader

### changed
- when a render plugin crashes, exits, times out, or answers with an unreadable
  line, the reader now shows the tail of what that plugin wrote to its own
  stderr next to the error, instead of discarding it. what the plugin wrote
  since it last answered a request is preferred, so a chatty plugin's routine
  log is not offered as the reason for a later hang; a plugin that dies without
  writing anything about the request that failed reports its last words from
  before it instead.
  `LEPITER_PLUGIN_STDERR_BYTES` caps how much is kept (default `2048`, `0`
  discards stderr as before)
- when every attempt at a plugin render fails, the reader lists each distinct
  failure instead of only the last, so a first attempt's diagnostic is no longer
  replaced by a bare timeout from the retry

### fixed
- the release workflow's supply-chain gate now checks the `lepiter-cli` binary,
  which it had never checked. `cargo cyclonedx` writes one sbom per workspace
  member, so the old `--override-filename` gave both members the same name and
  the collection step's `mv` destroyed one of them; both surviving files were
  rooted at `lepiter-core`, and `--fail-on added-components` compared that crate
  against itself while `ratatui`, `crossterm` and the other 170-odd dependencies
  the binary alone pulls in went ungated. each sbom is now named for the crate it
  describes, and the approved baseline for the binary is recorded for the first
  time in `sbom/lepiter-cli.cdx.json` (`sbom/lepiter-tui.cdx.json` named a
  directory, not a crate, and is gone)
- `![alt](target)` is now read as an image. the reader used to leak the `!` as
  literal text and show the rest as an ordinary link, so a picture written in a
  text snippet came out as `!alt (attachments/x.png)`. the alt text is now what
  is shown, styled apart from a link, and the target is listed and followable
  exactly as a link's is — `enter` on it in the reader opens the attachment.
  `[![alt](img.png)](page:x)` still resolves the outer target, `\![a](b)` is
  still a link, and an image inside a `{{annotation}}` is still annotation text.
  affects both the `show` output and the interactive reader
- a run of three asterisks is now a marker in its own right: `***bold italic***`
  opens bold and italic together and is closed only by another run of three, so
  none of its asterisks survive into the line. mixing marker widths used to leak
  them into the rendered text — `**a ***b*** c**` came out as a bold `a **`, a
  bold-italic `b` and a plain ` c**`, `***a**` came out as a bold `*a`, and
  `****x****` dropped its opening asterisks while keeping the closing four. a run
  of four or more asterisks is literal text, as is any run with no matching
  closer. affects both the `show` output and the interactive reader
- a lone `*` in prose no longer italicises the rest of the line. writing `we
  shipped 3 * 4 configs`, ending a sentence with a footnote marker, or leaving a
  `**` unclosed handed everything after it to emphasis. `**` and `*` now open
  emphasis only when a marker of the same length closes it later on the line,
  and a marker is read as an opener only when text follows it and as a closer
  only when text precedes it, so an asterisk with a space on either side is
  literal. affects both the `show` output and the interactive reader
- a lone `` ` `` in prose no longer styles the rest of the line as code, and
  inline code can now contain a backtick. any paragraph that merely mentioned a
  single backtick lost everything after it to the code style, and there was no
  way to write a code span holding one. a code span now opens on a run of
  backticks and closes at the next run of the same length, so `` ``a ` b`` ``
  reads as code containing a backtick, a run of two or more opens one span
  rather than an empty one, and an opening run with no matching closer stays
  literal text. content is taken verbatim, without CommonMark's stripping of a
  single leading and trailing space. affects both the `show` output and the
  interactive reader
- an asterisk inside `` ` `` backticks is no longer eaten and no longer restyles
  the rest of the line. reading a page containing `` `**kwargs` `` or `` `a * b` ``
  showed the code with the asterisks deleted, and the emphasis it switched on
  carried past the closing backtick — the text after a `` `**kwargs` `` span was
  rendered bold to the end of the line, and a line mixing `` `a * b` `` with a
  real `*italic*` had the emphasis land on the wrong words. affects both the
  `show` output and the interactive reader
- a `[label](target)` link whose label contains balanced brackets is now
  recognised. `[a [b] c](t)` was previously not seen as a link at all, so its
  target was invisible to `check`'s broken-link report and to backlinks, and
  export and import left it unrewritten. a linked image, `[![alt](img.png)](href)`,
  was worse than invisible: it was read as a link to `img.png`, so `check`
  validated the image source as if it were the link's destination and the export
  rewriter would rewrite the image source while leaving `href` untouched. the
  image source is now left alone and `href` is the target
- the reader now opens the link target that `check`, backlinks and the export
  and import rewriters resolve. reading a page, the `show` output and the
  interactive reader located links with a grammar of their own, so on a linked
  image — `[![alt](img.png)](href)` — the reader highlighted and opened the
  image source while the rest of the tool resolved `href`. surrounding
  whitespace is now trimmed from a displayed and opened target, `[a]( t )`
  opens `t`, and a link with no target at all, `[a]()` or `[[ ]]`, is shown as
  the plain text it is instead of as an empty link the reader offered to open

## 0.11.0 - 2026-08-17

### added
- `is_standalone_link()` public function in lepiter-core reports whether a line
  is one `[label](target)` markdown link and nothing else — the shape `import`
  reads back as a link snippet

### fixed
- a `[label](target)` link whose target contains balanced parentheses, such as
  `[Ruby](https://en.wikipedia.org/wiki/Ruby_(programming_language))`, is no
  longer cut short at the first `)` inside it — for that url, the closing `)`
  was dropped. the shortened url reached backlinks and `check`'s broken-link
  report, the reader displayed and opened it, and export and import rewrote the
  link over the short span, leaving the unmatched `)` behind as loose text
  (`see [Ruby](page:abc)) here`). a target whose parentheses never balance is
  now not recognised as a link at all, instead of being silently truncated
- `check` no longer silently swallows a corrupt or unreadable
  `lepiter.properties`. a malformed file could previously cause `check` to report
  the table-of-contents page as a false orphan and exit 1 with no mention of the
  real problem; it now prints a warning naming the file, and an unreadable
  (but present) file surfaces an error instead of being ignored. `info` reports
  the same warning on a malformed file
- a text snippet whose whole content is a single markdown link, such as
  `[label](https://example.com)`, now comes back from `export` -> `import` as a
  text snippet. it previously turned into a link snippet, changing the note's
  type behind the reader's back

### changed
- `KnowledgeBaseIndex::orphan_ids` takes the table-of-contents id as
  `Option<&str>` instead of `&str`. an absent id was previously spelled as an
  empty string by one caller and `<none>` by the other, both used as lookup
  keys; the absence is now in the type

## 0.10.0 - 2026-08-07

### added
- `check` now reports duplicate page ids. when two `.lepiter` files resolve to
  the same page id, one page was silently dropped from the index, search, links,
  and export with no diagnostic; `check` now lists the shared id and the files
  claiming it (a `duplicate_ids` section in the text report, a `duplicate_ids`
  array in `--json`) and exits non-zero
- `search --full-text` now shows a matching-context snippet for each content
  hit, so you can see why a page matched without opening it. the snippet appears
  as a `snippet` field in `--json`, a fourth column in `--tsv`, and an indented
  line beneath the match in the default table. a snippet is always a single line
  — line breaks and tabs in the page content are flattened to spaces — so a
  `--tsv` row stays one record and the default table stays readable even for
  pages authored with windows line endings. title and tag hits show an empty
  snippet, matching the tui

### fixed
- `[[Title]]` wikilinks and `page:`/`title:` links now require an exact title
  match instead of silently binding to a substring, so `[[Rust]]` no longer
  resolves to a page titled "Rust Programming". this stops `check` from hiding
  a genuinely broken link behind a fabricated graph edge, prevents wrong
  backlinks and TUI navigation, and keeps incorrect links out of exported
  markdown. the interactive `show <title>` and `links --for <title>` lookups
  keep their convenient substring matching
- `check` now lists every page that references a missing attachment. when
  several pages pointed at the same missing file, only one arbitrary page was
  reported, so fixing that page and re-running surfaced the next one with the
  same error. a page referencing the same missing file more than once is still
  reported once, and the `missing_attachments` count (text and `--json`) counts
  referencing pages
- `export`→`import` round-trip no longer silently converts some code snippets to
  plain text; all recognized code snippet types now round-trip losslessly
- a text snippet survives `export`→`import` as one snippet: line breaks and
  blank lines inside it no longer split it, and empty or whitespace-only
  snippets are no longer dropped. the same holds for headings and block quotes
- markup-looking content keeps its type through the round trip: prose reading
  `- like a list`, opening with a ```` ``` ```` fence or reading
  `[[unknown: …]]`, and a code snippet whose body quotes a fence. `show`,
  `search --full-text` and the tui print all of it the way the page has it
- `import` no longer drops a ```` ```diff ```` block that has no `-`/`+` lines
- `import --help` now states which parts of a page do not survive the round trip
- list items with sub-bullets or multiple content blocks are no longer truncated
  to their first line when a page is parsed; the nested content now appears in
  rendered, searched, and exported output
- code snippets are now highlighted with language-aware comment and string
  rules. pharo and gemstone `"…"` comments render as comments instead of green
  string literals (and an apostrophe inside such a comment no longer mis-colours
  the rest of the line), shell-command snippets recognise `#` comments, and
  `/* … */` block comments are highlighted
- the `ids`, `export`, and `import` subcommands now reject unknown `-`/`--`
  flags with an `unknown flag` error, matching the other subcommands. previously
  `export --typo out/` silently treated `--typo` as the output directory (and
  could create one named `--typo`), and `ids --bogus` tried to open a knowledge
  base literally named `--bogus`
- `lepiter-core`: `page_content_contains()` is now genuinely case-insensitive as
  documented. it only ever lowercased the page text, so a needle containing any
  capital letter — `"Hello"` against a page reading "Hello World" — could never
  match. cli and tui search already lowercased queries before calling it, so
  their behaviour is unchanged; this fixes the function for library callers
- `-h`/`--help` now prints usage for every subcommand. previously only `export`
  and `import` understood it; `check`, `ids`, `info`, `links`, `list`, `search`,
  `show`, and `tags` reported it as an unknown flag and exited 2
- `info` now takes the *first* path argument as the knowledge base, like every
  other subcommand. `info a b` previously read `b` and silently ignored `a`,
  while `list a b` read `a`
- `import` now warns on stderr when a page's `updated_at` frontmatter date can't
  be parsed, instead of silently discarding the timestamp

## 0.9.0 - 2026-07-05

### added
- `import` subcommand: converts exported markdown files (with yaml frontmatter)
  back into lepiter page json files. parses heading, paragraph, code, list,
  link, quote, and rewrite nodes. rewrites `.md` link targets back to internal
  `page:` references using the frontmatter id map from sibling files.
  unknown snippet types exported as `[[unknown: TYPE]]` markers are passed
  through with the original `__type` preserved. binary attachments are not
  copied (picture snippet references are kept but files must be restored
  separately)
- `export` subcommand: bulk-exports all pages to a directory of markdown files
  with yaml frontmatter (title, id, tags, updated_at) and rewritten internal
  links. wikilinks and `page:` links that resolve to known pages are converted
  to relative `.md` paths; unresolvable links are left as-is

### fixed
- `import`: a stray single quote in a file's yaml frontmatter no longer crashes
  the entire import run; the offending value is now read literally
- `import`: a frontmatter `id` containing `/`, `\`, or `..`, or an absolute
  path, is now rejected (with a warning) instead of writing the page outside the
  target knowledge base directory
- `import`: two input files sharing the same frontmatter `id` no longer silently
  overwrite each other; the first file (by filename order) is kept and the
  duplicate is skipped with a warning
- `import`: `bash`/`sh`/`shell` code fences are no longer upgraded to
  `shellCommandSnippet` — only the native `shellcommand` fence maps to that
  type. standard shell fences now correctly round-trip as `textSnippet`
- `export`: slug deduplication now tracks globally assigned slugs, preventing
  cross-base collisions (e.g. pages "Alpha", "Alpha", "Alpha-2" no longer
  produce two files named `alpha-2.md`)
- `search`, `list`, and `show` now reject unknown `--flags` with an error and a
  non-zero exit, matching the other subcommands, instead of silently treating a
  typo'd flag as the query or a positional path (e.g. `search --full-tekst fox`
  no longer runs a search for the literal text `--full-tekst`)

### changed
- `check --json` output now includes a top-level `"ok"` boolean so machine
  consumers can check knowledge base health without inspecting every array
- search: reuse a single buffer in `node_text_contains` instead of allocating a
  lowercased string per node per page
- tui: use `sort_by_cached_key` in `rebuild_visible_ids` to pre-compute sort
  keys once instead of repeated hash-map lookups during comparisons
- `register_page` uses binary insertion (`partition_point`) instead of
  re-sorting the entire id list on every call

### added
- `check` subcommand: detects duplicate page titles (case-insensitive) that cause
  ambiguous link resolution. reports the shared title and all page ids involved
- `check` subcommand: validates that attachment files referenced in page content
  exist on disk. reports the source page, attachment target, and resolved path
  for each missing attachment
- `KnowledgeBaseIndex::find_duplicate_titles` and `find_missing_attachments`
  methods in `lepiter-core` for programmatic access to the new checks

### changed
- `check` subcommand: now surfaces `index_issues` (metadata parse failures from
  `open()`) alongside `load_errors`. both appear in plain-text and `--json`
  output and count toward exit status 1
- `check` subcommand: now surfaces page-load errors (e.g. corrupted JSON files)
  instead of silently skipping them. load errors appear in plain-text output and
  in the `load_errors` array in `--json` output. pages that fail to load are
  counted as issues (exit status 1)
- `check` and `info --detail` share a single `analyze_links` implementation in
  `lepiter-core` instead of duplicating the link-analysis loop

### added
- `check` subcommand: validates knowledge base integrity by detecting broken
  internal links (forward links pointing to non-existent pages) and orphan pages
  (pages with no incoming backlinks). supports `--json` for structured output.
  exits with status 1 if any issues are found, making it suitable for CI
- `tags` subcommand: lists all unique tags with page counts (sorted by count
  descending). supports `--for <tag>` to list pages matching a tag
  (case-insensitive), `--json` for structured output, and `--tsv` for
  script-friendly tab-separated values
- `links` subcommand: outputs the page link graph with statistics (total links,
  most-linked pages, isolated pages). supports `--json` for structured output
  with nodes and edges arrays, `--dot` for graphviz DOT format, and
  `--for <page>` to show only links involving a specific page (ego graph)
- `info --detail` flag: shows broken wikilinks, orphan pages (no incoming links),
  tag distribution, and snippet type breakdown
- `info --json` flag: outputs all info data as JSON (combinable with `--detail`)
- `--json` flag for `list`, `search`, and `show` subcommands: outputs
  structured JSON matching the existing `info --json` pattern
- `plugin_loop_io` function accepts generic `BufRead`/`Write`, making the plugin
  SDK testable without spawning a subprocess and usable by embedders with custom
  IO. `plugin_loop` is now a thin convenience wrapper over `plugin_loop_io`
- unit tests for the IPC protocol: valid request, malformed JSON, empty lines,
  handler error propagation, serialization roundtrip, multiple requests

### changed
- content search (`search_hits` with `include_content=true`) now checks each
  node individually instead of rendering the full page to a string; this avoids
  a large allocation per non-metadata-matched page and terminates early on first
  match. new `page_content_contains` helper in `render.rs`
- `update_backlinks_for()` now maintains a forward links map alongside the
  backlinks map, making incremental backlink updates O(outgoing_links) instead
  of O(total_backlink_entries)
- the full-text search index (`text_index`) is now a bounded LRU cache instead
  of an unbounded `HashMap`, preventing memory growth in long-running TUI
  sessions with large knowledge bases. the default cap is 512 entries,
  configurable via `LEPITER_TUI_TEXT_INDEX_CACHE`
- `collect_text_fragments` uses a character budget instead of a fragment count
  limit, stopping collection once `MAX_WORD_SNIPPET_CHARS` (1200) is reached;
  the former `MAX_TEXT_FRAGMENTS` constant is removed

### fixed
- navigation history (`h` to go back) is now capped at 200 entries, matching
  the undo stack cap; previously it grew without bound during long sessions

## 0.8.0 - 2026-05-21

### changed
- search results are now ranked by relevance: title/id matches appear first,
  then tag matches, then content matches; within each tier results are sorted
  alphabetically by title. `SearchMatchKind` is refined from `Meta`/`Content`
  to `Title`/`Tag`/`Content`, with a `score()` method and an `is_meta()` helper

### changed
- `PageMeta` now pre-computes `id_lower` and `tags_lower` fields, eliminating
  per-keystroke `to_lowercase()` allocations in `page_meta_match_kind` during search
- deduplicated `lower_byte_to_raw_byte` helper (was identically defined in both
  `main.rs` and `render.rs`, now lives in `util.rs`)
- simplified `extract_attachment_relative` first branch from a confusing
  `Some(rest).map(|_| target)` pattern to a direct `starts_with` check
  (behaviour unchanged)

### added
- page creation from the TUI: press `n` in list mode to create a new page;
  type a title and press Enter to create a minimal `.lepiter` page (with a
  fresh UUID and an empty text snippet), then immediately enter edit mode
- snippet insertion in edit mode: press `Ctrl+A` to append a new empty text
  snippet to the current page; the cursor moves to the new snippet
- `KnowledgeBaseIndex::register_page()` public method to add a page to the
  index at runtime and re-sort the id list
- within-page content search: press `/` in page mode to search, `n`/`N` to
  cycle through matches, `Esc` to clear; matches are highlighted in the
  rendered page with the current match distinguished from other matches
- backlinks index: `KnowledgeBaseIndex::build_backlinks()` computes a reverse
  link index at load time, mapping each page to the set of pages that reference
  it via link nodes, inline `[label](target)` links, or `[[wiki]]` links
- `B` key in page mode displays incoming links (backlinks) for the current page
  in a navigable list; press Enter to open a linking page or Esc to return
- `extract_link_targets()` public function in lepiter-core extracts raw link
  target strings from a node tree (explicit links and inline markdown links)
- `O` key in page mode opens the current page via a user-configured external
  command (`LEPITER_OPEN_CMD`); the command receives the page id and file path as
  environment variables (`LEPITER_PAGE_ID`, `LEPITER_PAGE_PATH`)

### changed
- `LruCache` internals replaced: `HashMap` + `VecDeque` consolidated into a single `IndexMap`,
  eliminating duplicate key storage and improving cache-line behaviour for LRU promotion
- `extract_type`, `parse_heading`, and `is_code_snippet` are now public in lepiter-core;
  the TUI reuses them instead of maintaining separate copies
- the TUI now recognises `exampleSnippet`, `changesSnippet`, and
  `robocoderMetamodelSnippet` as editable code snippets (previously only 5 of 8 code
  snippet types were handled)
- syntax highlighting tokenizer no longer allocates a `String` per token or a `Vec<char>` per
  line; `CodeToken` now borrows `&str` slices directly from the source text

### fixed
- `show --open-links` now captures inline `[text](url)` and `[[wiki]]` links embedded
  in paragraph, heading, quote, and text nodes; previously only standalone link blocks
  were collected
- list items with multi-line content (code blocks, multiple paragraphs) now render all lines
  with proper indentation instead of truncating to the first line (TUI and plain-text renderers)
- edit-mode autosave now uses atomic writes (temp file + rename) to prevent page JSON
  corruption on crash or disk-full conditions
- `jsonSnippet` and `yamlSnippet` now render as code blocks with correct language
  tags instead of falling through to Unknown nodes
- transient plugin failures (timeout/crash) are no longer permanently cached in the LRU;
  subsequent renders for the same snippet retry the plugin instead of returning a stale error

## 0.7.0 - 2026-04-26

### changed
- editor paragraph lines now render full inline markdown (bold, italic, code, links)
  instead of only annotation highlighting
- `sorted_pages_by_title()` replaced by `sorted_pages()` which uses a cached title-sorted
  ordering computed once at `open()` time; `KnowledgeBaseIndex` now exposes `sorted_ids: Vec<PageId>`
- plugin child processes are now killed and reaped on exit (Drop impl for PluginProcess)
- `LruCache` accepts any key type implementing `Eq + Hash + Clone`, not just `String`
- plugin render cache now uses the shared `LruCache` instead of a hand-rolled implementation
- search filtering and title sorting no longer allocate a temporary String per page on every
  keystroke; the lowercased title is cached on `PageMeta` at parse time

### added
- `?` key opens a help overlay showing all keybindings for the current mode; dismiss with `Esc` or `?`
- PageUp/PageDown keys in page mode scroll by half a screen

### fixed
- plugin request timeout (`LEPITER_PLUGIN_TIMEOUT_MS`) is now enforced: a hung plugin no longer
  freezes the TUI indefinitely. Timed-out plugins are killed and respawned automatically before
  retrying.
- pressing `G` (jump to bottom) then `k`/Up no longer leaves the user stuck; `page_scroll`
  is clamped to content length before applying scroll deltas
- search snippets and match highlighting no longer silently break for pages with non-ASCII
  content (byte offsets from lowercased text are now correctly mapped back to the raw text)
- pressing Esc in search mode now clears the search and restores the full page list
- `page:Title` links now fall back to title resolution when the target is not a page ID
- `G` (jump to bottom) no longer wraps `page_scroll` on `u16` cast, fixing garbled scroll position
- plugin cache now uses LRU eviction instead of arbitrary hash-order eviction
- plugin IPC no longer spin-waits at 100% CPU when a plugin process crashes mid-request
- `LEPITER_PLUGIN_CACHE=0` now correctly disables the plugin cache even when the config file
  is missing or contains invalid JSON (was silently clamped to 1)
- code highlighting now correctly handles escaped backslashes in string literals
  (e.g. `"path\\to\\file"` no longer bleeds color past the closing quote)

## 0.6.0 - 2026-03-03

### added
- tui edit mode for text/code snippets with autosave and undo
- inline edit view: selected snippet highlighted in-page with a cursor marker
- edit-time syntax highlighting for code blocks
- annotation highlighting in text (`{{annotation:...}}`)
- editor documentation (`docs/editor.md`)

### changed
- non-editable snippets are tinted with a light yellow background in edit view
- read-only snippets are explicitly non-editable in the editor

### fixed
- multiline cursor tracking now handles `\\r` line breaks correctly

## 0.5.0 - 2026-03-01

### added
- `AttachmentResolver` for attachment path resolution and missing-file reporting
- external snippet renderers via ipc (`LEPITER_PLUGIN_CONFIG`)
- plugin sdk types + `lepiter_plugin_main!` macro
- tui snippet editor for text/code with auto-save and undo
- tui external snippet renderer hook via `LEPITER_PLUGIN_CONFIG` (experimental)

## 0.4.0 - 2026-02-28

### added
- bounded tui caches for large knowledge bases:
  - parsed page lru cache
  - rendered page lru cache
  - env configuration:
    - `LEPITER_TUI_PARSED_CACHE` (default `128`)
    - `LEPITER_TUI_RENDERED_CACHE` (default `128`)

### changed
- tui search now behaves as always-on full-text:
  - title/id/tags + content matches
  - incremental background indexing during typing and idle frames
  - content-hit snippet previews in list results
  - opening a content-hit result jumps to the first visible match when possible
- tui list footer now shows full-text index progress and cache occupancy

## 0.3.0 - 2026-02-26

### added
- shared search/title-resolution api in `lepiter-core`:
  - `filter_page_ids`
  - `search_hits`
  - `resolve_page_id_by_title`
  - `SearchMatchKind`, `SearchHit`, `TitleResolution`
- probe unknown-type introspection output (`unknown node types` section)
- probe markdown matrix output mode: `--matrix-md`
- snippet matrix refresh script: `scripts/refresh_snippet_matrix.sh`
- ci snippet-matrix drift check job
- manual snippet-matrix refresh workflow (`workflow_dispatch`)
- snippet parsing support:
  - `pictureSnippet` -> `Node::Link` (media url + caption-aware label)
  - `youtubeSnippet` -> `Node::Link` (`youtubeUrl`)
  - `elementSnippet` -> `Node::Code` (best-effort `code` extraction)
  - `pharoRewrite` -> `Node::Rewrite` (search/replace diff-style block)
  - `wordSnippet` -> `Node::Paragraph` (deterministic text extraction)
- fixture corpus page covering media/element snippets:
  - `lepiter-core/tests/fixtures/corpus/page-media.lepiter`
  - `lepiter-core/tests/fixtures/corpus/page-rewrite.lepiter`
  - `lepiter-core/tests/fixtures/corpus/page-word.lepiter`
- generic open plumbing:
  - target classification api in core (`LinkTargetKind`, `classify_link_target`)
  - tui link-follow can open external urls and attachments using `open` crate
  - `show --open-links` prints resolved link kinds for page links

### changed
- tui/cli search and title resolution now consume shared `lepiter-core` logic
- `docs/snippet-support-matrix.md` is now generated from probe output
- local `scripts/ci.sh` now validates snippet matrix docs are up to date

## 0.2.0 - 2026-02-26

### added
- cli subcommands: `show`, `list`, `ids`, `search`
- `show` defaults to title lookup; `--id` enables explicit id/uuid lookup
- `list` and `search` pretty table output, with `--tsv` for script use
- ansi markdown rendering in `show` with inline emphasis and code highlighting
- checked-in fixture corpus under `lepiter-core/tests/fixtures/corpus`
- ci unsafe gate via `unsafe-budget`
- release workflow with multi-platform binary packaging, sbom, and publish steps

### changed
- windows release packaging now uses `zip` (`Compress-Archive`) instead of `tar`
- parser list handling avoids duplicate list-item rendering in plain output

### fixed
- fixture tests no longer depend on large untracked corpus data
- release msvc packaging path handling failure
