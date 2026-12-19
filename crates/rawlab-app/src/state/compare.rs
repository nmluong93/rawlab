//! The Library compare view: two photos side by side, the select (kept) on the left and the
//! candidate on the right. Which two photos it shows and how the keys change them.

use rawlab_core::PhotoId;

use super::LibraryState;

/// Long side, in pixels, of the developed render each compare pane shows. Fit to half a
/// window this is sharp on a Retina screen, and one render is about 11 MB of texture.
pub const COMPARE_RENDER_SIDE: u32 = 2048;

/// Compare renders kept at once: the pair on screen and the last two candidates, so stepping
/// back is instant without holding many large textures.
pub const COMPARE_CACHE_CAPACITY: usize = 4;

/// The compare view's state. The active pane (the one marks apply to) is the Library
/// selection, so rating keys and the info panel work as in the grid.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Compare {
    /// The compare view is shown instead of the grid.
    pub open: bool,
    /// The photo being kept, on the left.
    pub select: Option<PhotoId>,
    /// The photo it is compared with, on the right.
    pub candidate: Option<PhotoId>,
}

impl Compare {
    /// Open on the selection: its first two photos when two or more are selected (the
    /// active one as the select), otherwise the active photo and the one after it (or before
    /// it, at the end). The candidate becomes active. Returns false, leaving the view closed,
    /// when there are not two photos to compare.
    pub fn start(&mut self, library: &mut LibraryState) -> bool {
        let Some(select) = library.selected() else {
            return false;
        };
        let other = library.selection().iter().copied().find(|&id| id != select);
        let candidate = other.or_else(|| {
            [1, -1]
                .into_iter()
                .filter_map(|step| library.neighbor(Some(select), step))
                .find(|&id| id != select)
        });
        let Some(candidate) = candidate else {
            return false;
        };
        *self = Compare {
            open: true,
            select: Some(select),
            candidate: Some(candidate),
        };
        library.select(Some(candidate));
        true
    }

    /// Left / Right: the previous or next photo becomes the candidate (the select is
    /// skipped) and active. Stays put at the ends.
    pub fn step_candidate(&mut self, library: &mut LibraryState, step: isize) {
        let mut next = library.neighbor(self.candidate, step);
        if next.is_some() && next == self.select {
            next = library.neighbor(next, step);
        }
        if let Some(id) = next.filter(|&id| Some(id) != self.select && Some(id) != self.candidate) {
            self.candidate = Some(id);
            library.select(Some(id));
        }
    }

    /// Up: the select and the candidate change places. The active photo stays active.
    pub fn swap(&mut self) {
        std::mem::swap(&mut self.select, &mut self.candidate);
    }

    /// Down: the candidate is kept instead (it becomes the select), and the next photo after
    /// it becomes the candidate.
    pub fn promote(&mut self, library: &mut LibraryState) {
        let Some(kept) = self.candidate else { return };
        self.select = Some(kept);
        self.candidate = [1, -1]
            .into_iter()
            .filter_map(|step| library.neighbor(Some(kept), step))
            .find(|&id| id != kept);
        library.select(self.candidate);
    }

    /// Keep the pair in step with the selection: a photo selected some other way (the
    /// filmstrip, auto-advance after a mark) that is neither of the two becomes the candidate.
    pub fn follow(&mut self, selected: Option<PhotoId>) {
        if let Some(id) = selected
            && Some(id) != self.select
            && Some(id) != self.candidate
        {
            self.candidate = Some(id);
        }
    }

