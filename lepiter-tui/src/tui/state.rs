//! what the tui shows and the operations on it.

use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use anyhow::{Context, Result};
use lepiter_core::{
    KnowledgeBaseIndex, LinkTargetKind, Page, PageId, PageMeta, PageText, SearchMatchKind,
};

use super::edit::{EditState, collect_snippets, load_raw_page};
use super::plugins::PluginManager;
use super::render::{RenderedPage, render_page};
use crate::page_file::{page_json, write_page};
use crate::util::{LruCache, cache_limit_from_env, matching_snippet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    List,
    Search,
    Page,
    PageSearch,
    Backlinks,
    Edit,
    NewPageTitle,
}

pub(super) struct App {
    pub(super) index: KnowledgeBaseIndex,
    pub(super) plugins: PluginManager,
    pub(super) edit: Option<EditState>,
    pub(super) visible_ids: Vec<PageId>,
    pub(super) selected: usize,
    pub(super) opened: Option<PageId>,
    pub(super) parsed_cache: LruCache<String, Arc<Page>>,
    pub(super) rendered_cache: LruCache<String, RenderedPage>,
    pub(super) page_scroll: usize,
    /// the largest scroll offset the page view allowed at its last draw: the
    /// wrapped height of the page minus the rows on screen. `None` before the
    /// first draw.
    pub(super) page_max_scroll: Option<usize>,
    pub(super) selected_link: usize,
    pub(super) search: String,
    pub(super) search_needle: String,
    pub(super) search_hit_kind: HashMap<PageId, SearchMatchKind>,
    pub(super) text_index: LruCache<String, PageText>,
    pub(super) text_index_queue: VecDeque<PageId>,
    pub(super) history: VecDeque<PageId>,
    pub(super) page_search: String,
    pub(super) page_search_needle: String,
    pub(super) page_search_match_lines: Vec<usize>,
    pub(super) page_search_current: usize,
    pub(super) backlink_ids: Vec<PageId>,
    pub(super) backlink_selected: usize,
    pub(super) new_page_title: String,
    pub(super) mode: Mode,
    pub(super) show_help: bool,
    pub(super) status: String,
}

impl App {
    pub(super) fn new(mut index: KnowledgeBaseIndex) -> Self {
        index.build_backlinks();
        let plugins = PluginManager::from_env();
        let max_parsed_cache = cache_limit_from_env("LEPITER_TUI_PARSED_CACHE", 128);
        let max_rendered_cache = cache_limit_from_env("LEPITER_TUI_RENDERED_CACHE", 128);
        let max_text_index = cache_limit_from_env("LEPITER_TUI_TEXT_INDEX_CACHE", 512);
        let mut app = Self {
            index,
            plugins,
            edit: None,
            visible_ids: Vec::new(),
            selected: 0,
            opened: None,
            parsed_cache: LruCache::new(max_parsed_cache),
            rendered_cache: LruCache::new(max_rendered_cache),
            page_scroll: 0,
            page_max_scroll: None,
            selected_link: 0,
            search: String::new(),
            search_needle: String::new(),
            search_hit_kind: HashMap::new(),
            text_index: LruCache::new(max_text_index),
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
        };
        app.plugins.apply_status(&mut app.status);
        app.reset_text_index_queue();
        app.rebuild_visible_ids();
        app
    }

    pub(super) fn tick(&mut self) {
        self.advance_full_text_index(4);
        if self.mode == Mode::Edit {
            let due = self.edit.as_mut().is_some_and(EditState::maybe_autosave);
            if due {
                self.save_edit();
            }
        }
    }

    /// writes the page being edited, and refreshes what is cached of it.
    pub(super) fn save_edit(&mut self) {
        let Some(edit) = self.edit.as_mut() else {
            return;
        };
        let id = edit.page_id.clone();
        match edit.save_to_disk() {
            Ok(()) => self.refresh_after_edit(&id),
            Err(err) => self.status = format!("edit save failed: {err:#}"),
        }
    }

    pub(super) fn update_search_needle(&mut self) {
        self.search_needle = self.search.trim().to_lowercase();
    }

