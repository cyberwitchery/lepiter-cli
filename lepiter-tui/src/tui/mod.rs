//! the interactive terminal reader and editor.

mod edit;
mod input;
mod plugins;
mod render;
mod state;
mod views;

use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyEventKind};
use ratatui::DefaultTerminal;

use crate::cli::{ArgSpec, open_kb, parse_args};
use input::KeyResult;
use state::App;

pub const SPEC: ArgSpec<'static> = ArgSpec {
    synopsis: "tui [kb-path]",
    summary: "opens the full-screen reader and editor.",
    details: "press `?` in it for the keys.",
    toggles: &[],
    valued: &[],
};

pub fn run_tui(args: Vec<String>) -> Result<()> {
    let Some(args) = parse_args(args, &SPEC)? else {
        return Ok(());
    };
    let index = open_kb(&args.kb_path(0))?;

    let mut terminal = ratatui::init();
    let app = App::new(index);
    let result = run_app(&mut terminal, app);
    ratatui::restore();
    result
}

fn run_app(terminal: &mut DefaultTerminal, mut app: App) -> Result<()> {
    loop {
        terminal.draw(|f| views::ui(f, &mut app))?;

        if !event::poll(Duration::from_millis(100))? {
            app.tick();
            continue;
        }

        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        match app.handle_key(key) {
            KeyResult::Quit => break,
            KeyResult::Continue => {}
            KeyResult::Tick => app.tick(),
            KeyResult::SearchTick => app.advance_full_text_index(4),
        }
    }

    Ok(())
}
