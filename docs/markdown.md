# export and import format

`lepiter-cli export <output-dir> [kb-path]` writes each page to a markdown file,
and `lepiter-cli import <input-dir> [kb-path]` turns such files back into page
files. this page describes what is in them, for reading or editing an export
before importing it again.

this is a page with text, code, a list, a link and a snippet of an unknown type:

````markdown
---
title: "Garden notes"
id: a1
tags: ["garden", "2026"]
updated_at: 2026-03-01T09:30:00+01:00
---

# Beds

see [Seed list](seed-list.md) first
\- this dash is prose

```python
rows = 4
```

- beans
- peas

[almanac](https://example.com/almanac)

[[unknown: wardleyMap]]
````

## files

the file name is the title in lowercase, with a hyphen for every run of
characters other than ascii letters and digits. pages whose names would collide
get `-2`, `-3` and so on. import takes a page's identity from `id` alone, so the
name matters only as a link target.

## frontmatter

it is yaml, but import reads only the form export writes, one `key: value` a line:

- `title`: in double quotes, required
- `id`: the page id, unquoted, required
- `tags`: a list of double-quoted values in brackets, left out when there are none
- `updated_at`: an rfc 3339 timestamp, left out when the page has none

inside double quotes the escapes are `\\`, `\"`, `\n`, `\xHH` and `\uHHHH`.
anything else (other keys, comments, unquoted titles, lists over several lines)
is an error naming the line. that file is not imported, the others are, and
import exits with 1. a file that does not start with `---` is skipped with a
warning.

## body

blank lines separate snippets.

- text is written as it is, headings and inline markdown included
- a line of `> ` is a quote
- a code snippet is a fenced block whose language names the snippet type
  (`pharo`, `python`, `shellcommand` and so on, see the
  [support matrix](snippet-support-matrix.md)). a language that names none
  comes back as a text snippet holding the fence. the fence is longer than any
  run of backticks in the code
- a list item starts with `- `, and its further lines are indented by two spaces
- a line that is nothing but `[label](target)` is a link snippet
- a rewrite snippet is a fenced block with the language `diff …`, its search
  lines after `-` and its replacement after `+`
- `[[unknown: type]]` stands for a snippet lepiter-cli does not know

prose that would read as one of these gets a backslash in front of the line, as
in the example. a blank line inside a text snippet is a line holding only a backslash.

## links

export turns a link to a page of the knowledge base into a link to its file, and
import turns `[label](name.md)` back into `[label](page:<id>)` when that file is
in the directory. a `[[wiki link]]` that names no page stays as it is.

## what does not survive

- attachments are not copied. the references to them stay, so copy `attachments/` yourself
- an unknown snippet keeps its type and loses its other fields
- picture, youtube and word snippets come back as link or text snippets
- example and changes snippets come back as text holding their `{{gtExample:…}}` or `{{gtChanges:…}}`
- a carriage return in text is dropped, and a crlf becomes a newline

import replaces a page file that is already there under the same id.
