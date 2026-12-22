use std::collections::{BTreeMap, HashMap};
use std::io::{self, Write};
use std::path::PathBuf;

use anyhow::Result;
use lepiter_core::{BrokenLink, KnowledgeBaseIndex, PageId, ParseIssue};
use serde::Serialize;

use super::output::{BrokenLinkJson, PageRefJson, print, title_or_id, write_json};
use super::{ArgSpec, open_kb, parse_args, read_kb_properties};

const SPEC: ArgSpec<'static> = ArgSpec {
    usage: "usage: lepiter-cli info [--detail] [--json] [kb-path]\n\n\
            prints a knowledge base metadata summary.\n\n\
            flags:\n  \
              --detail  show broken links, orphan pages, tag distribution, snippet type breakdown\n  \
              --json    output as json (combinable with --detail)",
    toggles: &["--detail", "--json"],
    valued: &[],
};

pub fn run_info(args: Vec<String>) -> Result<()> {
    let Some(args) = parse_args(args, &SPEC)? else {
        return Ok(());
    };

    print_kb_info(args.kb_path(0), args.has("--detail"), args.has("--json"))
}

pub fn print_kb_info(kb_path: PathBuf, detail: bool, json: bool) -> Result<()> {
    let index = open_kb(&kb_path)?;

    let props = read_kb_properties(&kb_path)?;

    let db_name = props
        .as_ref()
        .and_then(|v| v.get("databaseName"))
        .and_then(|v| v.as_str())
        .unwrap_or("<unknown>");
    let db_uuid = props
        .as_ref()
        .and_then(|v| v.get("uuid"))
        .and_then(|v| v.as_str())
        .unwrap_or("<unknown>");
    let schema = props
        .as_ref()
        .and_then(|v| v.get("schema"))
        .and_then(|v| v.as_str())
        .unwrap_or("<unknown>");
    let toc_page_id = props
        .as_ref()
        .and_then(|v| v.get("tableOfContents"))
        .and_then(|v| v.as_str());

    let mut min_updated = None;
    let mut max_updated = None;
    let mut tag_counts: HashMap<String, usize> = HashMap::new();
    for page in index.pages.values() {
        if let Some(ts) = page.updated_at {
            min_updated = Some(min_updated.map_or(ts, |x| if ts < x { ts } else { x }));
            max_updated = Some(max_updated.map_or(ts, |x| if ts > x { ts } else { x }));
        }
        for tag in &page.tags {
            *tag_counts.entry(tag.clone()).or_insert(0) += 1;
        }
    }

    let detailed = if detail {
        Some(compute_detailed_info(&index, toc_page_id))
    } else {
        None
    };

    let info = KbInfo {
        path: kb_path.display().to_string(),
        name: db_name.to_string(),
        uuid: db_uuid.to_string(),
        schema: schema.to_string(),
        table_of_contents: toc_page_id.unwrap_or("<none>").to_string(),
        page_count: index.pages.len(),
        index_issues: &index.index_issues,
        min_updated,
        max_updated,
        tag_counts: &tag_counts,
        detailed: detailed.as_ref(),
        index: &index,
    };

    print(|out| {
        if json {
            write_kb_info_json(out, &info)
        } else {
            write_kb_info_text(out, &info)
        }
    })
}

struct DetailedInfo {
    broken_links: Vec<BrokenLink>,
    orphan_ids: Vec<PageId>,
    snippet_types: Vec<(String, usize)>,
}

struct KbInfo<'a> {
    path: String,
    name: String,
    uuid: String,
    schema: String,
    table_of_contents: String,
    page_count: usize,
    index_issues: &'a [ParseIssue],
    min_updated: Option<lepiter_core::Timestamp>,
    max_updated: Option<lepiter_core::Timestamp>,
    tag_counts: &'a HashMap<String, usize>,
    detailed: Option<&'a DetailedInfo>,
    index: &'a KnowledgeBaseIndex,
}

