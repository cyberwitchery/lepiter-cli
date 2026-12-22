//! keys: the table of bindings per mode, and what each one does.
//!
//! [`bindings`] is the only list of keys. [`App::handle_key`] looks a key up in
//! it, the help overlay prints it, and a test holds `docs/tui.md` to it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::edit::{delete_char_at, delete_char_before, insert_char_at, move_cursor_vertical};
use super::state::{App, Mode};

/// Half the usable terminal height, for PageUp / PageDown scrolling.
fn page_scroll_half() -> isize {
    crossterm::terminal::size()
        .map(|(_, h)| (h.saturating_sub(6) / 2).max(1) as isize)
        .unwrap_or(10)
}

/// Result from processing a key event, telling the event loop what to do next.
pub(super) enum KeyResult {
    /// Exit the application.
    Quit,
    /// Continue without any tick processing.
    Continue,
    /// Run a full tick (text index + autosave).
    Tick,
    /// Advance the full-text search index only.
    SearchTick,
}

/// what a key does. a number is a direction: -1 is up or back, 1 down or on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Quit,
    ShowHelp,
    /// deletes the last character of a search or title input.
    DeleteInput,

    MoveSelection(isize),
    OpenSelected,
    StartSearch,
    CancelSearch,
    StartNewPage,
    CreatePage,
    CancelNewPage,

    Scroll(isize),
    ScrollHalfPage(isize),
    ScrollToTop,
    ScrollToBottom,
    StartPageSearch,
    ConfirmPageSearch,
    CancelPageSearch,
    NextMatch,
    PrevMatch,
    SelectLink(isize),
    FollowLink,
    ShowBacklinks,
    EditPage,
    OpenExternally,
    BackInHistory,
    BackToList,
    /// clears a page search, or goes back to the list when there is none.
    LeavePage,

    MoveBacklink(isize),
    OpenBacklink,
    BackToPage,

    MoveCursor(isize),
    MoveCursorLine(isize),
    CursorToStart,
    CursorToEnd,
    InsertNewline,
    DeleteBeforeCursor,
    DeleteAtCursor,
    ScrollPreview(isize),
    SwitchSnippet(isize),
    AppendSnippet,
    Undo,
    ExitEdit,
}

/// a key, held with control or not.
#[derive(Clone, Copy)]
struct Key {
    code: KeyCode,
    ctrl: bool,
}

const fn key(code: KeyCode) -> Key {
    Key { code, ctrl: false }
}

const fn ch(c: char) -> Key {
    key(KeyCode::Char(c))
}

const fn ctrl(c: char) -> Key {
    Key {
        code: KeyCode::Char(c),
        ctrl: true,
    }
}

/// one line of the key reference and the keys it stands for.
pub(super) struct Binding {
    pub(super) label: &'static str,
    pub(super) help: &'static str,
    /// empty for typing, which takes every key the mode does not bind.
    keys: &'static [(Key, Action)],
}

const fn bind(label: &'static str, help: &'static str, keys: &'static [(Key, Action)]) -> Binding {
    Binding { label, help, keys }
}

/// keys of the modes that take no text.
const GLOBAL: &[Binding] = &[
    bind("q", "quit", &[(ch('q'), Action::Quit)]),
    bind("?", "toggle this help", &[(ch('?'), Action::ShowHelp)]),
];

const LIST: &[Binding] = &[
    bind(
        "j / Down",
        "move down",
        &[
            (ch('j'), Action::MoveSelection(1)),
            (key(KeyCode::Down), Action::MoveSelection(1)),
        ],
    ),
    bind(
        "k / Up",
        "move up",
        &[
            (ch('k'), Action::MoveSelection(-1)),
            (key(KeyCode::Up), Action::MoveSelection(-1)),
        ],
    ),
    bind(
        "Enter",
        "open page",
        &[(key(KeyCode::Enter), Action::OpenSelected)],
    ),
    bind("/", "search pages", &[(ch('/'), Action::StartSearch)]),
    bind("n", "create new page", &[(ch('n'), Action::StartNewPage)]),
];

const SEARCH: &[Binding] = &[
    bind("type", "filter pages", &[]),
    bind(
        "Backspace",
        "delete character",
        &[(key(KeyCode::Backspace), Action::DeleteInput)],
    ),
    bind(
        "Up / Down",
        "navigate results",
        &[
            (key(KeyCode::Up), Action::MoveSelection(-1)),
            (key(KeyCode::Down), Action::MoveSelection(1)),
        ],
    ),
    bind(
        "Enter",
        "open selected",
        &[(key(KeyCode::Enter), Action::OpenSelected)],
    ),
    bind(
        "Esc",
        "cancel search",
        &[(key(KeyCode::Esc), Action::CancelSearch)],
    ),
];

const NEW_PAGE_TITLE: &[Binding] = &[
    bind("type", "enter the title", &[]),
    bind(
        "Backspace",
        "delete character",
        &[(key(KeyCode::Backspace), Action::DeleteInput)],
    ),
    bind(
        "Enter",
        "create page and edit it",
        &[(key(KeyCode::Enter), Action::CreatePage)],
    ),
    bind(
        "Esc",
        "cancel",
        &[(key(KeyCode::Esc), Action::CancelNewPage)],
    ),
];

const PAGE: &[Binding] = &[
    bind(
        "j / Down",
        "scroll down",
        &[
            (ch('j'), Action::Scroll(1)),
            (key(KeyCode::Down), Action::Scroll(1)),
        ],
    ),
    bind(
        "k / Up",
        "scroll up",
        &[
            (ch('k'), Action::Scroll(-1)),
            (key(KeyCode::Up), Action::Scroll(-1)),
        ],
    ),
    bind(
        "PgUp / PgDn",
        "half-page scroll",
        &[
            (key(KeyCode::PageUp), Action::ScrollHalfPage(-1)),
            (key(KeyCode::PageDown), Action::ScrollHalfPage(1)),
        ],
    ),
    bind("g", "go to top", &[(ch('g'), Action::ScrollToTop)]),
    bind("G", "go to bottom", &[(ch('G'), Action::ScrollToBottom)]),
    bind("/", "search in page", &[(ch('/'), Action::StartPageSearch)]),
    bind(
        "n / N",
        "next / prev match",
        &[(ch('n'), Action::NextMatch), (ch('N'), Action::PrevMatch)],
    ),
    bind(
        "Tab / Shift+Tab",
        "next / prev link",
        &[
            (key(KeyCode::Tab), Action::SelectLink(1)),
            (key(KeyCode::BackTab), Action::SelectLink(-1)),
        ],
    ),
    bind(
        "Enter",
        "follow link",
        &[(key(KeyCode::Enter), Action::FollowLink)],
    ),
    bind("B", "show backlinks", &[(ch('B'), Action::ShowBacklinks)]),
    bind("e", "edit page", &[(ch('e'), Action::EditPage)]),
    bind("O", "open externally", &[(ch('O'), Action::OpenExternally)]),
    bind("h", "back in history", &[(ch('h'), Action::BackInHistory)]),
    bind("b", "back to list", &[(ch('b'), Action::BackToList)]),
    bind(
        "Esc",
        "clear search / back",
        &[(key(KeyCode::Esc), Action::LeavePage)],
    ),
];

