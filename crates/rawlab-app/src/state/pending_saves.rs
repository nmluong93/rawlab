//! Edits handed to background save workers that have not reported yet, so reopening a photo
//! starts from them rather than the catalog's older copy.

use std::collections::HashMap;

use rawlab_core::{EditRecipe, PhotoId};

/// The latest unsaved edits per photo, each tagged with the ticket of its hand-off.
#[derive(Debug, Default)]
pub struct PendingSaves {
    by_photo: HashMap<PhotoId, (u64, EditRecipe)>,
    issued: u64,
}

impl PendingSaves {
    /// Record edits handed to a worker and return the ticket the worker reports back with.
    /// A newer hand-off for the same photo replaces the older one.
    pub fn hand_off(&mut self, id: PhotoId, recipe: EditRecipe) -> u64 {
        self.issued += 1;
        self.by_photo.insert(id, (self.issued, recipe));
        self.issued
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

    /// Forget a photo's edits (it was removed from the catalog).
    pub fn forget(&mut self, id: PhotoId) {
        self.by_photo.remove(&id);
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
        pending.finish(id, ticket);
        assert_eq!(pending.recipe(id), None);
    }

    #[test]
    fn a_late_older_worker_keeps_the_newer_edits() {
        let mut pending = PendingSaves::default();
        let id = PhotoId(1);
        let first = pending.hand_off(id, edited(1.0));
        let second = pending.hand_off(id, edited(2.0));
        assert_ne!(first, second);
        pending.finish(id, first);
        assert_eq!(pending.recipe(id), Some(&edited(2.0)));
        pending.finish(id, second);
        assert_eq!(pending.recipe(id), None);
    }

    #[test]
    fn tickets_are_unique_across_photos_and_forget_clears_one_photo() {
        let mut pending = PendingSaves::default();
        let a = pending.hand_off(PhotoId(1), edited(1.0));
        let b = pending.hand_off(PhotoId(2), edited(2.0));
        assert_ne!(a, b);
        // Another photo's ticket does not clear this one.
        pending.finish(PhotoId(1), b);
        assert!(pending.recipe(PhotoId(1)).is_some());
        pending.forget(PhotoId(1));
        assert_eq!(pending.recipe(PhotoId(1)), None);
        assert_eq!(pending.recipe(PhotoId(2)), Some(&edited(2.0)));
    }
}
