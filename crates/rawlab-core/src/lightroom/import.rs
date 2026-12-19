//! Import a Lightroom catalog into a rawlab catalog: add each photo's original (found where
//! Lightroom recorded it, or beside the catalog if both moved), then give the photos added now
//! their Lightroom edits, crop, rating, flag and color label.
//!
//! Photos already in the rawlab catalog are left exactly as they are, so importing again never
//! overwrites work done in rawlab. Originals are only read.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use super::catalog::{LrCatalog, LrPhoto};
use rayon::prelude::*;

use super::crop::{DEFAULT_ASPECT, crop_from_lightroom};
use super::mapping::map_settings;
use crate::catalog::{
    Catalog, CatalogError, ColorLabel, Flag, PhotoShape, ReadPhoto, in_import_pool, read_photo_shaped,
};
use crate::decode::RawDecoder;
use crate::recipe::EditRecipe;

/// What a catalog import did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CatalogImport {
    /// Photos added to the rawlab catalog.
    pub added: usize,
    /// Photos that were already in the rawlab catalog and were left as they were.
    pub already: usize,
    /// Added photos that got Lightroom edits.
    pub edited: usize,
    /// Originals found neither where Lightroom recorded them nor beside the catalog.
    pub missing: Vec<PathBuf>,
    /// Files rawlab cannot open (JPEG, TIFF, PSD, video, ...), skipped.
    pub not_raw: usize,
    /// Virtual copies, skipped: rawlab keeps one set of edits per photo.
    pub virtual_copies: usize,
    /// Photos whose Lightroom settings could not be read (imported without edits).
    pub unreadable_settings: usize,
    /// Files that could not be imported, with the reason.
    pub failed: Vec<(PathBuf, String)>,
    /// Lightroom settings rawlab has no equivalent for, with how many photos used them.
    pub unmapped: BTreeMap<String, usize>,
    /// The import stopped early because `keep_going` turned false.
    pub stopped: bool,
}

/// New photos read at once: read in parallel, then written one by one.
const CHUNK: usize = 32;

/// Import the Lightroom catalog `lr`, read from a file in `catalog_dir`, into `catalog`.
/// Nothing more is written once `keep_going` turns false. Each photo is added together with
/// its marks and edits before the next one, so a stopped import leaves no photo half done.
pub fn import_catalog(
    catalog: &mut Catalog,
    lr: &LrCatalog,
    catalog_dir: &Path,
    decoder: &dyn RawDecoder,
    keep_going: impl Fn() -> bool,
) -> CatalogImport {
    let mut report = CatalogImport {
        unreadable_settings: lr.unreadable_settings,
        ..Default::default()
    };
    // Each original once, with the photo that holds its edits (not a virtual copy).
    let mut seen = HashSet::new();
    let mut new: Vec<(PathBuf, &LrPhoto)> = Vec::new();
    for photo in &lr.photos {
        if photo.virtual_copy {
            report.virtual_copies += 1;
            continue;
        }
        let Some(path) = photo.locate(catalog_dir) else {
            report.missing.push(photo.path.clone());
            continue;
        };
        if !opens(&path, decoder) {
            report.not_raw += 1;
            continue;
        }
        let path = path.canonicalize().unwrap_or(path);
        if !seen.insert(path.clone()) {
            continue;
        }
        match catalog.find(&path) {
            Ok(Some(_)) => report.already += 1,
            Ok(None) => new.push((path, photo)),
            Err(e) => report.failed.push((path, e.to_string())),
        }
    }

    for chunk in new.chunks(CHUNK) {
        if !keep_going() {
            report.stopped = true;
            break;
        }
        let read: Vec<_> = in_import_pool(|| {
            chunk
                .par_iter()
                .map(|(path, _)| read_photo_shaped(path, decoder))
                .collect()
        });
        for ((path, photo), read) in chunk.iter().zip(read) {
            if !keep_going() {
                report.stopped = true;
                return report;
            }
            match read.and_then(|r| add_photo(catalog, photo, r, &mut report).map_err(|e| e.to_string())) {
                Ok(()) => {}
                Err(e) => report.failed.push((path.clone(), e)),
            }
        }
    }
    report
}

