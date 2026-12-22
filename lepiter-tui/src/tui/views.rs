//! drawing: one view per mode, and the help overlay.

use lepiter_core::{SearchMatchKind, find_ignore_case};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};

use super::edit::{
    apply_cursor_marker, ensure_scroll, render_edit_page, wrap_lines_with_cursor_and_highlight,
};
use super::input::{bindings, global_bindings};
use super::render::{
    highlight_page_search, highlight_selected_link_markers, sanitize_for_terminal,
};
use super::state::{App, Mode};

fn highlight_search_match(text: &str, query: &str) -> Line<'static> {
    let needle = query.trim();
    if needle.is_empty() {
        return Line::raw(text.to_string());
    }
    let Some(found) = find_ignore_case(text, needle) else {
        return Line::raw(text.to_string());
    };
    let before = &text[..found.start];
    let matched = &text[found.clone()];
    let after = &text[found.end..];
    let style = Style::default()
        .bg(Color::Yellow)
        .fg(Color::Black)
        .add_modifier(Modifier::BOLD);
    Line::from(vec![
        Span::raw(before.to_string()),
        Span::styled(matched.to_string(), style),
        Span::raw(after.to_string()),
    ])
}

pub(super) fn ui(frame: &mut Frame, app: &mut App) {
    match app.mode {
        Mode::List | Mode::Search | Mode::NewPageTitle => render_list_view(frame, app),
        Mode::Page | Mode::PageSearch => render_page_view(frame, app),
        Mode::Backlinks => render_backlinks_view(frame, app),
        Mode::Edit => render_edit_view(frame, app),
    }
    if app.show_help {
        render_help_overlay(frame, app.mode);
    }
}

fn render_list_view(frame: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(frame.area());

    if app.mode == Mode::NewPageTitle {
        let title_style = Style::default().fg(Color::Green);
        let title_bar = Paragraph::new(Line::from(vec![
            Span::styled("> ", title_style.add_modifier(Modifier::BOLD)),
            Span::styled(
                app.new_page_title.clone(),
                Style::default().fg(Color::White),
            ),
        ]))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("New Page Title (Enter to create, Esc to cancel)")
                .border_style(title_style),
        );
        frame.render_widget(title_bar, chunks[0]);
    } else {
        let search_title = if app.mode == Mode::Search {
            "Search (typing)"
        } else {
            "Search (/)"
        };
        let search_style = if app.mode == Mode::Search {
            Style::default().fg(Color::Yellow)
        } else {
            Style::default().fg(Color::Gray)
        };
        let search_bar = Paragraph::new(Line::from(vec![
            Span::styled("> ", search_style.add_modifier(Modifier::BOLD)),
            Span::styled(app.search.clone(), Style::default().fg(Color::White)),
        ]))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(search_title)
                .border_style(search_style),
        );
        frame.render_widget(search_bar, chunks[0]);
    }

    let items = app
        .visible_ids
        .iter()
        .map(|id| {
            let Some(meta) = app.index.page(id) else {
                return ListItem::new(id.clone());
            };
            let mut text = format!("{}  [{}]", meta.title, meta.id);
            if let Some(kind) = app.search_hit_kind.get(id)
                && *kind == SearchMatchKind::Content
                && let Some(snippet) = app.snippet_for(id)
            {
                text.push_str("  :: ");
                text.push_str(&snippet);
            }
            if !meta.tags.is_empty() {
                text.push_str("  #");
                text.push_str(&meta.tags.join(" #"));
            }
            let line = highlight_search_match(&sanitize_for_terminal(&text), &app.search);
            ListItem::new(line)
        })
        .collect::<Vec<_>>();

    let mut state = ListState::default();
    state.select(if app.visible_ids.is_empty() {
        None
    } else {
        Some(app.selected)
    });

    let title = if app.mode == Mode::Search {
        "Pages (filtered)".to_string()
    } else {
        "Pages".to_string()
    };

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(Style::default().fg(Color::Blue)),
        )
        .highlight_style(Style::default().bg(Color::DarkGray));
    frame.render_stateful_widget(list, chunks[1], &mut state);

    let mut status = format!(
        "matches: {} | index: {}/{} | cache p/r: {}/{} | j/k move | enter open | / search | n new | ? help | q quit",
        app.visible_ids.len(),
        app.text_index.len(),
        app.index.page_count(),
        app.parsed_cache.len(),
        app.rendered_cache.len()
    );
    if !app.status.is_empty() {
        status.push_str(" | ");
        status.push_str(&app.status);
    }
    let dashboard = format!("{}\n{}", app.plugins.status_line(), status);
    frame.render_widget(
        Paragraph::new(dashboard).style(Style::default().fg(Color::Gray)),
        chunks[2],
    );
}