    pub(super) fn rebuild_visible_ids(&mut self) {
        let query = self.search.trim();
        if query.is_empty() {
            self.visible_ids = self.index.sorted_ids().to_vec();
            self.search_hit_kind.clear();
            self.reset_text_index_queue();
        } else {
            let mut hit_kind: HashMap<PageId, SearchMatchKind> = HashMap::new();
            for (id, kind) in self.index.filter_page_ids_scored(query) {
                hit_kind.insert(id, kind);
            }
            for (id, text) in self.text_index.iter() {
                if hit_kind.contains_key(id) {
                    continue;
                }
                if text.contains(&self.search_needle) {
                    hit_kind.insert(id.clone(), SearchMatchKind::Content);
                }
            }

            let mut ids: Vec<_> = hit_kind.keys().cloned().collect();
            ids.sort_by_cached_key(|id| {
                let title = self.index.page(id).map_or("", |m| m.title_lower.as_str());
                (Reverse(hit_kind[id].score()), title.to_owned(), id.clone())
            });
            self.visible_ids = ids;
            self.search_hit_kind = hit_kind;
        }
        if self.selected >= self.visible_ids.len() {
            self.selected = self.visible_ids.len().saturating_sub(1);
        }
    }

    pub(super) fn selected_id(&self) -> Option<&str> {
        self.visible_ids.get(self.selected).map(String::as_str)
    }

    pub(super) fn move_selection(&mut self, delta: isize) {
        if self.visible_ids.is_empty() {
            self.selected = 0;
            return;
        }
        let max = self.visible_ids.len() as isize - 1;
        let next = (self.selected as isize + delta).clamp(0, max);
        self.selected = next as usize;
    }

    pub(super) fn open_selected_page(&mut self) {
        let Some(id) = self.selected_id().map(ToOwned::to_owned) else {
            return;
        };
        self.open_page(&id, false);
        if self.search_hit_kind.get(&id) == Some(&SearchMatchKind::Content) {
            self.jump_to_search_match(&id);
        }
    }

    pub(super) fn open_page(&mut self, id: &str, from_link: bool) {
        if !self.rendered_cache.touch(id) {
            let page = match self.get_or_load_page(id) {
                Ok(page) => page,
                Err(err) => {
                    self.status = format!("failed to load page: {err:#}");
                    return;
                }
            };
            let rendered = render_page(&page, &mut self.plugins);
            self.rendered_cache.insert(id.to_string(), rendered);
        }

        if from_link && let Some(current) = self.opened.as_ref() {
            if self.history.len() >= 200 {
                self.history.pop_front();
            }
            self.history.push_back(current.clone());
        }

        self.opened = Some(id.to_string());
        self.page_scroll = 0;
        self.selected_link = 0;
        self.clear_page_search();
        self.mode = Mode::Page;
        self.status.clear();
    }

    pub(super) fn enter_edit_mode(&mut self) {
        let Some(page_id) = self.opened.clone() else {
            self.status = "no page loaded".to_string();
            return;
        };
        let Some(meta) = self.index.page(&page_id) else {
            self.status = "page not found".to_string();
            return;
        };
        match load_raw_page(&meta.path) {
            Ok(raw) => {
                let mut snippets = Vec::new();
                collect_snippets(&raw, Vec::new(), &mut snippets);
                if snippets.is_empty() {
                    self.status = "no editable snippets".to_string();
                    return;
                }
                let buffer = snippets[0].text.clone();
                let edit = EditState::new(page_id, meta.path.clone(), raw, snippets, buffer);
                self.edit = Some(edit);
                self.mode = Mode::Edit;
                self.status.clear();
            }
            Err(err) => {
                self.status = format!("failed to load page json: {err:#}");
            }
        }
    }

    pub(super) fn exit_edit_mode(&mut self) {
        if self.edit.as_ref().is_some_and(|edit| edit.dirty) {
            self.save_edit();
        }
        self.edit = None;
        self.mode = Mode::Page;
    }

    pub(super) fn create_page(&mut self, title: &str) {
        let page_uuid = uuid::Uuid::new_v4().to_string();
        let now = lepiter_core::Timestamp::now().to_rfc3339();
        let raw = page_json(&page_uuid, title, &[], Some(&now), Vec::new());
        let file_path = self.index.root().join(format!("{page_uuid}.lepiter"));
        if let Err(err) = write_page(&file_path, &raw) {
            self.status = format!("failed to write page: {err:#}");
            return;
        }

        let meta = match PageMeta::from_file(&file_path) {
            Ok(meta) => meta,
            Err(err) => {
                self.status = format!("failed to read the new page: {err:#}");
                return;
            }
        };
        self.index.register_page(meta);
        // Existing pages may link to this title; rebuild to pick them up.
        self.index.build_backlinks();
        self.rebuild_visible_ids();
        self.open_page(&page_uuid, false);
        self.enter_edit_mode();
    }

