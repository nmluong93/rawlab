//! The Library loupe: one photo large, for culling. Which photo it should open, and where
//! the selection moves after a rating or flag when auto-advance is on.

use rawlab_core::PhotoId;

use super::LibraryState;

/// The loupe's state. The photo it shows is the Library selection, opened like a Develop photo
/// (so edits show, it can zoom to 1:1, and its neighbours are decoded ahead).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Loupe {
    /// The loupe is shown instead of the grid.
    pub open: bool,
    /// Move to the next photo after each rating or flag.
    pub auto_advance: bool,
    /// The photo last asked to open, so a failed open is not retried every frame.
    requested: Option<PhotoId>,
}

impl Loupe {
    /// The photo to open now: the selection, when it is not the open photo, not the one
    /// opening, and was not asked for already. Records the request.
    pub fn photo_to_open(
        &mut self,
        selected: Option<PhotoId>,
        open: Option<PhotoId>,
        opening: Option<PhotoId>,
    ) -> Option<PhotoId> {
        let want =
            selected.filter(|&id| Some(id) != open && Some(id) != opening && Some(id) != self.requested)?;
        self.requested = Some(want);
        Some(want)
    }

    /// Whether a photo that finished opening was asked for by the loupe (and the loupe is
    /// still up), so it stays in the Library instead of switching to Develop.
    pub fn wants(&self, id: Option<PhotoId>) -> bool {
        self.open && id.is_some() && id == self.requested
    }

    /// Forget the last request, so the next frame asks again (after the photo was closed or
    /// another one opened for Develop).
    pub fn forget_request(&mut self) {
        self.requested = None;
    }
}

/// Where the selection goes after marking `current`: the next photo in the Library order, or
/// `None` at the end. Decided before the mark is stored, because a filter can hide the photo
/// once it is marked.
pub fn advance_target(library: &LibraryState, current: Option<PhotoId>) -> Option<PhotoId> {
    let current = current?;
    library.neighbor(Some(current), 1).filter(|&next| next != current)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rawlab_core::{CatalogPhoto, Flag};

    use super::*;

    fn photos(n: i64) -> Vec<CatalogPhoto> {
        (1..=n)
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
                label: rawlab_core::ColorLabel::None,
                keywords: Vec::new(),
                collections: Vec::new(),
                copy: None,
            })
            .collect()
    }

    #[test]
    fn the_loupe_opens_the_selection_once() {
        let mut l = Loupe {
            open: true,
            ..Default::default()
        };
        let (a, b) = (PhotoId(1), PhotoId(2));
        assert_eq!(l.photo_to_open(Some(a), None, None), Some(a));
        // Asked already (still decoding, or it failed): not again.
        assert_eq!(l.photo_to_open(Some(a), None, None), None);
        assert!(l.wants(Some(a)));
        assert!(!l.wants(Some(b)));
        // Already open, or opening for Develop: nothing to do.
        assert_eq!(l.photo_to_open(Some(b), Some(b), None), None);
        assert_eq!(l.photo_to_open(Some(b), None, Some(b)), None);
        assert_eq!(l.photo_to_open(Some(b), Some(a), None), Some(b));
        assert_eq!(l.photo_to_open(None, Some(a), None), None);
        l.forget_request();
        assert_eq!(l.photo_to_open(Some(a), None, None), Some(a));
        // A closed loupe wants nothing.
        l.open = false;
        assert!(!l.wants(Some(a)));
    }

    #[test]
    fn advancing_moves_to_the_next_photo_and_stops_at_the_end() {
        let mut lib = LibraryState::default();
        lib.set_photos(photos(3), |_| true);
        let ids: Vec<PhotoId> = lib.photos().iter().map(|p| p.id).collect();
        assert_eq!(advance_target(&lib, Some(ids[0])), Some(ids[1]));
        assert_eq!(advance_target(&lib, Some(ids[1])), Some(ids[2]));
        assert_eq!(advance_target(&lib, Some(ids[2])), None);
        assert_eq!(advance_target(&lib, None), None);
    }
}
