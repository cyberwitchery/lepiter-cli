# lepiter-cli

terminal tools for reading lepiter knowledge bases stored as page json files.

this repository is a cargo workspace with two crates:

- `lepiter-core`: resilient parser, metadata index, and plain text renderer.
- `lepiter-cli` (package in `lepiter-tui/`): terminal ui and cli subcommands for browsing, reading, and editing pages.

the examples below read a knowledge base in `./lepiter/`, the default path of every subcommand. it is not part of
the repository: put your own there, or pass its path.

## features

- indexes pages by canonical page id (`PageId`), not filename.
- lazy loading: metadata first, full page parsing on demand.
- resilient parsing: unknown source node types are preserved as `Node::Unknown`.
- probe example to inspect corpus shape and parse issues.
- tui with full-screen list/search, page reading, in-page search, backlinks, page creation, markdown-like rendering, and internal link navigation.
- optional external snippet plugins via ipc (see `docs/plugins.md`).
- tui editor for text and code snippets (auto-save with undo).
- cli subcommands: `info`, `list`, `ids`, `search`, `show`, `links`, `tags`, `check`, `export`, `import` (`lepiter-cli help` for details).

## quick start

from repository root:

```bash
cargo test
cargo run -p lepiter-core --example probe -- ./lepiter
cargo run -p lepiter-cli -- ./lepiter
cargo run -p lepiter-cli -- tui ./lepiter
```

install the cli binary locally:

```bash
cargo install --path lepiter-tui
lepiter-cli tui ./lepiter
```

print knowledge base metadata:

```bash
lepiter-cli ./lepiter
# or
lepiter-cli info ./lepiter
```

## tui keybinds

`j/k` move, `enter` open, `/` search, `n` new page, `e` edit, `B` backlinks,
`q` quit. press `?` in the list, a page or its backlinks for the keys there;
[`docs/tui.md`](docs/tui.md) lists every binding.

## documentation

- architecture: [`docs/architecture.md`](docs/architecture.md)
- core api guide: [`docs/core-api.md`](docs/core-api.md)
- plugin system: [`docs/plugins.md`](docs/plugins.md)
- tui behavior: [`docs/tui.md`](docs/tui.md)
- editor: [`docs/editor.md`](docs/editor.md)
- export and import format: [`docs/markdown.md`](docs/markdown.md)
- environment variables: [`docs/configuration.md`](docs/configuration.md)
- snippet support matrix: [`docs/snippet-support-matrix.md`](docs/snippet-support-matrix.md)

api docs from rustdoc:

```bash
cargo doc --no-deps --open
```

## workspace layout

- `lepiter-core/`: the library. `src/lib.rs` lists the public api
- `lepiter-core/examples/`: `probe`, which reports what a knowledge base holds, and a demo plugin
- `lepiter-core/tests/fixtures/`: small knowledge bases for the tests, among them real gt book pages (`gt-book/`)
- `lepiter-tui/src/cli/`: one file per subcommand
- `lepiter-tui/src/tui/`: the reader and editor
- `docs/`: the pages above

[`docs/architecture.md`](docs/architecture.md) says what each module does.
