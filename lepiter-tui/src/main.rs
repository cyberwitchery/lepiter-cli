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
//! - `tui`: full-screen reader and editor
//! - `info`, `list`, `ids`, `tags`: what is in a knowledge base
//! - `search`, `show`, `links`: find a page, print it, print the link graph
//! - `check`: broken links, orphans, duplicates and missing attachments
//! - `export`, `import`: to markdown files and back
//!
//! `lepiter-cli help` lists their arguments, and
//! `lepiter-cli <subcommand> --help` describes one.
//!
//! # docs
//!
//! in the [repository](https://github.com/cyberwitchery/lepiter-cli/tree/main/docs):
//!
//! - `tui.md`: the reader and its keys
//! - `editor.md`: editing pages
//! - `markdown.md`: the format of `export` and `import`
//! - `plugins.md`: external snippet renderers
//! - `configuration.md`: environment variables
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
        return cli::print_usage();
    };

    let result = if matches!(name.as_str(), "-h" | "--help" | "help") {
        cli::print_usage()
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
