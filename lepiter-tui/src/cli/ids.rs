use std::io::Write;

use anyhow::Result;

use super::output::print;
use super::{ArgSpec, open_kb, parse_args};

pub(super) const SPEC: ArgSpec<'static> = ArgSpec {
    synopsis: "ids [kb-path]",
    summary: "prints page ids only, sorted by title.",
    details: "",
    toggles: &[],
    valued: &[],
};

pub fn run_ids(args: Vec<String>) -> Result<()> {
    let Some(args) = parse_args(args, &SPEC)? else {
        return Ok(());
    };

    let index = open_kb(&args.kb_path(0))?;
    print(|out| {
        for meta in index.sorted_pages() {
            writeln!(out, "{}", meta.id)?;
        }
        Ok(())
    })
}
