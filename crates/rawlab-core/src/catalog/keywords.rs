//! Keywords: words a photographer tags photos with to find them again. A keyword is stored
//! once by name (case does not matter: "Beach" and "beach" are one keyword) and linked to the
//! photos that carry it; one no photo carries any more is deleted.

use rusqlite::params;

use super::{Catalog, CatalogError, PhotoId};

/// Longest keyword kept, in characters.
pub const MAX_KEYWORD_LEN: usize = 100;

/// Separator between names in the photo query's `group_concat` (never part of a name).
const NAME_SEPARATOR: char = '\u{1f}';

/// The keywords typed in `text`, separated by commas or semicolons: trimmed, without control
/// characters, cut to [`MAX_KEYWORD_LEN`], without empty ones or repeats (ignoring case), in
/// the order typed.
pub fn parse_keywords(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split([',', ';']) {
        let clean: String = part.chars().filter(|c| !c.is_control()).collect();
        let name: String = clean.trim().chars().take(MAX_KEYWORD_LEN).collect();
        let name = name.trim_end().to_string();
        if !name.is_empty() && !out.iter().any(|k| k.to_lowercase() == name.to_lowercase()) {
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
    names.sort_by_key(|n| n.to_lowercase());
    names
}

impl Catalog {
    /// Give every photo in `ids` the keywords `names` (see [`parse_keywords`]), in one
    /// transaction. A keyword that exists under another case keeps its first spelling.
    pub fn add_keywords(&mut self, ids: &[PhotoId], names: &[String]) -> Result<(), CatalogError> {
        let tx = self.conn.savepoint()?;
        {
            let mut add_name =
                tx.prepare("INSERT INTO keywords (name) VALUES (?1) ON CONFLICT DO NOTHING")?;
            let mut link = tx.prepare(
                "INSERT INTO photo_keywords (photo_id, keyword_id)
                 SELECT ?1, id FROM keywords WHERE name = ?2
                 ON CONFLICT DO NOTHING",
            )?;
            for name in names {
                add_name.execute([name])?;
                for id in ids {
                    // A photo removed meanwhile fails its foreign key; skip it.
                    match link.execute(params![id.0, name]) {
                        Ok(_) => {}
                        Err(rusqlite::Error::SqliteFailure(e, _))
                            if e.code == rusqlite::ErrorCode::ConstraintViolation => {}
                        Err(e) => return Err(e.into()),
                    }
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Take the keyword `name` off every photo in `ids`, in one transaction; the keyword is
    /// deleted once no photo carries it.
    pub fn remove_keyword(&mut self, ids: &[PhotoId], name: &str) -> Result<(), CatalogError> {
        let tx = self.conn.savepoint()?;
        {
            let mut unlink = tx.prepare(
                "DELETE FROM photo_keywords
                 WHERE photo_id = ?1 AND keyword_id = (SELECT id FROM keywords WHERE name = ?2)",
            )?;
            for id in ids {
                unlink.execute(params![id.0, name])?;
            }
        }
        tx.execute(
            "DELETE FROM keywords WHERE name = ?1
             AND NOT EXISTS (SELECT 1 FROM photo_keywords pk WHERE pk.keyword_id = keywords.id)",
            [name],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every keyword in use, with how many photos carry it, sorted by name ignoring case.
    pub fn keywords(&self) -> Result<Vec<(String, usize)>, CatalogError> {
        let mut stmt = self.conn.prepare(
            "SELECT k.name, COUNT(pk.photo_id) FROM keywords k
             JOIN photo_keywords pk ON pk.keyword_id = k.id
             GROUP BY k.id ORDER BY k.name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)))?;
        Ok(rows.collect::<Result<_, _>>()?)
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
        assert_eq!(
            c.keywords().unwrap(),
            [
                ("Beach".to_string(), 3),
                ("sunset".to_string(), 2),
                ("Zebra".to_string(), 2)
            ]
        );
    }

    #[test]
    fn removing_a_keyword_from_its_last_photo_deletes_it() {
        let (mut c, ids) = catalog_with(2);
        c.add_keywords(&ids, &names(&["Beach"])).unwrap();
        c.remove_keyword(&ids[..1], "BEACH").unwrap();
        assert_eq!(c.keywords().unwrap(), [("Beach".to_string(), 1)]);
        c.remove_keyword(&ids[1..], "beach").unwrap();
        assert!(c.keywords().unwrap().is_empty());
        let left: i64 = c
            .conn
            .query_row("SELECT COUNT(*) FROM keywords", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn removing_a_photo_drops_its_keywords_and_missing_photos_are_skipped() {
        let (mut c, ids) = catalog_with(2);
        c.add_keywords(&[ids[0], PhotoId(999)], &names(&["Beach"]))
            .unwrap();
        c.remove(ids[0]).unwrap();
        assert_eq!(c.photos().unwrap()[0].keywords, Vec::<String>::new());
        assert!(c.keywords().unwrap().is_empty(), "no photo carries it any more");
    }
}
