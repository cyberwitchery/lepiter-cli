use std::io::{self, Write};

use anyhow::Result;
use lepiter_core::KnowledgeBaseIndex;

use super::format::truncate_chars;
use super::output::{PageMetaJson, print, write_json};
use super::{ArgSpec, open_kb, parse_args};

const SPEC: ArgSpec<'static> = ArgSpec {
    usage: "usage: lepiter-cli list [--tsv] [--json] [kb-path]\n\n\
            lists pages, as pretty columns by default.\n\n\
            flags:\n  \
              --tsv   output as tab-separated values\n  \
              --json  output page metadata as a json array",
    toggles: &["--tsv", "--json"],
    valued: &[],
};

pub fn run_list(args: Vec<String>) -> Result<()> {
    let Some(args) = parse_args(args, &SPEC)? else {
        return Ok(());
    };
    let tsv = args.has("--tsv");
    let json = args.has("--json");

    let index = open_kb(&args.kb_path(0))?;

    print(|out| {
        if json {
            write_list_json(out, &index)
        } else if tsv {
            write_list_tsv(out, &index)
        } else {
            write_list_plain(out, &index)
        }
    })
}

fn write_list_json(out: &mut impl Write, index: &KnowledgeBaseIndex) -> io::Result<()> {
    let pages: Vec<PageMetaJson> = index.sorted_pages().into_iter().map(Into::into).collect();
    write_json(out, &pages)
}

fn write_list_tsv(out: &mut impl Write, index: &KnowledgeBaseIndex) -> io::Result<()> {
    for meta in index.sorted_pages() {
        writeln!(out, "{}\t{}", meta.title, meta.id)?;
    }
    Ok(())
}

fn write_list_plain(out: &mut impl Write, index: &KnowledgeBaseIndex) -> io::Result<()> {
    let title_width = index
        .sorted_pages()
        .iter()
        .map(|m| m.title.chars().count())
        .max()
        .unwrap_or(5)
        .clamp(5, 64);

    writeln!(out, "{:<width$}  id", "title", width = title_width)?;
    writeln!(out, "{:-<width$}  {:-<36}", "", "", width = title_width)?;
    for meta in index.sorted_pages() {
        writeln!(
            out,
            "{:<width$}  {}",
            truncate_chars(&meta.title, title_width),
            meta.id,
            width = title_width
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{make_test_kb, output_string};

    // --- JSON output ---

    #[test]
    fn list_json_contains_all_pages() {
        let (_dir, index) = make_test_kb(&[("p1", "Alpha", "body"), ("p2", "Beta", "body")]);
        let out = output_string(|buf| write_list_json(buf, &index));
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed.len(), 2);
    }

    #[test]
    fn list_json_sorted_by_title() {
        let (_dir, index) = make_test_kb(&[
            ("p1", "Zebra", "body"),
            ("p2", "Alpha", "body"),
            ("p3", "Middle", "body"),
        ]);
        let out = output_string(|buf| write_list_json(buf, &index));
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap();
        let titles: Vec<&str> = parsed
            .iter()
            .map(|v| v["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles, vec!["Alpha", "Middle", "Zebra"]);
    }

    #[test]
    fn list_json_includes_id_and_title_fields() {
        let (_dir, index) = make_test_kb(&[("p1", "Alpha", "body")]);
        let out = output_string(|buf| write_list_json(buf, &index));
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed[0]["id"], "p1");
        assert_eq!(parsed[0]["title"], "Alpha");
    }

    #[test]
    fn list_json_excludes_internal_fields() {
        let (_dir, index) = make_test_kb(&[("p1", "Alpha", "body")]);
        let out = output_string(|buf| write_list_json(buf, &index));
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap();
        // Lowercase internal fields must not appear.
        assert!(parsed[0].get("id_lower").is_none());
        assert!(parsed[0].get("title_lower").is_none());
        assert!(parsed[0].get("tags_lower").is_none());
    }

    #[test]
    fn list_json_empty_kb() {
        let (_dir, index) = make_test_kb(&[]);
        let out = output_string(|buf| write_list_json(buf, &index));
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&out).unwrap();
        assert!(parsed.is_empty());
    }

    // --- TSV output ---

    #[test]
    fn list_tsv_contains_title_and_id() {
        let (_dir, index) = make_test_kb(&[("p1", "Alpha", "body")]);
        let out = output_string(|buf| write_list_tsv(buf, &index));
        let fields: Vec<&str> = out.trim().split('\t').collect();
        assert_eq!(fields[0], "Alpha");
        assert_eq!(fields[1], "p1");
    }

    #[test]
    fn list_tsv_sorted_by_title() {
        let (_dir, index) = make_test_kb(&[("p1", "Zebra", "body"), ("p2", "Alpha", "body")]);
        let out = output_string(|buf| write_list_tsv(buf, &index));
        let lines: Vec<&str> = out.trim().lines().collect();
        assert!(lines[0].starts_with("Alpha"));
        assert!(lines[1].starts_with("Zebra"));
    }

    #[test]
    fn list_tsv_empty_kb() {
        let (_dir, index) = make_test_kb(&[]);
        let out = output_string(|buf| write_list_tsv(buf, &index));
        assert!(out.is_empty());
    }

    // --- Plain table output ---

    #[test]
    fn list_plain_has_header_and_separator() {
        let (_dir, index) = make_test_kb(&[("p1", "Alpha", "body")]);
        let out = output_string(|buf| write_list_plain(buf, &index));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            lines[0].split_whitespace().collect::<Vec<_>>(),
            ["title", "id"]
        );
        assert!(
            lines[1].chars().all(|c| c == '-' || c == ' ') && lines[1].contains('-'),
            "{}",
            lines[1]
        );
    }

    #[test]
    fn list_plain_contains_page_data() {
        let (_dir, index) = make_test_kb(&[("p1", "Alpha", "body")]);
        let out = output_string(|buf| write_list_plain(buf, &index));
        let lines: Vec<&str> = out.lines().collect();
        // Header + separator + 1 data row.
        assert_eq!(lines.len(), 3);
        assert!(lines[2].contains("Alpha"));
        assert!(lines[2].contains("p1"));
    }

    #[test]
    fn list_plain_sorted_by_title() {
        let (_dir, index) = make_test_kb(&[
            ("p1", "Zebra", "body"),
            ("p2", "Alpha", "body"),
            ("p3", "Middle", "body"),
        ]);
        let out = output_string(|buf| write_list_plain(buf, &index));
        let data_lines: Vec<&str> = out.lines().skip(2).collect();
        assert_eq!(data_lines.len(), 3);
        assert!(data_lines[0].contains("Alpha"));
        assert!(data_lines[1].contains("Middle"));
        assert!(data_lines[2].contains("Zebra"));
    }

    #[test]
    fn list_plain_empty_kb_only_header() {
        let (_dir, index) = make_test_kb(&[]);
        let out = output_string(|buf| write_list_plain(buf, &index));
        let lines: Vec<&str> = out.trim().lines().collect();
        // Header + separator, no data rows.
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn list_plain_title_width_clamped_to_min_5() {
        let (_dir, index) = make_test_kb(&[("p1", "A", "body")]);
        let out = output_string(|buf| write_list_plain(buf, &index));
        // "title" is 5 chars, so the column is at least 5 wide.
        assert_eq!(out.lines().nth(2), Some("A      p1"));
    }
}
