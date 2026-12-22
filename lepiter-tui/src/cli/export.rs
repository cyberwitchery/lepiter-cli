use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use lepiter_core::{KnowledgeBaseIndex, LinkKind, LinkTargetKind, Page, page_to_markdown};

use super::{ArgSpec, open_kb, parse_args};

const SPEC: ArgSpec<'static> = ArgSpec {
    usage: "usage: lepiter-cli export <output-dir> [kb-path]\n\n\
            bulk-exports all pages to a directory of markdown files with\n\
            yaml frontmatter and rewritten internal links.",
    toggles: &[],
    valued: &[],
};

pub fn run_export(args: Vec<String>) -> Result<()> {
    let Some(args) = parse_args(args, &SPEC)? else {
        return Ok(());
    };

    let Some(out_dir) = args.positional(0) else {
        bail!("missing required argument: <output-dir>");
    };
    let out_dir = PathBuf::from(out_dir);
    let index = open_kb(&args.kb_path(1))?;

    let slug_map = build_slug_map(&index);

    fs::create_dir_all(&out_dir)
        .with_context(|| format!("failed to create output directory {}", out_dir.display()))?;

    let mut exported = 0usize;
    let mut errors = 0usize;

    for meta in index.sorted_pages() {
        let page = match index.load_page(&meta.id) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("warning: skipping page {}: {e:#}", meta.id);
                errors += 1;
                continue;
            }
        };

        let slug = &slug_map[&meta.id];
        let path = out_dir.join(format!("{slug}.md"));

        fs::write(&path, export_page(&page, &index, &slug_map))
            .with_context(|| format!("failed to write {}", path.display()))?;
        exported += 1;
    }

    eprintln!("exported {exported} pages to {}", out_dir.display());
    if errors > 0 {
        eprintln!("{errors} pages skipped due to errors");
    }

    Ok(())
}

fn build_slug_map(index: &KnowledgeBaseIndex) -> HashMap<String, String> {
    let mut slugs: HashMap<String, String> = HashMap::new();
    let mut assigned: HashSet<String> = HashSet::new();
    let mut base_counts: HashMap<String, usize> = HashMap::new();

    for meta in index.sorted_pages() {
        let base = slugify(&meta.title);
        let count = base_counts.entry(base.clone()).or_insert(0);
        *count += 1;
        let mut slug = if *count == 1 {
            base.clone()
        } else {
            format!("{base}-{count}")
        };
        while !assigned.insert(slug.clone()) {
            *count += 1;
            slug = format!("{base}-{count}");
        }
        slugs.insert(meta.id.clone(), slug);
    }

    slugs
}

fn slugify(title: &str) -> String {
    let mut result = String::with_capacity(title.len());
    let mut prev_hyphen = true; // treat start as hyphen to trim leading

    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            result.push(c.to_ascii_lowercase());
            prev_hyphen = false;
        } else if !prev_hyphen {
            result.push('-');
            prev_hyphen = true;
        }
    }

    let trimmed = result.trim_end_matches('-');
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed.to_string()
    }
}

fn export_page(
    page: &Page,
    index: &KnowledgeBaseIndex,
    slug_map: &HashMap<String, String>,
) -> String {
    let resolve = |kind: LinkKind, name: &str| -> Option<String> {
        match index.classify_link(kind, name) {
            LinkTargetKind::InternalPage(id) => slug_map.get(&id).map(|slug| format!("{slug}.md")),
            _ => None,
        }
    };
    page_to_markdown(page, &mut export_link_rewriter(resolve))
}

