//! Import Lightroom catalog: the status line that says what came over and what did not.

use rawlab_core::lightroom::CatalogImport;

/// Left-out settings named before "and N more".
const LISTED_SETTINGS: usize = 4;

/// The status line after a Lightroom catalog import.
pub fn catalog_import_status(r: &CatalogImport) -> String {
    let photos = |n: usize| {
        if n == 1 {
            "1 photo".to_string()
        } else {
            format!("{n} photos")
        }
    };
    let mut parts = vec![match (r.added, r.edited) {
        (0, _) => "No photos were added from the Lightroom catalog.".to_string(),
        (n, 0) => format!("Added {} from the Lightroom catalog.", photos(n)),
        (n, e) => format!("Added {} from the Lightroom catalog, {e} with edits.", photos(n)),
    }];
    if r.stopped {
        parts.push("The import stopped because the library was closed.".into());
    }
    if r.already > 0 {
        parts.push(format!(
            "{} already in the library kept their rawlab edits.",
            photos(r.already)
        ));
    }
    let mut skipped = Vec::new();
    if r.virtual_copies > 0 {
        skipped.push(format!("{} virtual copies", r.virtual_copies));
    }
    if r.not_raw > 0 {
        skipped.push(match r.not_raw {
            1 => "1 file that is not RAW".to_string(),
            n => format!("{n} files that are not RAW"),
        });
    }
    if !skipped.is_empty() {
        parts.push(format!("Skipped {}.", skipped.join(" and ")));
    }
    if let Some(first) = r.missing.first() {
        parts.push(format!(
            "{} not found, such as {}.",
            match r.missing.len() {
                1 => "1 original was".to_string(),
                n => format!("{n} originals were"),
            },
            first.display()
        ));
    }
    if r.unreadable_settings > 0 {
        parts.push(format!(
            "The edits of {} could not be read.",
            photos(r.unreadable_settings)
        ));
    }
    if !r.unmapped.is_empty() {
        let mut keys: Vec<(&String, &usize)> = r.unmapped.iter().collect();
        // Most used first; ties by name.
        keys.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let named: Vec<String> = keys
            .iter()
            .take(LISTED_SETTINGS)
            .map(|(k, n)| format!("{k} ({})", photos(**n)))
            .collect();
        let more = keys.len().saturating_sub(LISTED_SETTINGS);
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        parts.push(format!(
            "Settings rawlab does not have were left out: {}{more}.",
            named.join(", ")
        ));
    }
    if let Some((file, reason)) = r.failed.first() {
        let name = file.file_name().map_or_else(
            || file.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let others = match r.failed.len() - 1 {
            0 => String::new(),
            1 => " (and 1 other file)".to_string(),
            n => format!(" (and {n} other files)"),
        };
        parts.push(format!("Could not import {name}{others}: {reason}."));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_clean_import_says_what_was_added() {
        let r = CatalogImport {
            added: 12,
            edited: 9,
            ..Default::default()
        };
        assert_eq!(
            catalog_import_status(&r),
            "Added 12 photos from the Lightroom catalog, 9 with edits."
        );
        let none = CatalogImport::default();
        assert_eq!(
            catalog_import_status(&none),
            "No photos were added from the Lightroom catalog."
        );
    }

    #[test]
    fn everything_left_out_is_reported() {
        let r = CatalogImport {
            added: 1,
            already: 2,
            virtual_copies: 3,
            not_raw: 1,
            missing: vec![PathBuf::from("/Volumes/Old/A.ARW"), PathBuf::from("/b")],
            unreadable_settings: 1,
            failed: vec![(PathBuf::from("/x/bad.ARW"), "broken".into())],
            unmapped: [
                ("Look", 5),
                ("ConvertToGrayscale", 7),
                ("A", 1),
                ("B", 1),
                ("C", 1),
            ]
            .into_iter()
            .map(|(k, n)| (k.to_string(), n))
            .collect(),
            stopped: true,
            ..Default::default()
        };
        assert_eq!(
            catalog_import_status(&r),
            "Added 1 photo from the Lightroom catalog. \
             The import stopped because the library was closed. \
             2 photos already in the library kept their rawlab edits. \
             Skipped 3 virtual copies and 1 file that is not RAW. \
             2 originals were not found, such as /Volumes/Old/A.ARW. \
             The edits of 1 photo could not be read. \
             Settings rawlab does not have were left out: ConvertToGrayscale (7 photos), \
             Look (5 photos), A (1 photo), B (1 photo) and 1 more. \
             Could not import bad.ARW: broken."
        );
    }
}
