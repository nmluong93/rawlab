//! Culling: the marks a key sets (stars, pick, reject) and the Library filter that hides
//! photos by those marks, by edits or by file name.

use rawlab_core::{CatalogPhoto, Flag, MAX_RATING};

/// A mark set from the keyboard or a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Rating(u8),
    Flag(Flag),
}

impl Mark {
    /// The mark a typed character sets: `0`-`5` stars, `P` pick, `X` reject, `U` unflag.
    pub fn for_char(c: char) -> Option<Mark> {
        match c.to_ascii_lowercase() {
            'p' => Some(Mark::Flag(Flag::Pick)),
            'x' => Some(Mark::Flag(Flag::Reject)),
            'u' => Some(Mark::Flag(Flag::Unflagged)),
            d => d
                .to_digit(10)
                .map(|n| n as u8)
                .filter(|&n| n <= MAX_RATING)
                .map(Mark::Rating),
        }
    }

    /// Clicking star `clicked` on a photo rated `current`: sets it, or clears the rating when
    /// it is the rating already set.
    pub fn rating_click(current: u8, clicked: u8) -> Mark {
        Mark::Rating(if clicked == current { 0 } else { clicked })
    }

    /// Clicking a flag button: sets the flag, or unflags when it is the flag already set.
    pub fn flag_click(current: Flag, clicked: Flag) -> Mark {
        Mark::Flag(if clicked == current {
            Flag::Unflagged
        } else {
            clicked
        })
    }

    /// Set this mark on a photo.
    pub fn apply(self, photo: &mut CatalogPhoto) {
        match self {
            Mark::Rating(r) => photo.rating = r.min(MAX_RATING),
            Mark::Flag(f) => photo.flag = f,
        }
    }

    /// Status line after marking `n` photos.
    pub fn status(self, n: usize) -> String {
        let what = match self {
            Mark::Rating(0) => "Cleared the rating of".to_string(),
            Mark::Rating(r) => format!("Rated {r} star{}:", if r == 1 { "" } else { "s" }),
            Mark::Flag(Flag::Pick) => "Picked".into(),
            Mark::Flag(Flag::Reject) => "Rejected".into(),
            Mark::Flag(Flag::Unflagged) => "Unflagged".into(),
        };
        format!("{what} {n} photo{}", if n == 1 { "" } else { "s" })
    }
}

/// Which flags the Library shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlagFilter {
    #[default]
    All,
    Picked,
    Unflagged,
    Rejected,
    /// Everything except rejects.
    NotRejected,
}

impl FlagFilter {
    pub const ALL: [FlagFilter; 5] = [
        FlagFilter::All,
        FlagFilter::Picked,
        FlagFilter::NotRejected,
        FlagFilter::Unflagged,
        FlagFilter::Rejected,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FlagFilter::All => "Any flag",
            FlagFilter::Picked => "Picks",
            FlagFilter::Unflagged => "Unflagged",
            FlagFilter::Rejected => "Rejects",
            FlagFilter::NotRejected => "Not rejected",
        }
    }

    fn matches(self, flag: Flag) -> bool {
        match self {
            FlagFilter::All => true,
            FlagFilter::Picked => flag == Flag::Pick,
            FlagFilter::Unflagged => flag == Flag::Unflagged,
            FlagFilter::Rejected => flag == Flag::Reject,
            FlagFilter::NotRejected => flag != Flag::Reject,
        }
    }
}

/// What the Library grid shows. The default shows every photo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryFilter {
    /// Show photos with at least this many stars (0: any).
    pub min_rating: u8,
    pub flag: FlagFilter,
    pub edited_only: bool,
    /// Part of the file name, any case.
    pub text: String,
}

impl LibraryFilter {
    pub fn matches(&self, photo: &CatalogPhoto) -> bool {
        let text = self.text.trim();
        photo.rating >= self.min_rating
            && self.flag.matches(photo.flag)
            && (!self.edited_only || photo.edited)
            && (text.is_empty() || photo.file_name.to_lowercase().contains(&text.to_lowercase()))
    }

    /// True when the filter hides anything.
    pub fn is_active(&self) -> bool {
        self.min_rating > 0
            || self.flag != FlagFilter::All
            || self.edited_only
            || !self.text.trim().is_empty()
    }
}

/// Stars as text for the grid and info panel: `★★★☆☆`, empty for no rating.
pub fn stars(rating: u8) -> String {
    if rating == 0 {
        return String::new();
    }
    let r = rating.min(MAX_RATING) as usize;
    "★".repeat(r) + &"☆".repeat(MAX_RATING as usize - r)
}

