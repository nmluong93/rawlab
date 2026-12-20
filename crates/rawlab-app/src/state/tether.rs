//! Tethered capture through a watched folder: the camera's own tethering app (Sony Imaging
//! Edge Remote, for example) saves each shot into a folder, and every new RAW file that has
//! finished arriving is imported and opened.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How often the folder is looked at.
pub const TETHER_POLL: Duration = Duration::from_secs(1);

/// A watched folder and what is known about its files.
#[derive(Debug, Clone)]
pub struct TetherWatch {
    folder: PathBuf,
    /// Files already handled, or there before the watch started.
    known: HashSet<PathBuf>,
    /// New files and the size they had at the last look.
    arriving: HashMap<PathBuf, u64>,
}

impl TetherWatch {
    /// Watch `folder`, which holds `existing` files now; those are left alone.
    pub fn start(folder: PathBuf, existing: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            folder,
            known: existing.into_iter().collect(),
            arriving: HashMap::new(),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Take a look at the folder's RAW files and their sizes. Returns the new files that are
    /// complete: seen at the same non-zero size twice in a row, so a file the camera app is
    /// still writing is not imported half done. Oldest name first.
    pub fn poll(&mut self, listing: impl IntoIterator<Item = (PathBuf, u64)>) -> Vec<PathBuf> {
        let mut ready = Vec::new();
        let mut still = HashMap::new();
        for (path, size) in listing {
            if self.known.contains(&path) {
                continue;
            }
            if size > 0 && self.arriving.get(&path) == Some(&size) {
                ready.push(path);
            } else {
                still.insert(path, size);
            }
        }
        // A file that vanished while arriving is forgotten.
        self.arriving = still;
        ready.sort();
        self.known.extend(ready.iter().cloned());
        ready
    }

    /// The status line while tethered.
    pub fn status(&self) -> String {
        format!(
            "Tethered: new photos in {} are added and opened as they arrive.",
            self.folder.display()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str) -> PathBuf {
        PathBuf::from("/shots").join(name)
    }

    #[test]
    fn a_new_file_is_taken_once_it_stops_growing() {
        let mut w = TetherWatch::start("/shots".into(), [p("old.ARW")]);
        // The camera app starts writing.
        assert!(w.poll([(p("old.ARW"), 10), (p("new.ARW"), 100)]).is_empty());
        assert!(w.poll([(p("old.ARW"), 10), (p("new.ARW"), 900)]).is_empty());
        // Same size twice: done.
        assert_eq!(
            w.poll([(p("old.ARW"), 10), (p("new.ARW"), 900)]),
            vec![p("new.ARW")]
        );
        // Never twice.
        assert!(w.poll([(p("new.ARW"), 900)]).is_empty());
    }

    #[test]
    fn empty_and_vanished_files_are_not_taken() {
        let mut w = TetherWatch::start("/shots".into(), []);
        assert!(w.poll([(p("a.ARW"), 0)]).is_empty());
        assert!(w.poll([(p("a.ARW"), 0)]).is_empty());
        assert!(w.poll([(p("b.ARW"), 5)]).is_empty());
        // b went away (renamed by the camera app), then came back with another size.
        assert!(w.poll([]).is_empty());
        assert!(w.poll([(p("b.ARW"), 5)]).is_empty());
        assert_eq!(w.poll([(p("b.ARW"), 5)]), vec![p("b.ARW")]);
    }

    #[test]
    fn several_shots_come_in_name_order() {
        let mut w = TetherWatch::start("/shots".into(), []);
        let listing = [(p("DSC2.ARW"), 7), (p("DSC1.ARW"), 7)];
        w.poll(listing.clone());
        assert_eq!(w.poll(listing), vec![p("DSC1.ARW"), p("DSC2.ARW")]);
        assert!(w.status().contains("/shots"));
    }
}