fn compute_detailed_info(index: &KnowledgeBaseIndex, toc_page_id: Option<&str>) -> DetailedInfo {
    use lepiter_core::collect_node_types_in_file;

    let analysis = index.analyze_all();
    let orphan_ids = index.orphan_ids(&analysis.linked_pages, toc_page_id);

    // Log page-load errors.
    for err in &analysis.load_errors {
        eprintln!(
            "warning: failed to load page {} ({}): {}",
            err.page_id, err.title, err.error
        );
    }

    // Snippet type counting from raw JSON (independent of link analysis).
    let mut snippet_totals: HashMap<String, usize> = HashMap::new();
    for id in &index.sorted_ids {
        let meta = match index.pages.get(id) {
            Some(m) => m,
            None => continue,
        };
        if let Ok(types) = collect_node_types_in_file(&meta.path) {
            for (typ, count) in types {
                if is_snippet_type(&typ) {
                    *snippet_totals.entry(typ).or_insert(0) += count;
                }
            }
        }
    }

    let mut snippet_types: Vec<(String, usize)> = snippet_totals.into_iter().collect();
    snippet_types.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    DetailedInfo {
        broken_links: analysis.broken_links,
        orphan_ids,
        snippet_types,
    }
}

/// Returns true if the type string looks like a snippet type (as opposed to
/// a container type like "page" or "snippets").
fn is_snippet_type(typ: &str) -> bool {
    typ.ends_with("Snippet") || typ.ends_with("Rewrite") || typ.ends_with("snippet")
}

fn write_kb_info_text(out: &mut impl Write, info: &KbInfo<'_>) -> io::Result<()> {
    writeln!(out, "Knowledge Base")?;
    writeln!(out, "  path: {}", info.path)?;
    writeln!(out, "  name: {}", info.name)?;
    writeln!(out, "  uuid: {}", info.uuid)?;
    writeln!(out, "  schema: {}", info.schema)?;
    writeln!(out, "  table_of_contents: {}", info.table_of_contents)?;
    writeln!(out, "  pages: {}", info.page_count)?;
    writeln!(out, "  unique_tags: {}", info.tag_counts.len())?;
    writeln!(out, "  index_issues: {}", info.index_issues.len())?;
    match (info.min_updated, info.max_updated) {
        (Some(min), Some(max)) => {
            writeln!(
                out,
                "  updated_range: {} .. {}",
                min.to_rfc3339(),
                max.to_rfc3339()
            )?;
        }
        _ => writeln!(out, "  updated_range: <none>")?,
    }

    if !info.index_issues.is_empty() {
        writeln!(out, "\nIndex Issues:")?;
        for issue in info.index_issues {
            writeln!(out, "  - {}: {}", issue.path.display(), issue.message)?;
        }
    }

    if let Some(detail) = info.detailed {
        writeln!(out, "\nBroken Links ({}):", detail.broken_links.len())?;
        if detail.broken_links.is_empty() {
            writeln!(out, "  (none)")?;
        } else {
            for link in &detail.broken_links {
                writeln!(out, "  - {} -> {}", link.source_title, link.target)?;
            }
        }

        writeln!(out, "\nOrphan Pages ({}):", detail.orphan_ids.len())?;
        if detail.orphan_ids.is_empty() {
            writeln!(out, "  (none)")?;
        } else {
            for id in &detail.orphan_ids {
                writeln!(out, "  - {}", title_or_id(info.index, id))?;
            }
        }

        writeln!(out, "\nTag Distribution ({}):", info.tag_counts.len())?;
        if info.tag_counts.is_empty() {
            writeln!(out, "  (none)")?;
        } else {
            let mut sorted: Vec<_> = info.tag_counts.iter().collect();
            sorted.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            for (tag, count) in sorted {
                writeln!(out, "  {count:>4}  {tag}")?;
            }
        }

        writeln!(out, "\nSnippet Types ({}):", detail.snippet_types.len())?;
        if detail.snippet_types.is_empty() {
            writeln!(out, "  (none)")?;
        } else {
            for (typ, count) in &detail.snippet_types {
                writeln!(out, "  {count:>4}  {typ}")?;
            }
        }
    }

    Ok(())
}