const PAGE_SEARCH: &[Binding] = &[
    bind("type", "search page content", &[]),
    bind(
        "Backspace",
        "delete character",
        &[(key(KeyCode::Backspace), Action::DeleteInput)],
    ),
    bind(
        "Enter",
        "confirm search",
        &[(key(KeyCode::Enter), Action::ConfirmPageSearch)],
    ),
    bind(
        "Esc",
        "cancel search",
        &[(key(KeyCode::Esc), Action::CancelPageSearch)],
    ),
];

const BACKLINKS: &[Binding] = &[
    bind(
        "j / Down",
        "move down",
        &[
            (ch('j'), Action::MoveBacklink(1)),
            (key(KeyCode::Down), Action::MoveBacklink(1)),
        ],
    ),
    bind(
        "k / Up",
        "move up",
        &[
            (ch('k'), Action::MoveBacklink(-1)),
            (key(KeyCode::Up), Action::MoveBacklink(-1)),
        ],
    ),
    bind(
        "Enter",
        "open page",
        &[(key(KeyCode::Enter), Action::OpenBacklink)],
    ),
    bind(
        "Esc",
        "back to page",
        &[(key(KeyCode::Esc), Action::BackToPage)],
    ),
];

const EDIT: &[Binding] = &[
    bind("type", "insert text", &[]),
    bind(
        "Arrows",
        "move cursor",
        &[
            (key(KeyCode::Left), Action::MoveCursor(-1)),
            (key(KeyCode::Right), Action::MoveCursor(1)),
            (key(KeyCode::Up), Action::MoveCursorLine(-1)),
            (key(KeyCode::Down), Action::MoveCursorLine(1)),
        ],
    ),
    bind(
        "Home / End",
        "start / end of text",
        &[
            (key(KeyCode::Home), Action::CursorToStart),
            (key(KeyCode::End), Action::CursorToEnd),
        ],
    ),
    bind(
        "Enter",
        "insert line break",
        &[(key(KeyCode::Enter), Action::InsertNewline)],
    ),
    bind(
        "Backspace / Del",
        "delete before / at cursor",
        &[
            (key(KeyCode::Backspace), Action::DeleteBeforeCursor),
            (key(KeyCode::Delete), Action::DeleteAtCursor),
        ],
    ),
    bind(
        "PgUp / PgDn",
        "scroll preview",
        &[
            (key(KeyCode::PageUp), Action::ScrollPreview(-1)),
            (key(KeyCode::PageDown), Action::ScrollPreview(1)),
        ],
    ),
    bind(
        "Tab / Shift+Tab",
        "next / prev snippet",
        &[
            (key(KeyCode::Tab), Action::SwitchSnippet(1)),
            (key(KeyCode::BackTab), Action::SwitchSnippet(-1)),
        ],
    ),
    bind(
        "Ctrl+A",
        "append new text snippet",
        &[(ctrl('a'), Action::AppendSnippet)],
    ),
    bind("Ctrl+U", "undo", &[(ctrl('u'), Action::Undo)]),
    bind(
        "Esc",
        "save and exit",
        &[(key(KeyCode::Esc), Action::ExitEdit)],
    ),
];

/// the keys of `mode`, without the [`global_bindings`].
pub(super) fn bindings(mode: Mode) -> &'static [Binding] {
    match mode {
        Mode::List => LIST,
        Mode::Search => SEARCH,
        Mode::NewPageTitle => NEW_PAGE_TITLE,
        Mode::Page => PAGE,
        Mode::PageSearch => PAGE_SEARCH,
        Mode::Backlinks => BACKLINKS,
        Mode::Edit => EDIT,
    }
}

/// the keys every mode that takes no text shares.
pub(super) fn global_bindings(mode: Mode) -> &'static [Binding] {
    match mode {
        Mode::List | Mode::Page | Mode::Backlinks => GLOBAL,
        Mode::Search | Mode::NewPageTitle | Mode::PageSearch | Mode::Edit => &[],
    }
}

impl Mode {
    pub(super) fn title(self) -> &'static str {
        match self {
            Mode::List => "List",
            Mode::Search => "Search",
            Mode::NewPageTitle => "New Page",
            Mode::Page => "Page",
            Mode::PageSearch => "Page Search",
            Mode::Backlinks => "Backlinks",
            Mode::Edit => "Edit",
        }
    }
}

fn action_for(mode: Mode, event: KeyEvent) -> Option<Action> {
    let with_ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    bindings(mode)
        .iter()
        .chain(global_bindings(mode))
        .flat_map(|binding| binding.keys)
        .find(|(key, _)| key.code == event.code && (with_ctrl || !key.ctrl))
        .map(|(_, action)| *action)
}

impl App {
    pub(super) fn handle_key(&mut self, event: KeyEvent) -> KeyResult {
        if self.show_help {
            if matches!(event.code, KeyCode::Char('?') | KeyCode::Esc) {
                self.show_help = false;
            }
            return KeyResult::Continue;
        }

        let result = match self.mode {
            Mode::Search => KeyResult::SearchTick,
            Mode::PageSearch => KeyResult::Continue,
            _ => KeyResult::Tick,
        };
        match (action_for(self.mode, event), event.code) {
            (Some(Action::Quit), _) => return KeyResult::Quit,
            (Some(action), _) => self.perform(action),
            (None, KeyCode::Char(c)) => {
                self.type_char(c, event.modifiers.contains(KeyModifiers::CONTROL));
            }
            (None, _) => {}
        }
        result
    }