/// Add one read photo with its marks and edits, as one step: if any write fails, none of
/// them stays, so the next import tries the photo again.
fn add_photo(
    catalog: &mut Catalog,
    photo: &LrPhoto,
    ((new, thumb), shape): (ReadPhoto, PhotoShape),
    report: &mut CatalogImport,
) -> Result<(), CatalogError> {
    let recipe = photo.settings.as_ref().map(|settings| {
        let mapped = map_settings(settings, &EditRecipe::default());
        let mut recipe = mapped.recipe;
        // The crop is stored on the sensor's pixels; the shape says how they lie. Without a
        // preview the shape is taken as 3:2, which matters only for a turned crop.
        let aspect = shape.aspect.unwrap_or(DEFAULT_ASPECT);
        if let Some(crop) = crop_from_lightroom(settings, shape.orientation, aspect) {
            recipe.crop = crop;
        }
        (recipe, mapped.unmapped)
    });
    let added = catalog.atomically(|catalog| {
        let (id, added) = catalog.add(&new, thumb.as_deref())?;
        if !added {
            return Ok(false);
        }
        if photo.rating > 0 {
            catalog.set_rating(&[id], photo.rating)?;
        }
        if photo.flag != Flag::Unflagged {
            catalog.set_flag(&[id], photo.flag)?;
        }
        if photo.label != ColorLabel::None {
            catalog.set_label(&[id], photo.label)?;
        }
        if !photo.keywords.is_empty() {
            catalog.add_keywords(&[id], &photo.keywords)?;
        }
        if let Some((recipe, _)) = &recipe
            && *recipe != EditRecipe::default()
        {
            catalog.save_recipe(id, recipe)?;
        }
        Ok(true)
    })?;
    if !added {
        report.already += 1;
        return Ok(());
    }
    report.added += 1;
    if let Some((recipe, unmapped)) = recipe {
        report.edited += usize::from(recipe != EditRecipe::default());
        for key in unmapped {
            *report.unmapped.entry(key).or_default() += 1;
        }
    }
    Ok(())
}