/// The summary, as `info --json` prints it.
#[derive(Serialize)]
struct KbInfoJson<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    broken_links: Option<Vec<BrokenLinkJson<'a>>>,
    index_issues: usize,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    orphan_pages: Option<Vec<PageRefJson<'a>>>,
    pages: usize,
    path: &'a str,
    schema: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    snippet_types: Option<BTreeMap<&'a str, usize>>,
    table_of_contents: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag_distribution: Option<BTreeMap<&'a str, usize>>,
    unique_tags: usize,
    updated_range: Option<UpdatedRangeJson>,
    uuid: &'a str,
}

#[derive(Serialize)]
struct UpdatedRangeJson {
    max: String,
    min: String,
}

fn write_kb_info_json(out: &mut impl Write, info: &KbInfo<'_>) -> io::Result<()> {
    let detail = info.detailed;
    let json = KbInfoJson {
        broken_links: detail.map(|d| d.broken_links.iter().map(Into::into).collect()),
        index_issues: info.index_issues.len(),
        name: &info.name,
        orphan_pages: detail.map(|d| {
            d.orphan_ids
                .iter()
                .map(|id| PageRefJson::new(info.index, id))
                .collect()
        }),
        pages: info.page_count,
        path: &info.path,
        schema: &info.schema,
        snippet_types: detail.map(|d| {
            d.snippet_types
                .iter()
                .map(|(typ, count)| (typ.as_str(), *count))
                .collect()
        }),
        table_of_contents: &info.table_of_contents,
        tag_distribution: detail.map(|_| {
            info.tag_counts
                .iter()
                .map(|(tag, count)| (tag.as_str(), *count))
                .collect()
        }),
        unique_tags: info.tag_counts.len(),
        updated_range: info
            .min_updated
            .zip(info.max_updated)
            .map(|(min, max)| UpdatedRangeJson {
                max: max.to_rfc3339(),
                min: min.to_rfc3339(),
            }),
        uuid: &info.uuid,
    };
    write_json(out, &json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::make_test_kb;

    // --- is_snippet_type ---

    #[test]
    fn is_snippet_type_cases() {
        let cases = [
            ("textSnippet", true),
            ("pharoSnippet", true),
            ("codeSnippet", true),
            ("pythonSnippet", true),
            ("codesnippet", true),
            ("pharoRewrite", true),
            ("someRewrite", true),
            ("page", false),
            ("snippets", false),
            ("children", false),
        ];
        for (typ, expected) in cases {
            assert_eq!(is_snippet_type(typ), expected, "{typ}");
        }
    }

    // --- compute_detailed_info ---

    #[test]
    fn compute_detailed_info_counts_snippet_types() {
        let (_dir, index) = make_test_kb(&[("p1", "Page One", "hello world")]);
        let info = compute_detailed_info(&index, None);
        // container types (page, children) are not counted as snippets.
        assert_eq!(info.snippet_types, vec![("textSnippet".to_string(), 1)]);
    }

    #[test]
    fn compute_detailed_info_detects_orphan_pages() {
        // Two pages, neither links to the other — both should be orphans.
        let (_dir, index) =
            make_test_kb(&[("p1", "Page One", "hello"), ("p2", "Page Two", "world")]);
        let info = compute_detailed_info(&index, None);
        assert_eq!(info.orphan_ids.len(), 2);
    }

    #[test]
    fn compute_detailed_info_excludes_toc_from_orphans() {
        // Two pages, neither links to the other. "p1" is the TOC page.
        let (_dir, index) = make_test_kb(&[
            ("p1", "Table of Contents", "hello"),
            ("p2", "Page Two", "world"),
        ]);
        let info = compute_detailed_info(&index, Some("p1"));
        // p1 excluded as TOC, only p2 should be orphan.
        assert_eq!(info.orphan_ids.len(), 1);
        assert_eq!(info.orphan_ids[0], "p2");
    }
}
