use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use lepiter_core::{LinkKind, MarkdownPage, Timestamp};

use super::{ArgSpec, parse_args};
use crate::page_file::{page_json, write_page};

const SPEC: ArgSpec<'static> = ArgSpec {
    usage: "usage: lepiter-cli import <input-dir> [kb-path]\n\n\
            converts exported markdown files (with yaml frontmatter) back\n\
            into lepiter page json files. reverses the `export` subcommand.\n\
            a page file already there under the same id is replaced. a file\n\
            whose frontmatter is not what `export` writes is an error, and\n\
            the others are still imported.\n\n\
            page content survives the round trip, with these exceptions:\n  \
            - binary attachments (images, etc.) are not copied. picture\n    \
            snippet references are preserved but the files must be\n    \
            restored separately\n  \
            - an unknown snippet keeps its type but not its other fields\n  \
            - picture, youtube and word snippets come back as the link or\n    \
            text snippet their markdown form implies\n  \
            - example and changes snippets come back as text snippets\n    \
            holding their `{{gtExample:…}}` or `{{gtChanges:…}}` annotation\n  \
            - a carriage return in a text snippet is dropped; a crlf line\n    \
            break comes back as a plain newline",
    toggles: &[],
    valued: &[],
};

pub fn run_import(args: Vec<String>) -> Result<()> {
    let Some(args) = parse_args(args, &SPEC)? else {
        return Ok(());
    };

    let Some(input_dir) = args.positional(0) else {
        bail!("missing required argument: <input-dir>");
    };
    let input_dir = PathBuf::from(input_dir);
    let kb_path = args.kb_path(1);

    if !input_dir.is_dir() {
        bail!("input directory does not exist: {}", input_dir.display());
    }

    // collect all .md files and parse their frontmatter to build a slug→id map
    let mut files = Vec::new();
    let mut slug_to_id: HashMap<String, String> = HashMap::new();
    let mut claimed_ids: HashSet<String> = HashSet::new();

    let mut entries: Vec<_> = fs::read_dir(&input_dir)
        .with_context(|| format!("failed to read directory {}", input_dir.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "md"))
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let content = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        files.push((path, content));
    }

    let mut pages = Vec::new();
    let mut rejected = 0usize;
    for (path, content) in &files {
        let page = match MarkdownPage::parse(content) {
            Ok(Some(page)) => page,
            Ok(None) => {
                eprintln!("warning: skipping {} (no frontmatter)", path.display());
                continue;
            }
            Err(e) => {
                eprintln!("error: {}: {e}", path.display());
                rejected += 1;
                continue;
            }
        };

        if !id_is_safe(&page.id) {
            eprintln!(
                "warning: skipping {} (unsafe id would escape output directory: {})",
                path.display(),
                page.id
            );
            continue;
        }

        // first-seen id wins; entries are sorted by filename, so the survivor is
        // deterministic rather than dependent on directory iteration order.
        if !claimed_ids.insert(page.id.clone()) {
            eprintln!(
                "warning: skipping {} (duplicate id already used by an earlier file: {})",
                path.display(),
                page.id
            );
            continue;
        }

        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            slug_to_id.insert(format!("{stem}.md"), page.id.clone());
        }

        pages.push(page);
    }

    fs::create_dir_all(&kb_path)
        .with_context(|| format!("failed to create output directory {}", kb_path.display()))?;

    // `[label](slug.md)` goes back to `[label](page:id)`; other links stay as they are
    let mut to_internal = |kind: LinkKind, target: &str| match kind {
        LinkKind::Markdown => slug_to_id.get(target).map(|id| format!("page:{id}")),
        LinkKind::Wiki => None,
    };

    let mut imported = 0usize;
    let mut replaced = 0usize;

    for page in &pages {
        let updated_at = page.updated_at.as_ref().map(Timestamp::to_rfc3339);
        let json = page_json(
            &page.id,
            &page.title,
            &page.tags,
            updated_at.as_deref(),
            page.snippets(&mut to_internal),
        );
        let out_path = kb_path.join(format!("{}.lepiter", page.id));

        replaced += usize::from(out_path.exists());
        write_page(&out_path, &json)?;

        imported += 1;

        if imported.is_multiple_of(50) {
            eprint!(".");
        }
    }

    if imported >= 50 {
        eprintln!();
    }

    eprintln!("imported {imported} pages to {}", kb_path.display());
    if replaced > 0 {
        eprintln!("{replaced} of them replaced an existing page file");
    }

    if rejected > 0 {
        bail!("{rejected} files were not imported: their frontmatter is not what `export` writes");
    }

    Ok(())
}

