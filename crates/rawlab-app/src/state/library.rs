//! Library logic: which module is showing, the photo list and selection, where the catalog
//! lives, grid layout, when edits are saved, and import messages.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use rawlab_core::catalog::ImportReport;
use rawlab_core::{CatalogPhoto, PhotoId};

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
}

impl LibraryState {
    /// Replace the list (after an import or removal). `exists` tells whether an original is
    /// still on disk; it is asked once per photo here, not on every frame. The selection is kept
    /// when the photo is still listed.
    pub fn set_photos(&mut self, photos: Vec<CatalogPhoto>, exists: impl Fn(&Path) -> bool) {
        self.missing = photos.iter().filter(|p| !exists(&p.path)).map(|p| p.id).collect();
        self.keywords = keyword_counts(&photos);
        self.all = photos;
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
        self.refilter();
    }

    /// Change the keywords of photos (after the catalog stored the change), then filter
    /// again.
    pub fn edit_keywords(&mut self, ids: &[PhotoId], edit: &KeywordEdit) {
        for p in self.all.iter_mut().filter(|p| ids.contains(&p.id)) {
            edit.apply(p, &self.keywords);
        }
        self.keywords = keyword_counts(&self.all);
        self.refilter();
    }

    /// Every keyword in the catalog with how many photos carry it, sorted by name.
    pub fn keywords(&self) -> &[(String, usize)] {
        &self.keywords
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
        self.photos = self
            .all
            .iter()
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
        if let Some(p) = self.all.iter_mut().find(|p| p.id == id) {
            p.edited = edited;
        }
        if self.filter.edited_only {
            self.refilter();
        } else if let Some(p) = self.photos.iter_mut().find(|p| p.id == id) {
            p.edited = edited;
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

/// How long after the last change the recipe is saved: long enough that a slider drag is
/// saved once, at its end, short enough that a crash loses almost nothing.
pub const AUTOSAVE_DELAY: Duration = Duration::from_millis(500);

/// How long to wait before retrying a save that failed (for example while an import holds the
/// catalog's write lock).
pub const AUTOSAVE_RETRY: Duration = Duration::from_secs(5);

/// How long the UI's catalog connection waits for a busy catalog (an import writing) before a
/// save gives up and retries later, so the window never freezes on a save.
pub const UI_CATALOG_BUSY_WAIT: Duration = Duration::from_millis(50);

/// Tracks the open photo's recipe revision against the one last saved to the catalog.
#[derive(Debug, Clone, Copy)]
pub struct Autosave {
    saved: u64,
    seen: u64,
    changed_at: Instant,
    /// After a failed save, no retry before this time.
    retry_at: Option<Instant>,
}

impl Autosave {
    /// For a photo just opened at `revision` (already in the catalog).
    pub fn new(revision: u64, now: Instant) -> Self {
        Self {
            saved: revision,
            seen: revision,
            changed_at: now,
            retry_at: None,
        }
    }

    /// Note the editor's current revision; a new one restarts the delay.
    pub fn observe(&mut self, revision: u64, now: Instant) {
        if revision != self.seen {
            self.seen = revision;
            self.changed_at = now;
        }
    }

    /// True when there are edits not saved yet.
    pub fn dirty(&self) -> bool {
        self.seen != self.saved
    }

    /// Time left until a save is due: `Some(ZERO)` means save now, `None` that nothing is
    /// waiting.
    pub fn due_in(&self, now: Instant) -> Option<Duration> {
        let wait = |until: Instant| until.saturating_duration_since(now);
        self.dirty().then(|| {
            let settle = wait(self.changed_at + AUTOSAVE_DELAY);
            self.retry_at.map_or(settle, |r| settle.max(wait(r)))
        })
    }

    /// The revision last observed (what a save now would store).
    pub fn revision(&self) -> u64 {
        self.seen
    }

    pub fn mark_saved(&mut self, revision: u64) {
        self.saved = revision;
        self.retry_at = None;
    }

    /// A save failed: the edits stay unsaved and the next try waits [`AUTOSAVE_RETRY`]. Returns
    /// true for the first failure in a row, so the error is reported once, not every retry.
    pub fn mark_failed(&mut self, now: Instant) -> bool {
        let first = self.retry_at.is_none();
        self.retry_at = Some(now + AUTOSAVE_RETRY);
        first
    }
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
