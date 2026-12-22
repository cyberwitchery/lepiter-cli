//! how subcommands write to stdout, and the json shapes more than one of them uses.

use std::io::{self, BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result};
use lepiter_core::{BrokenLink, KnowledgeBaseIndex, PageMeta, Timestamp};
use serde::Serialize;

/// Runs `write` against stdout. A reader that closed the pipe ends the output
/// without an error; any other failure is reported.
pub(super) fn print(
    write: impl FnOnce(&mut BufWriter<io::StdoutLock<'static>>) -> io::Result<()>,
) -> Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    match write(&mut out).and_then(|()| out.flush()) {
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result.context("failed to write output"),
    }
}

/// Writes `value` as pretty json, ending in a newline.
pub(super) fn write_json(out: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, value)?;
    writeln!(out)
}

/// The title of page `id`, or the id itself when the index has no such page.
pub(super) fn title_or_id<'a>(index: &'a KnowledgeBaseIndex, id: &'a str) -> &'a str {
    index.pages.get(id).map_or(id, |meta| meta.title.as_str())
}

/// Page metadata, as `list` and `tags --for` print it.
#[derive(Serialize)]
pub(super) struct PageMetaJson<'a> {
    id: &'a str,
    title: &'a str,
    path: &'a Path,
    updated_at: Option<Timestamp>,
    tags: &'a [String],
}

impl<'a> From<&'a PageMeta> for PageMetaJson<'a> {
    fn from(meta: &'a PageMeta) -> Self {
        Self {
            id: &meta.id,
            title: &meta.title,
            path: &meta.path,
            updated_at: meta.updated_at,
            tags: &meta.tags,
        }
    }
}

/// A page named by id and title.
#[derive(Serialize)]
pub(super) struct PageRefJson<'a> {
    id: &'a str,
    title: &'a str,
}

impl<'a> PageRefJson<'a> {
    pub(super) fn new(index: &'a KnowledgeBaseIndex, id: &'a str) -> Self {
        Self {
            id,
            title: title_or_id(index, id),
        }
    }
}

/// A broken link, as `info --detail` and `check` print it.
#[derive(Serialize)]
pub(super) struct BrokenLinkJson<'a> {
    source_id: &'a str,
    source_title: &'a str,
    target: &'a str,
}

impl<'a> From<&'a BrokenLink> for BrokenLinkJson<'a> {
    fn from(link: &'a BrokenLink) -> Self {
        Self {
            source_id: &link.source_id,
            source_title: &link.source_title,
            target: &link.target,
        }
    }
}
