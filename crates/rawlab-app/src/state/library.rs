//! Library logic: which module is showing, the photo list and selection, the collection
//! shown, grid layout, and import messages.

use std::collections::HashSet;
use std::path::Path;

use rawlab_core::catalog::ImportReport;
use rawlab_core::catalog::{Collection, CollectionId};
use rawlab_core::{CatalogPhoto, PhotoId};

use super::collections::{
    CollectionDraft, checks_edits, collection_counts, is_smart, recount, set_membership,
};
use super::keywords::{KeywordEdit, keyword_counts};
use super::library_filter::{LibraryFilter, Mark};

/// The two modules, as in Lightroom: browse the catalog, or edit one photo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Module {
    #[default]
    Library,
    Develop,
}

/// The photos in the catalog, the ones the filter shows, which originals are missing, and the
/// selection.
#[derive(Debug, Default)]
pub struct LibraryState {
    /// Every photo in the catalog.
    all: Vec<CatalogPhoto>,
    /// The photos the filter shows, in grid order.
    photos: Vec<CatalogPhoto>,
    filter: LibraryFilter,
    missing: HashSet<PhotoId>,
    /// The active photo (shown in the info panel, opened by Enter).
    selected: Option<PhotoId>,
    /// Every selected photo, the active one included, in the order they were picked.
    selection: Vec<PhotoId>,
    /// Every keyword in the catalog with its photo count, kept with `all`.
    keywords: Vec<(String, usize)>,
    /// Every collection with its photo count, kept with `all`.
    collections: Vec<(Collection, usize)>,
    /// The collection the grid shows (`None`: every photo); the filter applies within it.
    source: Option<CollectionId>,
    /// Collection names being typed; kept here so a new library starts without them.
    collection_draft: CollectionDraft,
}

impl LibraryState {
    /// Replace the list (after an import or removal). `exists` tells whether an original is
    /// still on disk; it is asked once per photo here, not on every frame. The selection is kept
    /// when the photo is still listed.
    pub fn set_photos(&mut self, photos: Vec<CatalogPhoto>, exists: impl Fn(&Path) -> bool) {
        self.missing = photos.iter().filter(|p| !exists(&p.path)).map(|p| p.id).collect();
        self.keywords = keyword_counts(&photos);
        self.all = photos;
        self.recount_collections();
        if self.selected.is_some_and(|id| self.photo(id).is_none()) {
            self.selected = None;
        }
        self.refilter();
    }

    /// The photos the filter shows, in grid order.
    pub fn photos(&self) -> &[CatalogPhoto] {
        &self.photos
    }

    /// How many photos the catalog has, shown or not.
    pub fn total(&self) -> usize {
        self.all.len()
    }

    /// Any photo in the catalog, shown or not.
    pub fn photo(&self, id: PhotoId) -> Option<&CatalogPhoto> {
        self.all.iter().find(|p| p.id == id)
    }

    pub fn filter(&self) -> &LibraryFilter {
        &self.filter
    }

    /// Change the filter. Photos it hides leave the selection; when the active photo is
    /// hidden, the photo now in its place becomes active.
    pub fn set_filter(&mut self, filter: LibraryFilter) {
        if filter != self.filter {
            self.filter = filter;
            self.refilter();
        }
    }

    /// Set a mark on photos (after the catalog stored it), then filter again: a photo the
    /// filter no longer shows leaves the grid.
    pub fn set_mark(&mut self, ids: &[PhotoId], mark: Mark) {
        for p in self.all.iter_mut().filter(|p| ids.contains(&p.id)) {
            mark.apply(p);
        }
        recount(&mut self.collections, &self.all, is_smart);
        self.refilter();
    }

    /// Change the keywords of photos (after the catalog stored the change), then filter
    /// again.
    pub fn edit_keywords(&mut self, ids: &[PhotoId], edit: &KeywordEdit) {
        for p in self.all.iter_mut().filter(|p| ids.contains(&p.id)) {
            edit.apply(p, &self.keywords);
        }
        self.keywords = keyword_counts(&self.all);
        recount(&mut self.collections, &self.all, is_smart);
        self.refilter();
    }

    /// Every keyword in the catalog with how many photos carry it, sorted by name.
    pub fn keywords(&self) -> &[(String, usize)] {
        &self.keywords
    }

    /// Replace the collection list (read from the catalog). When the collection shown is gone,
    /// the grid shows every photo again.
    pub fn set_collections(&mut self, list: Vec<Collection>) {
        self.collections = collection_counts(list, &self.all);
        self.collection_draft.keep_known(&self.collections);
        if self.source.is_some_and(|id| self.collection(id).is_none()) {
            self.source = None;
        }
        // A smart collection's new rules may show other photos.
        self.refilter();
    }

