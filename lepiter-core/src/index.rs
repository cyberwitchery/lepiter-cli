use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;
use walkdir::WalkDir;

use serde::Serialize;

use crate::inline_link::LinkKind;
use crate::model::{
    AttachmentResolver, LinkTargetKind, Node, Page, PageId, PageMeta, ParseIssue, SearchHit,
    SearchMatchKind, TitleResolution,
};
use crate::parse::parse_item_recursive;
use crate::properties::KbProperties;
use crate::search::page_content_contains;
use crate::util::{
    PageAnnotation, extract_attachment_relative, extract_links, extract_page_annotations,
    extract_uuid_like, is_external_target, uid_from_base36, uid_from_uuid, uuid_from_uid,
};

/// Indexed knowledge base metadata with lazy page loading.
#[derive(Debug, Clone)]
pub struct KnowledgeBaseIndex {
    root: PathBuf,
    /// Metadata map keyed by canonical page id.
    pages: HashMap<PageId, PageMeta>,
    /// Page ids in case-insensitive title sort order, ties by id, computed at
    /// open time, maintained by [`Self::register_page`].
    sorted_ids: Vec<PageId>,
    /// Exact-title lookup index: lowercased title -> page ids sharing that title.
    /// Kept in sync with `pages` by [`Self::register_page`].
    title_index: HashMap<String, Vec<PageId>>,
    /// Non-fatal issues encountered while scanning metadata.
    index_issues: Vec<ParseIssue>,
    /// Reverse link index: target page id -> sorted list of source page ids that link to it.
    backlinks: HashMap<PageId, Vec<PageId>>,
    /// Forward link index: source page id -> set of target page ids it links to.
    /// Kept in sync with `backlinks`.
    forward_links: HashMap<PageId, HashSet<PageId>>,
    /// Ids claimed by more than one `.lepiter` file, captured during [`Self::open`]
    /// before the collision is lost to `pages`.
    duplicate_ids: Vec<DuplicateId>,
    /// what `lepiter.properties` says.
    properties: KbProperties,
    /// this knowledge base's uid, from `properties`.
    database_id: Option<u128>,
}

/// Former entry point for opening a knowledge base.
#[deprecated(since = "0.13.0", note = "use `KnowledgeBaseIndex::open`")]
pub struct KnowledgeBase;

#[allow(deprecated)]
impl KnowledgeBase {
    /// See [`KnowledgeBaseIndex::open`].
    pub fn open(path: impl AsRef<Path>) -> Result<KnowledgeBaseIndex> {
        KnowledgeBaseIndex::open(path)
    }
}

impl KnowledgeBaseIndex {
    /// Scans a knowledge base directory and builds a page metadata index.
    ///
    /// This operation only reads metadata and does not parse full page content.
    /// Full parsing is done lazily via [`Self::load_page`]. A page or a
    /// `lepiter.properties` that cannot be read is in [`Self::index_issues`].
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let root = path.as_ref().to_path_buf();
        let mut pages = HashMap::new();
        let mut issues = Vec::new();
        let mut id_paths: HashMap<PageId, Vec<PathBuf>> = HashMap::new();

        for entry in WalkDir::new(&root)
            .min_depth(1)
            .max_depth(1)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let file_type = entry.file_type();
            let file_path = entry.path();
            if !file_type.is_file()
                || file_path.extension().and_then(|e| e.to_str()) != Some("lepiter")
            {
                continue;
            }