/// Whether `decoder` opens files like `path` (by extension).
fn opens(path: &Path, decoder: &dyn RawDecoder) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| decoder.extensions().contains(&e.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{DecodeError, Orientation, PhotoSummary, PreviewImage};
    use crate::lightroom::read_catalog;
    use crate::{RawFrame, recipe::Crop};

    /// Reads summaries without RAW files: upright, a 3:2 preview.
    struct FakeDecoder;

    impl RawDecoder for FakeDecoder {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn extensions(&self) -> &'static [&'static str] {
            &["arw"]
        }
        fn decode_file(&self, _path: &Path) -> Result<RawFrame, DecodeError> {
            Err(DecodeError::Unsupported("fake".into()))
        }
        fn read_summary(&self, _path: &Path) -> Result<PhotoSummary, DecodeError> {
            Ok(PhotoSummary {
                make: "Sony".into(),
                model: "ILCE-7M2".into(),
                lens: None,
                captured: None,
                orientation: Orientation::Normal,
                preview: Some(PreviewImage {
                    width: 30,
                    height: 20,
                    rgb: vec![100; 30 * 20 * 3],
                }),
            })
        }
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "rawlab-lrimport-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.canonicalize().unwrap()
    }

    const EDIT: &str = "s = { Exposure2012 = 0.7, Clarity2012 = 15, ConvertToGrayscale = true, \
        HasCrop = true, CropLeft = 0.1, CropTop = 0.2, CropRight = 0.9, CropBottom = 0.8, CropAngle = 0 }";

    #[test]
    fn photos_marks_edits_and_crops_come_over_and_existing_photos_stay() {
        let dir = temp("all");
        let photos = dir.join("Photos/2024");
        std::fs::create_dir_all(&photos).unwrap();
        for f in ["A.ARW", "B.ARW", "C.ARW", "D.JPG"] {
            std::fs::write(photos.join(f), b"raw").unwrap();
        }
        let lrcat = dir.join("Catalog/Lightroom Catalog.lrcat");
        std::fs::create_dir_all(lrcat.parent().unwrap()).unwrap();
        // The recorded root is from another computer; the relative one finds the photos.
        crate::synthetic::lightroom_catalog(
            &lrcat,
            "D:/Pictures/",
            Some("../Photos/"),
            &[
                ("2024/", "A", "ARW", 3.0, 1.0, "Green", None, Some(EDIT), 1),
                ("2024/", "A", "ARW", 1.0, 0.0, "", Some(1), Some(EDIT), 1),
                ("2024/", "B", "ARW", 0.0, -1.0, "", None, None, 0),
                (
                    "2024/",
                    "C",
                    "ARW",
                    5.0,
                    0.0,
                    "",
                    None,
                    Some("s = { Contrast2012 = 10 }"),
                    1,
                ),
                ("2024/", "D", "JPG", 0.0, 0.0, "", None, None, 0),
                ("2024/", "gone", "ARW", 0.0, 0.0, "", None, None, 0),
            ],
        )
        .unwrap();
        crate::synthetic::lightroom_keywords(&lrcat, &[(1, "Beach"), (4, "Kept out")]).unwrap();
        let lr = read_catalog(&lrcat, &dir.join("scratch")).unwrap();
        let mut catalog = Catalog::open_in_memory().unwrap();
        // C was already imported and edited in rawlab.
        let c_path = photos.join("C.ARW").canonicalize().unwrap();
        let (c_id, _) = catalog
            .add(
                &crate::catalog::NewPhoto {
                    path: c_path,
                    file_size: 3,
                    camera: None,
                    lens: None,
                    captured: None,
                },
                None,
            )
            .unwrap();
        let mine = EditRecipe {
            contrast: -40.0,
            ..Default::default()
        };
        catalog.save_recipe(c_id, &mine).unwrap();

        let r = import_catalog(&mut catalog, &lr, lrcat.parent().unwrap(), &FakeDecoder, || true);
        assert_eq!((r.added, r.already, r.edited), (2, 1, 1));
        assert_eq!((r.virtual_copies, r.not_raw, r.missing.len()), (1, 1, 1));
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.unmapped.get("ConvertToGrayscale"), Some(&1));
        assert!(!r.unmapped.contains_key("CropLeft"));

        let all = catalog.photos().unwrap();
        let by_name = |n: &str| all.iter().find(|p| p.path.ends_with(n)).unwrap();
        let a = by_name("A.ARW");
        assert_eq!((a.rating, a.flag, a.label), (3, Flag::Pick, ColorLabel::Green));
        assert_eq!(a.keywords, ["Beach"]);
        let ra = catalog.recipe(a.id).unwrap();
        assert_eq!((ra.exposure, ra.clarity), (0.7, 15.0));
        let want = Crop {
            left: 0.1,
            top: 0.2,
            right: 0.9,
            bottom: 0.8,
            angle: 0.0,
        };
        assert!((ra.crop.left - want.left).abs() < 1e-5 && (ra.crop.bottom - want.bottom).abs() < 1e-5);
        let b = by_name("B.ARW");
        assert_eq!(b.flag, Flag::Reject);
        assert_eq!(catalog.recipe(b.id).unwrap(), EditRecipe::default());
        assert_eq!(catalog.recipe(c_id).unwrap(), mine, "rawlab edits are kept");
        assert_eq!(by_name("C.ARW").rating, 0, "rawlab marks are kept");
        assert!(by_name("C.ARW").keywords.is_empty(), "and its keywords");

        let again = import_catalog(&mut catalog, &lr, lrcat.parent().unwrap(), &FakeDecoder, || true);
        assert_eq!((again.added, again.already), (0, 3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stopped_import_leaves_no_photo_half_done_and_the_next_one_finishes() {
        let dir = temp("stop");
        for f in ["A.ARW", "B.ARW", "C.ARW"] {
            std::fs::write(dir.join(f), b"raw").unwrap();
        }
        let root = format!("{}/", dir.display());
        let lrcat = dir.join("c.lrcat");
        let edit = Some("s = { Exposure2012 = 1 }");
        crate::synthetic::lightroom_catalog(
            &lrcat,
            &root,
            None,
            &[
                ("", "A", "ARW", 4.0, 0.0, "", None, edit, 1),
                ("", "B", "ARW", 2.0, 0.0, "", None, edit, 1),
                ("", "C", "ARW", 1.0, 0.0, "", None, edit, 1),
            ],
        )
        .unwrap();
        let lr = read_catalog(&lrcat, &dir.join("scratch")).unwrap();
        let mut catalog = Catalog::open_in_memory().unwrap();
        // Allowed to go on for the chunk and the first photo only.
        let calls = std::cell::Cell::new(0);
        let keep_going = || {
            calls.set(calls.get() + 1);
            calls.get() <= 2
        };
        let r = import_catalog(&mut catalog, &lr, &dir, &FakeDecoder, keep_going);
        assert!(r.stopped);
        assert_eq!((r.added, r.edited), (1, 1));
        let photos = catalog.photos().unwrap();
        assert_eq!(photos.len(), 1);
        assert_eq!(photos[0].rating, 4, "the photo added has its marks");
        assert_eq!(
            catalog.recipe(photos[0].id).unwrap().exposure,
            1.0,
            "and its edits"
        );

        let r = import_catalog(&mut catalog, &lr, &dir, &FakeDecoder, || true);
        assert_eq!((r.added, r.already, r.edited, r.stopped), (2, 1, 2, false));
        for p in catalog.photos().unwrap() {
            assert_eq!(catalog.recipe(p.id).unwrap().exposure, 1.0, "{:?}", p.path);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_that_fails_part_way_leaves_the_photo_out_so_the_next_import_retries_it() {
        let dir = temp("fail");
        std::fs::write(dir.join("A.ARW"), b"raw").unwrap();
        let root = format!("{}/", dir.display());
        let lrcat = dir.join("c.lrcat");
        crate::synthetic::lightroom_catalog(
            &lrcat,
            &root,
            None,
            &[(
                "",
                "A",
                "ARW",
                4.0,
                0.0,
                "",
                None,
                Some("s = { Exposure2012 = 1 }"),
                1,
            )],
        )
        .unwrap();
        let lr = read_catalog(&lrcat, &dir.join("scratch")).unwrap();
        let mut catalog = Catalog::open_in_memory().unwrap();
        // Setting the rating fails, after the photo itself was added.
        catalog.execute_for_test(
            "CREATE TRIGGER no_rating BEFORE UPDATE OF rating ON photos
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        );
        let r = import_catalog(&mut catalog, &lr, &dir, &FakeDecoder, || true);
        assert_eq!((r.added, r.failed.len()), (0, 1), "{:?}", r.failed);
        assert!(
            catalog.photos().unwrap().is_empty(),
            "no photo without its marks and edits"
        );

        catalog.execute_for_test("DROP TRIGGER no_rating");
        let r = import_catalog(&mut catalog, &lr, &dir, &FakeDecoder, || true);
        assert_eq!((r.added, r.edited), (1, 1));
        let p = &catalog.photos().unwrap()[0];
        assert_eq!(p.rating, 4);
        assert_eq!(catalog.recipe(p.id).unwrap().exposure, 1.0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