/// The export link policy, layered over the shared [`lepiter_core`] scanner:
/// `[[wikilink]]` becomes a markdown link only when its target resolves to an
/// exported page (otherwise left verbatim), while `[label](target)` always
/// keeps markdown syntax with the target resolved when possible.
fn export_link_rewriter(
    resolve: impl Fn(LinkKind, &str) -> Option<String>,
) -> impl FnMut(LinkKind, &str) -> Option<String> {
    move |kind, name| match kind {
        LinkKind::Wiki => resolve(kind, name),
        LinkKind::Markdown => Some(resolve(kind, name).unwrap_or_else(|| name.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{TestDir, write_page};
    use lepiter_core::{KnowledgeBaseIndex, rewrite_inline_links};

    #[test]
    fn slugify_cases() {
        let cases = [
            ("My Cool Page", "my-cool-page"),
            ("Page 42", "page-42"),
            ("Hello, World!", "hello-world"),
            ("foo---bar", "foo-bar"),
            ("--hello--", "hello"),
            ("  spaces  ", "spaces"),
            ("", "untitled"),
            ("---", "untitled"),
            ("!@#", "untitled"),
        ];
        for (title, slug) in cases {
            assert_eq!(slugify(title), slug, "{title:?}");
        }
    }

    #[test]
    fn rewrite_links_for_export() {
        let resolve = |_: LinkKind, name: &str| -> Option<String> {
            match name {
                "Other" => Some("other.md".to_string()),
                "Spaced " => Some("spaced.md".to_string()),
                "page:p1" => Some("alpha.md".to_string()),
                _ => None,
            }
        };
        let cases = [
            (
                "see [[Other]] and [link](page:p1) and [[Missing]]",
                "see [Other](other.md) and [link](alpha.md) and [[Missing]]",
            ),
            ("[docs](https://example.com)", "[docs](https://example.com)"),
            ("日本語テキスト [[リンク]]", "日本語テキスト [[リンク]]"),
            ("see [[Spaced ]]", "see [Spaced](spaced.md)"),
            (
                "```\n[[Other]] [link](page:p1)\n```",
                "```\n[[Other]] [link](page:p1)\n```",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(
                rewrite_inline_links(text, export_link_rewriter(resolve)),
                expected,
                "{text:?}"
            );
        }
    }

    fn make_test_kb(pages: &[(&str, &str)]) -> (TestDir, KnowledgeBaseIndex) {
        let dir = TestDir::new();
        for (id, title) in pages {
            write_page(&dir, id, title, &[], serde_json::json!([]));
        }
        let index = KnowledgeBaseIndex::open(&dir).unwrap();
        (dir, index)
    }

    #[test]
    fn export_links_a_wikilink_to_the_page_titled_as_written() {
        let (_dir, index) = make_test_kb(&[("p1", "Twin"), ("p2", "Twin ")]);
        let page = Page {
            id: "p3".into(),
            title: "Links".into(),
            updated_at: None,
            tags: Vec::new(),
            content: vec![lepiter_core::Node::Paragraph {
                text: "see [[Twin ]] and [[Twin]]".into(),
            }],
        };
        assert_eq!(
            export_page(&page, &index, &build_slug_map(&index)),
            "---\ntitle: \"Links\"\nid: p3\n---\n\nsee [Twin](twin-2.md) and [Twin](twin.md)\n\n"
        );
    }

    #[test]
    fn build_slug_map_cross_slug_collision() {
        let (_dir, index) = make_test_kb(&[("p1", "Alpha"), ("p2", "Alpha"), ("p3", "Alpha-2")]);
        let slugs = build_slug_map(&index);

        let mut values: Vec<&str> = slugs.values().map(|s| s.as_str()).collect();
        values.sort();
        // all three must get distinct slugs — no silent overwrites
        assert_eq!(values.len(), 3);
        assert!(
            values[0] != values[1] && values[1] != values[2],
            "duplicate slug in {:?}",
            values
        );
        assert!(values.contains(&"alpha"));
        assert!(values.contains(&"alpha-2"));
        // "Alpha-2" base collides with the suffix-assigned "alpha-2", so it
        // gets bumped to "alpha-2-2"
        assert!(values.contains(&"alpha-2-2"));
    }
}
