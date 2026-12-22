use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};

use anyhow::{Result, bail};
use lepiter_core::{KnowledgeBaseIndex, LinkEdge};
use serde::Serialize;

use super::output::{PageRefJson, print, title_or_id, write_json};
use super::{ArgSpec, open_kb, parse_args, resolve_page_id_by_title};

const SPEC: ArgSpec<'static> = ArgSpec {
    usage: "usage: lepiter-cli links [--dot] [--json] [--for <page>] [kb-path]\n\n\
            shows the page link graph.\n\n\
            flags:\n  \
              --dot       output as graphviz dot\n  \
              --json      output as json with nodes and edges arrays\n  \
              --for PAGE  show only links involving PAGE (ego graph, resolved by title)",
    toggles: &["--dot", "--json"],
    valued: &[("--for", "page")],
};

pub fn run_links(args: Vec<String>) -> Result<()> {
    let Some(args) = parse_args(args, &SPEC)? else {
        return Ok(());
    };
    let dot = args.has("--dot");
    let json = args.has("--json");

    if dot && json {
        bail!("--dot and --json are mutually exclusive");
    }

    let index = open_kb(&args.kb_path(0))?;

    let graph = index.build_link_graph();

    let ego_page_id = match args.value("--for") {
        Some(title) => Some(resolve_page_id_by_title(&index, title)?),
        None => None,
    };

    let edges: Vec<&LinkEdge> = match &ego_page_id {
        Some(id) => graph.ego(id),
        None => graph.edges.iter().collect(),
    };

    print(|out| {
        if json {
            write_links_json(out, &index, &edges, ego_page_id.as_deref())
        } else if dot {
            write_links_dot(out, &index, &edges)
        } else {
            write_links_text(out, &index, &edges, ego_page_id.as_deref())
        }
    })
}

/// The link graph, as `links --json` prints it.
#[derive(Serialize)]
struct LinksJson<'a> {
    edges: Vec<EdgeJson<'a>>,
    nodes: Vec<PageRefJson<'a>>,
}

#[derive(Serialize)]
struct EdgeJson<'a> {
    source: &'a str,
    target: &'a str,
}

fn write_links_json(
    out: &mut impl Write,
    index: &KnowledgeBaseIndex,
    edges: &[&LinkEdge],
    ego_id: Option<&str>,
) -> io::Result<()> {
    let mut node_ids: BTreeSet<&str> = ego_id.into_iter().collect();
    for edge in edges {
        node_ids.insert(&edge.source);
        node_ids.insert(&edge.target);
    }

    let json = LinksJson {
        edges: edges
            .iter()
            .map(|edge| EdgeJson {
                source: &edge.source,
                target: &edge.target,
            })
            .collect(),
        nodes: node_ids
            .into_iter()
            .map(|id| PageRefJson::new(index, id))
            .collect(),
    };
    write_json(out, &json)
}

fn write_links_dot(
    out: &mut impl Write,
    index: &KnowledgeBaseIndex,
    edges: &[&LinkEdge],
) -> io::Result<()> {
    fn dot_escape(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"")
    }

    let mut node_ids = BTreeSet::new();
    for edge in edges {
        node_ids.insert(&edge.source);
        node_ids.insert(&edge.target);
    }

    writeln!(out, "digraph links {{")?;
    writeln!(out, "  rankdir=LR;")?;
    for id in &node_ids {
        writeln!(
            out,
            "  \"{}\" [label=\"{}\"];",
            dot_escape(id),
            dot_escape(title_or_id(index, id))
        )?;
    }
    for edge in edges {
        writeln!(
            out,
            "  \"{}\" -> \"{}\";",
            dot_escape(&edge.source),
            dot_escape(&edge.target)
        )?;
    }
    writeln!(out, "}}")
}

fn write_links_text(
    out: &mut impl Write,
    index: &KnowledgeBaseIndex,
    edges: &[&LinkEdge],
    ego_id: Option<&str>,
) -> io::Result<()> {
    let mut in_degree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut out_degree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut connected: BTreeSet<&str> = BTreeSet::new();

    for edge in edges {
        *in_degree.entry(&edge.target).or_insert(0) += 1;
        *out_degree.entry(&edge.source).or_insert(0) += 1;
        connected.insert(&edge.source);
        connected.insert(&edge.target);
    }

    let total_pages = if ego_id.is_some() {
        connected.len()
    } else {
        index.page_count()
    };

    writeln!(
        out,
        "Link Graph{}",
        ego_id.map_or(String::new(), |id| format!(
            " (ego: {})",
            title_or_id(index, id)
        ))
    )?;
    writeln!(out, "  pages: {total_pages}")?;
    writeln!(out, "  links: {}", edges.len())?;

    // Most linked-to pages (by in-degree), top 10.
    let mut by_in: Vec<(&str, usize)> = in_degree.iter().map(|(k, v)| (*k, *v)).collect();
    by_in.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| index.cmp_by_title(a.0, b.0)));

    if !by_in.is_empty() {
        writeln!(out, "\nMost Linked Pages:")?;
        for (id, count) in by_in.iter().take(10) {
            writeln!(out, "  {count:>4}  {}", title_or_id(index, id))?;
        }
    }

    // Isolated pages (not in any edge) — only in full-graph mode.
    if ego_id.is_none() {
        let isolated: Vec<&str> = index
            .sorted_ids()
            .iter()
            .filter(|id| !connected.contains(id.as_str()))
            .map(String::as_str)
            .collect();
        if !isolated.is_empty() {
            writeln!(out, "\nIsolated Pages ({}):", isolated.len())?;
            for id in &isolated {
                writeln!(out, "  {}", title_or_id(index, id))?;
            }
        }
    }

    Ok(())
}