/// Text for the status bar: the count shown, and the total when a filter hides some.
pub fn count_label(shown: usize, total: usize) -> String {
    if shown == total {
        format!(
            "{total} photo{} in the catalog",
            if total == 1 { "" } else { "s" }
        )
    } else {
        format!("{shown} of {total} photos shown (filtered)")
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rawlab_core::PhotoId;

    use super::*;

    fn photo(name: &str, rating: u8, flag: Flag, edited: bool) -> CatalogPhoto {
        CatalogPhoto {
            id: PhotoId(1),
            path: PathBuf::from(format!("/p/{name}")),
            file_name: name.into(),
            camera: None,
            lens: None,
            captured: None,
            edited,
            has_thumbnail: false,
            rating,
            flag,
        }
    }

    #[test]
    fn keys_map_to_marks() {
        assert_eq!(Mark::for_char('0'), Some(Mark::Rating(0)));
        assert_eq!(Mark::for_char('5'), Some(Mark::Rating(5)));
        assert_eq!(Mark::for_char('6'), None);
        assert_eq!(Mark::for_char('P'), Some(Mark::Flag(Flag::Pick)));
        assert_eq!(Mark::for_char('x'), Some(Mark::Flag(Flag::Reject)));
        assert_eq!(Mark::for_char('u'), Some(Mark::Flag(Flag::Unflagged)));
        assert_eq!(Mark::for_char('g'), None);
    }

    #[test]
    fn clicking_the_mark_already_set_clears_it() {
        assert_eq!(Mark::rating_click(0, 3), Mark::Rating(3));
        assert_eq!(Mark::rating_click(3, 3), Mark::Rating(0));
        assert_eq!(Mark::rating_click(3, 5), Mark::Rating(5));
        assert_eq!(
            Mark::flag_click(Flag::Unflagged, Flag::Pick),
            Mark::Flag(Flag::Pick)
        );
        assert_eq!(
            Mark::flag_click(Flag::Pick, Flag::Pick),
            Mark::Flag(Flag::Unflagged)
        );
        assert_eq!(
            Mark::flag_click(Flag::Pick, Flag::Reject),
            Mark::Flag(Flag::Reject)
        );
    }

    #[test]
    fn marks_change_only_their_own_field() {
        let mut p = photo("a.arw", 2, Flag::Pick, false);
        Mark::Rating(4).apply(&mut p);
        assert_eq!((p.rating, p.flag), (4, Flag::Pick));
        Mark::Flag(Flag::Reject).apply(&mut p);
        assert_eq!((p.rating, p.flag), (4, Flag::Reject));
    }

    #[test]
    fn mark_status_reads_naturally() {
        assert_eq!(Mark::Rating(1).status(1), "Rated 1 star: 1 photo");
        assert_eq!(Mark::Rating(3).status(2), "Rated 3 stars: 2 photos");
        assert_eq!(Mark::Rating(0).status(1), "Cleared the rating of 1 photo");
        assert_eq!(Mark::Flag(Flag::Reject).status(3), "Rejected 3 photos");
    }

    #[test]
    fn default_filter_shows_everything() {
        let f = LibraryFilter::default();
        assert!(!f.is_active());
        assert!(f.matches(&photo("a.arw", 0, Flag::Reject, false)));
    }

    #[test]
    fn filter_by_rating_flag_edits_and_name() {
        let f = LibraryFilter {
            min_rating: 3,
            ..LibraryFilter::default()
        };
        assert!(f.is_active());
        assert!(f.matches(&photo("a.arw", 3, Flag::Unflagged, false)));
        assert!(!f.matches(&photo("a.arw", 2, Flag::Unflagged, false)));

        let f = LibraryFilter {
            flag: FlagFilter::NotRejected,
            ..LibraryFilter::default()
        };
        assert!(f.matches(&photo("a.arw", 0, Flag::Pick, false)));
        assert!(!f.matches(&photo("a.arw", 0, Flag::Reject, false)));

        let f = LibraryFilter {
            edited_only: true,
            ..LibraryFilter::default()
        };
        assert!(!f.matches(&photo("a.arw", 0, Flag::Unflagged, false)));
        assert!(f.matches(&photo("a.arw", 0, Flag::Unflagged, true)));

        let f = LibraryFilter {
            text: " dsc01 ".into(),
            ..LibraryFilter::default()
        };
        assert!(f.is_active());
        assert!(f.matches(&photo("DSC01234.ARW", 0, Flag::Unflagged, false)));
        assert!(!f.matches(&photo("DSC09999.ARW", 0, Flag::Unflagged, false)));
    }

    #[test]
    fn blank_search_text_is_not_a_filter() {
        let f = LibraryFilter {
            text: "   ".into(),
            ..LibraryFilter::default()
        };
        assert!(!f.is_active());
    }

    #[test]
    fn every_flag_filter_has_a_label_and_matches_its_flags() {
        for f in FlagFilter::ALL {
            assert!(!f.label().is_empty());
        }
        assert!(FlagFilter::Picked.matches(Flag::Pick));
        assert!(!FlagFilter::Picked.matches(Flag::Unflagged));
        assert!(FlagFilter::Rejected.matches(Flag::Reject));
        assert!(FlagFilter::Unflagged.matches(Flag::Unflagged));
    }

    #[test]
    fn stars_and_counts() {
        assert_eq!(stars(0), "");
        assert_eq!(stars(3), "★★★☆☆");
        assert_eq!(stars(9), "★★★★★");
        assert_eq!(count_label(1, 1), "1 photo in the catalog");
        assert_eq!(count_label(4, 4), "4 photos in the catalog");
        assert_eq!(count_label(2, 4), "2 of 4 photos shown (filtered)");
    }
}