    /// How many photos collection `id` holds (0 when unknown).
    pub fn collection_count(&self, id: CollectionId) -> usize {
        self.collections
            .iter()
            .find(|(c, _)| c.id == id)
            .map_or(0, |(_, n)| *n)
    }

    /// The collections with the names being typed, for the Collections panel.
    pub fn collections_and_draft(&mut self) -> (&[(Collection, usize)], &mut CollectionDraft) {
        (&self.collections, &mut self.collection_draft)
    }

    pub fn collection_draft_mut(&mut self) -> &mut CollectionDraft {
        &mut self.collection_draft
    }

    /// Every collection with how many photos it holds, sorted by name.
    #[cfg(test)]
    pub fn collections(&self) -> &[(Collection, usize)] {
        &self.collections
    }

    pub fn collection(&self, id: CollectionId) -> Option<&Collection> {
        self.collections.iter().map(|(c, _)| c).find(|c| c.id == id)
    }

    /// The collection the grid shows; `None` for every photo.
    pub fn source(&self) -> Option<CollectionId> {
        self.source
    }

    /// Show a collection (`None`: every photo); unknown ids show every photo.
    pub fn set_source(&mut self, id: Option<CollectionId>) {
        let id = id.filter(|&id| self.collection(id).is_some());
        if id != self.source {
            self.source = id;
            self.refilter();
        }
    }

    /// Put photos in a collection or take them out (after the catalog stored it), then show
    /// the grid again: a photo taken out of the collection shown leaves it.
    pub fn set_in_collection(&mut self, id: CollectionId, ids: &[PhotoId], member: bool) {
        set_membership(&mut self.all, id, ids, member);
        recount(&mut self.collections, &self.all, |c| c.id == id);
        self.refilter();
    }

    /// A deleted collection: no photo lists it any more.
    pub fn forget_collection(&mut self, id: CollectionId) {
        let ids: Vec<PhotoId> = self.all.iter().map(|p| p.id).collect();
        self.set_in_collection(id, &ids, false);
    }

    fn recount_collections(&mut self) {
        recount(&mut self.collections, &self.all, |_| true);
    }

    /// How many photos a mark applies to (see [`Self::mark_targets`]), without a copy.
    pub fn target_count(&self) -> usize {
        if self.selection.is_empty() {
            usize::from(self.selected.is_some())
        } else {
            self.selection.len()
        }
    }

    /// The photos a mark applies to: the selection, or the active photo alone.
    pub fn mark_targets(&self) -> Vec<PhotoId> {
        if self.selection.is_empty() {
            self.selected.into_iter().collect()
        } else {
            self.selection.clone()
        }
    }

    fn refilter(&mut self) {
        let old_index = self
            .selected
            .and_then(|id| self.photos.iter().position(|p| p.id == id));
        let source = self
            .source
            .and_then(|id| self.collections.iter().map(|(c, _)| c).find(|c| c.id == id))
            .map(|c| c.member_test());
        self.photos = self
            .all
            .iter()
            .filter(|p| source.as_ref().is_none_or(|in_source| in_source(p)))
            .filter(|p| self.filter.matches(p))
            .cloned()
            .collect();
        let shown: HashSet<PhotoId> = self.photos.iter().map(|p| p.id).collect();
        self.selection.retain(|id| shown.contains(id));
        if let Some(id) = self.selected
            && !shown.contains(&id)
        {
            let next = old_index
                .and_then(|i| self.photos.get(i.min(self.photos.len().saturating_sub(1))))
                .map(|p| p.id);
            self.selected = next;
            self.selection = next.into_iter().collect();
        }
    }

    /// Whether a photo that finished opening may be shown: one outside the catalog always,
    /// a catalog photo only while it is still listed (it may have been removed meanwhile).
    pub fn can_show(&self, id: Option<PhotoId>) -> bool {
        id.is_none_or(|id| self.photo(id).is_some())
    }

    pub fn is_missing(&self, id: PhotoId) -> bool {
        self.missing.contains(&id)
    }

    pub fn selected(&self) -> Option<PhotoId> {
        self.selected
    }

    /// Select one photo alone (a plain click).
    pub fn select(&mut self, id: Option<PhotoId>) {
        self.selected = id.filter(|id| self.photo(*id).is_some());
        self.selection = self.selected.into_iter().collect();
    }