fn render_page_view(frame: &mut Frame, app: &mut App) {
    let has_search_bar = app.mode == Mode::PageSearch;
    let mut constraints = vec![
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(3),
    ];
    if has_search_bar {
        constraints.push(Constraint::Length(1));
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(frame.area());
    let header = if let Some(page) = app.current_rendered_page() {
        format!("{} [{}]", page.title, page.id)
    } else {
        "No page loaded".to_string()
    };
    frame.render_widget(
        Paragraph::new(header).style(Style::default().fg(Color::Cyan)),
        chunks[0],
    );

    let text = if let Some(page) = app.current_rendered_page() {
        let mut lines = if page.links.is_empty() {
            page.lines.clone()
        } else {
            highlight_selected_link_markers(&page.lines, app.selected_link + 1)
        };
        if !app.page_search_needle.is_empty() {
            let current_line = app
                .page_search_match_lines
                .get(app.page_search_current)
                .copied();
            lines = highlight_page_search(&lines, &app.page_search_needle, current_line);
        }
        Text::from(lines)
    } else {
        Text::from(vec![Line::raw("Press Enter on a page from the list")])
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .title("Page")
        .border_style(Style::default().fg(Color::Blue));
    let inner = block.inner(chunks[1]);
    let paragraph = Paragraph::new(text).block(block).wrap(Wrap { trim: false });
    // scrolling counts wrapped screen rows, so the bottom is the wrapped height
    // less the rows the view has. line_count adds the block's top and bottom
    // but wraps at the width it is given, so it gets the width inside the
    // side borders and the outer height.
    let max_scroll = paragraph
        .line_count(inner.width)
        .saturating_sub(usize::from(chunks[1].height));
    app.page_max_scroll = Some(max_scroll);
    app.page_scroll = app.page_scroll.min(max_scroll);
    let paragraph = paragraph.scroll((app.page_scroll.min(u16::MAX as usize) as u16, 0));
    frame.render_widget(paragraph, chunks[1]);

    let mut footer = if !app.page_search_needle.is_empty() {
        let total = app.page_search_match_lines.len();
        if total > 0 {
            format!(
                "match {}/{} | n/N next/prev | / search | Esc clear | ? help | q quit",
                app.page_search_current + 1,
                total
            )
        } else {
            "no matches | / search | Esc clear | ? help | q quit".to_string()
        }
    } else {
        "j/k scroll | tab/backtab link | enter follow | / search | B backlinks | h back | b list | ? help | q quit".to_string()
    };
    if let Some(page) = app.current_rendered_page() {
        if let Some(link) = page.links.get(app.selected_link) {
            footer.push('\n');
            footer.push_str(&format!(
                "link {}/{}: {} -> {}",
                app.selected_link + 1,
                page.links.len(),
                link.label,
                link.target
            ));
        } else {
            footer.push_str("\nno links on page");
        }
    }
    let dashboard = format!("{}\n{}", app.plugins.status_line(), footer);
    frame.render_widget(Paragraph::new(dashboard), chunks[2]);

    if has_search_bar {
        let search_input = Line::from(vec![
            Span::styled(
                "/",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(app.page_search.clone(), Style::default().fg(Color::White)),
        ]);
        frame.render_widget(
            Paragraph::new(search_input).style(Style::default().bg(Color::Black)),
            chunks[3],
        );
    }
}

fn render_backlinks_view(frame: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(2),
        ])
        .split(frame.area());

    let source_title = app
        .opened
        .as_ref()
        .and_then(|id| app.index.page(id))
        .map(|m| m.title.as_str())
        .unwrap_or("?");
    let header = Paragraph::new(format!("Backlinks to: {source_title}")).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Backlinks (B)")
            .border_style(Style::default().fg(Color::Magenta)),
    );
    frame.render_widget(header, chunks[0]);

    let items = app
        .backlink_ids
        .iter()
        .map(|id| {
            let Some(meta) = app.index.page(id) else {
                return ListItem::new(id.clone());
            };
            let text = format!("{}  [{}]", meta.title, meta.id);
            ListItem::new(sanitize_for_terminal(&text))
        })
        .collect::<Vec<_>>();

    let mut state = ListState::default();
    state.select(if app.backlink_ids.is_empty() {
        None
    } else {
        Some(app.backlink_selected)
    });

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!("{} incoming links", app.backlink_ids.len()))
                .border_style(Style::default().fg(Color::Blue)),
        )
        .highlight_style(Style::default().bg(Color::DarkGray));
    frame.render_stateful_widget(list, chunks[1], &mut state);

    let footer = "j/k navigate | enter open | esc back to page | q quit";
    let dashboard = format!("{}\n{}", app.plugins.status_line(), footer);
    frame.render_widget(
        Paragraph::new(dashboard).style(Style::default().fg(Color::Gray)),
        chunks[2],
    );
}