    pub(super) fn refresh_after_edit(&mut self, id: &str) {
        if let Ok(page) = self.index.load_page(id) {
            let page = Arc::new(page);
            self.parsed_cache.insert(id.to_string(), Arc::clone(&page));
            let rendered = render_page(&page, &mut self.plugins);
            self.rendered_cache.insert(id.to_string(), rendered);
            self.text_index.insert(id.to_string(), PageText::new(&page));
        }
        self.index.update_backlinks_for(id);
    }

    pub(super) fn get_or_load_page(&mut self, id: &str) -> Result<Arc<Page>> {
        if let Some(page) = self.parsed_cache.get(id) {
            return Ok(Arc::clone(page));
        }

        let page = Arc::new(self.index.load_page(id)?);
        self.parsed_cache.insert(id.to_string(), Arc::clone(&page));
        Ok(page)
    }

    pub(super) fn reset_text_index_queue(&mut self) {
        self.text_index_queue = self.index.sorted_ids().iter().cloned().collect();
    }

    pub(super) fn back_to_list(&mut self) {
        self.mode = Mode::List;
    }

    pub(super) fn back_in_history(&mut self) {
        if let Some(prev) = self.history.pop_back() {
            self.open_page(&prev, false);
        } else {
            self.mode = Mode::List;
        }
    }

    pub(super) fn show_backlinks(&mut self) {
        let Some(page_id) = &self.opened else {
            self.status = "no page open".to_string();
            return;
        };
        let backlinks = self.index.backlinks_for(page_id).to_vec();
        if backlinks.is_empty() {
            self.status = "no backlinks for this page".to_string();
            return;
        }
        self.backlink_ids = backlinks;
        self.backlink_selected = 0;
        self.mode = Mode::Backlinks;
    }

    pub(super) fn move_backlink_selection(&mut self, delta: isize) {
        if self.backlink_ids.is_empty() {
            self.backlink_selected = 0;
            return;
        }
        let max = self.backlink_ids.len() as isize - 1;
        let next = (self.backlink_selected as isize + delta).clamp(0, max);
        self.backlink_selected = next as usize;
    }

    pub(super) fn open_selected_backlink(&mut self) {
        let Some(id) = self.backlink_ids.get(self.backlink_selected).cloned() else {
            return;
        };
        self.open_page(&id, true);
    }

    pub(super) fn scroll_page(&mut self, delta: isize) {
        // Clamp page_scroll to the bottom before applying delta, so a scroll
        // past the end can be brought back with small deltas. The last draw
        // knows the wrapped height; before it, fall back to the source lines.
        let max = self
            .page_max_scroll
            .or_else(|| self.current_rendered_page().map(|page| page.lines.len()));
        if let Some(max) = max {
            self.page_scroll = self.page_scroll.min(max);
        }
        let next = self.page_scroll as isize + delta;
        self.page_scroll = next.max(0) as usize;
    }

    pub(super) fn current_rendered_page(&self) -> Option<&RenderedPage> {
        let id = self.opened.as_ref()?;
        self.rendered_cache.peek(id)
    }

    pub(super) fn move_link_selection(&mut self, delta: isize) {
        let Some(page) = self.current_rendered_page() else {
            return;
        };
        if page.links.is_empty() {
            self.selected_link = 0;
            return;
        }
        let max = page.links.len() as isize - 1;
        let next = (self.selected_link as isize + delta).clamp(0, max);
        self.selected_link = next as usize;
    }

    pub(super) fn open_externally(&mut self) {
        let Some(page_id) = &self.opened else {
            self.status = "no page open".to_string();
            return;
        };
        let Some(meta) = self.index.page(page_id) else {
            self.status = "page not found in index".to_string();
            return;
        };
        let cmd = match std::env::var("LEPITER_OPEN_CMD") {
            Ok(cmd) if !cmd.trim().is_empty() => cmd,
            _ => {
                self.status = "set LEPITER_OPEN_CMD to enable open-externally".to_string();
                return;
            }
        };
        match std::process::Command::new("sh")
            .args(["-c", &cmd])
            .env("LEPITER_PAGE_ID", page_id)
            .env("LEPITER_PAGE_PATH", &meta.path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(_) => self.status = "opened externally".to_string(),
            Err(err) => self.status = format!("failed to open externally: {err:#}"),
        }
    }