            match PageMeta::from_file(file_path) {
                Ok(meta) => {
                    id_paths
                        .entry(meta.id.clone())
                        .or_default()
                        .push(file_path.to_path_buf());
                    pages.insert(meta.id.clone(), meta);
                }
                Err(err) => issues.push(ParseIssue {
                    path: file_path.to_path_buf(),
                    message: format!("{err:#}"),
                }),
            }
        }

        let sorted_ids = compute_sorted_ids(&pages);
        let title_index = compute_title_index(&pages, &sorted_ids);
        let duplicate_ids = collect_duplicate_ids(id_paths);
        let (properties, issue) = KbProperties::read(&root);
        issues.extend(issue);
        let database_id = properties.uuid.as_deref().and_then(uid_from_uuid);

        Ok(Self {
            root,
            pages,
            sorted_ids,
            title_index,
            index_issues: issues,
            backlinks: HashMap::new(),
            forward_links: HashMap::new(),
            duplicate_ids,
            properties,
            database_id,
        })
    }

    /// Metadata of page `id`, or `None` when the index has no such page.
    pub fn page(&self, id: &str) -> Option<&PageMeta> {
        self.pages.get(id)
    }

    /// Number of pages in the index.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Page ids in case-insensitive title order, ties by id.
    pub fn sorted_ids(&self) -> &[PageId] {
        &self.sorted_ids
    }

    /// Non-fatal issues met while opening the knowledge base.
    pub fn index_issues(&self) -> &[ParseIssue] {
        &self.index_issues
    }

    /// Ids claimed by more than one page file, sorted by id.
    pub fn duplicate_ids(&self) -> &[DuplicateId] {
        &self.duplicate_ids
    }

    /// What the knowledge base's `lepiter.properties` says about it.
    pub fn properties(&self) -> &KbProperties {
        &self.properties
    }

    /// Registers a page in the index, inserting it at the correct
    /// sorted position via binary search.  If the page already exists, its old sort position
    /// is removed first so re-registration never creates duplicates
    /// (and handles title changes correctly).
    ///
    /// The exact-title index is kept in sync as well: on a title change the
    /// page id is moved from its stale title bucket to the new one, and
    /// now-empty buckets are dropped.
    pub fn register_page(&mut self, meta: PageMeta) {
        let id = meta.id.clone();
        let new_title_lower = meta.title_lower.clone();
        let old_title_lower = self.pages.get(&id).map(|m| m.title_lower.clone());

        if old_title_lower.is_some()
            && let Some(pos) = self.sorted_ids.iter().position(|i| i == &id)
        {
            self.sorted_ids.remove(pos);
        }
        self.pages.insert(id.clone(), meta);
        insert_sorted_by_title(&mut self.sorted_ids, &self.pages, id.clone());

        if old_title_lower.as_deref() != Some(new_title_lower.as_str()) {
            if let Some(old) = &old_title_lower {
                self.remove_from_title_index(old, &id);
            }
            insert_sorted_by_title(
                self.title_index.entry(new_title_lower).or_default(),
                &self.pages,
                id,
            );
        }
    }

    /// Removes `id` from the `title_lower` bucket of the exact-title index,
    /// dropping the bucket entirely once it is empty.
    fn remove_from_title_index(&mut self, title_lower: &str, id: &str) {
        if let Some(bucket) = self.title_index.get_mut(title_lower) {
            bucket.retain(|i| i != id);
            if bucket.is_empty() {
                self.title_index.remove(title_lower);
            }
        }
    }

    /// Loads and parses a single page by canonical id.
    ///
    /// Returns an error if the id is missing from the index or if JSON parsing fails.
    pub fn load_page(&self, id: &str) -> Result<Page> {
        let meta = self
            .pages
            .get(id)
            .with_context(|| format!("page id not found: {id}"))?;

        let file = File::open(&meta.path)
            .with_context(|| format!("failed to open page file {}", meta.path.display()))?;
        let reader = BufReader::new(file);
        let raw: Value =
            serde_json::from_reader(reader).with_context(|| "failed to decode page JSON")?;

        let mut content = Vec::new();
        if let Some(items) = raw
            .get("children")
            .and_then(|v| v.get("items"))
            .and_then(Value::as_array)
        {
            for item in items {
                parse_item_recursive(item, &mut content);
            }
        }

        Ok(Page {
            id: meta.id.clone(),
            title: meta.title.clone(),
            updated_at: meta.updated_at,
            tags: meta.tags.clone(),
            content,
        })
    }

    /// Returns metadata entries in cached title-sorted order.
    pub fn sorted_pages(&self) -> Vec<&PageMeta> {
        self.sorted_ids
            .iter()
            .filter_map(|id| self.pages.get(id))
            .collect()
    }

    /// orders two page ids as [`Self::sorted_ids`] does.
    pub fn cmp_by_title(&self, a: &str, b: &str) -> Ordering {
        title_sort_key(&self.pages, a).cmp(&title_sort_key(&self.pages, b))
    }

    /// Returns page ids filtered by metadata query (title/id/tags), sorted by title.
    pub fn filter_page_ids(&self, query: &str) -> Vec<PageId> {
        let needle = query.trim().to_lowercase();
        let mut metas = self.sorted_pages();
        if !needle.is_empty() {
            metas.retain(|m| page_meta_match_kind(m, &needle).is_some());
        }
        metas.into_iter().map(|m| m.id.clone()).collect()
    }

    /// Returns page ids with their match kinds, filtered by metadata query.
    pub fn filter_page_ids_scored(&self, query: &str) -> Vec<(PageId, SearchMatchKind)> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let metas = self.sorted_pages();
        metas
            .into_iter()
            .filter_map(|m| page_meta_match_kind(m, &needle).map(|kind| (m.id.clone(), kind)))
            .collect()
    }

    /// Searches pages by metadata and optionally content, returning hits
    /// ranked by relevance (title > tag > content), with ties broken
    /// alphabetically by title.
    pub fn search_hits(&self, query: &str, include_content: bool) -> Vec<SearchHit> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }

        let mut by_id: HashMap<PageId, SearchMatchKind> = HashMap::new();
        let metas = self.sorted_pages();

        for meta in &metas {
            if let Some(kind) = page_meta_match_kind(meta, &needle) {
                by_id.insert(meta.id.clone(), kind);
            }
        }

        if include_content {
            for meta in &metas {
                if by_id.contains_key(&meta.id) {
                    continue;
                }
                let Ok(page) = self.load_page(&meta.id) else {
                    continue;
                };
                if page_content_contains(&page, &needle) {
                    by_id.insert(meta.id.clone(), SearchMatchKind::Content);
                }
            }
        }

        let mut hits: Vec<SearchHit> = metas
            .iter()
            .filter_map(|meta| {
                by_id.get(&meta.id).map(|kind| SearchHit {
                    id: meta.id.clone(),
                    kind: *kind,
                })
            })
            .collect();
        hits.sort_by_key(|h| std::cmp::Reverse(h.kind.score()));
        hits
    }

    /// Resolves a page id from title using case-insensitive exact match, then partial match.
    pub fn resolve_page_id_by_title(&self, title: &str) -> TitleResolution {
        let needle = title.trim().to_lowercase();
        if needle.is_empty() {
            return TitleResolution::NotFound;
        }

        if let Some(exact) = self.resolve_exact_from_index(&needle) {
            return exact;
        }

        let partial = self
            .sorted_pages()
            .iter()
            .filter(|m| m.title_lower.contains(&needle))
            .map(|m| m.id.clone())
            .collect::<Vec<_>>();
        match partial.len() {
            1 => TitleResolution::Unique(partial[0].clone()),
            0 => TitleResolution::NotFound,
            _ => TitleResolution::Ambiguous(partial),
        }
    }

    /// Looks up exact (case-insensitive) title matches via the precomputed
    /// index.  `needle` must already be lowercased; it is not trimmed.  Returns
    /// `None` when no page has that exact title, so callers can decide whether
    /// to report `NotFound` or fall back to a substring search.
    fn resolve_exact_from_index(&self, needle: &str) -> Option<TitleResolution> {
        match self.title_index.get(needle).map(Vec::as_slice) {
            Some([id]) => Some(TitleResolution::Unique(id.clone())),
            Some(ids) if ids.len() > 1 => Some(TitleResolution::Ambiguous(ids.to_vec())),
            _ => None,
        }
    }

    /// Resolves a page id from title using a case-insensitive *exact* match
    /// only, never falling back to a substring like [`Self::resolve_page_id_by_title`].
    /// Used for wikilink/`page:`/`title:` resolution, where a substring hit would
    /// fabricate a graph edge and hide a genuinely broken link.
    pub fn resolve_page_id_by_title_exact(&self, title: &str) -> TitleResolution {
        let needle = title.trim().to_lowercase();
        if needle.is_empty() {
            return TitleResolution::NotFound;
        }

        self.resolve_exact_from_index(&needle)
            .unwrap_or(TitleResolution::NotFound)
    }

    /// Classifies a raw link target for navigation/open behavior.
    pub fn classify_link_target(&self, raw: &str) -> LinkTargetKind {
        let target = raw.trim();
        if target.is_empty() {
            return LinkTargetKind::Unknown(raw.to_string());
        }

        if self.pages.contains_key(target) {
            return LinkTargetKind::InternalPage(target.to_string());
        }

        if let Some(rest) = target.strip_prefix("page:") {
            let id = rest.trim();
            if self.pages.contains_key(id) {
                return LinkTargetKind::InternalPage(id.to_string());
            }
            if let TitleResolution::Unique(resolved) = self.resolve_page_id_by_title_exact(id) {
                return LinkTargetKind::InternalPage(resolved);
            }
        }
        if let Some(rest) = target.strip_prefix("title:") {
            return match self.resolve_page_id_by_title_exact(rest.trim()) {
                TitleResolution::Unique(id) => LinkTargetKind::InternalPage(id),
                _ => LinkTargetKind::Unknown(target.to_string()),
            };
        }

        if let Some(uuid) = extract_uuid_like(target)
            && self.pages.contains_key(uuid)
        {
            return LinkTargetKind::InternalPage(uuid.to_string());
        }

        if is_external_target(target) {
            return LinkTargetKind::ExternalUrl(target.to_string());
        }

        if let Some(path) = self.attachment_resolver().resolve_path(target) {
            return LinkTargetKind::AttachmentPath(path);
        }

        match self.resolve_page_id_by_title_exact(target) {
            TitleResolution::Unique(id) => LinkTargetKind::InternalPage(id),
            _ => LinkTargetKind::Unknown(target.to_string()),
        }
    }

    /// [`Self::classify_link_target`] for a link's kind and [`crate::InlineLink::name`],
    /// except that a wikilink names the page titled exactly as written first.
    pub fn classify_link(&self, kind: LinkKind, name: &str) -> LinkTargetKind {
        if kind == LinkKind::Wiki
            && let Some(TitleResolution::Unique(id)) =
                self.resolve_exact_from_index(&name.to_lowercase())
        {
            return LinkTargetKind::InternalPage(id);
        }
        self.classify_link_target(name)
    }

    /// what a `{{gtPage:…}}` annotation links to, or `None` when it names another
    /// knowledge base. a title resolves as written, untrimmed.
    fn classify_page_annotation(
        &self,
        annotation: &PageAnnotation,
    ) -> Option<(String, LinkTargetKind)> {
        if let Some(db) = &annotation.db
            && self
                .database_id
                .is_none_or(|own| uid_from_base36(db) != Some(own))
        {
            return None;
        }
        if let Some(name) = &annotation.name {
            let kind = match self.resolve_exact_from_index(&name.to_lowercase()) {
                Some(TitleResolution::Unique(id)) => LinkTargetKind::InternalPage(id),
                _ => LinkTargetKind::Unknown(name.clone()),
            };
            return Some((name.clone(), kind));
        }
        let id = annotation.id.as_ref()?;
        let kind = uid_from_base36(id)
            .map(uuid_from_uid)
            .filter(|page_id| self.pages.contains_key(page_id))
            .map_or_else(
                || LinkTargetKind::Unknown(id.clone()),
                LinkTargetKind::InternalPage,
            );
        Some((id.clone(), kind))
    }

    /// every link in `nodes`: the inline ones, then the page annotations.
    fn page_links(&self, nodes: &[Node]) -> Vec<PageLink> {
        let inline = self.inline_links(nodes).into_iter();
        let annotated = self.annotation_links(nodes).into_iter();
        inline
            .map(|(target, kind)| (target, kind, true))
            .chain(annotated.map(|(target, kind)| (target, kind, false)))
            .map(|(target, kind, inline)| PageLink {
                target,
                kind,
                inline,
            })
            .collect()
    }

    /// the inline links in `nodes`, each target with what it links to.
    fn inline_links(&self, nodes: &[Node]) -> Vec<(String, LinkTargetKind)> {
        extract_links(nodes)
            .into_iter()
            .map(|(kind, name)| {
                let link = self.classify_link(kind, &name);
                let target = match kind {
                    LinkKind::Wiki => name.trim().to_string(),
                    LinkKind::Markdown => name,
                };
                (target, link)
            })
            .collect()
    }

    /// the `{{gtPage:…}}` annotations in `nodes` naming this knowledge base, with what each links to.
    fn annotation_links(&self, nodes: &[Node]) -> Vec<(String, LinkTargetKind)> {
        extract_page_annotations(nodes)
            .iter()
            .filter_map(|annotation| self.classify_page_annotation(annotation))
            .collect()
    }

    /// Builds the reverse link index by loading every page, extracting link
    /// targets, classifying them, and recording which pages link to which.
    ///
    /// Call this once after [`Self::open`] when backlink data is needed.
    pub fn build_backlinks(&mut self) {
        self.forward_links.clear();
        self.backlinks.clear();
        // edges come in title order of their source, which is the order kept here
        for LinkEdge { source, target } in self.scan_all_pages().edges {
            self.backlinks
                .entry(target.clone())
                .or_default()
                .push(source.clone());
            self.forward_links.entry(source).or_default().insert(target);
        }
    }

    /// Incrementally updates the backlinks index for a single page.
    ///
    /// Removes any existing outgoing links from `page_id`, then re-extracts
    /// and classifies its current links.  Much cheaper than a full
    /// [`Self::build_backlinks`] call when only one page changed.
    pub fn update_backlinks_for(&mut self, page_id: &str) {
        // 1. Remove page_id from only the targets it previously linked to.
        if let Some(old_targets) = self.forward_links.remove(page_id) {
            for target_id in &old_targets {
                if let Some(sources) = self.backlinks.get_mut(target_id) {
                    sources.retain(|s| s != page_id);
                    if sources.is_empty() {
                        self.backlinks.remove(target_id);
                    }
                }
            }
        }

        // 2. Re-extract outgoing links from the (possibly updated) page.
        let page = match self.load_page(page_id) {
            Ok(p) => p,
            Err(e) => {
                log::warn!("update_backlinks_for: failed to load page {page_id}: {e:#}");
                return;
            }
        };
        for LinkEdge { source, target } in self.link_edges(page_id, &self.page_links(&page.content))
        {
            insert_sorted_by_title(
                self.backlinks.entry(target.clone()).or_default(),
                &self.pages,
                source.clone(),
            );
            self.forward_links.entry(source).or_default().insert(target);
        }
    }

    /// the edges `links` give the page `source`: one per page it links to, itself excluded.
    fn link_edges(&self, source: &str, links: &[PageLink]) -> Vec<LinkEdge> {
        let mut seen = HashSet::new();
        links
            .iter()
            .filter_map(|link| match &link.kind {
                LinkTargetKind::InternalPage(id) if id != source && seen.insert(id) => {
                    Some(LinkEdge {
                        source: source.to_string(),
                        target: id.clone(),
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// Returns the page ids that link to the given page, sorted by title.
    pub fn backlinks_for(&self, id: &str) -> &[PageId] {
        self.backlinks
            .get(id)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Builds the full directed link graph across all pages.
    ///
    /// Each edge represents one internal page-to-page link (deduplicated per
    /// source/target pair).  Self-links are excluded.
    pub fn build_link_graph(&self) -> LinkGraph {
        LinkGraph {
            edges: self.scan_all_pages().edges,
        }
    }

    /// Returns the root path used to build this index.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns an attachment resolver rooted at this knowledge base.
    pub fn attachment_resolver(&self) -> AttachmentResolver {
        AttachmentResolver::new(&self.root)
    }
    /// Scans all pages in a single pass, collecting broken links, linked
    /// pages, link graph edges, missing attachments, and load errors.
    pub fn scan_all_pages(&self) -> LinkAnalysisResult {
        let resolver = self.attachment_resolver();
        let mut result = LinkAnalysisResult::default();
        for meta in self.sorted_pages() {
            let page = match self.load_page(&meta.id) {
                Ok(page) => page,
                Err(err) => {
                    result.load_errors.push(PageLoadError {
                        page_id: meta.id.clone(),
                        title: meta.title.clone(),
                        error: format!("{err:#}"),
                    });
                    continue;
                }
            };
            let links = self.page_links(&page.content);
            let edges = self.link_edges(&meta.id, &links);
            result
                .linked_pages
                .extend(edges.iter().map(|edge| edge.target.clone()));
            result.edges.extend(edges);

            let mut seen_attachments = HashSet::new();
            for link in links {
                if let LinkTargetKind::Unknown(_) = link.kind {
                    result.broken_links.push(BrokenLink {
                        source_title: meta.title.clone(),
                        source_id: meta.id.clone(),
                        target: link.target.clone(),
                    });
                }
                if link.inline
                    && extract_attachment_relative(&link.target).is_some()
                    && let Ok(resolved) = resolver.resolve(&link.target)
                    && !resolved.exists
                    && seen_attachments.insert(resolved.path.clone())
                {
                    result.missing_attachments.push(MissingAttachment {
                        source_title: meta.title.clone(),
                        source_id: meta.id.clone(),
                        target: link.target,
                        resolved_path: resolved.path,
                    });
                }
            }
        }
        result
    }

    /// alias for [`Self::scan_all_pages`].
    #[deprecated(since = "0.13.0", note = "use `scan_all_pages`")]
    pub fn analyze_all(&self) -> LinkAnalysisResult {
        self.scan_all_pages()
    }

    /// alias for [`Self::scan_all_pages`].
    #[deprecated(since = "0.13.0", note = "use `scan_all_pages`")]
    pub fn analyze_links(&self) -> LinkAnalysisResult {
        self.scan_all_pages()
    }

    /// Returns page ids that are not linked to by any other page.
    ///
    /// The `toc_page_id` (table-of-contents), when present, is excluded from the
    /// result since it serves as the root entry point and is not expected to be
    /// linked to.
    pub fn orphan_ids(
        &self,
        linked_pages: &HashSet<PageId>,
        toc_page_id: Option<&str>,
    ) -> Vec<PageId> {
        self.sorted_ids
            .iter()
            .filter(|id| !linked_pages.contains(*id) && Some(id.as_str()) != toc_page_id)
            .cloned()
            .collect()
    }

    /// Finds page titles shared by more than one page (case-insensitive).
    pub fn find_duplicate_titles(&self) -> Vec<DuplicateTitle> {
        let mut by_title: HashMap<&str, Vec<&PageMeta>> = HashMap::new();
        for meta in self.sorted_pages() {
            by_title.entry(&meta.title_lower).or_default().push(meta);
        }
        let mut dupes: Vec<DuplicateTitle> = by_title
            .into_iter()
            .filter(|(_, metas)| metas.len() > 1)
            .map(|(_, metas)| {
                let title = metas[0].title.clone();
                let mut page_ids: Vec<PageId> = metas.iter().map(|m| m.id.clone()).collect();
                page_ids.sort();
                DuplicateTitle { title, page_ids }
            })
            .collect();
        dupes.sort_by_key(|a| a.title.to_lowercase());
        dupes
    }

    /// Returns page ids claimed by more than one file, captured at open time.
    #[deprecated(since = "0.13.0", note = "use `duplicate_ids`")]
    pub fn find_duplicate_ids(&self) -> Vec<DuplicateId> {
        self.duplicate_ids.clone()
    }

    /// Finds attachment references whose files are missing from disk; see
    /// [`LinkAnalysisResult::missing_attachments`].
    pub fn find_missing_attachments(&self) -> Vec<MissingAttachment> {
        self.scan_all_pages().missing_attachments
    }
}

/// A link target that could not be resolved to any known page.
#[derive(Debug, Clone)]
pub struct BrokenLink {
    /// Title of the page containing the broken link.
    pub source_title: String,
    /// Id of the page containing the broken link.
    pub source_id: PageId,
    /// The raw unresolved link target.
    pub target: String,
}

/// A page that could not be loaded during link analysis.
#[derive(Debug, Clone)]
pub struct PageLoadError {
    /// Id of the page that failed to load.
    pub page_id: PageId,
    /// Title from the metadata index.
    pub title: String,
    /// Human-readable error message.
    pub error: String,
}

/// a link on a page: its target as written, and what it links to.
struct PageLink {
    target: String,
    kind: LinkTargetKind,
    /// a wikilink or markdown link rather than a `{{gtPage:…}}` annotation.
    inline: bool,
}

/// Result of [`KnowledgeBaseIndex::scan_all_pages`].
#[derive(Debug, Clone, Default)]
pub struct LinkAnalysisResult {
    /// Links whose targets could not be resolved.
    pub broken_links: Vec<BrokenLink>,
    /// Set of page ids that are linked to by at least one other page.
    pub linked_pages: HashSet<PageId>,
    /// Pages that could not be loaded (e.g. corrupted JSON).
    pub load_errors: Vec<PageLoadError>,
    /// Attachment references whose files are missing from disk, at most one
    /// per (referencing page, resolved path).
    pub missing_attachments: Vec<MissingAttachment>,
    /// Deduplicated directed link graph edges (self-links excluded).
    pub edges: Vec<LinkEdge>,
}

/// A directed edge in the page link graph.
#[derive(Debug, Clone, Serialize)]
pub struct LinkEdge {
    /// Page id of the linking page.
    pub source: PageId,
    /// Page id of the linked-to page.
    pub target: PageId,
}

/// Directed link graph across all pages in a knowledge base.
#[derive(Debug, Clone)]
pub struct LinkGraph {
    /// Deduplicated directed edges (self-links excluded).
    pub edges: Vec<LinkEdge>,
}

/// A set of pages that share the same title (case-insensitive).
#[derive(Debug, Clone)]
pub struct DuplicateTitle {
    /// The shared title, cased as on the first page in `page_ids`.
    pub title: String,
    /// Page ids sharing this title.
    pub page_ids: Vec<PageId>,
}

/// A set of `.lepiter` files that resolve to the same page id.
#[derive(Debug, Clone)]
pub struct DuplicateId {
    /// The shared page id.
    pub id: PageId,
    /// Paths of the files claiming this id, sorted.
    pub paths: Vec<PathBuf>,
}

/// An attachment reference that points to a file not found on disk.
#[derive(Debug, Clone)]
pub struct MissingAttachment {
    /// Title of the page referencing the attachment.
    pub source_title: String,
    /// Id of the page referencing the attachment.
    pub source_id: PageId,
    /// The raw attachment target string from the page content.
    pub target: String,
    /// The resolved path that was not found.
    pub resolved_path: PathBuf,
}

impl LinkGraph {
    /// Returns edges filtered to only those involving `page_id` (as source or target).
    pub fn ego(&self, page_id: &str) -> Vec<&LinkEdge> {
        self.edges
            .iter()
            .filter(|e| e.source == page_id || e.target == page_id)
            .collect()
    }
}

/// Returns the sort key for `id`: its case-insensitive title (`""` if unknown), then `id`.
///
/// Free function so callers can split-borrow `pages` and `backlinks`
/// without conflicting on `&self`.
fn title_sort_key<'a>(pages: &'a HashMap<PageId, PageMeta>, id: &'a str) -> (&'a str, &'a str) {
    let title = pages.get(id).map_or("", |m| m.title_lower.as_str());
    (title, id)
}

/// Inserts `source_id` into `sources` at the position that keeps the vec
/// sorted by title.  Uses `partition_point` (binary search).
fn insert_sorted_by_title(
    sources: &mut Vec<PageId>,
    pages: &HashMap<PageId, PageMeta>,
    source_id: String,
) {
    let key = title_sort_key(pages, &source_id);
    let pos = sources.partition_point(|id| title_sort_key(pages, id) < key);
    sources.insert(pos, source_id);
}

fn compute_sorted_ids(pages: &HashMap<PageId, PageMeta>) -> Vec<PageId> {
    let mut entries: Vec<&PageMeta> = pages.values().collect();
    entries.sort_by_key(|m| (m.title_lower.as_str(), m.id.as_str()));
    entries.into_iter().map(|m| m.id.clone()).collect()
}

/// Collapses the scan-time id -> paths map into sorted `DuplicateId`s for every
/// id claimed by more than one file.
fn collect_duplicate_ids(id_paths: HashMap<PageId, Vec<PathBuf>>) -> Vec<DuplicateId> {
    let mut dupes: Vec<DuplicateId> = id_paths
        .into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .map(|(id, mut paths)| {
            paths.sort();
            DuplicateId { id, paths }
        })
        .collect();
    dupes.sort_by(|a, b| a.id.cmp(&b.id));
    dupes
}

/// Builds the exact-title lookup index keyed by lowercased title.  Ids are
/// collected in `sorted_ids` order so a bucket matches what a title-sorted
/// full scan would have produced.
fn compute_title_index(
    pages: &HashMap<PageId, PageMeta>,
    sorted_ids: &[PageId],
) -> HashMap<String, Vec<PageId>> {
    let mut index: HashMap<String, Vec<PageId>> = HashMap::new();
    for id in sorted_ids {
        if let Some(meta) = pages.get(id) {
            index
                .entry(meta.title_lower.clone())
                .or_default()
                .push(id.clone());
        }
    }
    index
}

fn page_meta_match_kind(meta: &PageMeta, needle: &str) -> Option<SearchMatchKind> {
    if meta.title_lower.contains(needle) || meta.id_lower.contains(needle) {
        Some(SearchMatchKind::Title)
    } else if meta.tags_lower.iter().any(|t| t.contains(needle)) {
        Some(SearchMatchKind::Tag)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use serde_json::json;
    use std::fs;

    fn make_kb_on_disk(pages: &[(&str, &str, &[&str], &str)]) -> (TestDir, KnowledgeBaseIndex) {
        let dir = TestDir::new();
        for (id, title, tags, body_text) in pages {
            let tags_json: Vec<Value> = tags.iter().map(|t| json!(t)).collect();
            let content = json!({
                "uid": {"uuid": id},
                "pageType": {"title": title},
                "tags": tags_json,
                "children": {"items": [
                    {"__type": "textSnippet", "string": body_text}
                ]}
            });
            let file_path = dir.join(format!("{id}.lepiter"));
            fs::write(&file_path, serde_json::to_vec(&content).unwrap()).unwrap();
        }
        let index = KnowledgeBaseIndex::open(&dir).unwrap();
        (dir, index)
    }

    #[test]
    fn filter_page_ids_matches_title_id_and_tags() {
        let mut pages = HashMap::new();
        pages.insert(
            "id-1".to_string(),
            PageMeta {
                id: "id-1".to_string(),
                id_lower: "id-1".to_string(),
                title: "Alpha".to_string(),
                title_lower: "alpha".to_string(),
                path: PathBuf::from("/tmp/a"),
                updated_at: None,
                tags: vec!["rust".to_string()],
                tags_lower: vec!["rust".to_string()],
            },
        );
        pages.insert(
            "id-2".to_string(),
            PageMeta {
                id: "id-2".to_string(),
                id_lower: "id-2".to_string(),
                title: "Beta".to_string(),
                title_lower: "beta".to_string(),
                path: PathBuf::from("/tmp/b"),
                updated_at: None,
                tags: vec!["pharo".to_string()],
                tags_lower: vec!["pharo".to_string()],
            },
        );
        let sorted_ids = compute_sorted_ids(&pages);
        let title_index = compute_title_index(&pages, &sorted_ids);
        let index = KnowledgeBaseIndex {
            root: PathBuf::from("/tmp"),
            pages,
            sorted_ids,
            title_index,
            index_issues: Vec::new(),
            backlinks: HashMap::new(),
            forward_links: HashMap::new(),
            duplicate_ids: Vec::new(),
            properties: KbProperties::default(),
            database_id: None,
        };

        assert_eq!(index.filter_page_ids("alpha"), vec!["id-1".to_string()]);
        assert_eq!(index.filter_page_ids("id-2"), vec!["id-2".to_string()]);
        assert_eq!(index.filter_page_ids("pharo"), vec!["id-2".to_string()]);
        assert_eq!(
            index.filter_page_ids(""),
            vec!["id-1".to_string(), "id-2".to_string()]
        );
    }

    #[test]
    fn resolve_page_id_by_title_handles_unique_ambiguous_and_missing() {
        let mut pages = HashMap::new();
        pages.insert(
            "id-1".to_string(),
            PageMeta {
                id: "id-1".to_string(),
                id_lower: "id-1".to_string(),
                title: "Alpha".to_string(),
                title_lower: "alpha".to_string(),
                path: PathBuf::from("/tmp/a"),
                updated_at: None,
                tags: Vec::new(),
                tags_lower: Vec::new(),
            },
        );
        pages.insert(
            "id-2".to_string(),
            PageMeta {
                id: "id-2".to_string(),
                id_lower: "id-2".to_string(),
                title: "Alphabet".to_string(),
                title_lower: "alphabet".to_string(),
                path: PathBuf::from("/tmp/b"),
                updated_at: None,
                tags: Vec::new(),
                tags_lower: Vec::new(),
            },
        );
        let sorted_ids = compute_sorted_ids(&pages);
        let title_index = compute_title_index(&pages, &sorted_ids);
        let index = KnowledgeBaseIndex {
            root: PathBuf::from("/tmp"),
            pages,
            sorted_ids,
            title_index,
            index_issues: Vec::new(),
            backlinks: HashMap::new(),
            forward_links: HashMap::new(),
            duplicate_ids: Vec::new(),
            properties: KbProperties::default(),
            database_id: None,
        };

        assert_eq!(
            index.resolve_page_id_by_title("Alpha"),
            TitleResolution::Unique("id-1".to_string())
        );
        assert_eq!(
            index.resolve_page_id_by_title("ALPHA"),
            TitleResolution::Unique("id-1".to_string())
        );
        assert!(matches!(
            index.resolve_page_id_by_title("alp"),
            TitleResolution::Ambiguous(_)
        ));
        assert_eq!(
            index.resolve_page_id_by_title("zzz"),
            TitleResolution::NotFound
        );

        // The exact resolver agrees on a genuine exact match (case-insensitive)...
        assert_eq!(
            index.resolve_page_id_by_title_exact("ALPHA"),
            TitleResolution::Unique("id-1".to_string())
        );
        // ...but never falls back to a substring: "alp" resolves to nothing,
        // "alpha" only to its exact match.
        assert_eq!(
            index.resolve_page_id_by_title_exact("alp"),
            TitleResolution::NotFound
        );
        assert_eq!(
            index.resolve_page_id_by_title_exact("alpha"),
            TitleResolution::Unique("id-1".to_string())
        );
    }

    #[test]
    fn resolve_page_id_by_title_exact_reports_duplicate_titles_as_ambiguous() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Rust", &[], "one"),
            ("p2", "Rust", &[], "two"),
            ("p3", "Rust Programming", &[], "three"),
        ]);
        assert!(matches!(
            index.resolve_page_id_by_title_exact("Rust"),
            TitleResolution::Ambiguous(ids) if ids.len() == 2
        ));
    }

    #[test]
    fn classify_link_target_covers_internal_attachment_external_unknown() {
        let mut pages = HashMap::new();
        pages.insert(
            "8a505fa0-2222-3333-4444-555555555555".to_string(),
            PageMeta {
                id: "8a505fa0-2222-3333-4444-555555555555".to_string(),
                id_lower: "8a505fa0-2222-3333-4444-555555555555".to_string(),
                title: "Alpha".to_string(),
                title_lower: "alpha".to_string(),
                path: PathBuf::from("/tmp/a"),
                updated_at: None,
                tags: Vec::new(),
                tags_lower: Vec::new(),
            },
        );
        let sorted_ids = compute_sorted_ids(&pages);
        let title_index = compute_title_index(&pages, &sorted_ids);
        let index = KnowledgeBaseIndex {
            root: PathBuf::from("/kb"),
            pages,
            sorted_ids,
            title_index,
            index_issues: Vec::new(),
            backlinks: HashMap::new(),
            forward_links: HashMap::new(),
            duplicate_ids: Vec::new(),
            properties: KbProperties::default(),
            database_id: None,
        };

        let id = "8a505fa0-2222-3333-4444-555555555555";
        let internal = || LinkTargetKind::InternalPage(id.to_string());
        let cases: &[(&str, LinkTargetKind)] = &[
            (id, internal()),
            ("title:alpha", internal()),
            ("go to 8a505fa0-2222-3333-4444-555555555555 now", internal()),
            (
                "attachments/image.png",
                LinkTargetKind::AttachmentPath(PathBuf::from("/kb/attachments/image.png")),
            ),
            (
                "https://example.com",
                LinkTargetKind::ExternalUrl("https://example.com".to_string()),
            ),
            (
                "not a thing",
                LinkTargetKind::Unknown("not a thing".to_string()),
            ),
            // page: prefix falls back to title resolution
            ("page:Alpha", internal()),
            // page: prefix with unknown title stays Unknown
            (
                "page:Nonexistent",
                LinkTargetKind::Unknown("page:Nonexistent".to_string()),
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(&index.classify_link_target(input), expected, "{input:?}");
        }
    }

    #[test]
    fn search_hits_empty_query_returns_nothing() {
        let (_dir, index) = make_kb_on_disk(&[("p1", "Alpha", &[], "hello world")]);
        assert!(index.search_hits("", false).is_empty());
        assert!(index.search_hits("  ", true).is_empty());
    }

    #[test]
    fn search_hits_content_flag_searches_page_body() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "the quick brown fox"),
            ("p2", "Beta", &[], "lazy dog sleeps"),
        ]);

        let no_content = index.search_hits("fox", false);
        assert!(no_content.is_empty());

        let with_content = index.search_hits("fox", true);
        assert_eq!(with_content.len(), 1);
        assert_eq!(with_content[0].id, "p1");
        assert_eq!(with_content[0].kind, SearchMatchKind::Content);
    }

    #[test]
    fn search_hits_content_finds_an_example_snippet_selector() {
        let (dir, _) = make_kb_on_disk(&[("p1", "Alpha", &[], "text")]);
        let page = json!({
            "uid": {"uuid": "p2"},
            "pageType": {"title": "Beta"},
            "children": {"items": [
                {"__type": "exampleSnippet", "exampleBehaviorName": "A", "exampleSelector": "rewriteToSecond"}
            ]}
        });
        fs::write(dir.join("p2.lepiter"), page.to_string()).unwrap();
        let index = KnowledgeBaseIndex::open(&dir).unwrap();
        let hits = index.search_hits("rewriteToSecond", true);
        assert_eq!(
            hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            ["p2"]
        );
    }

    #[test]
    fn search_hits_same_score_sorted_alphabetically() {
        let (dir, _) = make_kb_on_disk(&[
            ("p1", "Zebra", &["common"], "body"),
            ("p2", "Alpha", &["common"], "body"),
            ("p3", "Middle", &["common"], "body"),
        ]);
        // each open draws new hash keys
        for _ in 0..8 {
            let hits = KnowledgeBaseIndex::open(&dir)
                .unwrap()
                .search_hits("common", false);
            let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
            // all tag matches → same score → alphabetical by title
            assert_eq!(ids, vec!["p2", "p3", "p1"]);
        }
    }

    #[test]
    fn search_hits_mixed_kinds_ranked_correctly() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "cli tools are great"),
            ("p2", "Beta", &["cli"], "no match"),
            ("p3", "CLI Reference", &[], "no match"),
            ("p4", "Delta", &[], "no match"),
        ]);
        let hits = index.search_hits("cli", true);
        assert_eq!(hits.len(), 3);
        // title match first
        assert_eq!(hits[0].id, "p3");
        assert_eq!(hits[0].kind, SearchMatchKind::Title);
        // tag match second
        assert_eq!(hits[1].id, "p2");
        assert_eq!(hits[1].kind, SearchMatchKind::Tag);
        // content match last
        assert_eq!(hits[2].id, "p1");
        assert_eq!(hits[2].kind, SearchMatchKind::Content);
    }

    #[test]
    fn search_hits_title_with_tag_stays_title() {
        // page matches both title and tag — kind should be Title (highest)
        let (_dir, index) =
            make_kb_on_disk(&[("p1", "Rust Guide", &["rust"], "also mentions rust")]);
        let hits = index.search_hits("rust", true);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, SearchMatchKind::Title);
    }

    #[test]
    fn search_hits_tag_match_takes_priority_over_content() {
        let (_dir, index) = make_kb_on_disk(&[("p1", "Some Page", &["fox"], "the fox jumps")]);
        let hits = index.search_hits("fox", true);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, SearchMatchKind::Tag);
    }

    #[test]
    fn search_hits_id_match_counts_as_title() {
        let (_dir, index) = make_kb_on_disk(&[("rustacean", "Some Page", &[], "body")]);
        let hits = index.search_hits("rustacean", false);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, SearchMatchKind::Title);
    }

    #[test]
    fn filter_page_ids_scored_returns_kinds() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Rust Intro", &[], "body"),
            ("p2", "Beta", &["rust"], "body"),
            ("p3", "Gamma", &[], "body"),
        ]);
        let scored = index.filter_page_ids_scored("rust");
        assert_eq!(scored.len(), 2);
        let map: HashMap<&str, SearchMatchKind> =
            scored.iter().map(|(id, k)| (id.as_str(), *k)).collect();
        assert_eq!(map["p1"], SearchMatchKind::Title);
        assert_eq!(map["p2"], SearchMatchKind::Tag);
    }

    #[test]
    fn classify_link_target_page_prefix() {
        let (_dir, index) = make_kb_on_disk(&[("p1", "Alpha", &[], "body")]);
        assert!(matches!(
            index.classify_link_target("page:p1"),
            LinkTargetKind::InternalPage(id) if id == "p1"
        ));
        assert!(matches!(
            index.classify_link_target("page:nonexistent"),
            LinkTargetKind::Unknown(_)
        ));
    }

    #[test]
    fn classify_link_target_title_fallback() {
        let (_dir, index) = make_kb_on_disk(&[("p1", "My Special Page", &[], "body")]);
        assert!(matches!(
            index.classify_link_target("My Special Page"),
            LinkTargetKind::InternalPage(id) if id == "p1"
        ));
    }

    #[test]
    fn classify_link_target_blank_padded_and_scheme_inputs() {
        let (_dir, index) = make_kb_on_disk(&[("p1", "Alpha", &[], "body")]);
        let cases: &[(&str, LinkTargetKind)] = &[
            ("", LinkTargetKind::Unknown(String::new())),
            ("   ", LinkTargetKind::Unknown("   ".to_string())),
            ("\t\n", LinkTargetKind::Unknown("\t\n".to_string())),
            (
                "  https://example.com  ",
                LinkTargetKind::ExternalUrl("https://example.com".to_string()),
            ),
            (
                "HTTPS://EXAMPLE.COM",
                LinkTargetKind::ExternalUrl("HTTPS://EXAMPLE.COM".to_string()),
            ),
            (
                "Http://Example.Com",
                LinkTargetKind::ExternalUrl("Http://Example.Com".to_string()),
            ),
            (
                "MAILTO:user@host.com",
                LinkTargetKind::ExternalUrl("MAILTO:user@host.com".to_string()),
            ),
            (
                "ftp://files.example.com",
                LinkTargetKind::ExternalUrl("ftp://files.example.com".to_string()),
            ),
            (
                "ssh://git.example.com",
                LinkTargetKind::ExternalUrl("ssh://git.example.com".to_string()),
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(&index.classify_link_target(input), expected, "{input:?}");
        }
    }

    #[test]
    fn a_wikilink_names_the_page_titled_as_written_first() {
        let (_dir, mut index) = make_kb_on_disk(&[
            ("p1", "Target ", &[], "body"),
            ("p2", "Twin", &[], "body"),
            ("p3", "Twin ", &[], "body"),
            ("p4", "Plain", &[], "body"),
            ("p5", "Source", &[], "see [[Target ]]"),
        ]);
        let internal = |id: &str| LinkTargetKind::InternalPage(id.to_string());
        let cases = [
            ("[[Target ]]", "Target", internal("p1")),
            ("[[Twin ]]", "Twin", internal("p3")),
            ("[[Plain ]]", "Plain", internal("p4")),
            (
                "[a](<Target >)",
                "Target ",
                LinkTargetKind::Unknown("Target".to_string()),
            ),
        ];
        for (text, target, kind) in cases {
            let nodes = [Node::Paragraph { text: text.into() }];
            assert_eq!(
                index.inline_links(&nodes),
                [(target.to_string(), kind)],
                "{text:?}"
            );
        }
        let edges = index.scan_all_pages().edges;
        assert_eq!(edges.len(), 1);
        assert_eq!(
            (edges[0].source.as_str(), edges[0].target.as_str()),
            ("p5", "p1")
        );
        index.update_backlinks_for("p5");
        assert_eq!(index.backlinks_for("p1"), &["p5"]);
        index.build_backlinks();
        assert_eq!(index.backlinks_for("p1"), &["p5"]);
    }

    #[test]
    fn resolve_page_id_by_title_empty_and_whitespace() {
        let (_dir, index) = make_kb_on_disk(&[("p1", "Alpha", &[], "body")]);
        assert_eq!(
            index.resolve_page_id_by_title(""),
            TitleResolution::NotFound
        );
        assert_eq!(
            index.resolve_page_id_by_title("   "),
            TitleResolution::NotFound
        );
    }

    #[test]
    fn filter_page_ids_no_match_returns_empty() {
        let (_dir, index) = make_kb_on_disk(&[("p1", "Alpha", &[], "body")]);
        assert!(index.filter_page_ids("zzzzz").is_empty());
    }

    #[test]
    fn open_without_lepiter_files_returns_empty_index() -> anyhow::Result<()> {
        let cases: &[&[(&str, &[u8])]] = &[&[], &[("readme.txt", b"hello"), ("data.json", b"{}")]];
        for files in cases {
            let dir = TestDir::new();
            for (name, body) in *files {
                fs::write(dir.join(name), body)?;
            }
            let index = KnowledgeBaseIndex::open(&dir)?;

            assert!(index.pages.is_empty(), "{files:?}");
            assert!(index.index_issues.is_empty(), "{files:?}");
        }
        Ok(())
    }

    #[test]
    fn open_reports_invalid_json_as_issue() -> anyhow::Result<()> {
        let dir = TestDir::new();
        fs::write(dir.join("broken.lepiter"), b"not json at all")?;
        let index = KnowledgeBaseIndex::open(&dir)?;

        assert!(index.pages.is_empty());
        assert_eq!(index.index_issues.len(), 1);
        assert!(index.index_issues[0].message.contains("failed to decode"));
        Ok(())
    }

    #[test]
    fn open_reports_wrong_json_structure_as_issue() -> anyhow::Result<()> {
        let dir = TestDir::new();
        fs::write(dir.join("array.lepiter"), b"[1, 2, 3]")?;
        let index = KnowledgeBaseIndex::open(&dir)?;

        assert!(index.pages.is_empty());
        assert_eq!(index.index_issues.len(), 1);
        assert!(index.index_issues[0].path.ends_with("array.lepiter"));
        assert!(
            index.index_issues[0]
                .message
                .contains("failed to decode page metadata"),
            "{}",
            index.index_issues[0].message
        );
        Ok(())
    }

    #[test]
    fn open_fills_in_defaults_for_minimal_page() -> anyhow::Result<()> {
        let dir = TestDir::new();
        fs::write(dir.join("mypage.lepiter"), b"{}")?;
        let index = KnowledgeBaseIndex::open(&dir)?;

        assert_eq!(index.pages.len(), 1);
        let meta = index.pages.values().next().unwrap();
        assert_eq!(meta.id, "mypage");
        assert_eq!(meta.title, "mypage");
        Ok(())
    }

    #[test]
    fn open_reports_duplicate_ids_across_files() -> anyhow::Result<()> {
        let dir = TestDir::new();
        let page = |body: &str| {
            json!({
                "uid": {"uuid": "shared"},
                "pageType": {"title": "Whatever"},
                "tags": [],
                "children": {"items": [{"__type": "textSnippet", "string": body}]}
            })
        };
        let a = dir.join("a.lepiter");
        let b = dir.join("b.lepiter");
        fs::write(&a, serde_json::to_vec(&page("first"))?)?;
        fs::write(&b, serde_json::to_vec(&page("second"))?)?;

        let index = KnowledgeBaseIndex::open(&dir)?;

        assert_eq!(index.pages.len(), 1);
        let dupes = index.duplicate_ids();
        assert_eq!(dupes.len(), 1);
        assert_eq!(dupes[0].id, "shared");
        assert_eq!(dupes[0].paths, vec![a, b]);
        Ok(())
    }

    #[test]
    fn open_reports_no_duplicate_ids_for_unique_kb() -> anyhow::Result<()> {
        let (_dir, index) = make_kb_on_disk(&[("p1", "Alpha", &[], "a"), ("p2", "Beta", &[], "b")]);
        assert!(index.duplicate_ids().is_empty());
        Ok(())
    }

    #[test]
    fn load_page_nonexistent_id_errors() -> anyhow::Result<()> {
        let dir = TestDir::new();
        let index = KnowledgeBaseIndex::open(&dir)?;

        let err = index.load_page("does-not-exist");
        assert!(err.is_err());
        assert!(format!("{:#}", err.unwrap_err()).contains("page id not found"));
        Ok(())
    }

    #[test]
    fn load_page_missing_children_yields_empty_content() -> anyhow::Result<()> {
        let dir = TestDir::new();
        let content = json!({"uid": {"uuid": "pg-1"}, "pageType": {"title": "T"}});
        fs::write(dir.join("pg-1.lepiter"), serde_json::to_vec(&content)?)?;
        let index = KnowledgeBaseIndex::open(&dir)?;
        let page = index.load_page("pg-1")?;

        assert!(page.content.is_empty());
        Ok(())
    }

    #[test]
    fn build_backlinks_computes_reverse_index() {
        let (_dir, mut index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [[Beta]]"),
            ("p2", "Beta", &[], "links to [a](page:p1) and [[Gamma]]"),
            ("p3", "Gamma", &[], "no links here"),
        ]);
        index.build_backlinks();

        // p1 is linked to by p2 (via page:p1)
        assert_eq!(index.backlinks_for("p1"), &["p2"]);
        // p2 ("Beta") is linked to by p1 (via [[Beta]])
        assert_eq!(index.backlinks_for("p2"), &["p1"]);
        // p3 ("Gamma") is linked to by p2 (via [[Gamma]])
        assert_eq!(index.backlinks_for("p3"), &["p2"]);
    }

    #[test]
    fn build_backlinks_excludes_self_links() {
        let (_dir, mut index) = make_kb_on_disk(&[("p1", "Alpha", &[], "see [[Alpha]]")]);
        index.build_backlinks();
        assert!(index.backlinks_for("p1").is_empty());
    }

    #[test]
    fn backlinks_for_unknown_page_returns_empty() {
        let (_dir, mut index) = make_kb_on_disk(&[("p1", "Alpha", &[], "text")]);
        index.build_backlinks();
        assert!(index.backlinks_for("nonexistent").is_empty());
    }

    #[test]
    fn build_backlinks_deduplicates_multiple_links() {
        let (_dir, mut index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "[[Beta]] and [[Beta]] again"),
            ("p2", "Beta", &[], "nothing"),
        ]);
        index.build_backlinks();
        // p1 links to p2 twice but should only appear once
        assert_eq!(index.backlinks_for("p2"), &["p1"]);
    }

    #[test]
    fn build_backlinks_sorted_by_title() {
        let (_dir, mut index) = make_kb_on_disk(&[
            ("p1", "Zebra", &[], "links to [[Target]]"),
            ("p2", "Alpha", &[], "links to [[Target]]"),
            ("p3", "Target", &[], "nothing"),
        ]);
        index.build_backlinks();
        assert_eq!(index.backlinks_for("p3"), &["p2", "p1"]);
    }

    #[test]
    fn tied_titles_sort_by_id_in_ids_and_backlinks() {
        let (_dir, mut index) = make_kb_on_disk(&[
            ("p5", "Same", &[], "[[Zebra]]"),
            ("p2", "same", &[], "[[Zebra]]"),
            ("p0", "Zebra", &[], "nothing"),
            ("p8", "SAME", &[], "[[Zebra]]"),
            ("p1", "Same", &[], "[[Zebra]]"),
            ("p7", "same", &[], "[[Zebra]]"),
            ("p9", "Alpha", &[], "[[Zebra]]"),
            ("p3", "Same", &[], "[[Zebra]]"),
            ("p6", "SAME", &[], "[[Zebra]]"),
            ("p4", "same", &[], "[[Zebra]]"),
        ]);
        assert_eq!(
            index.sorted_ids,
            ["p9", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8", "p0"]
        );
        index.build_backlinks();
        assert_eq!(index.backlinks_for("p0"), &index.sorted_ids[..9]);
    }

    #[test]
    fn update_backlinks_for_replaces_changed_link() {
        let (dir, mut index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [[Beta]]"),
            ("p2", "Beta", &[], "nothing"),
            ("p3", "Gamma", &[], "nothing"),
        ]);
        index.build_backlinks();
        assert_eq!(index.backlinks_for("p2"), &["p1"]);
        assert!(index.backlinks_for("p3").is_empty());

        // Edit p1 to link to Gamma instead of Beta.
        let content = json!({
            "uid": {"uuid": "p1"},
            "pageType": {"title": "Alpha"},
            "children": {"items": [
                {"__type": "textSnippet", "string": "see [[Gamma]]"}
            ]}
        });
        fs::write(
            dir.join("p1.lepiter"),
            serde_json::to_vec(&content).unwrap(),
        )
        .unwrap();

        index.update_backlinks_for("p1");
        assert!(index.backlinks_for("p2").is_empty());
        assert_eq!(index.backlinks_for("p3"), &["p1"]);
    }

    #[test]
    fn update_backlinks_for_preserves_other_sources() {
        let (dir, mut index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [[Gamma]]"),
            ("p2", "Beta", &[], "see [[Gamma]]"),
            ("p3", "Gamma", &[], "nothing"),
        ]);
        index.build_backlinks();
        assert_eq!(index.backlinks_for("p3"), &["p1", "p2"]);

        // Edit p1 to remove its link; p2's link should remain.
        let content = json!({
            "uid": {"uuid": "p1"},
            "pageType": {"title": "Alpha"},
            "children": {"items": [
                {"__type": "textSnippet", "string": "no link"}
            ]}
        });
        fs::write(
            dir.join("p1.lepiter"),
            serde_json::to_vec(&content).unwrap(),
        )
        .unwrap();

        index.update_backlinks_for("p1");
        assert_eq!(index.backlinks_for("p3"), &["p2"]);
    }

    #[test]
    fn update_backlinks_for_deduplicates() {
        let (dir, mut index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "nothing"),
            ("p2", "Beta", &[], "nothing"),
        ]);
        index.build_backlinks();

        // Edit p1 to link to Beta twice.
        let content = json!({
            "uid": {"uuid": "p1"},
            "pageType": {"title": "Alpha"},
            "children": {"items": [
                {"__type": "textSnippet", "string": "[[Beta]] and [[Beta]] again"}
            ]}
        });
        fs::write(
            dir.join("p1.lepiter"),
            serde_json::to_vec(&content).unwrap(),
        )
        .unwrap();

        index.update_backlinks_for("p1");
        assert_eq!(index.backlinks_for("p2"), &["p1"]);
    }

    #[test]
    fn update_backlinks_for_excludes_self_links() {
        let (dir, mut index) = make_kb_on_disk(&[("p1", "Alpha", &[], "nothing")]);
        index.build_backlinks();

        // Edit p1 to link to itself.
        let content = json!({
            "uid": {"uuid": "p1"},
            "pageType": {"title": "Alpha"},
            "children": {"items": [
                {"__type": "textSnippet", "string": "see [[Alpha]]"}
            ]}
        });
        fs::write(
            dir.join("p1.lepiter"),
            serde_json::to_vec(&content).unwrap(),
        )
        .unwrap();

        index.update_backlinks_for("p1");
        assert!(index.backlinks_for("p1").is_empty());
    }

    #[test]
    fn update_backlinks_for_maintains_sort_order() {
        let (dir, mut index) = make_kb_on_disk(&[
            ("p1", "Zebra", &[], "nothing"),
            ("p2", "Alpha", &[], "links to [[Target]]"),
            ("p3", "Target", &[], "nothing"),
        ]);
        index.build_backlinks();
        assert_eq!(index.backlinks_for("p3"), &["p2"]);

        // Edit p1 (Zebra) to also link to Target; result should be sorted Alpha, Zebra.
        let content = json!({
            "uid": {"uuid": "p1"},
            "pageType": {"title": "Zebra"},
            "children": {"items": [
                {"__type": "textSnippet", "string": "links to [[Target]]"}
            ]}
        });
        fs::write(
            dir.join("p1.lepiter"),
            serde_json::to_vec(&content).unwrap(),
        )
        .unwrap();

        index.update_backlinks_for("p1");
        assert_eq!(index.backlinks_for("p3"), &["p2", "p1"]);
    }

    #[test]
    fn register_page_adds_and_resorts() {
        let dir = TestDir::new();
        let mut index = KnowledgeBaseIndex::open(&dir).unwrap();
        assert!(index.sorted_ids.is_empty());

        index.register_page(meta_with_title("alpha", "Alpha"));
        index.register_page(meta_with_title("gamma", "Gamma"));
        index.register_page(meta_with_title("beta", "Beta"));
        index.register_page(meta_with_title("beta2", "BETA"));
        assert_eq!(index.sorted_ids, vec!["alpha", "beta", "beta2", "gamma"]);
        assert!(index.pages.contains_key("beta"));
    }

    #[test]
    fn register_page_reregistration_no_duplicate() {
        let dir = TestDir::new();
        let mut index = KnowledgeBaseIndex::open(&dir).unwrap();

        let meta = PageMeta {
            id: "dup".to_string(),
            id_lower: "dup".to_string(),
            title: "Original".to_string(),
            title_lower: "original".to_string(),
            path: dir.join("dup.lepiter"),
            updated_at: None,
            tags: Vec::new(),
            tags_lower: Vec::new(),
        };
        index.register_page(meta);
        assert_eq!(index.sorted_ids.len(), 1);

        // Re-register same id with a different title.
        let updated = PageMeta {
            id: "dup".to_string(),
            id_lower: "dup".to_string(),
            title: "Renamed".to_string(),
            title_lower: "renamed".to_string(),
            path: dir.join("dup.lepiter"),
            updated_at: None,
            tags: Vec::new(),
            tags_lower: Vec::new(),
        };
        index.register_page(updated);

        // sorted_ids must still contain the id exactly once.
        assert_eq!(index.sorted_ids.len(), 1);
        assert_eq!(index.sorted_ids[0], "dup");
        // The page data should reflect the updated title.
        assert_eq!(index.pages["dup"].title, "Renamed");
    }

    fn meta_with_title(id: &str, title: &str) -> PageMeta {
        PageMeta {
            id: id.to_string(),
            id_lower: id.to_lowercase(),
            title: title.to_string(),
            title_lower: title.to_lowercase(),
            path: PathBuf::from(format!("/tmp/{id}.lepiter")),
            updated_at: None,
            tags: Vec::new(),
            tags_lower: Vec::new(),
        }
    }

    #[test]
    fn register_page_title_change_updates_exact_title_index() {
        let dir = TestDir::new();
        let mut index = KnowledgeBaseIndex::open(&dir).unwrap();

        index.register_page(meta_with_title("pg", "Old Title"));
        assert_eq!(
            index.resolve_page_id_by_title_exact("Old Title"),
            TitleResolution::Unique("pg".to_string())
        );

        // Rename the page; the exact index must follow the new title only.
        index.register_page(meta_with_title("pg", "New Title"));
        assert_eq!(
            index.resolve_page_id_by_title_exact("new title"),
            TitleResolution::Unique("pg".to_string())
        );
        assert_eq!(
            index.resolve_page_id_by_title_exact("Old Title"),
            TitleResolution::NotFound
        );
    }

    #[test]
    fn register_page_duplicate_titles_resolve_ambiguous_via_index() {
        let dir = TestDir::new();
        let mut index = KnowledgeBaseIndex::open(&dir).unwrap();

        index.register_page(meta_with_title("p2", "Shared"));
        index.register_page(meta_with_title("p1", "Shared"));

        assert_eq!(
            index.resolve_page_id_by_title_exact("shared"),
            TitleResolution::Ambiguous(vec!["p1".to_string(), "p2".to_string()])
        );
    }

    #[test]
    fn register_page_rename_out_of_shared_bucket_leaves_other_unique() {
        let dir = TestDir::new();
        let mut index = KnowledgeBaseIndex::open(&dir).unwrap();

        index.register_page(meta_with_title("p1", "Shared"));
        index.register_page(meta_with_title("p2", "Shared"));

        // Rename p1 away from the shared title: the bucket shrinks to one, so
        // "Shared" now resolves uniquely to p2 and "Renamed" to p1.
        index.register_page(meta_with_title("p1", "Renamed"));
        assert_eq!(
            index.resolve_page_id_by_title_exact("Shared"),
            TitleResolution::Unique("p2".to_string())
        );
        assert_eq!(
            index.resolve_page_id_by_title_exact("Renamed"),
            TitleResolution::Unique("p1".to_string())
        );
    }

    #[test]
    fn link_graph_ego_filters_by_page() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [[Beta]]"),
            ("p2", "Beta", &[], "see [[Gamma]]"),
            ("p3", "Gamma", &[], "nothing"),
        ]);
        let graph = index.build_link_graph();
        let ego = graph.ego("p2");
        assert_eq!(ego.len(), 2);
        let pairs: Vec<(&str, &str)> = ego
            .iter()
            .map(|e| (e.source.as_str(), e.target.as_str()))
            .collect();
        assert!(pairs.contains(&("p1", "p2")));
        assert!(pairs.contains(&("p2", "p3")));
    }

    #[test]
    fn link_graph_ego_unconnected_page() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [[Beta]]"),
            ("p2", "Beta", &[], "nothing"),
            ("p3", "Gamma", &[], "nothing"),
        ]);
        let graph = index.build_link_graph();
        assert!(graph.ego("p3").is_empty());
    }

    // -----------------------------------------------------------------------
    // scan_all_pages: links
    // -----------------------------------------------------------------------

    #[test]
    fn scan_all_pages_detects_broken_links() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Page One", &[], "see [link](page:nonexistent) here"),
            ("p2", "Page Two", &[], "hello"),
        ]);
        let result = index.scan_all_pages();
        assert_eq!(result.broken_links.len(), 1);
        assert_eq!(result.broken_links[0].source_id, "p1");
        assert_eq!(result.broken_links[0].target, "page:nonexistent");
        assert!(result.load_errors.is_empty());
    }

    #[test]
    fn scan_all_pages_captures_load_errors() {
        // Create a valid page, then corrupt its file after indexing.
        let (dir, index) = make_kb_on_disk(&[("p1", "Page One", &[], "hello")]);
        let page_path = dir.join("p1.lepiter");
        fs::write(&page_path, b"NOT VALID JSON").unwrap();
        let result = index.scan_all_pages();
        assert_eq!(result.load_errors.len(), 1);
        assert_eq!(result.load_errors[0].page_id, "p1");
        assert_eq!(result.load_errors[0].title, "Page One");
    }

    #[test]
    fn scan_all_pages_skips_a_link_in_code_but_not_its_bare_twin() {
        let (_dir, index) = make_kb_on_disk(&[
            (
                "p1",
                "Page One",
                &[],
                "`[[Gone]]` or [[Gone]]\n```\n[[Gone]] [[Page Two]]\n```",
            ),
            ("p2", "Page Two", &[], ""),
        ]);
        let result = index.scan_all_pages();
        assert_eq!(result.broken_links.len(), 1);
        assert!(result.edges.is_empty());
    }

    fn make_kb_with_uuid(
        uuid: &str,
        pages: &[(&str, &str, &[&str], &str)],
    ) -> (TestDir, KnowledgeBaseIndex) {
        let (dir, _) = make_kb_on_disk(pages);
        fs::write(
            dir.join("lepiter.properties"),
            json!({ "uuid": uuid }).to_string(),
        )
        .unwrap();
        let index = KnowledgeBaseIndex::open(&dir).unwrap();
        (dir, index)
    }

    #[test]
    fn a_gt_page_annotation_links_a_page_of_this_knowledge_base() {
        let (_dir, mut index) = make_kb_with_uuid(
            "11111111-2222-3333-4444-555555555555",
            &[
                (
                    "p1",
                    "Source",
                    &[],
                    "{{gtPage:Bare}} {{gtPage:Spaced |db=51vbb0nzpw6rs2rntv5xqzu35|label=s}} \
                     {{gtPage:id=e58h992dm4ds8uri3tnxj2nje}} {{gtPage:attachments/gone}} \
                     {{gtPage:Named|id=e58h992dm4ds8uri3tnxj2nje}} \
                     {{gtPage:id=f5lxx1zz5oxftqflll12hk78q}}",
                ),
                ("p2", "Bare", &[], ""),
                ("p3", "Spaced ", &[], ""),
                ("p4", "Named", &[], ""),
                ("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "By id", &[], ""),
            ],
        );
        let result = index.scan_all_pages();
        let mut targets: Vec<&str> = result.edges.iter().map(|e| e.target.as_str()).collect();
        targets.sort();
        assert_eq!(
            targets,
            ["aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "p2", "p3", "p4"]
        );
        assert_eq!(index.orphan_ids(&result.linked_pages, None), ["p1"]);
        let broken: Vec<&str> = result
            .broken_links
            .iter()
            .map(|b| b.target.as_str())
            .collect();
        assert_eq!(broken, ["attachments/gone", "f5lxx1zz5oxftqflll12hk78q"]);
        assert!(result.missing_attachments.is_empty());
        index.build_backlinks();
        assert_eq!(index.backlinks_for("p2"), ["p1"]);
        index.update_backlinks_for("p1");
        assert_eq!(index.backlinks_for("p3"), ["p1"]);
    }

    #[test]
    fn a_gt_page_annotation_naming_another_database_is_no_link() {
        for (uuid, db) in [
            (
                Some("11111111-2222-3333-4444-555555555555"),
                "10dgnsy3z96jty74mrfol4axh",
            ),
            (None, "51vbb0nzpw6rs2rntv5xqzu35"),
        ] {
            let text = ["{{gtPage:Other|db=", db, "}} {{gtPage:Here}}"].concat();
            let pages: &[(&str, &str, &[&str], &str)] = &[
                ("p1", "Source", &[], &text),
                ("p2", "Other", &[], ""),
                ("p3", "Here", &[], ""),
            ];
            let (_dir, index) = match uuid {
                Some(uuid) => make_kb_with_uuid(uuid, pages),
                None => make_kb_on_disk(pages),
            };
            let result = index.scan_all_pages();
            let targets: Vec<&str> = result.edges.iter().map(|e| e.target.as_str()).collect();
            assert_eq!(targets, ["p3"], "{db}");
            assert!(result.broken_links.is_empty());
        }
    }

    // -----------------------------------------------------------------------
    // orphan_ids
    // -----------------------------------------------------------------------

    #[test]
    fn orphan_ids_excludes_linked_pages() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Page One", &[], "see [link](page:p2) for more"),
            ("p2", "Page Two", &[], "target page"),
        ]);
        let result = index.scan_all_pages();
        let orphans = index.orphan_ids(&result.linked_pages, None);
        // p2 is linked to by p1, so only p1 should be orphan.
        assert_eq!(orphans, vec!["p1"]);
    }

    #[test]
    fn orphan_ids_excludes_toc_page() {
        let (_dir, index) = make_kb_on_disk(&[
            ("toc", "Table of Contents", &[], "hello"),
            ("p1", "Page One", &[], "world"),
        ]);
        let result = index.scan_all_pages();
        let orphans = index.orphan_ids(&result.linked_pages, Some("toc"));
        // toc excluded, only p1 should be orphan.
        assert_eq!(orphans, vec!["p1"]);
    }

    // -----------------------------------------------------------------------
    // find_duplicate_titles
    // -----------------------------------------------------------------------

    #[test]
    fn find_duplicate_titles_none_when_unique() {
        type Pages<'a> = &'a [(&'a str, &'a str, &'a [&'a str], &'a str)];
        let cases: &[Pages] = &[
            &[],
            &[("p1", "Alpha", &[], "body"), ("p2", "Beta", &[], "body")],
        ];
        for pages in cases {
            let (_dir, index) = make_kb_on_disk(pages);
            assert!(index.find_duplicate_titles().is_empty(), "{pages:?}");
        }
    }

    #[test]
    fn find_duplicate_titles_detects_exact_match() {
        let (_dir, index) =
            make_kb_on_disk(&[("p1", "Alpha", &[], "body"), ("p2", "Alpha", &[], "body")]);
        let dupes = index.find_duplicate_titles();
        assert_eq!(dupes.len(), 1);
        assert_eq!(dupes[0].title, "Alpha");
        assert_eq!(dupes[0].page_ids.len(), 2);
        assert!(dupes[0].page_ids.contains(&"p1".to_string()));
        assert!(dupes[0].page_ids.contains(&"p2".to_string()));
    }

    #[test]
    fn find_duplicate_titles_case_insensitive() {
        let (dir, _) = make_kb_on_disk(&[
            ("p5", "ALPHA", &[], "body"),
            ("p2", "Alpha", &[], "body"),
            ("p8", "ALPHA", &[], "body"),
            ("p1", "alpha", &[], "body"),
            ("p7", "Alpha", &[], "body"),
            ("p3", "ALPHA", &[], "body"),
            ("p6", "Alpha", &[], "body"),
            ("p4", "ALPHA", &[], "body"),
        ]);
        // each open draws new hash keys
        for _ in 0..8 {
            let dupes = KnowledgeBaseIndex::open(&dir)
                .unwrap()
                .find_duplicate_titles();
            assert_eq!(dupes.len(), 1);
            assert_eq!(dupes[0].title, "alpha");
            assert_eq!(dupes[0].page_ids.len(), 8);
        }
    }

    #[test]
    fn find_duplicate_titles_multiple_groups() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "body"),
            ("p2", "Alpha", &[], "body"),
            ("p3", "Beta", &[], "body"),
            ("p4", "Beta", &[], "body"),
            ("p5", "Gamma", &[], "body"),
        ]);
        let dupes = index.find_duplicate_titles();
        assert_eq!(dupes.len(), 2);
        // sorted alphabetically
        assert_eq!(dupes[0].title, "Alpha");
        assert_eq!(dupes[1].title, "Beta");
    }

    // -----------------------------------------------------------------------
    // find_missing_attachments
    // -----------------------------------------------------------------------

    #[test]
    fn find_missing_attachments_detects_missing_file() {
        let (_dir, index) =
            make_kb_on_disk(&[("p1", "Alpha", &[], "see [img](attachments/missing.png)")]);
        let missing = index.find_missing_attachments();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].source_id, "p1");
        assert_eq!(missing[0].target, "attachments/missing.png");
    }

    #[test]
    fn find_missing_attachments_mixed() {
        let (dir, index) = make_kb_on_disk(&[(
            "p1",
            "Alpha",
            &[],
            "see [a](attachments/ok.png) and [b](attachments/gone.png)",
        )]);
        let att_dir = dir.join("attachments");
        fs::create_dir_all(&att_dir).unwrap();
        fs::write(att_dir.join("ok.png"), b"data").unwrap();
        let missing = index.find_missing_attachments();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].target, "attachments/gone.png");
    }

    #[test]
    fn find_missing_attachments_ignores_non_attachment_links() {
        for body in [
            "no attachment refs",
            "see [link](page:p2) and [ext](https://example.com)",
        ] {
            let (_dir, index) = make_kb_on_disk(&[("p1", "Alpha", &[], body)]);
            assert!(index.find_missing_attachments().is_empty(), "{body:?}");
        }
    }

    // -----------------------------------------------------------------------
    // scan_all_pages: everything
    // -----------------------------------------------------------------------

    #[test]
    fn scan_all_pages_combines_broken_links_and_missing_attachments() {
        let (_dir, index) = make_kb_on_disk(&[(
            "p1",
            "Alpha",
            &[],
            "see [link](page:nonexistent) and [img](attachments/gone.png)",
        )]);
        let result = index.scan_all_pages();
        assert_eq!(result.broken_links.len(), 1);
        assert_eq!(result.broken_links[0].target, "page:nonexistent");
        assert_eq!(result.missing_attachments.len(), 1);
        assert_eq!(result.missing_attachments[0].target, "attachments/gone.png");
    }

    #[test]
    fn scan_all_pages_tracks_linked_pages() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [link](page:p2) here"),
            ("p2", "Beta", &[], "nothing"),
        ]);
        let result = index.scan_all_pages();
        assert!(result.linked_pages.contains("p2"));
        assert!(!result.linked_pages.contains("p1"));
        assert!(result.broken_links.is_empty());
        assert!(result.missing_attachments.is_empty());
    }

    #[test]
    fn scan_all_pages_reports_missing_attachment_once_per_page() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [img](attachments/missing.png)"),
            (
                "p2",
                "Beta",
                &[],
                "see [a](attachments/missing.png) and [b](attachments/missing.png)",
            ),
            ("p3", "Gamma", &[], "see [img](attachments/missing.png)"),
        ]);
        let result = index.scan_all_pages();
        let reported: Vec<(&str, &str)> = result
            .missing_attachments
            .iter()
            .map(|m| (m.source_id.as_str(), m.source_title.as_str()))
            .collect();
        assert_eq!(
            reported,
            vec![("p1", "Alpha"), ("p2", "Beta"), ("p3", "Gamma")]
        );
    }

    #[test]
    fn scan_all_pages_mixed_links_and_attachments() {
        let (_dir, index) = make_kb_on_disk(&[
            (
                "p1",
                "Alpha",
                &[],
                "see [link](page:p2) and [img](attachments/gone.png)",
            ),
            (
                "p2",
                "Beta",
                &[],
                "see [link](page:nonexistent) and [ext](https://example.com)",
            ),
        ]);
        let result = index.scan_all_pages();
        // p1 links to p2 (valid), p2 has a broken link
        assert!(result.linked_pages.contains("p2"));
        assert_eq!(result.broken_links.len(), 1);
        assert_eq!(result.broken_links[0].source_id, "p2");
        // p1 has a missing attachment
        assert_eq!(result.missing_attachments.len(), 1);
        assert_eq!(result.missing_attachments[0].source_id, "p1");
        assert!(result.load_errors.is_empty());
    }

    // -----------------------------------------------------------------------
    // scan_all_pages
    // -----------------------------------------------------------------------

    #[test]
    fn scan_all_pages_collects_edges_and_analysis() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [[Beta]]"),
            ("p2", "Beta", &[], "links to [a](page:p1) and [[Gamma]]"),
            ("p3", "Gamma", &[], "no links here"),
        ]);
        let result = index.scan_all_pages();
        // edges match build_link_graph output
        assert_eq!(result.edges.len(), 3);
        let pairs: Vec<(&str, &str)> = result
            .edges
            .iter()
            .map(|e| (e.source.as_str(), e.target.as_str()))
            .collect();
        assert!(pairs.contains(&("p1", "p2")));
        assert!(pairs.contains(&("p2", "p1")));
        assert!(pairs.contains(&("p2", "p3")));
        // linked_pages consistent with edges
        assert!(result.linked_pages.contains("p1"));
        assert!(result.linked_pages.contains("p2"));
        assert!(result.linked_pages.contains("p3"));
        assert!(result.broken_links.is_empty());
    }

    #[test]
    fn scan_all_pages_edges_exclude_self_links() {
        let (_dir, index) = make_kb_on_disk(&[("p1", "Alpha", &[], "see [[Alpha]]")]);
        let result = index.scan_all_pages();
        assert!(result.edges.is_empty());
    }

    #[test]
    fn scan_all_pages_edges_deduplicated() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "[[Beta]] and [[Beta]] again"),
            ("p2", "Beta", &[], "nothing"),
        ]);
        let result = index.scan_all_pages();
        assert_eq!(result.edges.len(), 1);
    }

    #[test]
    fn scan_all_pages_mixed_edges_and_broken() {
        let (_dir, index) = make_kb_on_disk(&[
            (
                "p1",
                "Alpha",
                &[],
                "see [link](page:p2) and [bad](page:nonexistent)",
            ),
            ("p2", "Beta", &[], "nothing"),
        ]);
        let result = index.scan_all_pages();
        assert_eq!(result.edges.len(), 1);
        assert_eq!(result.edges[0].source, "p1");
        assert_eq!(result.edges[0].target, "p2");
        assert_eq!(result.broken_links.len(), 1);
        assert_eq!(result.broken_links[0].target, "page:nonexistent");
    }

    #[test]
    fn scan_all_pages_wikilink_requires_exact_title_not_substring() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Guide", &[], "see [[Rust]]"),
            ("p2", "Rust Programming", &[], "nothing"),
        ]);
        let result = index.scan_all_pages();
        // `[[Rust]]` has no exact-title match: no edge, one broken link.
        assert!(
            result.edges.is_empty(),
            "substring title match fabricated a graph edge: {:?}",
            result.edges
        );
        assert_eq!(result.broken_links.len(), 1);
        assert_eq!(result.broken_links[0].source_id, "p1");
        assert_eq!(result.broken_links[0].target, "Rust");
    }

    #[test]
    fn scan_all_pages_empty_kb() {
        let (_dir, index) = make_kb_on_disk(&[]);
        let result = index.scan_all_pages();
        assert!(result.edges.is_empty());
        assert!(result.broken_links.is_empty());
        assert!(result.linked_pages.is_empty());
        assert!(result.load_errors.is_empty());
        assert!(result.missing_attachments.is_empty());
    }

    #[test]
    fn scan_all_pages_edges_match_build_link_graph() {
        let (_dir, index) = make_kb_on_disk(&[
            ("p1", "Alpha", &[], "see [[Beta]]"),
            ("p2", "Beta", &[], "see [[Gamma]]"),
            ("p3", "Gamma", &[], "nothing"),
        ]);
        let scan = index.scan_all_pages();
        let graph = index.build_link_graph();
        assert_eq!(scan.edges.len(), graph.edges.len());
        for (a, b) in scan.edges.iter().zip(graph.edges.iter()) {
            assert_eq!(a.source, b.source);
            assert_eq!(a.target, b.target);
        }
    }
}
