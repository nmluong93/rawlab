//! Keywords: words a photographer tags photos with to find them again. A keyword is stored
//! once by name (case does not matter: "Beach" and "beach" are one keyword, compared through
//! [`keyword_key`]) and linked to the photos that carry it; one no photo carries any more is
//! deleted (a trigger in the schema, and [`Catalog::add_keywords`] for one never linked).

use rusqlite::params;

use super::{Catalog, CatalogError, PhotoId};

/// Longest keyword kept, in characters.
pub const MAX_KEYWORD_LEN: usize = 100;

/// Separator between names in [`KEYWORDS_COLUMN`]'s `group_concat` (never part of a name,
/// since [`clean_keyword`] drops control characters).
const NAME_SEPARATOR: char = '\u{1f}';

/// The photo query column listing a photo's keyword names, joined by [`NAME_SEPARATOR`]
/// (`char(31)`; a test checks the two agree).
pub(super) const KEYWORDS_COLUMN: &str = "(SELECT group_concat(k.name, char(31)) \
     FROM photo_keywords pk JOIN keywords k ON k.id = pk.keyword_id WHERE pk.photo_id = p.id)";

/// The form two keyword names are compared in: equal keys are the same keyword. The one
/// definition of "ignoring case", used by the catalog and the app alike.
pub fn keyword_key(name: &str) -> String {
    name.to_lowercase()
}

/// One keyword name cleaned for storing: without control characters, trimmed and cut to
/// [`MAX_KEYWORD_LEN`]; `None` when nothing is left.
pub(crate) fn clean_keyword(raw: &str) -> Option<String> {
    let clean: String = raw.chars().filter(|c| !c.is_control()).collect();
    let name: String = clean.trim().chars().take(MAX_KEYWORD_LEN).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_string())
}

/// The keywords typed in `text`, separated by commas or semicolons: cleaned (see
/// [`clean_keyword`]), without repeats (ignoring case), in the order typed.
pub fn parse_keywords(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in text.split([',', ';']).filter_map(clean_keyword) {
        if !out.iter().any(|k| keyword_key(k) == keyword_key(&name)) {
            out.push(name);
        }
    }
    out
}

/// The keywords of one photo as the photo query returns them, sorted ignoring case.
pub(super) fn split_keywords(joined: Option<String>) -> Vec<String> {
    let mut names: Vec<String> = joined
        .map(|j| j.split(NAME_SEPARATOR).map(str::to_string).collect())
        .unwrap_or_default();
    names.sort_by_key(|n| keyword_key(n));
    names
}