    /// The photos on screen, select first.
    pub fn pair(&self) -> Vec<PhotoId> {
        self.select.into_iter().chain(self.candidate).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rawlab_core::{CatalogPhoto, ColorLabel, Flag};

    use super::*;

    fn library(n: i64) -> LibraryState {
        let photos = (1..=n)
            .map(|i| CatalogPhoto {
                id: PhotoId(i),
                path: PathBuf::from(format!("/p/{i}.arw")),
                file_name: format!("{i}.arw"),
                camera: None,
                lens: None,
                captured: None,
                edited: false,
                has_thumbnail: false,
                rating: 0,
                flag: Flag::Unflagged,
                label: ColorLabel::None,
                keywords: Vec::new(),
                collections: Vec::new(),
                copy: None,
            })
            .collect();
        let mut l = LibraryState::default();
        l.set_photos(photos, |_| true);
        l
    }

    fn ids(c: &Compare) -> (Option<i64>, Option<i64>) {
        (c.select.map(|p| p.0), c.candidate.map(|p| p.0))
    }

    #[test]
    fn compare_starts_on_the_active_photo_and_the_next_one() {
        let mut l = library(3);
        l.select(Some(PhotoId(2)));
        let mut c = Compare::default();
        assert!(c.start(&mut l));
        assert!(c.open);
        assert_eq!(ids(&c), (Some(2), Some(3)));
        assert_eq!(l.selected(), Some(PhotoId(3)), "the candidate is active");
        // At the end the candidate is the photo before.
        l.select(Some(PhotoId(3)));
        assert!(c.start(&mut l));
        assert_eq!(ids(&c), (Some(3), Some(2)));
    }

    #[test]
    fn compare_starts_on_two_selected_photos() {
        let mut l = library(5);
        l.select(Some(PhotoId(4)));
        l.toggle(PhotoId(1));
        // Cmd+click made 1 active; 4 was picked first.
        let mut c = Compare::default();
        assert!(c.start(&mut l));
        assert_eq!(ids(&c), (Some(1), Some(4)));
    }

    #[test]
    fn compare_needs_two_photos() {
        let mut c = Compare::default();
        let mut l = library(1);
        l.select(Some(PhotoId(1)));
        assert!(!c.start(&mut l));
        assert!(!c.open);
        let mut l = library(3);
        assert!(!c.start(&mut l), "nothing selected");
    }

    #[test]
    fn stepping_the_candidate_skips_the_select_and_stops_at_the_ends() {
        let mut l = library(4);
        l.select(Some(PhotoId(2)));
        let mut c = Compare::default();
        c.start(&mut l);
        assert_eq!(ids(&c), (Some(2), Some(3)));
        c.step_candidate(&mut l, -1);
        assert_eq!(ids(&c), (Some(2), Some(1)), "2 is the select, so it is skipped");
        assert_eq!(l.selected(), Some(PhotoId(1)));
        c.step_candidate(&mut l, -1);
        assert_eq!(ids(&c), (Some(2), Some(1)));
        c.step_candidate(&mut l, 1);
        c.step_candidate(&mut l, 1);
        c.step_candidate(&mut l, 1);
        assert_eq!(ids(&c), (Some(2), Some(4)));
    }

    #[test]
    fn swap_and_promote_change_the_pair() {
        let mut l = library(4);
        l.select(Some(PhotoId(1)));
        let mut c = Compare::default();
        c.start(&mut l);
        c.swap();
        assert_eq!(ids(&c), (Some(2), Some(1)));
        c.swap();
        c.promote(&mut l);
        assert_eq!(ids(&c), (Some(2), Some(3)));
        assert_eq!(l.selected(), Some(PhotoId(3)));
        assert_eq!(c.pair(), vec![PhotoId(2), PhotoId(3)]);
    }

    #[test]
    fn a_photo_selected_elsewhere_becomes_the_candidate() {
        let mut l = library(5);
        l.select(Some(PhotoId(1)));
        let mut c = Compare::default();
        c.start(&mut l);
        c.follow(Some(PhotoId(1)));
        assert_eq!(ids(&c), (Some(1), Some(2)), "the select stays");
        c.follow(Some(PhotoId(5)));
        assert_eq!(ids(&c), (Some(1), Some(5)));
        c.follow(None);
        assert_eq!(ids(&c), (Some(1), Some(5)));
    }
}
