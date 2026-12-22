# configuration

lepiter-cli has no config file. these environment variables change how the tui
behaves, and none of them has to be set. a value that is not a whole number is
ignored where one is expected.

## caches

each is a number of pages, at least 1 (`0` counts as 1).

| variable | default | holds |
|----------|---------|-------|
| `LEPITER_TUI_PARSED_CACHE` | `128` | parsed pages |
| `LEPITER_TUI_RENDERED_CACHE` | `128` | rendered pages |
| `LEPITER_TUI_TEXT_INDEX_CACHE` | `512` | page text for the search. in a larger knowledge base, content matches are found only in the pages held |

## editing and opening

| variable | default | meaning |
|----------|---------|---------|
| `LEPITER_EDIT_AUTOSAVE_MS` | `500` | how long after the last change the editor saves |
| `LEPITER_OPEN_CMD` | unset | the shell command `O` runs for the open page. it gets the page's id in `LEPITER_PAGE_ID` and its file in `LEPITER_PAGE_PATH`, relative if the knowledge base was opened by a relative path |

## plugins

[plugins.md](plugins.md) describes plugins.

| variable | default | meaning |
|----------|---------|---------|
| `LEPITER_PLUGIN_CONFIG` | unset | the json file that lists the plugins. without it there are none |
| `LEPITER_PLUGIN_CACHE` | `128` | rendered snippets kept, `0` for none |
| `LEPITER_PLUGIN_TIMEOUT_MS` | `250` | how long a plugin may take for a snippet |
| `LEPITER_PLUGIN_RETRIES` | `1` | attempts after a failed one |
| `LEPITER_PLUGIN_STDERR_BYTES` | `2048` | how much of a plugin's stderr is kept for error messages, `0` for none |