    pub(super) fn follow_selected_link(&mut self) {
        let Some(page) = self.current_rendered_page() else {
            return;
        };
        let Some(link) = page.links.get(self.selected_link) else {
            self.status = "no link selected".to_string();
            return;
        };

        match self.index.classify_link(link.kind, &link.target) {
            LinkTargetKind::InternalPage(target_id) => {
                self.open_page(&target_id, true);
            }
            LinkTargetKind::AttachmentPath(_path) => {
                let resolver = self.index.attachment_resolver();
                match resolver.resolve_existing(&link.target) {
                    Ok(path) => {
                        let display = path.display().to_string();
                        match open_with_system(&display) {
                            Ok(()) => self.status = format!("opened attachment: {display}"),
                            Err(err) => self.status = format!("failed to open attachment: {err:#}"),
                        }
                    }
                    Err(err) => self.status = format!("attachment error: {err}"),
                }
            }
            LinkTargetKind::ExternalUrl(url) => match open_with_system(&url) {
                Ok(()) => self.status = format!("opened external link: {url}"),
                Err(err) => self.status = format!("failed to open external link: {err:#}"),
            },
            LinkTargetKind::Unknown(raw) => {
                self.status = format!("unresolved link target: {raw}");
            }
        }
    }

    pub(super) fn advance_full_text_index(&mut self, batch_size: usize) {
        if self.search_needle.is_empty() {
            return;
        }

        let mut changed = false;

        for _ in 0..batch_size {
            let Some(id) = self.text_index_queue.pop_front() else {
                break;
            };
            if self.text_index.contains_key(&id) {
                continue;
            }

            let Ok(page) = self.get_or_load_page(&id) else {
                continue;
            };
            let text = PageText::new(&page);
            if text.contains(&self.search_needle) {
                changed = true;
            }
            self.text_index.insert(id, text);
        }

        if changed {
            self.rebuild_visible_ids();
        }
    }

    pub(super) fn snippet_for(&self, id: &str) -> Option<String> {
        let (text, matched) = self.text_index.peek(id)?.find(&self.search_needle)?;
        matching_snippet(text, matched)
    }

    pub(super) fn jump_to_search_match(&mut self, id: &str) {
        if self.search_needle.is_empty() {
            return;
        }
        let Some(page) = self.rendered_cache.peek(id) else {
            return;
        };
        let mut line_idx = 0usize;
        for (idx, line) in page.lines.iter().enumerate() {
            let text = line
                .spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
                .to_lowercase();
            if text.contains(&self.search_needle) {
                line_idx = idx;
                break;
            }
        }
        self.page_scroll = line_idx;
    }

    pub(super) fn update_page_search_needle(&mut self) {
        self.page_search_needle = self.page_search.trim().to_lowercase();
    }

    pub(super) fn rebuild_page_search_matches(&mut self) {
        self.page_search_match_lines.clear();
        self.page_search_current = 0;
        if self.page_search_needle.is_empty() {
            return;
        }
        let id = match self.opened.as_ref() {
            Some(id) => id.clone(),
            None => return,
        };
        let Some(page) = self.rendered_cache.peek(&id) else {
            return;
        };
        let needle = self.page_search_needle.clone();
        let matches: Vec<usize> = page
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                let text = line
                    .spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
                    .to_lowercase();
                text.contains(&needle)
            })
            .map(|(idx, _)| idx)
            .collect();
        self.page_search_match_lines = matches;
    }

    pub(super) fn page_search_next(&mut self) {
        if self.page_search_match_lines.is_empty() {
            return;
        }
        self.page_search_current =
            (self.page_search_current + 1) % self.page_search_match_lines.len();
        self.page_scroll = self.page_search_match_lines[self.page_search_current];
    }

    pub(super) fn page_search_prev(&mut self) {
        if self.page_search_match_lines.is_empty() {
            return;
        }
        if self.page_search_current == 0 {
            self.page_search_current = self.page_search_match_lines.len() - 1;
        } else {
            self.page_search_current -= 1;
        }
        self.page_scroll = self.page_search_match_lines[self.page_search_current];
    }

    pub(super) fn clear_page_search(&mut self) {
        self.page_search.clear();
        self.page_search_needle.clear();
        self.page_search_match_lines.clear();
        self.page_search_current = 0;
    }
}

fn open_with_system(target: &str) -> Result<()> {
    open::that(target).with_context(|| format!("failed to open target `{target}`"))?;
    Ok(())
}
