use std::collections::HashMap;
use std::io::{self, Write};

use anyhow::Result;
use lepiter_core::{KnowledgeBaseIndex, PageMeta};
use serde::Serialize;

use super::format::truncate_chars;
use super::output::{PageMetaJson, print, write_json};
use super::{ArgSpec, open_kb, parse_args};

const SPEC: ArgSpec<'static> = ArgSpec {
    usage: "usage: lepiter-cli tags [--tsv] [--json] [--for <tag>] [kb-path]\n\n\
            lists tags with page counts, or the pages carrying one tag.\n\n\
            flags:\n  \
              --for TAG   list pages tagged with TAG (case-insensitive)\n  \
              --tsv       output as tab-separated values\n  \
              --json      output as json",
    toggles: &["--json", "--tsv"],
    valued: &[("--for", "tag")],
};

pub fn run_tags(args: Vec<String>) -> Result<()> {
    let Some(args) = parse_args(args, &SPEC)? else {
        return Ok(());
    };
    let json = args.has("--json");
    let tsv = args.has("--tsv");

    let index = open_kb(&args.kb_path(0))?;

    print(|out| match args.value("--for") {
        Some(tag) => write_tag_pages(out, &index, tag, json, tsv),
        None => write_tag_summary(out, &index, json, tsv),
    })
}

fn collect_tag_counts(index: &KnowledgeBaseIndex) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for meta in index.pages.values() {
        for tag in &meta.tags {
            *counts.entry(tag.clone()).or_insert(0) += 1;
        }
    }
    let mut sorted: Vec<(String, usize)> = counts.into_iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    sorted
}

/// One tag, as `tags --json` prints it.
#[derive(Serialize)]
struct TagCountJson<'a> {
    count: usize,
    tag: &'a str,
}

fn write_tag_summary(
    out: &mut impl Write,
    index: &KnowledgeBaseIndex,
    json: bool,
    tsv: bool,
) -> io::Result<()> {
    let tags = collect_tag_counts(index);

    if json {
        let tags: Vec<TagCountJson> = tags
            .iter()
            .map(|(tag, count)| TagCountJson { count: *count, tag })
            .collect();
        return write_json(out, &tags);
    }

    if tsv {
        for (tag, count) in &tags {
            writeln!(out, "{tag}\t{count}")?;
        }
        return Ok(());
    }

    writeln!(out, "Tags ({} unique)", tags.len())?;
    if tags.is_empty() {
        writeln!(out, "  (none)")?;
    } else {
        for (tag, count) in &tags {
            writeln!(out, "  {count:>4}  {tag}")?;
        }
    }
    Ok(())
}

fn write_tag_pages(
    out: &mut impl Write,
    index: &KnowledgeBaseIndex,
    tag: &str,
    json: bool,
    tsv: bool,
) -> io::Result<()> {
    let needle = tag.to_lowercase();
    let pages: Vec<&PageMeta> = index
        .sorted_pages()
        .into_iter()
        .filter(|m| m.tags_lower.iter().any(|t| t == &needle))
        .collect();

    if json {
        let pages: Vec<PageMetaJson> = pages.into_iter().map(Into::into).collect();
        return write_json(out, &pages);
    }

    if tsv {
        for meta in &pages {
            writeln!(out, "{}\t{}", meta.title, meta.id)?;
        }
        return Ok(());
    }

    writeln!(out, "Pages tagged \"{tag}\" ({})", pages.len())?;
    if pages.is_empty() {
        writeln!(out, "  (none)")?;
    } else {
        let title_width = pages
            .iter()
            .map(|m| m.title.chars().count())
            .max()
            .unwrap_or(5)
            .clamp(5, 64);
        for meta in &pages {
            writeln!(
                out,
                "  {:<width$}  {}",
                truncate_chars(&meta.title, title_width),
                meta.id,
                width = title_width
            )?;
        }
    }
    Ok(())
}
