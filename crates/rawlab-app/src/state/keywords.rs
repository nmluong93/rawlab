//! Keywords in the Library: adding and removing them on the selected photos (mirroring what
//! the catalog stored), the keyword list for the filter, and the status line.

use rawlab_core::catalog::keyword_key;
use rawlab_core::{CatalogPhoto, PhotoId};

/// A change to the keywords of some photos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeywordEdit {
    /// Add these keywords (already parsed with `rawlab_core::catalog::parse_keywords`).
    Add(Vec<String>),
    /// Take this keyword off.
    Remove(String),
}

impl KeywordEdit {
    /// Apply to one photo as the catalog does: names match ignoring case, a keyword already
    /// known (`known`, every keyword in the catalog) keeps its spelling, and the list stays
    /// sorted ignoring case.
    pub fn apply(&self, photo: &mut CatalogPhoto, known: &[(String, usize)]) {
        let same = |a: &str, b: &str| keyword_key(a) == keyword_key(b);
        match self {
            KeywordEdit::Add(names) => {
                for name in names {
                    if photo.keywords.iter().any(|k| same(k, name)) {
                        continue;
                    }
                    let spelled = known.iter().find(|(k, _)| same(k, name)).map_or(name, |(k, _)| k);
                    photo.keywords.push(spelled.clone());
                }
                photo.keywords.sort_by_key(|k| keyword_key(k));
            }
            KeywordEdit::Remove(name) => photo.keywords.retain(|k| !same(k, name)),
        }
    }

    /// The status line after the edit reached `n` photos.
    pub fn status(&self, n: usize) -> String {
        let photos = if n == 1 {
            "1 photo".to_string()
        } else {
            format!("{n} photos")
        };
        match self {
            KeywordEdit::Add(names) if names.len() == 1 => {
                format!("Added the keyword \"{}\" to {photos}.", names[0])
            }
            KeywordEdit::Add(names) => format!("Added {} keywords to {photos}.", names.len()),
            KeywordEdit::Remove(name) => format!("Removed the keyword \"{name}\" from {photos}."),
        }
    }
}

/// The keywords being typed in the info panel, kept for one active photo: text half typed
/// for one photo is dropped when another becomes active, so Enter cannot add it there.
#[derive(Debug, Default)]
pub struct KeywordInput {
    text: String,
    photo: Option<PhotoId>,
}

impl KeywordInput {
    /// The text to edit while `photo` is active (cleared if the active photo changed).
    pub fn for_photo(&mut self, photo: Option<PhotoId>) -> &mut String {
        if self.photo != photo {
            self.photo = photo;
            self.text.clear();
        }
        &mut self.text
    }
}

/// Every keyword the photos carry, with how many carry it, sorted by name ignoring case.
/// Spellings that differ only in case count as one, under the first spelling met.
pub fn keyword_counts(photos: &[CatalogPhoto]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for k in photos.iter().flat_map(|p| &p.keywords) {
        let key = keyword_key(k);
        match index.get(&key) {
            Some(&i) => counts[i].1 += 1,
            None => {
                index.insert(key, counts.len());
                counts.push((k.clone(), 1));
            }
        }
    }
    counts.sort_by_key(|(k, _)| keyword_key(k));
    counts
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rawlab_core::{ColorLabel, Flag};

    use super::*;

    fn photo(keywords: &[&str]) -> CatalogPhoto {
        CatalogPhoto {
            id: PhotoId(1),
            path: PathBuf::from("/p/a.ARW"),
            file_name: "a.ARW".into(),
            camera: None,
            lens: None,
            captured: None,
            edited: false,
            has_thumbnail: false,
            rating: 0,
            flag: Flag::Unflagged,
            label: ColorLabel::None,
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            collections: Vec::new(),
            copy: None,
        }
    }

    #[test]
    fn adding_keeps_known_spellings_skips_repeats_and_sorts() {
        let mut p = photo(&["sunset"]);
        let known = vec![("Beach".to_string(), 3)];
        KeywordEdit::Add(vec!["beach".into(), "SUNSET".into(), "Alps".into()]).apply(&mut p, &known);
        assert_eq!(p.keywords, ["Alps", "Beach", "sunset"]);
        KeywordEdit::Remove("BEACH".into()).apply(&mut p, &known);
        assert_eq!(p.keywords, ["Alps", "sunset"]);
    }

    #[test]
    fn counts_merge_case_and_sort() {
        let photos = [photo(&["Beach", "zoo"]), photo(&["beach"]), photo(&["Alps"])];
        assert_eq!(
            keyword_counts(&photos),
            [
                ("Alps".to_string(), 1),
                ("Beach".to_string(), 2),
                ("zoo".to_string(), 1)
            ]
        );
    }

    #[test]
    fn status_lines() {
        assert_eq!(
            KeywordEdit::Add(vec!["Beach".into()]).status(1),
            "Added the keyword \"Beach\" to 1 photo."
        );
        assert_eq!(
            KeywordEdit::Add(vec!["a".into(), "b".into()]).status(3),
            "Added 2 keywords to 3 photos."
        );
        assert_eq!(
            KeywordEdit::Remove("Beach".into()).status(2),
            "Removed the keyword \"Beach\" from 2 photos."
        );
    }

    #[test]
    fn typed_text_stays_with_its_photo() {
        let mut input = KeywordInput::default();
        input.for_photo(Some(PhotoId(1))).push_str("Bea");
        assert_eq!(input.for_photo(Some(PhotoId(1))), "Bea");
        assert_eq!(
            input.for_photo(Some(PhotoId(2))),
            "",
            "another photo starts empty"
        );
        input.for_photo(Some(PhotoId(2))).push_str("xy");
        assert_eq!(input.for_photo(None), "");
    }
}
