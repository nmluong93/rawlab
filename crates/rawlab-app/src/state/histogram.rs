//! When to count a new histogram: at most one count runs at a time, and the latest edit is
//! always counted once the running one finishes.

/// What a histogram was counted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistogramKey {
    /// Which opening of a photo (a counter), so a new photo is always recounted.
    pub photo: u64,
    pub revision: u64,
    pub before: bool,
}

/// Bookkeeping for the background histogram count.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HistogramRequests {
    shown: Option<HistogramKey>,
    running: Option<HistogramKey>,
}

impl HistogramRequests {
    /// True when a count for `key` should start now (and records it as running).
    pub fn start(&mut self, key: HistogramKey) -> bool {
        if self.running.is_some() || self.shown == Some(key) {
            return false;
        }
        self.running = Some(key);
        true
    }

    /// A count finished. Returns true when its result should be shown: it belongs to the photo
    /// still open (`current_photo`).
    pub fn finished(&mut self, key: HistogramKey, current_photo: u64) -> bool {
        self.running = None;
        if key.photo != current_photo {
            return false;
        }
        self.shown = Some(key);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(revision: u64) -> HistogramKey {
        HistogramKey {
            photo: 1,
            revision,
            before: false,
        }
    }

    #[test]
    fn one_count_at_a_time_and_the_latest_wins() {
        let mut r = HistogramRequests::default();
        assert!(r.start(key(1)));
        assert!(!r.start(key(2)), "still counting revision 1");
        assert!(r.finished(key(1), 1));
        assert!(r.start(key(2)), "revision 2 is counted next");
        assert!(r.finished(key(2), 1));
        assert!(!r.start(key(2)), "already shown");
    }

    #[test]
    fn result_for_a_closed_photo_is_dropped() {
        let mut r = HistogramRequests::default();
        assert!(r.start(key(1)));
        assert!(!r.finished(key(1), 2));
        let next = HistogramKey { photo: 2, ..key(0) };
        assert!(r.start(next));
    }

    #[test]
    fn before_after_toggle_recounts() {
        let mut r = HistogramRequests::default();
        assert!(r.start(key(3)));
        r.finished(key(3), 1);
        assert!(r.start(HistogramKey {
            before: true,
            ..key(3)
        }));
    }
}
