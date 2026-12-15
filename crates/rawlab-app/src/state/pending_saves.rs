//! Edits handed to background save workers that have not reported yet, so reopening a photo
//! starts from them rather than the catalog's older copy, and the tickets that keep an older
//! worker from overwriting newer edits in the catalog.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rawlab_core::{EditRecipe, PhotoId};

/// One save of one photo's edits. It is current until a newer save of the same photo starts.
///
/// The latest ticket per photo is the one piece of state shared with workers (an atomic, not
/// a lock): a worker retrying a busy catalog must learn that it was overtaken before it
/// writes, and a message would arrive too late.
#[derive(Debug, Clone)]
pub struct SaveTicket {
    number: u64,
    latest: Arc<AtomicU64>,
}

impl SaveTicket {
    /// Whether no newer save of this photo has started. A save checks this under the
    /// catalog's write lock, after any newer save was announced, so the newest edits win.
    pub fn is_current(&self) -> bool {
        self.latest.load(Ordering::SeqCst) == self.number
    }

    /// The number the worker reports back with.
    pub fn number(&self) -> u64 {
        self.number
    }
}

/// The latest unsaved edits per photo, and the latest save ticket per photo.
#[derive(Debug, Default)]
pub struct PendingSaves {
    by_photo: HashMap<PhotoId, (u64, EditRecipe)>,
    // Kept for the whole session: a worker holds its photo's counter, so it must never be
    // swapped for a fresh one while that worker can still check it.
    latest: HashMap<PhotoId, Arc<AtomicU64>>,
    issued: u64,
}

impl PendingSaves {
    /// Start a new save of this photo's edits: every earlier ticket for it stops being current.
    /// Call before writing, whether on the UI thread or on a worker.
    pub fn start(&mut self, id: PhotoId) -> SaveTicket {
        self.issued += 1;
        let latest = self.latest.entry(id).or_default().clone();
        latest.store(self.issued, Ordering::SeqCst);
        SaveTicket {
            number: self.issued,
            latest,
        }
    }

    /// Record edits handed to a worker and return the ticket it saves and reports with. A
    /// newer hand-off for the same photo replaces the older one.
    pub fn hand_off(&mut self, id: PhotoId, recipe: EditRecipe) -> SaveTicket {
        let ticket = self.start(id);
        self.by_photo.insert(id, (ticket.number, recipe));
        ticket
    }

    /// The edits still on their way to the catalog for this photo, if any.
    pub fn recipe(&self, id: PhotoId) -> Option<&EditRecipe> {
        self.by_photo.get(&id).map(|(_, r)| r)
    }

    /// A worker reported. Only the latest hand-off for the photo clears its edits; an older
    /// worker finishing late must not drop newer ones.
    pub fn finish(&mut self, id: PhotoId, ticket: u64) {
        if self.by_photo.get(&id).is_some_and(|(t, _)| *t == ticket) {
            self.by_photo.remove(&id);
        }
    }

    /// Forget a photo's edits (it was removed from the catalog); its workers stop writing.
    /// Whether any handed-off edits are still waiting for their worker.
    pub fn has_any(&self) -> bool {
        !self.by_photo.is_empty()
    }

    /// Forget every photo's pending edits and stop all their workers: the library is no
    /// longer ours to write.
    pub fn forget_all(&mut self) {
        let ids: Vec<PhotoId> = self.latest.keys().copied().collect();
        for id in ids {
            self.forget(id);
        }
    }

    pub fn forget(&mut self, id: PhotoId) {
        self.by_photo.remove(&id);
        if self.latest.contains_key(&id) {
            self.start(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edited(exposure: f32) -> EditRecipe {
        EditRecipe {
            exposure,
            ..Default::default()
        }
    }

    #[test]
    fn handed_off_edits_are_pending_until_their_worker_reports() {
        let mut pending = PendingSaves::default();
        let id = PhotoId(1);
        let ticket = pending.hand_off(id, edited(1.0));
        assert_eq!(pending.recipe(id), Some(&edited(1.0)));
        assert_eq!(pending.recipe(PhotoId(2)), None);
        pending.finish(id, ticket.number());
        assert_eq!(pending.recipe(id), None);
    }

    #[test]
    fn a_late_older_worker_keeps_the_newer_edits() {
        let mut pending = PendingSaves::default();
        let id = PhotoId(1);
        let first = pending.hand_off(id, edited(1.0));
        let second = pending.hand_off(id, edited(2.0));
        assert!(!first.is_current());
        assert!(second.is_current());
        pending.finish(id, first.number());
        assert_eq!(pending.recipe(id), Some(&edited(2.0)));
        pending.finish(id, second.number());
        assert_eq!(pending.recipe(id), None);
        // A save from the UI thread overtakes every worker of that photo.
        pending.start(id);
        assert!(!second.is_current());
    }

    #[test]
    fn tickets_are_per_photo_and_forget_stops_that_photos_workers() {
        let mut pending = PendingSaves::default();
        let a = pending.hand_off(PhotoId(1), edited(1.0));
        let b = pending.hand_off(PhotoId(2), edited(2.0));
        assert!(a.is_current() && b.is_current());
        // Another photo's ticket does not clear this one.
        pending.finish(PhotoId(1), b.number());
        assert!(pending.recipe(PhotoId(1)).is_some());
        pending.forget(PhotoId(1));
        assert_eq!(pending.recipe(PhotoId(1)), None);
        assert!(!a.is_current());
        assert!(b.is_current());
        assert_eq!(pending.recipe(PhotoId(2)), Some(&edited(2.0)));
    }

    #[test]
    fn forget_all_stops_every_worker() {
        let mut pending = PendingSaves::default();
        let a = pending.hand_off(PhotoId(1), edited(1.0));
        let b = pending.hand_off(PhotoId(2), edited(2.0));
        assert!(pending.has_any());
        pending.forget_all();
        assert!(!pending.has_any());
        assert!(!a.is_current() && !b.is_current());
        assert_eq!(pending.recipe(PhotoId(1)), None);
        assert_eq!(pending.recipe(PhotoId(2)), None);
    }
}