impl Catalog {
    /// Give every photo in `ids` the keywords `names` (see [`parse_keywords`]), in one
    /// transaction. A keyword that exists under another case keeps its first spelling.
    /// Photos no longer in the catalog are skipped.
    pub fn add_keywords(&mut self, ids: &[PhotoId], names: &[String]) -> Result<(), CatalogError> {
        let tx = self.conn.savepoint()?;
        {
            let mut add_name =
                tx.prepare("INSERT INTO keywords (name, key) VALUES (?1, ?2) ON CONFLICT (key) DO NOTHING")?;
            let mut link = tx.prepare(
                "INSERT INTO photo_keywords (photo_id, keyword_id)
                 SELECT ?1, id FROM keywords WHERE key = ?2
                 ON CONFLICT DO NOTHING",
            )?;
            let mut drop_unused = tx.prepare(
                "DELETE FROM keywords WHERE key = ?1
                 AND NOT EXISTS (SELECT 1 FROM photo_keywords pk WHERE pk.keyword_id = keywords.id)",
            )?;
            for name in names {
                let key = keyword_key(name);
                add_name.execute(params![name, key])?;
                for id in ids {
                    // A photo removed meanwhile fails its foreign key; skip it.
                    match link.execute(params![id.0, key]) {
                        Ok(_) => {}
                        Err(rusqlite::Error::SqliteFailure(e, _))
                            if e.code == rusqlite::ErrorCode::ConstraintViolation => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                // No photo took it (none given, or all gone): do not keep it.
                drop_unused.execute([&key])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Take the keyword `name` (any case) off every photo in `ids`, in one transaction; the
    /// schema's trigger deletes it once no photo carries it.
    pub fn remove_keyword(&mut self, ids: &[PhotoId], name: &str) -> Result<(), CatalogError> {
        let tx = self.conn.savepoint()?;
        {
            let mut unlink = tx.prepare(
                "DELETE FROM photo_keywords
                 WHERE photo_id = ?1 AND keyword_id = (SELECT id FROM keywords WHERE key = ?2)",
            )?;
            let key = keyword_key(name);
            for id in ids {
                unlink.execute(params![id.0, key])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::catalog::NewPhoto;

    fn catalog_with(n: usize) -> (Catalog, Vec<PhotoId>) {
        let mut c = Catalog::open_in_memory().unwrap();
        let ids = (0..n)
            .map(|i| {
                let photo = NewPhoto {
                    path: PathBuf::from(format!("/p/{i}.ARW")),
                    file_size: 1,
                    ..Default::default()
                };
                c.add(&photo, None).unwrap().0
            })
            .collect();
        (c, ids)
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// Every row of the keywords table (orphans included), with how many photos carry it,
    /// sorted by key.
    fn stored(c: &Catalog) -> Vec<(String, i64)> {
        let mut stmt = c
            .conn
            .prepare(
                "SELECT k.name, COUNT(pk.photo_id) FROM keywords k
                 LEFT JOIN photo_keywords pk ON pk.keyword_id = k.id
                 GROUP BY k.id ORDER BY k.key",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn row(name: &str, n: i64) -> (String, i64) {
        (name.to_string(), n)
    }

    #[test]
    fn typed_keywords_are_split_cleaned_and_deduplicated() {
        assert_eq!(
            parse_keywords(" beach, Sunset ;; beach ,  family\u{7} trip ,"),
            ["beach", "Sunset", "family trip"]
        );
        assert!(parse_keywords(" , ;").is_empty());
        let long = "x".repeat(150);
        assert_eq!(parse_keywords(&long)[0].chars().count(), MAX_KEYWORD_LEN);
        assert!(!parse_keywords("a\u{1f}b")[0].contains(NAME_SEPARATOR));
    }

    #[test]
    fn the_sql_separator_is_the_rust_one() {
        assert!(KEYWORDS_COLUMN.contains(&format!("char({})", NAME_SEPARATOR as u32)));
    }

    #[test]
    fn photos_carry_keywords_shared_by_name_ignoring_case() {
        let (mut c, ids) = catalog_with(3);
        c.add_keywords(&ids[..2], &names(&["Beach", "sunset"])).unwrap();
        c.add_keywords(&ids[1..], &names(&["beach", "Zebra"])).unwrap();
        let photos = c.photos().unwrap();
        assert_eq!(photos[0].keywords, ["Beach", "sunset"]);
        assert_eq!(
            photos[1].keywords,
            ["Beach", "sunset", "Zebra"],
            "one Beach, sorted"
        );
        assert_eq!(photos[2].keywords, ["Beach", "Zebra"]);
        assert_eq!(stored(&c), [row("Beach", 3), row("sunset", 2), row("Zebra", 2)]);
    }

    #[test]
    fn case_is_ignored_beyond_ascii() {
        let (mut c, ids) = catalog_with(1);
        c.add_keywords(&ids, &names(&["Élan"])).unwrap();
        c.add_keywords(&ids, &names(&["élan", "ÄRGER"])).unwrap();
        assert_eq!(c.photos().unwrap()[0].keywords, ["ÄRGER", "Élan"]);
        c.remove_keyword(&ids, "élan").unwrap();
        c.remove_keyword(&ids, "ärger").unwrap();
        assert!(c.photos().unwrap()[0].keywords.is_empty());
        assert!(stored(&c).is_empty());
    }

    #[test]
    fn removing_a_keyword_from_its_last_photo_deletes_it() {
        let (mut c, ids) = catalog_with(2);
        c.add_keywords(&ids, &names(&["Beach"])).unwrap();
        c.remove_keyword(&ids[..1], "BEACH").unwrap();
        assert_eq!(stored(&c), [row("Beach", 1)]);
        c.remove_keyword(&ids[1..], "beach").unwrap();
        assert!(stored(&c).is_empty());
    }

    #[test]
    fn removing_a_photo_drops_its_keywords_and_missing_photos_are_skipped() {
        let (mut c, ids) = catalog_with(2);
        c.add_keywords(&[ids[0], PhotoId(999)], &names(&["Beach"]))
            .unwrap();
        c.remove(ids[0]).unwrap();
        assert_eq!(c.photos().unwrap()[0].keywords, Vec::<String>::new());
        assert!(stored(&c).is_empty(), "no photo carries it any more");
    }

    #[test]
    fn a_keyword_no_photo_takes_is_not_kept() {
        let (mut c, ids) = catalog_with(1);
        c.add_keywords(&[], &names(&["Beach"])).unwrap();
        c.add_keywords(&[PhotoId(999)], &names(&["Alps"])).unwrap();
        assert!(stored(&c).is_empty());
        // A later spelling is then the one stored.
        c.add_keywords(&ids, &names(&["beach"])).unwrap();
        assert_eq!(stored(&c), [row("beach", 1)]);
    }
}