    /// Every selected photo, in the order picked; the active one is among them.
    pub fn selection(&self) -> &[PhotoId] {
        &self.selection
    }

    pub fn is_selected(&self, id: PhotoId) -> bool {
        self.selection.contains(&id)
    }

    /// Cmd+click: add a photo to the selection, or take it out. The photo added becomes the
    /// active one; taking out the active one makes the last picked active.
    pub fn toggle(&mut self, id: PhotoId) {
        if !self.photos.iter().any(|p| p.id == id) {
            return;
        }
        if let Some(i) = self.selection.iter().position(|&s| s == id) {
            self.selection.remove(i);
            if self.selected == Some(id) {
                self.selected = self.selection.last().copied();
            }
        } else {
            self.selection.push(id);
            self.selected = Some(id);
        }
    }

    /// Shift+click: select every photo from the active one to `id` in grid order.
    pub fn extend_to(&mut self, id: PhotoId) {
        let pos = |x: PhotoId| self.photos.iter().position(|p| p.id == x);
        let Some(to) = pos(id) else { return };
        let from = self.selected.and_then(pos).unwrap_or(to);
        let (a, b) = (from.min(to), from.max(to));
        self.selection = self.photos[a..=b].iter().map(|p| p.id).collect();
        self.selected = Some(id);
    }

    /// Cmd+A: every photo; the active one stays.
    pub fn select_all(&mut self) {
        self.selection = self.photos.iter().map(|p| p.id).collect();
        if self.selected.is_none() {
            self.selected = self.selection.first().copied();
        }
    }

    /// The photo `step` places after (or before, when negative) `from` in the grid order,
    /// stopping at the ends. With nothing to start from, the first photo.
    pub fn neighbor(&self, from: Option<PhotoId>, step: isize) -> Option<PhotoId> {
        let last = self.photos.len().checked_sub(1)?;
        let Some(i) = from.and_then(|id| self.photos.iter().position(|p| p.id == id)) else {
            return self.photos.first().map(|p| p.id);
        };
        let j = i.saturating_add_signed(step).min(last);
        Some(self.photos[j].id)
    }

    /// Record whether a photo has saved edits (after an autosave), so the grid badge updates
    /// without reloading the list.
    pub fn set_edited(&mut self, id: PhotoId, edited: bool) {
        self.set_edited_many(&[(id, edited)]);
    }

    /// [`Self::set_edited`] for many photos at once (after Sync), filtering once.
    pub fn set_edited_many(&mut self, changes: &[(PhotoId, bool)]) {
        let mut changed = false;
        for &(id, edited) in changes {
            for p in self
                .all
                .iter_mut()
                .chain(self.photos.iter_mut())
                .filter(|p| p.id == id)
            {
                changed |= p.edited != edited;
                p.edited = edited;
            }
        }
        // Only the Edited filter and smart collections with an edits rule can show the grid
        // differently; otherwise the badge was all that changed.
        let reads_edits = self.collections.iter().any(|(c, _)| checks_edits(c));
        if changed && (self.filter.edited_only || reads_edits) {
            recount(&mut self.collections, &self.all, checks_edits);
            self.refilter();
        }
    }

    /// Record that a photo now has a stored thumbnail.
    pub fn set_has_thumbnail(&mut self, id: PhotoId) {
        for p in self
            .all
            .iter_mut()
            .chain(self.photos.iter_mut())
            .filter(|p| p.id == id)
        {
            p.has_thumbnail = true;
        }
    }
}

/// Grid cell size in points, thumbnail plus the file name below it.
pub const GRID_CELL: (f32, f32) = (176.0, 196.0);

/// How many grid columns fit in `width` points (at least one).
pub fn grid_columns(width: f32, cell_width: f32) -> usize {
    if !(width.is_finite() && cell_width > 0.0) {
        return 1;
    }
    ((width / cell_width).floor() as usize).max(1)
}

/// Status line after an import.
pub fn import_status(report: &ImportReport) -> String {
    let existing = report.photos.len() - report.added;
    let mut parts = vec![format!(
        "Imported {} photo{}",
        report.added,
        if report.added == 1 { "" } else { "s" }
    )];
    if existing > 0 {
        parts.push(format!("{existing} already in the catalog"));
    }
    if let Some((path, why)) = report.failed.first() {
        let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        parts.push(match report.failed.len() {
            1 => format!("could not import {name}: {why}"),
            n => format!("{n} could not be imported (first: {name}: {why})"),
        });
    }
    parts.join(" · ")
}
