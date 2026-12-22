# editor

the tui editor is snippet-level and read-only for unknown snippet types. it edits only text and code snippets and writes changes back to the page json file.

## editable snippets

- `textSnippet`
- `pharoSnippet`, `pharoLinkSnippet`
- `pythonSnippet`, `javascriptSnippet`, `jsonSnippet`, `yamlSnippet`
- `shellCommandSnippet`
- `gemstoneSnippet`
- `robocoderMetamodelSnippet`

the editor changes the field the reader shows: the first of `string`, `text` and
`content` for text, and of `code`, `source` and those three for code.

## behavior

- open from page view with `e`
- navigate snippets with `tab` / `shift+tab`
- cursor movement with arrows, `home`, `end`
- append a new text snippet with `ctrl+a`
- undo with `ctrl+u` (snapshot-based)
- exit with `esc`; pending changes are saved
- autosave after idle ([`LEPITER_EDIT_AUTOSAVE_MS`](configuration.md), `500` by default)
- non-editable snippets are tinted light yellow
- current snippet is highlighted in-page with a cursor marker, and a text snippet shows its source while it is edited

## saving

a save writes the page to a temporary file in the same directory, flushes it to
disk and renames it over the old one, so a crash or a full disk leaves the old
page as it was. the file keeps its permissions, and the page's `editTime` is set.

## limitations

- unknown or non-textual snippets are read-only
- no multi-snippet editing in a single buffer
