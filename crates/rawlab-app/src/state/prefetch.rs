//! Decoding photos before they are asked for: which photos to decode ahead (the neighbours of
//! the photo in Develop), which decodes are running, and the few finished ones kept until the
//! photo is opened. The values are generic so the bookkeeping is tested without RAW files.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Most decoded photos kept ahead. A 24 MP ARW is about 48 MB of sensor data, so two cost
/// about 100 MB on top of the open photo.
pub const PREFETCH_CAPACITY: usize = 2;

/// Photos decoded ahead of time, and the decodes still running.
#[derive(Debug)]
pub struct Prefetch<T> {
    capacity: usize,
    /// Photos wanted now, in priority order (at most `capacity`).
    wanted: Vec<PathBuf>,
    running: HashSet<PathBuf>,
    ready: HashMap<PathBuf, T>,
}

impl<T> Default for Prefetch<T> {
    fn default() -> Self {
        Self::new(PREFETCH_CAPACITY)
    }
}

impl<T> Prefetch<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            wanted: Vec::new(),
            running: HashSet::new(),
            ready: HashMap::new(),
        }
    }

    /// Ask for these photos (most wanted first; only the first `capacity` count). Decoded
    /// photos no longer wanted are dropped to free their memory. Returns the photos to start
    /// decoding now: wanted, not ready and not already running.
    pub fn want(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
        let mut wanted: Vec<PathBuf> = Vec::new();
        for p in paths {
            if wanted.len() == self.capacity {
                break;
            }
            if !wanted.contains(&p) {
                wanted.push(p);
            }
        }
        self.ready.retain(|p, _| wanted.contains(p));
        self.wanted = wanted;
        let start: Vec<PathBuf> = self
            .wanted
            .iter()
            .filter(|p| !self.ready.contains_key(*p) && !self.running.contains(*p))
            .cloned()
            .collect();
        self.running.extend(start.iter().cloned());
        start
    }

    /// A decode finished. Kept only if the photo is still wanted (the user may have moved on).
    pub fn finished(&mut self, path: &Path, value: T) {
        self.running.remove(path);
        if self.wanted.iter().any(|p| p == path) {
            self.ready.insert(path.to_path_buf(), value);
        }
    }

    /// A decode finished but its result is not kept: it failed (opening the photo decodes it
    /// again and shows the error), or the photo was opened straight from it.
    pub fn dropped(&mut self, path: &Path) {
        self.running.remove(path);
    }

    /// Take a decoded photo to open it. It is no longer kept here.
    pub fn take(&mut self, path: &Path) -> Option<T> {
        let value = self.ready.remove(path)?;
        self.wanted.retain(|p| p != path);
        Some(value)
    }

    /// The photo is being decoded ahead right now.
    pub fn is_running(&self, path: &Path) -> bool {
        self.running.contains(path)
    }

    /// Number of decoded photos kept.
    #[cfg(test)]
    pub fn ready_len(&self) -> usize {
        self.ready.len()
    }

    /// Drop everything (the library closed). Running decodes are ignored when they finish.
    pub fn clear(&mut self) {
        self.wanted.clear();
        self.ready.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    #[test]
    fn starts_each_wanted_photo_once() {
        let mut f: Prefetch<u32> = Prefetch::new(2);
        assert_eq!(f.want([p("a"), p("b")]), vec![p("a"), p("b")]);
        // Asking again while they run starts nothing new.
        assert!(f.want([p("a"), p("b")]).is_empty());
        assert!(f.is_running(&p("a")));
        f.finished(&p("a"), 1);
        assert!(!f.is_running(&p("a")));
        assert!(f.want([p("b"), p("a")]).is_empty());
        assert_eq!(f.take(&p("a")), Some(1));
        assert_eq!(f.take(&p("a")), None);
    }

    #[test]
    fn keeps_at_most_capacity_and_drops_what_is_no_longer_wanted() {
        let mut f: Prefetch<u32> = Prefetch::new(2);
        assert_eq!(f.want([p("a"), p("b"), p("c")]), vec![p("a"), p("b")]);
        f.finished(&p("a"), 1);
        f.finished(&p("b"), 2);
        assert_eq!(f.ready_len(), 2);
        // Moving on: b stays, a is dropped, c starts.
        assert_eq!(f.want([p("b"), p("c")]), vec![p("c")]);
        assert_eq!(f.ready_len(), 1);
        assert_eq!(f.take(&p("a")), None);
        assert_eq!(f.take(&p("b")), Some(2));
    }

    #[test]
    fn a_decode_finishing_after_the_user_moved_on_is_not_kept() {
        let mut f: Prefetch<u32> = Prefetch::new(2);
        f.want([p("a")]);
        f.want([p("x")]);
        f.finished(&p("a"), 1);
        assert_eq!(f.ready_len(), 0);
        // It can be started again later.
        assert_eq!(f.want([p("a")]), vec![p("a")]);
    }

    #[test]
    fn a_failed_decode_can_be_tried_again() {
        let mut f: Prefetch<u32> = Prefetch::new(2);
        f.want([p("a")]);
        f.dropped(&p("a"));
        assert!(!f.is_running(&p("a")));
        assert_eq!(f.want([p("a")]), vec![p("a")]);
    }

    #[test]
    fn clear_drops_ready_photos_and_ignores_late_results() {
        let mut f: Prefetch<u32> = Prefetch::new(2);
        f.want([p("a"), p("b")]);
        f.finished(&p("a"), 1);
        f.clear();
        f.finished(&p("b"), 2);
        assert_eq!(f.ready_len(), 0);
    }

    #[test]
    fn duplicates_count_once() {
        let mut f: Prefetch<u32> = Prefetch::new(2);
        assert_eq!(f.want([p("a"), p("a"), p("b")]), vec![p("a"), p("b")]);
    }
}
