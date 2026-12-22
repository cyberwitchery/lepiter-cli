//! terminal cli and tui for browsing and editing lepiter knowledge bases.
//!
//! the binary is `lepiter-cli` and supports both command-line subcommands and
//! an interactive tui. the tui uses lazy loading for pages and renders snippets
//! with a markdown-like style.
//!
//! # quick start
//!
//! ```bash
//! lepiter-cli ./lepiter
//! lepiter-cli tui ./lepiter
//! ```
//!
//! # subcommands
//!
//! - `tui`: full-screen list, page reader, and snippet editor
//! - `list`, `ids`, `search`, `show`, `info`: non-interactive output
//!
//! # configuration
//!
//! - `LEPITER_TUI_PARSED_CACHE` / `LEPITER_TUI_RENDERED_CACHE` / `LEPITER_TUI_TEXT_INDEX_CACHE`: cache sizes
//! - `LEPITER_EDIT_AUTOSAVE_MS`: edit autosave delay
//! - `LEPITER_PLUGIN_CONFIG`: external snippet renderer config
//! - `LEPITER_OPEN_CMD`: shell command to open a page externally (receives
//!   `LEPITER_PAGE_ID` and `LEPITER_PAGE_PATH` as env vars)
//!
//! # docs
//!
//! - tui behavior: `docs/tui.md`
//! - editor: `docs/editor.md`
//! - plugins: `docs/plugins.md`
mod cli;
mod highlight;
mod inline;
mod page_file;
#[cfg(test)]
mod test_util;
mod tui;
mod util;

use std::path::PathBuf;

use anyhow::Result;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(name) = args.next() else {
        eprintln!("{}", cli::usage());
        return Ok(());
    };

    let result = if matches!(name.as_str(), "-h" | "--help" | "help") {
        eprintln!("{}", cli::usage());
        Ok(())
    } else if let Some(command) = cli::find_command(&name) {
        (command.run)(args.collect())
    } else if PathBuf::from(&name).is_dir() {
        cli::print_kb_info(PathBuf::from(name), false, false)
    } else {
        eprintln!("unknown subcommand: {name}\n{}", cli::usage());
        std::process::exit(2);
    };

    match result {
        Err(err) if err.downcast_ref::<cli::UsageError>().is_some() => {
            eprintln!("{err}");
            std::process::exit(2);
        }
        other => other,
    }
}