/// Rejects frontmatter ids that would escape the output directory when joined as
/// a filename. Real Lepiter ids are UUIDs, so this never rejects legitimate input.
fn id_is_safe(id: &str) -> bool {
    !id.contains('/')
        && !id.contains('\\')
        && !id.contains("..")
        && !PathBuf::from(id).is_absolute()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TestDir;

    #[test]
    fn a_file_with_foreign_frontmatter_fails_the_import_but_not_the_other_files() {
        let dir = TestDir::new();
        let input_dir = dir.join("input");
        let out_dir = dir.join("output");
        std::fs::create_dir_all(&input_dir).unwrap();
        for (name, content) in [
            ("bad.md", "---\ntitle: |\n  block\nid: bad\n---\n\nbody\n"),
            (
                "good.md",
                "---\ntitle: \"Good\"\nid: good\n---\n\n[b](bad.md)\n",
            ),
            ("readme.md", "no frontmatter\n"),
        ] {
            std::fs::write(input_dir.join(name), content).unwrap();
        }

        let error = run_import(vec![
            input_dir.to_str().unwrap().to_string(),
            out_dir.to_str().unwrap().to_string(),
        ])
        .unwrap_err();

        assert!(error.to_string().starts_with("1 files"), "{error}");
        let written = std::fs::read_dir(&out_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<Vec<_>>();
        assert_eq!(written, ["good.lepiter"]);
    }

    #[test]
    fn id_is_safe_rejects_traversal_and_absolute() {
        // real UUID-style ids pass
        assert!(id_is_safe("550e8400-e29b-41d4-a716-446655440000"));
        assert!(id_is_safe("simple-id-123"));
        // path-escaping ids are rejected
        assert!(!id_is_safe("../../tmp/evil"));
        assert!(!id_is_safe("/tmp/evil"));
        assert!(!id_is_safe("foo/bar"));
        assert!(!id_is_safe("foo\\bar"));
        assert!(!id_is_safe(".."));
    }

    #[test]
    fn import_skips_traversal_id_without_writing_outside_kb() {
        // `tempfile` picks the name: a timestamp cannot, because `SystemTime::now`
        // ticks at microsecond granularity here, so two tests in the same process
        // stamp the same value and share a directory.
        let dir = TestDir::new();
        let input_dir = dir.join("input");
        let out_dir = dir.join("output");
        std::fs::create_dir_all(&input_dir).unwrap();

        // `id: ../escaped` would resolve to `<dir>/escaped.lepiter`, outside kb
        std::fs::write(
            input_dir.join("evil.md"),
            "---\ntitle: \"Evil\"\nid: ../escaped\n---\n\nbody\n",
        )
        .unwrap();
        // a well-formed sibling confirms the run continues after skipping
        std::fs::write(
            input_dir.join("good.md"),
            "---\ntitle: \"Good\"\nid: good-id\n---\n\nbody\n",
        )
        .unwrap();

        run_import(vec![
            input_dir.to_str().unwrap().to_string(),
            out_dir.to_str().unwrap().to_string(),
        ])
        .unwrap();

        assert!(!dir.join("escaped.lepiter").exists());
        assert!(!out_dir.join("../escaped.lepiter").exists());
        assert!(out_dir.join("good-id.lepiter").exists());
    }

    #[test]
    fn import_skips_duplicate_id_keeping_first_file() {
        // `tempfile` picks the name: a timestamp cannot, because `SystemTime::now`
        // ticks at microsecond granularity here, so two tests in the same process
        // stamp the same value and share a directory.
        let dir = TestDir::new();
        let input_dir = dir.join("input");
        let out_dir = dir.join("output");
        std::fs::create_dir_all(&input_dir).unwrap();

        // two files share `id: shared`; the alphabetically-first filename wins
        std::fs::write(
            input_dir.join("a-first.md"),
            "---\ntitle: \"First\"\nid: shared\n---\n\nfirst body\n",
        )
        .unwrap();
        std::fs::write(
            input_dir.join("b-second.md"),
            "---\ntitle: \"Second\"\nid: shared\n---\n\nsecond body\n",
        )
        .unwrap();
        // a sibling with a distinct id must still import
        std::fs::write(
            input_dir.join("c-sibling.md"),
            "---\ntitle: \"Sibling\"\nid: sibling\n---\n\nsibling body\n",
        )
        .unwrap();

        run_import(vec![
            input_dir.to_str().unwrap().to_string(),
            out_dir.to_str().unwrap().to_string(),
        ])
        .unwrap();

        // exactly one output for the shared id, and it is the first file's content
        let shared_path = out_dir.join("shared.lepiter");
        assert!(shared_path.exists());
        let shared: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&shared_path).unwrap()).unwrap();
        assert_eq!(shared["pageType"]["title"], "First");

        // the sibling still imports
        assert!(out_dir.join("sibling.lepiter").exists());

        // only two files total: the survivor and the sibling
        let count = std::fs::read_dir(&out_dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "lepiter")
            })
            .count();
        assert_eq!(count, 2);
    }

    #[test]
    fn end_to_end_import() {
        // `tempfile` picks the name: a timestamp cannot, because `SystemTime::now`
        // ticks at microsecond granularity here, so two tests in the same process
        // stamp the same value and share a directory.
        let dir = TestDir::new();
        let out_dir = dir.join("output");
        let input_dir = dir.join("input");
        std::fs::create_dir_all(&input_dir).unwrap();

        // write two markdown files
        std::fs::write(
            input_dir.join("alpha.md"),
            "---\ntitle: \"Alpha\"\nid: id-alpha\n---\n\n## heading\n\nsome text\n\n[Beta](beta.md)\n",
        ).unwrap();
        std::fs::write(
            input_dir.join("beta.md"),
            "---\ntitle: \"Beta\"\nid: id-beta\n---\n\nsee [link](alpha.md) here\n",
        )
        .unwrap();

        run_import(vec![
            input_dir.to_str().unwrap().to_string(),
            out_dir.to_str().unwrap().to_string(),
        ])
        .unwrap();

        // verify output files exist and parse
        let alpha_path = out_dir.join("id-alpha.lepiter");
        assert!(alpha_path.exists());
        let alpha: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&alpha_path).unwrap()).unwrap();
        assert_eq!(alpha["uid"]["uuid"], "id-alpha");
        assert_eq!(alpha["pageType"]["title"], "Alpha");
        let items = alpha["children"]["items"].as_array().unwrap();
        assert_eq!(items[0]["string"], "## heading");

        // check link was rewritten
        let link_item = items.iter().find(|i| i["__type"] == "linkSnippet").unwrap();
        assert_eq!(link_item["url"], "page:id-beta");

        let beta_path = out_dir.join("id-beta.lepiter");
        assert!(beta_path.exists());
        let beta: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&beta_path).unwrap()).unwrap();
        let beta_items = beta["children"]["items"].as_array().unwrap();
        let text_item = &beta_items[0];
        assert_eq!(text_item["string"], "see [link](page:id-alpha) here");
    }
}
