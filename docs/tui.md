# tui behavior

## modes

- `List`: full-screen page index
- `Search`: filtered list input state
- `Page`: full-screen page reader
- `PageSearch`: in-page search input state
- `Backlinks`: pages linking to the current page
- `NewPageTitle`: title input for a new page
- `Edit`: snippet-level editor (text/code only)

`?` toggles a per-mode help overlay in every mode.

## search

- trigger with `/` from any mode
- always-on full-text matching:
  - title, id, tags
  - page content (incrementally indexed in background)
- content matches show snippet previews in the list
- opening a content-hit result attempts to jump to first visible match
- `esc` returns to list view
- in page mode, `/` searches within the page; `n`/`N` jump between matches

## rendering

- markdown-like inline styling in text blocks:
  - `***bold italic***`, `**bold**`, `*italic*`, `` `inline code` ``, links
- basic language-aware code highlighting for common snippet languages
- control characters are sanitized for terminal safety
- unknown snippet types can be rendered by external plugins (see `docs/plugins.md`)

## editing

- open with `e` from page view
- exit with `esc`
- navigate snippets with `tab` / `shift+tab`
- cursor movement with arrow keys, `home`, `end`
- `ctrl+u` undo (snapshot-based)
- auto-save after idle (default 500ms, `LEPITER_EDIT_AUTOSAVE_MS`)
- editable snippets: `textSnippet` and code snippets (`pharoSnippet`, `pythonSnippet`, `javascriptSnippet`, `shellCommandSnippet`, `gemstoneSnippet`)
- non-editable snippets are read-only and tinted light yellow
- the current snippet is highlighted in-page with a visible cursor marker

## link navigation

links are extracted from:

- explicit `Node::Link`
- markdown links `[text](target)`
- wiki-style links `[[Title]]`

navigation:

- `tab` / `shift+tab`: select link
- `enter`: follow selected link
- `h`: back through link history
- `B`: list pages linking to the current page (backlinks view)

internal targets resolve by:

- exact page id
- `page:<id>`
- uuid-like target text
- exact page-title match

external targets:

- attachment paths are resolved relative to the kb root before opening
- urls are opened via the system opener (`open` crate)
- failures are reported in the tui status line

## open externally

press `O` in page mode to open the current page with an external command. this
requires the `LEPITER_OPEN_CMD` environment variable to be set to a shell
command. the command receives `LEPITER_PAGE_ID` (page uuid) and
`LEPITER_PAGE_PATH` (absolute path to the `.lepiter` file) as environment
variables.

## caching

tui keeps bounded lru caches:

- parsed pages
- rendered pages

configure limits with env vars:

- `LEPITER_TUI_PARSED_CACHE` (default `128`)
- `LEPITER_TUI_RENDERED_CACHE` (default `128`)

the list footer shows cache occupancy and full-text index progress.

## keybindings reference

### list, page and backlinks

| key | action |
|-----|--------|
| `q` | quit |
| `?` | toggle this help |

### list

| key | action |
|-----|--------|
| `j / Down` | move down |
| `k / Up` | move up |
| `Enter` | open page |
| `/` | search pages |
| `n` | create new page |

### search

| key | action |
|-----|--------|
| `type` | filter pages |
| `Backspace` | delete character |
| `Up / Down` | navigate results |
| `Enter` | open selected |
| `Esc` | cancel search |

### new page

| key | action |
|-----|--------|
| `type` | enter the title |
| `Backspace` | delete character |
| `Enter` | create page and edit it |
| `Esc` | cancel |

### page

| key | action |
|-----|--------|
| `j / Down` | scroll down |
| `k / Up` | scroll up |
| `PgUp / PgDn` | half-page scroll |
| `g` | go to top |
| `G` | go to bottom |
| `/` | search in page |
| `n / N` | next / prev match |
| `Tab / Shift+Tab` | next / prev link |
| `Enter` | follow link |
| `B` | show backlinks |
| `e` | edit page |
| `O` | open externally |
| `h` | back in history |
| `b` | back to list |
| `Esc` | clear search / back |

### page search

| key | action |
|-----|--------|
| `type` | search page content |
| `Backspace` | delete character |
| `Enter` | confirm search |
| `Esc` | cancel search |

### backlinks

| key | action |
|-----|--------|
| `j / Down` | move down |
| `k / Up` | move up |
| `Enter` | open page |
| `Esc` | back to page |

### edit

| key | action |
|-----|--------|
| `type` | insert text |
| `Arrows` | move cursor |
| `Home / End` | start / end of text |
| `Enter` | insert line break |
| `Backspace / Del` | delete before / at cursor |
| `PgUp / PgDn` | scroll preview |
| `Tab / Shift+Tab` | next / prev snippet |
| `Ctrl+A` | append new text snippet |
| `Ctrl+U` | undo |
| `Esc` | save and exit |
