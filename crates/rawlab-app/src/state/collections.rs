//! Collections in the Library: which one the grid shows, how many photos each holds, the
//! names being typed, and mirroring the catalog's changes on the photo list.

use rawlab_core::catalog::{Collection, CollectionId, CollectionKind, SmartRules};
use rawlab_core::{CatalogPhoto, PhotoId};

use super::smart_rules::SmartDraft;

/// What the user asked for in the Collections panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionAction {
    /// Show this collection in the grid (`None`: every photo).
    Show(Option<CollectionId>),
    /// A new collection with this name, holding the selected photos when `with_selection`.
    Create {
        name: String,
        with_selection: bool,
    },
    Rename(CollectionId, String),
    /// Delete the collection (its photos stay in the catalog).
    Delete(CollectionId),
    /// Put the selected photos in the collection.
    AddSelected(CollectionId),
    /// Take the selected photos out of the collection.
    RemoveSelected(CollectionId),
    /// A new smart collection with these rules.
    CreateSmart {
        name: String,
        rules: SmartRules,
    },
    /// New rules for a smart collection.
    SetRules(CollectionId, SmartRules),
}

/// The names being typed in the Collections panel: a new collection, or a new name for one.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CollectionDraft {
    /// The name of the collection being created (`None`: not creating).
    pub creating: Option<String>,
    /// Put the selected photos in the new collection.
    pub with_selection: bool,
    /// The collection being renamed, with the name typed so far.
    pub renaming: Option<(CollectionId, String)>,
    /// The collection whose deletion waits for a yes.
    pub deleting: Option<CollectionId>,
    /// The smart collection editor, while open.
    pub smart: Option<SmartDraft>,
}

impl CollectionDraft {
    /// Start typing a new collection's name; it takes the selection when there is one.
    pub fn start_create(&mut self, selected: usize) {
        *self = Self::default();
        self.creating = Some(String::new());
        self.with_selection = selected > 0;
    }

    /// Start renaming `c`, beginning from its name.
    pub fn start_rename(&mut self, c: &Collection) {
        *self = Self::default();
        self.renaming = Some((c.id, c.name.clone()));
    }

    /// Open the smart collection editor: a new one, or the rules of `c`.
    pub fn start_smart(&mut self, c: Option<&Collection>) {
        *self = Self::default();
        self.smart = Some(match c {
            Some(Collection {
                id,
                name,
                kind: CollectionKind::Smart(rules),
            }) => SmartDraft::edit(*id, name, rules),
            _ => SmartDraft::new(),
        });
    }

    /// Ask before deleting `id`.
    pub fn start_delete(&mut self, id: CollectionId) {
        *self = Self::default();
        self.deleting = Some(id);
    }

    /// Drop a rename or delete of a collection not in `list` (deleted, or from another
    /// library), so it can never reach a collection the user did not pick.
    pub fn keep_known(&mut self, list: &[(Collection, usize)]) {
        let known = |id: CollectionId| list.iter().any(|(c, _)| c.id == id);
        if self.renaming.as_ref().is_some_and(|(id, _)| !known(*id)) {
            self.renaming = None;
        }
        if self.deleting.is_some_and(|id| !known(id)) {
            self.deleting = None;
        }
        if self
            .smart
            .as_ref()
            .and_then(|s| s.editing)
            .is_some_and(|id| !known(id))
        {
            self.smart = None;
        }
    }
}

/// How many of `photos` are in `c`.
fn count_in(c: &Collection, photos: &[CatalogPhoto]) -> usize {
    let test = c.member_test();
    photos.iter().filter(|p| test(p)).count()
}

/// Each collection with how many of `photos` are in it, in the catalog's order.
pub fn collection_counts(list: Vec<Collection>, photos: &[CatalogPhoto]) -> Vec<(Collection, usize)> {
    list.into_iter()
        .map(|c| {
            let n = count_in(&c, photos);
            (c, n)
        })
        .collect()
}