    /// the text the mode's input line holds, for a mode that has one.
    fn input_mut(&mut self) -> Option<&mut String> {
        match self.mode {
            Mode::Search => Some(&mut self.search),
            Mode::PageSearch => Some(&mut self.page_search),
            Mode::NewPageTitle => Some(&mut self.new_page_title),
            Mode::List | Mode::Page | Mode::Backlinks | Mode::Edit => None,
        }
    }

    fn type_char(&mut self, c: char, with_ctrl: bool) {
        if let Some(input) = self.input_mut() {
            input.push(c);
            self.input_changed();
        } else if self.mode == Mode::Edit && !with_ctrl {
            self.insert_in_edit(c);
        }
    }

    fn input_changed(&mut self) {
        match self.mode {
            Mode::Search => self.search_changed(),
            Mode::PageSearch => {
                self.page_search_changed();
                if let Some(&line) = self.page_search_match_lines.first() {
                    self.page_scroll = line;
                }
            }
            _ => {}
        }
    }

    fn search_changed(&mut self) {
        self.update_search_needle();
        self.rebuild_visible_ids();
    }

    fn page_search_changed(&mut self) {
        self.update_page_search_needle();
        self.rebuild_page_search_matches();
    }

    fn perform(&mut self, action: Action) {
        match action {
            // the event loop quits
            Action::Quit => {}
            Action::ShowHelp => self.show_help = true,
            Action::DeleteInput => {
                if let Some(input) = self.input_mut() {
                    input.pop();
                    self.input_changed();
                }
            }

            Action::MoveSelection(delta) => self.move_selection(delta),
            Action::OpenSelected => {
                self.mode = Mode::List;
                self.open_selected_page();
            }
            Action::StartSearch => {
                self.search.clear();
                self.search_changed();
                self.mode = Mode::Search;
            }
            Action::CancelSearch => {
                self.search.clear();
                self.search_changed();
                self.mode = Mode::List;
            }
            Action::StartNewPage => {
                self.new_page_title.clear();
                self.mode = Mode::NewPageTitle;
            }
            Action::CreatePage => {
                let title = std::mem::take(&mut self.new_page_title);
                match title.trim() {
                    "" => self.mode = Mode::List,
                    title => self.create_page(title),
                }
            }
            Action::CancelNewPage => {
                self.new_page_title.clear();
                self.mode = Mode::List;
            }

            Action::Scroll(delta) => self.scroll_page(delta),
            Action::ScrollHalfPage(direction) => {
                self.scroll_page(direction * page_scroll_half());
            }
            Action::ScrollToTop => self.page_scroll = 0,
            // before the first draw the bottom is unknown; the draw clamps.
            Action::ScrollToBottom => {
                self.page_scroll = self.page_max_scroll.unwrap_or(usize::MAX);
            }
            Action::StartPageSearch => {
                self.page_search.clear();
                self.page_search_changed();
                self.mode = Mode::PageSearch;
            }
            Action::ConfirmPageSearch => {
                self.mode = Mode::Page;
                if !self.page_search_match_lines.is_empty() {
                    self.page_scroll = self.page_search_match_lines[self.page_search_current];
                }
            }
            Action::CancelPageSearch => {
                self.clear_page_search();
                self.mode = Mode::Page;
            }
            Action::NextMatch => self.page_search_next(),
            Action::PrevMatch => self.page_search_prev(),
            Action::SelectLink(delta) => self.move_link_selection(delta),
            Action::FollowLink => self.follow_selected_link(),
            Action::ShowBacklinks => self.show_backlinks(),
            Action::EditPage => self.enter_edit_mode(),
            Action::OpenExternally => self.open_externally(),
            Action::BackInHistory => self.back_in_history(),
            Action::BackToList => self.back_to_list(),
            Action::LeavePage if self.page_search_needle.is_empty() => self.back_to_list(),
            Action::LeavePage => self.clear_page_search(),

            Action::MoveBacklink(delta) => self.move_backlink_selection(delta),
            Action::OpenBacklink => self.open_selected_backlink(),
            Action::BackToPage => self.mode = Mode::Page,

            Action::SwitchSnippet(delta) => self.switch_edit_snippet(delta),
            Action::ExitEdit => self.exit_edit_mode(),
            Action::Undo => {
                if self.edit.as_mut().is_some_and(|edit| edit.undo()) {
                    self.save_edit();
                }
            }
            Action::AppendSnippet => {
                if let Some(edit) = self.edit.as_mut() {
                    edit.append_text_snippet();
                }
            }
            Action::ScrollPreview(direction) => {
                if let Some(edit) = self.edit.as_mut() {
                    edit.preview_scroll = edit.preview_scroll.saturating_add_signed(direction * 10);
                    edit.follow_cursor = false;
                    edit.snapshot_pending = true;
                }
            }
            Action::InsertNewline => self.insert_in_edit('\n'),
            Action::MoveCursor(_)
            | Action::MoveCursorLine(_)
            | Action::CursorToStart
            | Action::CursorToEnd => self.move_edit_cursor(action),
            Action::DeleteBeforeCursor | Action::DeleteAtCursor => self.delete_in_edit(action),
        }
    }

    fn move_edit_cursor(&mut self, action: Action) {
        let Some(edit) = self.edit.as_mut().filter(|edit| edit.is_editable()) else {
            return;
        };
        let len = edit.buffer.chars().count();
        match action {
            Action::MoveCursor(delta) => {
                edit.cursor = edit.cursor.saturating_add_signed(delta).min(len);
            }
            Action::MoveCursorLine(delta) => move_cursor_vertical(edit, delta),
            Action::CursorToStart => edit.cursor = 0,
            Action::CursorToEnd => edit.cursor = len,
            _ => return,
        }
        edit.snapshot_pending = true;
    }

    fn delete_in_edit(&mut self, action: Action) {
        let Some(edit) = self.edit.as_mut().filter(|edit| edit.is_editable()) else {
            return;
        };
        let before = action == Action::DeleteBeforeCursor;
        let nothing_there = match before {
            true => edit.cursor == 0,
            false => edit.cursor >= edit.buffer.chars().count(),
        };
        if nothing_there {
            return;
        }
        edit.maybe_push_undo_snapshot();
        let delete = if before {
            delete_char_before
        } else {
            delete_char_at
        };
        if delete(&mut edit.buffer, &mut edit.cursor) {
            edit.commit_buffer();
        }
    }

