//! When the open photo's edits are saved: the delay after the last change, retries after a
//! failed save, and how long the UI waits for a busy catalog.

use std::time::{Duration, Instant};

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