/// Count again the collections `which` picks (after a change that only they can feel).
pub fn recount(
    counts: &mut [(Collection, usize)],
    photos: &[CatalogPhoto],
    which: impl Fn(&Collection) -> bool,
) {
    for (c, n) in counts.iter_mut().filter(|(c, _)| which(c)) {
        *n = count_in(c, photos);
    }
}

/// Whether a collection's rules read marks or keywords (smart collections do).
pub fn is_smart(c: &Collection) -> bool {
    matches!(c.kind, CollectionKind::Smart(_))
}

/// Whether a collection's rules read saved edits.
pub fn checks_edits(c: &Collection) -> bool {
    matches!(&c.kind, CollectionKind::Smart(r) if r.checks_edits())
}

/// Put the photos `ids` in collection `id` (`member`), or take them out, as the catalog did.
pub fn set_membership(photos: &mut [CatalogPhoto], id: CollectionId, ids: &[PhotoId], member: bool) {
    for p in photos.iter_mut().filter(|p| ids.contains(&p.id)) {
        p.collections.retain(|&c| c != id);
        if member {
            p.collections.push(id);
            p.collections.sort();
        }
    }
}

/// The status line after a change to the collection named `name` that reached `n` photos.
pub fn collection_status(action: &CollectionAction, name: &str, n: usize) -> String {
    let photos = if n == 1 {
        "1 photo".to_string()
    } else {
        format!("{n} photos")
    };
    match action {
        CollectionAction::Show(_) => String::new(),
        CollectionAction::Create { .. } if n == 0 => format!("Created the collection \"{name}\"."),
        CollectionAction::Create { .. } => format!("Created the collection \"{name}\" with {photos}."),
        CollectionAction::Rename(..) => format!("Renamed the collection to \"{name}\"."),
        CollectionAction::Delete(_) => {
            format!("Deleted the collection \"{name}\"; its photos are still in the catalog.")
        }
        CollectionAction::AddSelected(_) => format!("Added {photos} to \"{name}\"."),
        CollectionAction::RemoveSelected(_) => format!("Removed {photos} from \"{name}\"."),
        CollectionAction::CreateSmart { .. } => {
            format!("Created the smart collection \"{name}\"; it holds {photos}.")
        }
        CollectionAction::SetRules(..) => format!("Changed the rules of \"{name}\"; it holds {photos}."),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rawlab_core::{ColorLabel, Flag};

    use super::*;

    fn photo(id: i64, collections: &[i64]) -> CatalogPhoto {
        CatalogPhoto {
            id: PhotoId(id),
            path: PathBuf::from(format!("/p/{id}.ARW")),
            file_name: format!("{id}.ARW"),
            camera: None,
            lens: None,
            captured: None,
            edited: false,
            has_thumbnail: false,
            rating: 0,
            flag: Flag::Unflagged,
            label: ColorLabel::None,
            keywords: Vec::new(),
            collections: collections.iter().map(|&c| CollectionId(c)).collect(),
            copy: None,
        }
    }

    fn collection(id: i64, name: &str) -> Collection {
        Collection::manual(CollectionId(id), name)
    }

    #[test]
    fn counts_and_membership_follow_the_photos() {
        let mut photos = [photo(1, &[1]), photo(2, &[1, 2]), photo(3, &[])];
        let list = vec![collection(2, "Alps"), collection(1, "Beach")];
        let counts = collection_counts(list.clone(), &photos);
        assert_eq!(counts, [(list[0].clone(), 1), (list[1].clone(), 2)]);
        set_membership(&mut photos, CollectionId(2), &[PhotoId(1), PhotoId(3)], true);
        assert_eq!(photos[0].collections, [CollectionId(1), CollectionId(2)]);
        set_membership(&mut photos, CollectionId(1), &[PhotoId(1), PhotoId(2)], false);
        let left: Vec<_> = photos.iter().map(|p| p.collections.clone()).collect();
        assert_eq!(
            left,
            [
                vec![CollectionId(2)],
                vec![CollectionId(2)],
                vec![CollectionId(2)]
            ]
        );
    }

    #[test]
    fn drafts_start_one_at_a_time() {
        let mut d = CollectionDraft::default();
        d.start_create(3);
        assert_eq!((d.creating.as_deref(), d.with_selection), (Some(""), true));
        d.start_rename(&collection(4, "Alps"));
        assert_eq!(d.creating, None);
        assert_eq!(d.renaming, Some((CollectionId(4), "Alps".into())));
        d.start_create(0);
        assert!(!d.with_selection && d.renaming.is_none());
        d.start_delete(CollectionId(4));
        assert_eq!((d.creating.as_ref(), d.deleting), (None, Some(CollectionId(4))));
    }

    #[test]
    fn drafts_for_unknown_collections_are_dropped() {
        let mut d = CollectionDraft::default();
        d.start_rename(&collection(4, "Alps"));
        d.keep_known(&[(collection(4, "Alps"), 0)]);
        assert!(d.renaming.is_some());
        d.keep_known(&[(collection(5, "Beach"), 0)]);
        assert_eq!(d.renaming, None);
        d.start_delete(CollectionId(4));
        d.keep_known(&[]);
        assert_eq!(d.deleting, None);
    }

    #[test]
    fn status_lines() {
        let id = CollectionId(1);
        let create = |with_selection| CollectionAction::Create {
            name: "x".into(),
            with_selection,
        };
        assert_eq!(
            collection_status(&create(false), "Alps", 0),
            "Created the collection \"Alps\"."
        );
        assert_eq!(
            collection_status(&create(true), "Alps", 2),
            "Created the collection \"Alps\" with 2 photos."
        );
        assert_eq!(
            collection_status(&CollectionAction::AddSelected(id), "Alps", 1),
            "Added 1 photo to \"Alps\"."
        );
        assert_eq!(
            collection_status(&CollectionAction::RemoveSelected(id), "Alps", 3),
            "Removed 3 photos from \"Alps\"."
        );
        let rules = SmartRules::default();
        assert_eq!(
            collection_status(
                &CollectionAction::CreateSmart {
                    name: "x".into(),
                    rules: rules.clone()
                },
                "Picks",
                1
            ),
            "Created the smart collection \"Picks\"; it holds 1 photo."
        );
        assert_eq!(
            collection_status(&CollectionAction::SetRules(id, rules), "Picks", 0),
            "Changed the rules of \"Picks\"; it holds 0 photos."
        );
        assert_eq!(
            collection_status(&CollectionAction::Delete(id), "Alps", 0),
            "Deleted the collection \"Alps\"; its photos are still in the catalog."
        );
    }

    #[test]
    fn smart_collections_count_the_photos_their_rules_match() {
        use rawlab_core::catalog::Rule;
        let photos = [photo(1, &[]), photo(2, &[])];
        let edited = SmartRules {
            rules: vec![Rule::Edited { edited: false }],
            ..SmartRules::default()
        };
        let smart = Collection {
            id: CollectionId(5),
            name: "Untouched".into(),
            kind: CollectionKind::Smart(edited.clone()),
        };
        let unreadable = Collection {
            kind: CollectionKind::Unreadable,
            ..collection(6, "Future")
        };
        let counts = collection_counts(vec![smart.clone(), unreadable], &photos);
        assert_eq!((counts[0].1, counts[1].1), (2, 0));
        let mut d = CollectionDraft::default();
        d.start_smart(Some(&smart));
        assert_eq!(d.smart.as_ref().unwrap().editing, Some(CollectionId(5)));
        d.keep_known(&[]);
        assert_eq!(d.smart, None, "rules of a collection no longer listed");
        d.start_smart(None);
        assert_eq!(d.smart.as_ref().unwrap().editing, None);
    }
}