    fn insert_in_edit(&mut self, c: char) {
        let Some(edit) = self.edit.as_mut().filter(|edit| edit.is_editable()) else {
            return;
        };
        edit.maybe_push_undo_snapshot();
        insert_char_at(&mut edit.buffer, &mut edit.cursor, c);
        edit.commit_buffer();
    }

    fn switch_edit_snippet(&mut self, delta: isize) {
        let Some(edit) = self.edit.as_mut() else {
            return;
        };
        edit.commit_buffer();
        if edit.dirty {
            self.save_edit();
        }
        let Some(edit) = self.edit.as_mut().filter(|edit| !edit.snippets.is_empty()) else {
            return;
        };
        edit.selected = edit
            .selected
            .saturating_add_signed(delta)
            .min(edit.snippets.len() - 1);
        if let Some(entry) = edit.current() {
            edit.set_buffer(entry.text.clone());
        }
        edit.follow_cursor = true;
    }
}

#[cfg(test)]
mod tests {
    use super::super::edit::{EditState, collect_snippets};
    use super::super::plugins::PluginManager;
    use super::*;
    use crate::util::LruCache;
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
    use serde_json::json;
    use std::collections::{HashMap, VecDeque};
    use std::path::PathBuf;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn key_ctrl(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::CONTROL,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    /// Build a minimal App with no pages for testing key routing logic.
    fn make_app() -> App {
        let mut index = lepiter_core::KnowledgeBaseIndex::open(fixtures_dir()).unwrap();
        index.build_backlinks();
        App {
            index,
            plugins: PluginManager::empty(),
            edit: None,
            visible_ids: Vec::new(),
            selected: 0,
            opened: None,
            parsed_cache: LruCache::new(16),
            rendered_cache: LruCache::new(16),
            page_scroll: 0,
            page_max_scroll: None,
            selected_link: 0,
            search: String::new(),
            search_needle: String::new(),
            search_hit_kind: HashMap::new(),
            text_index: LruCache::new(16),
            text_index_queue: VecDeque::new(),
            history: VecDeque::new(),
            page_search: String::new(),
            page_search_needle: String::new(),
            page_search_match_lines: Vec::new(),
            page_search_current: 0,
            backlink_ids: Vec::new(),
            backlink_selected: 0,
            new_page_title: String::new(),
            mode: Mode::List,
            show_help: false,
            status: String::new(),
        }
    }

    #[test]
    fn docs_list_every_binding() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs/tui.md");
        let docs = std::fs::read_to_string(path).unwrap();
        let table = |title: &str, bindings: &[Binding]| {
            let rows = bindings
                .iter()
                .map(|b| format!("| `{}` | {} |\n", b.label, b.help))
                .collect::<String>();
            format!("### {title}\n\n| key | action |\n|-----|--------|\n{rows}")
        };
        let mut tables = vec![table("list, page and backlinks", GLOBAL)];
        for mode in [
            Mode::List,
            Mode::Search,
            Mode::NewPageTitle,
            Mode::Page,
            Mode::PageSearch,
            Mode::Backlinks,
            Mode::Edit,
        ] {
            tables.push(table(&mode.title().to_lowercase(), bindings(mode)));
        }
        let expected = tables.join("\n");
        assert!(
            docs.contains(&expected),
            "docs/tui.md should hold:\n{expected}"
        );
    }

    #[test]
    fn no_mode_binds_a_key_twice() {
        for mode in [
            Mode::List,
            Mode::Search,
            Mode::NewPageTitle,
            Mode::Page,
            Mode::PageSearch,
            Mode::Backlinks,
            Mode::Edit,
        ] {
            let mut seen = Vec::new();
            for binding in bindings(mode).iter().chain(global_bindings(mode)) {
                for (key, _) in binding.keys {
                    assert!(!seen.contains(&key.code), "{mode:?} {:?}", key.code);
                    seen.push(key.code);
                }
            }
        }
    }

