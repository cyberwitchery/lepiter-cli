use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use lepiter_core::{
    KnowledgeBaseIndex, Node, ParseIssue, SNIPPET_TYPES, SnippetKind, SnippetType,
    collect_node_types_in_file, collect_snippet_types_in_file,
};

fn main() -> Result<()> {
    let mut matrix_md = false;
    let mut kb_path = PathBuf::from("./lepiter");

    for arg in std::env::args().skip(1) {
        if arg == "--matrix-md" {
            matrix_md = true;
        } else {
            kb_path = PathBuf::from(arg);
        }
    }

    let index = KnowledgeBaseIndex::open(&kb_path)?;
    let pages = index.sorted_pages();

    if matrix_md {
        let mut observed: HashMap<String, usize> = HashMap::new();
        for page in &pages {
            for (typ, count) in collect_snippet_types_in_file(&page.path)? {
                *observed.entry(typ).or_insert(0) += count;
            }
        }
        print_matrix_markdown(&observed);
        return Ok(());
    }

    let mut global_types: HashMap<String, usize> = HashMap::new();
    let mut unknown_types: HashMap<String, usize> = HashMap::new();
    let mut issues: Vec<ParseIssue> = index.index_issues().to_vec();

    for page in &pages {
        match collect_node_types_in_file(&page.path) {
            Ok(counts) => {
                for (typ, count) in counts {
                    *global_types.entry(typ).or_insert(0) += count;
                }
            }
            Err(err) => issues.push(ParseIssue {
                path: page.path.clone(),
                message: format!("{err:#}"),
            }),
        }
    }

    for page in &pages {
        match index.load_page(&page.id) {
            Ok(parsed) => collect_unknown_counts(&parsed.content, &mut unknown_types),
            Err(err) => issues.push(ParseIssue {
                path: page.path.clone(),
                message: format!("{err:#}"),
            }),
        }
    }

    println!("pages: {}", pages.len());
    for page in &pages {
        println!("{}\t{}", page.id, page.title);
    }

    let mut type_rows = global_types.into_iter().collect::<Vec<_>>();
    type_rows.sort_by(|a, b| a.0.cmp(&b.0));
    println!("\nnode types observed:");
    for (typ, count) in type_rows {
        println!("{typ}\t{count}");
    }

    let mut unknown_rows = unknown_types.into_iter().collect::<Vec<_>>();
    unknown_rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    println!("\nunknown node types:");
    if unknown_rows.is_empty() {
        println!("<none>");
    } else {
        for (typ, count) in unknown_rows {
            println!("{typ}\t{count}");
        }
    }

    println!("\nparse failures: {}", issues.len());
    for issue in issues {
        println!("{}\t{}", issue.path.display(), issue.message);
    }

    Ok(())
}

fn collect_unknown_counts(nodes: &[Node], out: &mut HashMap<String, usize>) {
    for node in nodes {
        match node {
            Node::Unknown { typ, .. } => {
                *out.entry(typ.clone()).or_insert(0) += 1;
            }
            Node::List { items } => {
                for item in items {
                    collect_unknown_counts(item, out);
                }
            }
            _ => {}
        }
    }
}

/// one row per snippet type in `SNIPPET_TYPES`, then one per unhandled type observed.
fn print_matrix_markdown(observed: &HashMap<String, usize>) {
    let count = |name: &str| observed.get(name).copied().unwrap_or(0);
    let yes_no = |yes: bool| if yes { "yes" } else { "no" };

    println!("# snippet support matrix");
    println!();
    println!(
        "this matrix is generated from `cargo run -p lepiter-core --example probe -- --matrix-md <kb-path>`:\n\
         one row per type in `lepiter_core::SNIPPET_TYPES`, then the types it does not handle that\n\
         the knowledge base has. \"observed\" counts the snippets in that knowledge base."
    );
    println!();
    println!(
        "| source type | observed | parser mapping | render | fence language | editable | link nav | status |"
    );
    println!("|---|---:|---|---|---|---|---|---|");

    for typ in SNIPPET_TYPES {
        let support = support(typ.kind);
        println!(
            "| `{}` | {} | {} | {} | {} | {} | {} | {} |",
            typ.name,
            count(typ.name),
            support.mapping,
            support.render,
            typ.language
                .map_or("-".to_string(), |lang| format!("`{lang}`")),
            yes_no(typ.is_editable()),
            support.link_nav,
            support.status
        );
    }

    let mut unhandled: Vec<_> = observed
        .iter()
        .filter(|(name, _)| SnippetType::of(name).is_none())
        .collect();
    unhandled.sort();
    for (name, count) in unhandled {
        println!(
            "| `{name}` | {count} | `Node::Unknown` | `[[unknown: <type>]]` | - | no | no | fallback |"
        );
    }
}

struct Support {
    mapping: &'static str,
    render: &'static str,
    link_nav: &'static str,
    status: &'static str,
}

fn support(kind: SnippetKind) -> Support {
    let (mapping, render, link_nav, status) = match kind {
        SnippetKind::Text => (
            "`Node::Paragraph`/`Node::Heading`/`Node::Quote`/`Node::Text`",
            "markdown-like",
            "yes",
            "full",
        ),
        SnippetKind::Quote => ("`Node::Quote`", "quote block", "no", "full"),
        SnippetKind::List => ("`Node::List`", "list block", "yes", "full"),
        SnippetKind::Code => ("`Node::Code`", "code block", "no", "full"),
        SnippetKind::PharoLink => (
            "`Node::Code` (`Node::Link` with a `url`)",
            "code block",
            "with a `url`",
            "full",
        ),
        SnippetKind::Element => ("`Node::Code`", "code block", "no", "partial"),
        SnippetKind::Link => ("`Node::Link`", "link line", "yes", "full"),
        SnippetKind::Picture => (
            "`Node::Link`",
            "link line (media reference)",
            "yes (target-dependent)",
            "partial",
        ),
        SnippetKind::Youtube => (
            "`Node::Link`",
            "link line (youtube url)",
            "yes (target-dependent)",
            "partial",
        ),
        SnippetKind::Rewrite => ("`Node::Rewrite`", "rewrite diff block", "no", "full"),
        SnippetKind::Word => ("`Node::Paragraph`", "paragraph text", "no", "full"),
        SnippetKind::Example => (
            "`Node::Paragraph`",
            "`{{gtExample:…}}` annotation",
            "no",
            "full",
        ),
        SnippetKind::Changes => (
            "`Node::Paragraph`",
            "`{{gtChanges:…}}` annotation",
            "no",
            "full",
        ),
    };
    Support {
        mapping,
        render,
        link_nav,
        status,
    }
}