fn render_edit_view(frame: &mut Frame, app: &mut App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(3),
        ])
        .split(frame.area());

    let (header_text, mut page_lines, mut cursor, mut highlight_line, scroll) =
        if let Some(edit) = app.edit.as_mut() {
            let total = edit.snippets.len();
            let (typ, editable) = edit
                .current()
                .map(|s| (s.typ.clone(), s.editable))
                .unwrap_or_else(|| ("<unknown>".to_string(), false));
            let status = if editable { "editable" } else { "read-only" };
            let header = format!(
                "edit {} ({}/{}) [{}] {}",
                edit.page_id,
                edit.selected + 1,
                total,
                typ,
                status
            );
            let (lines, cursor, highlight_start) = render_edit_page(edit, &mut app.plugins);
            let scroll = edit.preview_scroll;
            (header, lines, cursor, highlight_start, scroll)
        } else {
            ("edit".to_string(), Vec::new(), None, None, 0usize)
        };

    frame.render_widget(
        Paragraph::new(header_text).style(Style::default().fg(Color::Cyan)),
        chunks[0],
    );

    let wrap_width = chunks[1].width.saturating_sub(2) as usize;
    let (wrapped_lines, wrapped_cursor, wrapped_highlight) =
        wrap_lines_with_cursor_and_highlight(&page_lines, wrap_width, cursor, highlight_line);
    cursor = wrapped_cursor;
    highlight_line = wrapped_highlight;
    page_lines = wrapped_lines;

    if let Some(edit) = app.edit.as_mut() {
        let view_height = chunks[1].height.saturating_sub(2) as usize;
        if edit.follow_cursor {
            if let Some((cursor_line, _)) = cursor {
                edit.preview_scroll = ensure_scroll(cursor_line, edit.preview_scroll, view_height);
            } else if let Some(line) = highlight_line {
                edit.preview_scroll = ensure_scroll(line, edit.preview_scroll, view_height);
            }
        }
        let max_scroll = page_lines.len().saturating_sub(view_height);
        if edit.preview_scroll > max_scroll {
            edit.preview_scroll = max_scroll;
        }
    }

    let scroll = app
        .edit
        .as_ref()
        .map(|e| e.preview_scroll)
        .unwrap_or(scroll);
    if let Some((cursor_line, cursor_col)) = cursor {
        apply_cursor_marker(&mut page_lines, cursor_line, cursor_col);
    }
    let text = Text::from(page_lines);
    let paragraph = Paragraph::new(text)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Page")
                .border_style(Style::default().fg(Color::Blue)),
        )
        .scroll((scroll as u16, 0));
    frame.render_widget(paragraph, chunks[1]);

    let footer = "tab/backtab snippet | arrows move | pgup/pgdn page | type to edit | ctrl+u undo | esc done";
    let dashboard = format!("{}\n{}", app.plugins.status_line(), footer);
    frame.render_widget(
        Paragraph::new(dashboard).style(Style::default().fg(Color::Gray)),
        chunks[2],
    );
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    let w = width.min(area.width);
    let h = height.min(area.height);
    Rect::new(x, y, w, h)
}

fn render_help_overlay(frame: &mut Frame, mode: Mode) {
    let key = Style::default()
        .fg(Color::Yellow)
        .add_modifier(Modifier::BOLD);
    let desc = Style::default().fg(Color::White);
    let heading = Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(Color::DarkGray);

    let mut lines: Vec<Line<'static>> = Vec::new();

    lines.push(Line::from(vec![Span::styled(
        "  Keyboard Shortcuts",
        heading,
    )]));
    lines.push(Line::raw(""));

    for (title, bindings) in [
        (mode.title(), bindings(mode)),
        ("Global", global_bindings(mode)),
    ] {
        lines.push(Line::from(vec![
            Span::styled("  ", dim),
            Span::styled(title, heading),
        ]));
        for binding in bindings {
            lines.push(Line::from(vec![
                Span::raw("    "),
                Span::styled(format!("{:<16}", binding.label), key),
                Span::styled(binding.help, desc),
            ]));
        }
        lines.push(Line::raw(""));
    }

    lines.push(Line::from(vec![Span::styled(
        "  press ? or Esc to close",
        dim,
    )]));

    let content_height = lines.len() as u16 + 2; // +2 for borders
    let content_width = 46;
    let area = centered_rect(content_width, content_height, frame.area());

    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Help ")
        .border_style(Style::default().fg(Color::Cyan))
        .style(Style::default().bg(Color::Black));
    let paragraph = Paragraph::new(lines).block(block);
    frame.render_widget(paragraph, area);
}