    fn fixtures_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("lepiter-core")
            .join("tests")
            .join("fixtures")
            .join("corpus")
    }

    /// Build an App that has a page opened in Page mode with some links.
    fn make_app_on_page() -> App {
        let mut app = make_app();
        app.rebuild_visible_ids();
        // Open the first page so we're in Page mode.
        if let Some(id) = app.visible_ids.first().cloned() {
            app.open_page(&id, false);
        }
        assert_eq!(app.mode, Mode::Page);
        app
    }

    fn make_edit_state() -> EditState {
        let raw = json!({
            "children": {
                "items": [
                    {"__type": "textSnippet", "string": "hello world"},
                    {"__type": "textSnippet", "string": "second snippet"}
                ]
            }
        });
        let mut snippets = Vec::new();
        collect_snippets(&raw, Vec::new(), &mut snippets);
        let buffer = snippets[0].text.clone();
        EditState::new(
            "test-page".into(),
            PathBuf::from("/tmp/test.json"),
            raw,
            snippets,
            buffer,
        )
    }

    /// An App in `mode`: Page mode has a page open, the others start empty.
    fn make_app_in(mode: Mode) -> App {
        if mode == Mode::Page {
            return make_app_on_page();
        }
        let mut app = make_app();
        app.mode = mode;
        app
    }

    /// An App over a one-page knowledge base whose page has two links.
    fn make_app_on_page_with_two_links() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let page = json!({
            "uid": { "uuid": "two-links" },
            "pageType": { "title": "two links" },
            "children": { "items": [
                { "__type": "textSnippet", "string": "[a](https://a.example) and [b](https://b.example)" }
            ] }
        });
        std::fs::write(dir.path().join("two-links.lepiter"), page.to_string()).unwrap();
        let mut app = make_app();
        app.index = lepiter_core::KnowledgeBaseIndex::open(dir.path()).unwrap();
        app.open_page("two-links", false);
        assert_eq!(app.mode, Mode::Page);
        assert_eq!(app.current_rendered_page().unwrap().links.len(), 2);
        (dir, app)
    }

    // ── Help mode ──────────────────────────────────────────────────

    #[test]
    fn help_mode_dismisses_only_on_question_mark_or_esc() {
        let cases = [
            (KeyCode::Char('?'), false),
            (KeyCode::Esc, false),
            // 'q' must NOT quit while help is showing.
            (KeyCode::Char('q'), true),
            (KeyCode::Enter, true),
        ];
        for (code, still_shown) in cases {
            let mut app = make_app();
            app.show_help = true;
            let result = app.handle_key(press(code));
            assert_eq!(app.show_help, still_shown, "{code:?}");
            assert!(matches!(result, KeyResult::Continue), "{code:?}");
        }
    }

    // ── q and ? per mode ───────────────────────────────────────────

    #[test]
    fn q_quits_and_question_mark_shows_help_in_every_browsing_mode() {
        let cases = [
            (Mode::List, 'q', true),
            (Mode::Page, 'q', true),
            (Mode::Backlinks, 'q', true),
            (Mode::List, '?', false),
            (Mode::Page, '?', false),
            (Mode::Backlinks, '?', false),
        ];
        for (mode, c, quits) in cases {
            let mut app = make_app_in(mode);
            assert!(!app.show_help);
            let result = app.handle_key(press(KeyCode::Char(c)));
            assert_eq!(matches!(result, KeyResult::Quit), quits, "{mode:?} {c}");
            assert_eq!(app.show_help, !quits, "{mode:?} {c}");
        }
    }

    // ── List mode ──────────────────────────────────────────────────

    #[test]
    fn list_slash_enters_search_mode() {
        let mut app = make_app();
        app.handle_key(press(KeyCode::Char('/')));
        assert_eq!(app.mode, Mode::Search);
        assert!(app.search.is_empty());
    }

    #[test]
    fn list_esc_stays_in_list() {
        let mut app = make_app();
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn list_movement_keys_move_the_selection() {
        let cases = [
            (KeyCode::Char('j'), 0, 1),
            (KeyCode::Char('k'), 1, 0),
            (KeyCode::Down, 0, 1),
            (KeyCode::Up, 1, 0),
            (KeyCode::Char('k'), 0, 0),
        ];
        for (code, start, expected) in cases {
            let mut app = make_app();
            app.rebuild_visible_ids();
            assert!(app.visible_ids.len() >= 2);
            app.selected = start;
            app.handle_key(press(code));
            assert_eq!(app.selected, expected, "{code:?} from {start}");
        }
    }

    #[test]
    fn list_enter_opens_page() {
        let mut app = make_app();
        app.rebuild_visible_ids();
        if app.visible_ids.is_empty() {
            return;
        }
        app.selected = 0;
        app.handle_key(press(KeyCode::Enter));
        assert_eq!(app.mode, Mode::Page);
        assert!(app.opened.is_some());
    }

    // ── Search mode ────────────────────────────────────────────────

    #[test]
    fn search_typing_accumulates_chars() {
        let mut app = make_app();
        app.mode = Mode::Search;
        app.handle_key(press(KeyCode::Char('a')));
        app.handle_key(press(KeyCode::Char('b')));
        app.handle_key(press(KeyCode::Char('c')));
        assert_eq!(app.search, "abc");
    }

    #[test]
    fn search_backspace_removes_last_char() {
        let mut app = make_app();
        app.mode = Mode::Search;
        app.search = "abc".to_string();
        app.handle_key(press(KeyCode::Backspace));
        assert_eq!(app.search, "ab");
    }

    #[test]
    fn search_backspace_on_empty_is_noop() {
        let mut app = make_app();
        app.mode = Mode::Search;
        app.handle_key(press(KeyCode::Backspace));
        assert!(app.search.is_empty());
    }

    #[test]
    fn search_esc_clears_and_returns_to_list() {
        let mut app = make_app();
        app.mode = Mode::Search;
        app.search = "query".to_string();
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::List);
        assert!(app.search.is_empty());
    }

    #[test]
    fn search_enter_opens_selected_page() {
        let mut app = make_app();
        app.rebuild_visible_ids();
        app.mode = Mode::Search;
        app.handle_key(press(KeyCode::Enter));
        assert_eq!(app.mode, Mode::Page);
        assert_eq!(app.opened.as_deref(), Some(app.visible_ids[0].as_str()));
    }

    #[test]
    fn search_up_down_navigate_results() {
        let mut app = make_app();
        app.rebuild_visible_ids();
        app.mode = Mode::Search;
        if app.visible_ids.len() < 2 {
            return;
        }
        app.selected = 0;
        app.handle_key(press(KeyCode::Down));
        assert_eq!(app.selected, 1);
        app.handle_key(press(KeyCode::Up));
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn search_lists_tied_titles_in_page_id_order() {
        let dir = tempfile::tempdir().unwrap();
        for (id, title) in [
            ("p5", "Same"),
            ("p2", "same"),
            ("p8", "SAME"),
            ("p1", "Same"),
            ("p7", "same"),
            ("p3", "SAME"),
            ("p6", "Same"),
            ("p4", "same"),
        ] {
            let page = json!({ "uid": { "uuid": id }, "pageType": { "title": title } });
            std::fs::write(dir.path().join(format!("{id}.lepiter")), page.to_string()).unwrap();
        }
        let mut app = make_app();
        app.index = lepiter_core::KnowledgeBaseIndex::open(dir.path()).unwrap();
        app.search = "same".to_string();
        app.rebuild_visible_ids();
        assert_eq!(
            app.visible_ids,
            ["p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"]
        );
    }

    #[test]
    fn search_always_returns_search_tick() {
        for code in [KeyCode::Char('x'), KeyCode::Esc, KeyCode::F(1)] {
            let mut app = make_app();
            app.mode = Mode::Search;
            let result = app.handle_key(press(code));
            assert!(matches!(result, KeyResult::SearchTick), "{code:?}");
        }
    }

    // ── Page mode ──────────────────────────────────────────────────

    #[test]
    fn page_b_returns_to_list() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('b')));
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn page_scroll_keys_scroll_the_page_not_the_list() {
        let cases = [
            (KeyCode::Char('j'), 0, 1),
            (KeyCode::Char('k'), 5, 4),
            (KeyCode::Char('k'), 0, 0),
            (KeyCode::Down, 0, 1),
            (KeyCode::Up, 3, 2),
            (KeyCode::Char('g'), 50, 0),
        ];
        for (code, start, expected) in cases {
            let mut app = make_app_on_page();
            let selected = app.selected;
            app.page_scroll = start;
            app.handle_key(press(code));
            assert_eq!(app.page_scroll, expected, "{code:?} from {start}");
            assert_eq!(app.selected, selected, "{code:?} moved the list selection");
        }
    }

    #[test]
    fn page_big_g_scrolls_to_bottom() {
        let mut app = make_app_on_page();
        let last = app
            .current_rendered_page()
            .unwrap()
            .lines
            .iter()
            .map(|line| line.to_string())
            .rfind(|line| !line.trim().is_empty())
            .unwrap();
        app.handle_key(press(KeyCode::Char('G')));
        let screen = draw(&mut app, 80, 24);
        assert!(screen.contains(last.trim()), "{last:?} not on screen");
    }

    #[test]
    fn page_scrolling_reaches_the_bottom_of_wrapped_text() {
        // a first source line that wraps to more rows than a 40x12 page view
        // shows: at word boundaries, and as one unbroken run that only fits
        // the 38 columns inside the borders, not the 40 outside them.
        for first in ["wrapped words ".repeat(15), "x".repeat(240)] {
            let mut app = make_app_on_page();
            let id = app.opened.clone().unwrap();
            let mut page = app.current_rendered_page().unwrap().clone();
            page.lines = vec![
                ratatui::text::Line::raw(first.clone()),
                ratatui::text::Line::raw("BOTTOM_SENTINEL"),
            ];
            page.links.clear();
            app.rendered_cache.insert(id, page);

            for keys in [vec![KeyCode::Char('G')], vec![KeyCode::Char('j'); 100]] {
                app.page_scroll = 0;
                assert!(!draw(&mut app, 40, 12).contains("BOTTOM_SENTINEL"));
                for code in &keys {
                    app.handle_key(press(*code));
                }
                let screen = draw(&mut app, 40, 12);
                assert!(screen.contains("BOTTOM_SENTINEL"), "{first:.20}: {keys:?}");
                // and the view can come back up at once.
                let bottom = app.page_scroll;
                app.handle_key(press(KeyCode::Char('k')));
                assert_eq!(app.page_scroll, bottom - 1, "{first:.20}: {keys:?}");
            }
        }
    }

    fn draw(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| crate::tui::views::ui(frame, app))
            .unwrap();
        format!("{:?}", terminal.backend().buffer())
    }

    #[test]
    fn page_esc_returns_to_list() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn page_slash_enters_page_search() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('/')));
        assert_eq!(app.mode, Mode::PageSearch);
    }

    #[test]
    fn page_h_goes_back_in_history() {
        let mut app = make_app_on_page();
        // No history — should go to List.
        app.handle_key(press(KeyCode::Char('h')));
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn page_h_with_history_opens_previous() {
        let mut app = make_app();
        app.rebuild_visible_ids();
        if app.visible_ids.len() < 2 {
            return;
        }
        // Open first page, then open second as a link follow.
        let first = app.visible_ids[0].clone();
        let second = app.visible_ids[1].clone();
        app.open_page(&first, false);
        app.open_page(&second, true); // pushes first to history
        assert_eq!(app.opened.as_deref(), Some(second.as_str()));

        app.handle_key(press(KeyCode::Char('h')));
        assert_eq!(app.opened.as_deref(), Some(first.as_str()));
        assert_eq!(app.mode, Mode::Page);
    }

    #[test]
    fn page_tab_cycles_link_selection_forward() {
        let (_dir, mut app) = make_app_on_page_with_two_links();
        assert_eq!(app.selected_link, 0);
        app.handle_key(press(KeyCode::Tab));
        assert_eq!(app.selected_link, 1);
    }

    #[test]
    fn page_backtab_cycles_link_selection_backward() {
        let (_dir, mut app) = make_app_on_page_with_two_links();
        app.selected_link = 1;
        app.handle_key(press(KeyCode::BackTab));
        assert_eq!(app.selected_link, 0);
    }

    #[test]
    fn page_tab_on_a_page_without_links_resets_link_selection() {
        for code in [KeyCode::Tab, KeyCode::BackTab] {
            let mut app = make_app_on_page();
            app.selected_link = 3;
            app.handle_key(press(code));
            assert_eq!(app.selected_link, 0, "{code:?}");
        }
    }

    #[test]
    fn page_pageup_scrolls_half_page() {
        let mut app = make_app_on_page();
        app.page_scroll = 20;
        app.handle_key(press(KeyCode::PageUp));
        assert!(app.page_scroll < 20);
    }

    #[test]
    fn page_pagedown_scrolls_half_page() {
        let mut app = make_app_on_page();
        app.page_scroll = 0;
        app.handle_key(press(KeyCode::PageDown));
        assert!(app.page_scroll > 0);
    }

    // ── Edit mode ──────────────────────────────────────────────────

    #[test]
    fn edit_mode_returns_tick() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        app.edit = Some(make_edit_state());
        let result = app.handle_key(press(KeyCode::Char('x')));
        assert!(matches!(result, KeyResult::Tick));
    }

    #[test]
    fn edit_esc_exits_to_page_mode() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        app.edit = Some(make_edit_state());
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::Page);
        assert!(app.edit.is_none());
    }

    #[test]
    fn edit_page_keys_scroll_the_preview() {
        let cases = [
            (KeyCode::PageUp, 15, 5),
            (KeyCode::PageDown, 0, 10),
            (KeyCode::PageUp, 3, 0),
        ];
        for (code, start, expected) in cases {
            let mut app = make_app();
            app.mode = Mode::Edit;
            let mut edit = make_edit_state();
            edit.preview_scroll = start;
            app.edit = Some(edit);
            app.handle_key(press(code));
            assert_eq!(
                app.edit.as_ref().unwrap().preview_scroll,
                expected,
                "{code:?} from {start}"
            );
        }
    }

    #[test]
    fn edit_cursor_keys_move_the_cursor() {
        // The buffer is "hello world", 11 chars.
        let cases = [
            (KeyCode::Left, 5, 4),
            (KeyCode::Right, 0, 1),
            (KeyCode::Left, 0, 0),
            (KeyCode::Right, 11, 11),
            (KeyCode::Home, 5, 0),
            (KeyCode::End, 0, 11),
        ];
        for (code, start, expected) in cases {
            let mut app = make_app();
            app.mode = Mode::Edit;
            let mut edit = make_edit_state();
            assert_eq!(edit.buffer, "hello world");
            edit.cursor = start;
            app.edit = Some(edit);
            app.handle_key(press(code));
            assert_eq!(
                app.edit.as_ref().unwrap().cursor,
                expected,
                "{code:?} from {start}"
            );
        }
    }

    #[test]
    fn edit_char_inserts_into_buffer() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        let mut edit = make_edit_state();
        edit.cursor = 0;
        app.edit = Some(edit);
        app.handle_key(press(KeyCode::Char('X')));
        assert_eq!(app.edit.as_ref().unwrap().buffer, "Xhello world");
        assert_eq!(app.edit.as_ref().unwrap().cursor, 1);
    }

    #[test]
    fn edit_enter_inserts_newline() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        let mut edit = make_edit_state();
        edit.cursor = 5;
        app.edit = Some(edit);
        app.handle_key(press(KeyCode::Enter));
        assert_eq!(app.edit.as_ref().unwrap().buffer, "hello\n world");
        assert_eq!(app.edit.as_ref().unwrap().cursor, 6);
    }

    #[test]
    fn edit_backspace_deletes_before_cursor() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        let mut edit = make_edit_state();
        edit.cursor = 1;
        app.edit = Some(edit);
        app.handle_key(press(KeyCode::Backspace));
        assert_eq!(app.edit.as_ref().unwrap().buffer, "ello world");
        assert_eq!(app.edit.as_ref().unwrap().cursor, 0);
    }

    #[test]
    fn edit_delete_removes_char_at_cursor() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        let mut edit = make_edit_state();
        edit.cursor = 0;
        app.edit = Some(edit);
        app.handle_key(press(KeyCode::Delete));
        assert_eq!(app.edit.as_ref().unwrap().buffer, "ello world");
        assert_eq!(app.edit.as_ref().unwrap().cursor, 0);
    }

    #[test]
    fn edit_ctrl_u_undoes() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        let mut edit = make_edit_state();
        // Push a snapshot, then modify.
        edit.push_undo_snapshot();
        let original = edit.buffer.clone();
        edit.buffer = "modified".to_string();
        edit.cursor = 8;
        edit.commit_buffer();
        app.edit = Some(edit);

        app.handle_key(key_ctrl(KeyCode::Char('u')));
        assert_eq!(app.edit.as_ref().unwrap().buffer, original);
    }

    #[test]
    fn edit_ctrl_char_is_ignored() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        let edit = make_edit_state();
        let before = edit.buffer.clone();
        app.edit = Some(edit);
        app.handle_key(key_ctrl(KeyCode::Char('b')));
        assert_eq!(app.edit.as_ref().unwrap().buffer, before);
    }

    #[test]
    fn edit_tab_and_backtab_switch_snippets_within_bounds() {
        // make_edit_state has two snippets.
        let cases = [
            (0, KeyCode::Tab, 1),
            (1, KeyCode::BackTab, 0),
            (1, KeyCode::Tab, 1),
            (0, KeyCode::BackTab, 0),
        ];
        for (start, code, expected) in cases {
            let mut app = make_app();
            app.mode = Mode::Edit;
            let mut edit = make_edit_state();
            assert_eq!(edit.snippets.len(), 2);
            edit.selected = start;
            let text = edit.snippets[start].text.clone();
            edit.set_buffer(text);
            app.edit = Some(edit);
            app.handle_key(press(code));
            assert_eq!(
                app.edit.as_ref().unwrap().selected,
                expected,
                "{code:?} from {start}"
            );
        }
    }

    // ── Open externally ────────────────────────────────────────────

    #[test]
    fn page_shift_o_triggers_open_externally() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('O')));
        // Without LEPITER_OPEN_CMD set, the method prompts the user.
        assert!(app.status.contains("LEPITER_OPEN_CMD"));
    }

    #[test]
    fn list_shift_o_is_noop() {
        let mut app = make_app();
        app.handle_key(press(KeyCode::Char('O')));
        assert!(app.status.is_empty());
    }

    // ── Mode transitions ───────────────────────────────────────────

    #[test]
    fn page_to_edit_to_page_roundtrip() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('e')));
        assert_eq!(app.mode, Mode::Edit);
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::Page);
    }

    // ── Unrecognized keys ──────────────────────────────────────────

    #[test]
    fn list_and_page_keys_return_tick() {
        let cases = [
            (Mode::List, KeyCode::Esc),
            (Mode::List, KeyCode::F(12)),
            (Mode::Page, KeyCode::F(12)),
        ];
        for (mode, code) in cases {
            let mut app = make_app_in(mode);
            let result = app.handle_key(press(code));
            assert!(matches!(result, KeyResult::Tick), "{mode:?} {code:?}");
        }
    }

    // ── Page mode: keys that should NOT work ───────────────────────

    #[test]
    fn list_g_does_not_change_scroll() {
        let mut app = make_app();
        app.page_scroll = 42;
        app.handle_key(press(KeyCode::Char('g')));
        // 'g' only works in Page mode; in List, it's a no-op.
        assert_eq!(app.page_scroll, 42);
    }

    // ── Page search mode ──────────────────────────────────────────

    #[test]
    fn page_search_accumulates_chars() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('/')));
        app.handle_key(press(KeyCode::Char('h')));
        app.handle_key(press(KeyCode::Char('e')));
        assert_eq!(app.page_search, "he");
        assert_eq!(app.page_search_needle, "he");
    }

    #[test]
    fn page_search_backspace_removes_char() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('/')));
        app.handle_key(press(KeyCode::Char('a')));
        app.handle_key(press(KeyCode::Char('b')));
        app.handle_key(press(KeyCode::Backspace));
        assert_eq!(app.page_search, "a");
    }

    #[test]
    fn page_search_esc_clears_and_returns_to_page() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('/')));
        app.handle_key(press(KeyCode::Char('x')));
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::Page);
        assert!(app.page_search.is_empty());
        assert!(app.page_search_needle.is_empty());
    }

    #[test]
    fn page_search_enter_returns_to_page_with_search_active() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('/')));
        app.handle_key(press(KeyCode::Char('t')));
        app.handle_key(press(KeyCode::Enter));
        assert_eq!(app.mode, Mode::Page);
        // Search needle should be preserved after Enter.
        assert_eq!(app.page_search_needle, "t");
    }

    #[test]
    fn page_search_returns_continue() {
        let mut app = make_app_on_page();
        app.handle_key(press(KeyCode::Char('/')));
        let result = app.handle_key(press(KeyCode::Char('x')));
        assert!(matches!(result, KeyResult::Continue));
    }

    #[test]
    fn page_esc_clears_active_search_before_going_to_list() {
        let mut app = make_app_on_page();
        // Enter page search and confirm with Enter
        app.handle_key(press(KeyCode::Char('/')));
        app.handle_key(press(KeyCode::Char('t')));
        app.handle_key(press(KeyCode::Enter));
        assert_eq!(app.mode, Mode::Page);
        assert!(!app.page_search_needle.is_empty());
        // First Esc clears the search but stays in Page mode.
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::Page);
        assert!(app.page_search_needle.is_empty());
        // Second Esc goes to list.
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn page_n_without_search_is_noop() {
        let mut app = make_app_on_page();
        let scroll_before = app.page_scroll;
        app.handle_key(press(KeyCode::Char('n')));
        assert_eq!(app.page_scroll, scroll_before);
    }

    #[test]
    fn page_search_n_cycles_forward() {
        let mut app = make_app_on_page();
        // Set up a fake match list to test cycling.
        app.page_search_needle = "test".to_string();
        app.page_search_match_lines = vec![5, 10, 20];
        app.page_search_current = 0;
        app.handle_key(press(KeyCode::Char('n')));
        assert_eq!(app.page_search_current, 1);
        assert_eq!(app.page_scroll, 10);
        app.handle_key(press(KeyCode::Char('n')));
        assert_eq!(app.page_search_current, 2);
        assert_eq!(app.page_scroll, 20);
        // Wraps around.
        app.handle_key(press(KeyCode::Char('n')));
        assert_eq!(app.page_search_current, 0);
        assert_eq!(app.page_scroll, 5);
    }

    #[test]
    fn page_search_shift_n_cycles_backward() {
        let mut app = make_app_on_page();
        app.page_search_needle = "test".to_string();
        app.page_search_match_lines = vec![5, 10, 20];
        app.page_search_current = 0;
        // N (shift-n) goes backward, wrapping to end.
        app.handle_key(press(KeyCode::Char('N')));
        assert_eq!(app.page_search_current, 2);
        assert_eq!(app.page_scroll, 20);
        app.handle_key(press(KeyCode::Char('N')));
        assert_eq!(app.page_search_current, 1);
        assert_eq!(app.page_scroll, 10);
    }

    #[test]
    fn open_page_clears_page_search() {
        let mut app = make_app_on_page();
        app.page_search = "something".to_string();
        app.page_search_needle = "something".to_string();
        app.page_search_match_lines = vec![1, 2];
        app.page_search_current = 1;
        let id = app.visible_ids[1].clone();
        app.open_page(&id, false);
        assert!(app.page_search.is_empty());
        assert!(app.page_search_needle.is_empty());
        assert!(app.page_search_match_lines.is_empty());
        assert_eq!(app.page_search_current, 0);
    }

    // ── Backlinks mode ─────────────────────────────────────────────

    #[test]
    fn page_shift_b_shows_backlinks_or_status() {
        let mut app = make_app_on_page();
        assert_eq!(app.opened.as_deref(), Some("fixture-page-alpha"));
        app.handle_key(press(KeyCode::Char('B')));
        assert_eq!(app.mode, Mode::Backlinks);
        assert_eq!(app.backlink_ids, vec!["fixture-page-beta".to_string()]);
    }

    #[test]
    fn backlinks_esc_returns_to_page() {
        let mut app = make_app_on_page();
        app.mode = Mode::Backlinks;
        app.backlink_ids = vec!["dummy".to_string()];
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::Page);
    }

    #[test]
    fn backlinks_j_k_navigate() {
        let mut app = make_app();
        app.mode = Mode::Backlinks;
        app.backlink_ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        app.backlink_selected = 0;

        app.handle_key(press(KeyCode::Char('j')));
        assert_eq!(app.backlink_selected, 1);

        app.handle_key(press(KeyCode::Char('k')));
        assert_eq!(app.backlink_selected, 0);
    }

    #[test]
    fn backlinks_selection_clamps() {
        let mut app = make_app();
        app.mode = Mode::Backlinks;
        app.backlink_ids = vec!["a".to_string()];
        app.backlink_selected = 0;

        app.handle_key(press(KeyCode::Char('k')));
        assert_eq!(app.backlink_selected, 0);

        app.handle_key(press(KeyCode::Char('j')));
        assert_eq!(app.backlink_selected, 0); // only 1 item
    }

    #[test]
    fn backlinks_returns_tick() {
        let mut app = make_app();
        app.mode = Mode::Backlinks;
        let result = app.handle_key(press(KeyCode::Char('j')));
        assert!(matches!(result, KeyResult::Tick));
    }

    // ── New page title mode ───────────────────────────────────────

    #[test]
    fn list_n_enters_new_page_title_mode() {
        let mut app = make_app();
        app.handle_key(press(KeyCode::Char('n')));
        assert_eq!(app.mode, Mode::NewPageTitle);
        assert!(app.new_page_title.is_empty());
    }

    #[test]
    fn new_page_title_typing_accumulates() {
        let mut app = make_app();
        app.mode = Mode::NewPageTitle;
        app.handle_key(press(KeyCode::Char('H')));
        app.handle_key(press(KeyCode::Char('i')));
        assert_eq!(app.new_page_title, "Hi");
    }

    #[test]
    fn new_page_title_backspace_removes_char() {
        let mut app = make_app();
        app.mode = Mode::NewPageTitle;
        app.new_page_title = "abc".to_string();
        app.handle_key(press(KeyCode::Backspace));
        assert_eq!(app.new_page_title, "ab");
    }

    #[test]
    fn new_page_title_esc_cancels() {
        let mut app = make_app();
        app.mode = Mode::NewPageTitle;
        app.new_page_title = "something".to_string();
        app.handle_key(press(KeyCode::Esc));
        assert_eq!(app.mode, Mode::List);
        assert!(app.new_page_title.is_empty());
    }

    #[test]
    fn new_page_title_empty_enter_returns_to_list() {
        let mut app = make_app();
        app.mode = Mode::NewPageTitle;
        app.handle_key(press(KeyCode::Enter));
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn new_page_title_returns_tick() {
        let mut app = make_app();
        app.mode = Mode::NewPageTitle;
        let result = app.handle_key(press(KeyCode::Char('x')));
        assert!(matches!(result, KeyResult::Tick));
    }

    // ── Ctrl+A append snippet ─────────────────────────────────────

    #[test]
    fn edit_ctrl_a_appends_snippet() {
        let mut app = make_app();
        app.mode = Mode::Edit;
        let edit = make_edit_state();
        assert_eq!(edit.snippets.len(), 2);
        app.edit = Some(edit);
        app.handle_key(key_ctrl(KeyCode::Char('a')));
        let edit = app.edit.as_ref().unwrap();
        assert_eq!(edit.snippets.len(), 3);
        assert_eq!(edit.selected, 2);
        assert!(edit.buffer.is_empty());
        assert!(edit.dirty);
    }
}
