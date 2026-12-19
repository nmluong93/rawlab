use std::path::{Path, PathBuf};
use std::time::Duration;

use super::library::volumes_in;
use super::lock::LOCK_FILE_NAME;
use super::*;
use crate::RawFrame;
use crate::decode::{DecodeError, Orientation, PhotoSummary, PreviewImage, RawDecoder};
use crate::recipe::CURRENT_PROCESS_VERSION;
use crate::recipe::EditRecipe;

/// A fresh, empty folder unique to one test (tests run in parallel).
fn temp_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rawlab-catalog-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn new_photo(path: &str, captured: Option<&str>) -> NewPhoto {
    NewPhoto {
        path: PathBuf::from(path),
        file_size: 1234,
        camera: Some("Sony ILCE-7M2".into()),
        lens: None,
        captured: captured.map(str::to_string),
    }
}

/// A decoder that reads summaries from file names, so import runs without RAW files: a file
/// named `bad*` fails, `nopreview*` has no preview, the rest have a 40x20 preview stored
/// sideways (EXIF 6). Photos are taken on 2026-01-01, `d2*` on 2026-01-02, and `undated*` have
/// no capture time.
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
    fn read_summary(&self, path: &Path) -> Result<PhotoSummary, DecodeError> {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("bad") {
            return Err(DecodeError::Corrupt("broken".into()));
        }
        Ok(PhotoSummary {
            make: "Sony".into(),
            model: "ILCE-7M2".into(),
            lens: Some("FE 28-70mm F3.5-5.6 OSS".into()),
            captured: match name.as_str() {
                n if n.starts_with("undated") => None,
                n if n.starts_with("d2") => Some(format!("2026:01:02 10:00:{}", n.len())),
                n => Some(format!("2026:01:01 10:00:{}", n.len())),
            },
            orientation: Orientation::Rotate90,
            preview: (!name.starts_with("nopreview")).then(|| PreviewImage {
                width: 40,
                height: 20,
                rgb: vec![128; 40 * 20 * 3],
            }),
        })
    }
}

#[test]
fn new_catalog_is_empty() {
    let c = Catalog::open_in_memory().unwrap();
    assert!(c.photos().unwrap().is_empty());
}

#[test]
fn adding_the_same_path_twice_keeps_one_photo() {
    let mut c = Catalog::open_in_memory().unwrap();
    let (a, added) = c
        .add(&new_photo("/photos/_DSC3831.ARW", None), Some(b"jpeg"))
        .unwrap();
    assert!(added);
    let (b, added) = c.add(&new_photo("/photos/_DSC3831.ARW", None), None).unwrap();
    assert!(!added);
    assert_eq!(a, b);
    let photos = c.photos().unwrap();
    assert_eq!(photos.len(), 1);
    assert_eq!(photos[0].file_name, "_DSC3831.ARW");
    assert_eq!(photos[0].camera.as_deref(), Some("Sony ILCE-7M2"));
    assert!(photos[0].has_thumbnail);
    assert!(!photos[0].edited);
    assert_eq!(c.find(Path::new("/photos/_DSC3831.ARW")).unwrap(), Some(a));
    assert_eq!(c.find(Path::new("/photos/other.ARW")).unwrap(), None);
}

#[test]
fn photos_are_sorted_by_capture_time_then_name() {
    let mut c = Catalog::open_in_memory().unwrap();
    c.add(&new_photo("/p/c.arw", None), None).unwrap();
    c.add(&new_photo("/p/b.arw", Some("2026:05:01 09:00:00")), None)
        .unwrap();
    c.add(&new_photo("/p/a.arw", Some("2026:06:01 09:00:00")), None)
        .unwrap();
    let names: Vec<_> = c.photos().unwrap().into_iter().map(|p| p.file_name).collect();
    assert_eq!(names, ["b.arw", "a.arw", "c.arw"]);
}

#[test]
fn recipe_roundtrip_and_edited_flag() {
    let mut c = Catalog::open_in_memory().unwrap();
    let (id, _) = c.add(&new_photo("/p/a.arw", None), None).unwrap();
    assert_eq!(c.recipe(id).unwrap(), EditRecipe::default());

    let edited = EditRecipe {
        exposure: 0.7,
        shadows: 40.0,
        ..Default::default()
    };
    c.save_recipe(id, &edited).unwrap();
    assert_eq!(c.recipe(id).unwrap(), edited);
    assert!(c.photo(id).unwrap().edited);

    // Back to the defaults (Reset All) counts as not edited.
    c.save_recipe(id, &EditRecipe::default()).unwrap();
    assert_eq!(c.recipe(id).unwrap(), EditRecipe::default());
    assert!(!c.photo(id).unwrap().edited);
}

#[test]
fn edits_survive_closing_and_reopening_the_catalog() {
    let dir = temp_dir("reopen");
    let file = dir.join("catalog.db");
    let edited = EditRecipe {
        exposure: -1.3,
        clarity: 25.0,
        ..Default::default()
    };
    let id = {
        let mut c = Catalog::open(&file).unwrap();
        let (id, _) = c.add(&new_photo("/p/a.arw", None), Some(b"thumb")).unwrap();
        c.save_recipe(id, &edited).unwrap();
        id
    };
    let c = Catalog::open(&file).unwrap();
    assert_eq!(c.recipe(id).unwrap(), edited);
    assert_eq!(c.thumbnail(id).unwrap().as_deref(), Some(&b"thumb"[..]));
    drop(c);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn open_creates_missing_folders() {
    let dir = temp_dir("create");
    let file = dir.join("a").join("b").join("catalog.db");
    Catalog::open(&file).unwrap();
    assert!(file.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn recipe_from_a_newer_build_is_refused() {
    let dir = temp_dir("newer-recipe");
    let file = dir.join("catalog.db");
    let id = {
        let mut c = Catalog::open(&file).unwrap();
        c.add(&new_photo("/p/a.arw", None), None).unwrap().0
    };
    let raw = rusqlite::Connection::open(&file).unwrap();
    let future = format!("{{\"process_version\": {}}}", CURRENT_PROCESS_VERSION + 1);
    raw.execute("UPDATE photos SET recipe = ?1", [future]).unwrap();
    drop(raw);
    let c = Catalog::open(&file).unwrap();
    assert!(matches!(c.recipe(id), Err(CatalogError::Recipe(_))));
    drop(c);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn catalog_from_a_newer_build_is_refused() {
    let dir = temp_dir("newer-schema");
    let file = dir.join("catalog.db");
    Catalog::open(&file).unwrap();
    let raw = rusqlite::Connection::open(&file).unwrap();
    raw.pragma_update(None, "user_version", 99).unwrap();
    drop(raw);
    assert!(matches!(
        Catalog::open(&file),
        Err(CatalogError::NewerVersion(99))
    ));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn schema_1_catalog_is_upgraded_with_photos_unrated_and_unlabeled() {
    let dir = temp_dir("schema-1-upgrade");
    let file = dir.join("catalog.db");
    let raw = rusqlite::Connection::open(&file).unwrap();
    raw.execute_batch(super::schema::MIGRATIONS[0]).unwrap();
    raw.pragma_update(None, "user_version", 1).unwrap();
    raw.execute(
        "INSERT INTO photos (path, file_name, file_size, imported_at) VALUES ('/p/a.arw', 'a.arw', 1, 0)",
        [],
    )
    .unwrap();
    drop(raw);
    let c = Catalog::open(&file).unwrap();
    let photos = c.photos().unwrap();
    assert_eq!(photos.len(), 1);
    assert_eq!(
        (photos[0].rating, photos[0].flag, photos[0].label),
        (0, Flag::Unflagged, ColorLabel::None)
    );
    drop(c);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn thumbnails_are_replaced_and_removed_with_the_photo() {
    let mut c = Catalog::open_in_memory().unwrap();
    let (id, _) = c.add(&new_photo("/p/a.arw", None), None).unwrap();
    assert_eq!(c.thumbnail(id).unwrap(), None);
    c.set_thumbnail(id, b"one").unwrap();
    c.set_thumbnail(id, b"two").unwrap();
    assert_eq!(c.thumbnail(id).unwrap().as_deref(), Some(&b"two"[..]));

    c.remove(id).unwrap();
    assert!(c.photos().unwrap().is_empty());
    assert_eq!(c.thumbnail(id).unwrap(), None);
    assert!(matches!(c.photo(id), Err(CatalogError::NotFound(_))));
    assert!(matches!(c.recipe(id), Err(CatalogError::NotFound(_))));
    assert!(matches!(
        c.save_recipe(id, &EditRecipe::default()),
        Err(CatalogError::NotFound(_))
    ));
    assert!(matches!(
        c.set_thumbnail(id, b"x"),
        Err(CatalogError::NotFound(_))
    ));
}

#[test]
fn collect_finds_raw_files_in_folders_in_any_case() {
    let dir = temp_dir("collect");
    for f in [
        "a.ARW",
        "b.jpg",
        "sub/c.arw",
        "sub/deeper/d.Arw",
        ".hidden/e.arw",
        ".f.arw",
    ] {
        let p = dir.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"x").unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    // The folder and one file inside it: the file is listed once.
    let found = collect_raw_files(&[dir.clone(), dir.join("a.ARW"), dir.join("b.jpg")], &["arw"]);
    let rel: Vec<_> = found
        .iter()
        .map(|p| p.strip_prefix(&dir).unwrap().to_path_buf())
        .collect();
    assert_eq!(
        rel,
        [
            PathBuf::from("a.ARW"),
            PathBuf::from("sub/c.arw"),
            PathBuf::from("sub/deeper/d.Arw")
        ]
    );
    // A missing path is skipped.
    assert!(collect_raw_files(&[dir.join("nope.arw")], &["arw"]).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn import_adds_new_files_skips_known_ones_and_reports_failures() {
    let dir = temp_dir("import");
    for f in ["one.arw", "nopreview.arw", "bad.arw"] {
        std::fs::write(dir.join(f), b"raw bytes").unwrap();
    }
    let files = collect_raw_files(std::slice::from_ref(&dir), &["arw"]);
    let mut c = Catalog::open_in_memory().unwrap();

    let first = import_files(&mut c, &files, &FakeDecoder);
    assert_eq!(first.added, 2);
    assert_eq!(first.photos.len(), 2);
    assert_eq!(first.failed.len(), 1);
    assert!(first.failed[0].0.ends_with("bad.arw"));

    let photos = c.photos().unwrap();
    let one = photos.iter().find(|p| p.file_name == "one.arw").unwrap();
    assert_eq!(one.lens.as_deref(), Some("FE 28-70mm F3.5-5.6 OSS"));
    assert!(one.has_thumbnail);
    // The sideways 40x20 preview is stored upright.
    let thumb = decode_thumbnail(&c.thumbnail(one.id).unwrap().unwrap()).unwrap();
    assert_eq!((thumb.width, thumb.height), (20, 40));
    let nopreview = photos.iter().find(|p| p.file_name == "nopreview.arw").unwrap();
    assert!(!nopreview.has_thumbnail);

    // Edits survive a second import of the same folder.
    let edited = EditRecipe {
        exposure: 1.0,
        ..Default::default()
    };
    c.save_recipe(one.id, &edited).unwrap();
    let again = import_files(&mut c, &files, &FakeDecoder);
    assert_eq!(again.added, 0);
    assert_eq!(again.photos, first.photos);
    assert_eq!(c.recipe(one.id).unwrap(), edited);
    assert_eq!(c.photos().unwrap().len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_import_stops_writing_once_told_to() {
    let dir = temp_dir("import-stop");
    for f in ["a.arw", "b.arw", "c.arw"] {
        std::fs::write(dir.join(f), b"raw bytes").unwrap();
    }
    let files = collect_raw_files(std::slice::from_ref(&dir), &["arw"]);
    let mut c = Catalog::open_in_memory().unwrap();
    // The library is taken over after the first photo is written.
    let written = std::cell::Cell::new(0);
    let report = import_files_while(&mut c, &files, &FakeDecoder, || {
        written.set(written.get() + 1);
        written.get() <= 1
    });
    assert_eq!(report.added, 1);
    assert!(report.failed.is_empty());
    assert_eq!(c.photos().unwrap().len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn thumbnail_size_fits_and_never_enlarges() {
    assert_eq!(thumbnail_size((6000, 4000), 320), (320, 213));
    assert_eq!(thumbnail_size((4000, 6000), 320), (213, 320));
    assert_eq!(thumbnail_size((100, 50), 320), (100, 50));
    assert_eq!(thumbnail_size((10000, 1), 320), (320, 1));
    assert_eq!(thumbnail_size((0, 0), 320), (1, 1));
}

#[test]
fn preview_thumbnail_turns_and_scales() {
    let preview = PreviewImage {
        width: 1600,
        height: 1000,
        rgb: vec![0; 1600 * 1000 * 3],
    };
    let upright = preview_thumbnail(preview.clone(), Orientation::Normal, 320);
    assert_eq!((upright.width, upright.height), (320, 200));
    let turned = preview_thumbnail(preview, Orientation::Rotate270, 320);
    assert_eq!((turned.width, turned.height), (200, 320));
    assert_eq!(turned.rgb.len(), 200 * 320 * 3);
    // A preview whose pixels do not match its size gives an empty image, not a panic.
    let broken = PreviewImage {
        width: 10,
        height: 10,
        rgb: vec![0; 5],
    };
    assert_eq!(preview_thumbnail(broken, Orientation::Normal, 320).width, 0);
}

#[test]
fn thumbnail_encodes_and_decodes() {
    let rgba: Vec<u8> = (0..32 * 16).flat_map(|_| [200, 100, 50, 255]).collect();
    let jpeg = encode_thumbnail(32, 16, &rgba, crate::export::PixelLayout::Rgba8).unwrap();
    let t = decode_thumbnail(&jpeg).unwrap();
    assert_eq!((t.width, t.height), (32, 16));
    let px = &t.rgba[..4];
    assert!(px[0].abs_diff(200) <= 4 && px[1].abs_diff(100) <= 4 && px[2].abs_diff(50) <= 4 && px[3] == 255);
    assert!(decode_thumbnail(b"not a jpeg").is_err());
}

#[test]
fn refused_catalog_is_left_untouched() {
    let dir = temp_dir("refused-untouched");
    let file = dir.join("catalog.db");
    let raw = rusqlite::Connection::open(&file).unwrap();
    raw.pragma_update(None, "user_version", 99).unwrap();
    drop(raw);
    assert!(matches!(
        Catalog::open(&file),
        Err(CatalogError::NewerVersion(99))
    ));
    let raw = rusqlite::Connection::open(&file).unwrap();
    let mode: String = raw
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
    drop(raw);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn import_reports_a_path_the_catalog_cannot_store() {
    use std::os::unix::ffi::OsStrExt;
    let bad = PathBuf::from(std::ffi::OsStr::from_bytes(b"/photos/\xff.arw"));
    let mut c = Catalog::open_in_memory().unwrap();
    let report = import_files(&mut c, &[bad], &FakeDecoder);
    assert_eq!(report.added, 0);
    assert_eq!(report.failed.len(), 1);
    assert!(report.failed[0].1.contains("UTF-8"), "{}", report.failed[0].1);
}

#[test]
fn many_connections_can_create_a_new_catalog_at_once() {
    // First run: the UI and a worker may both open a catalog that does not exist yet. Each
    // must see the finished schema rather than fail on the other's half-done migration.
    let path = temp_dir("concurrent-create").join("catalog.db");
    let start = std::sync::Arc::new(std::sync::Barrier::new(8));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let (path, start) = (path.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                Catalog::open(&path).map(|c| c.photos().map(|p| p.len()))
            })
        })
        .collect();
    for handle in handles {
        let opened = handle.join().expect("no panic");
        assert!(matches!(opened, Ok(Ok(0))), "{opened:?}");
    }
}

#[test]
fn conditional_save_writes_only_while_current() {
    let mut c = Catalog::open_in_memory().unwrap();
    let (id, _) = c.add(&new_photo("/p/a.ARW", None), None).unwrap();
    let newer = EditRecipe {
        exposure: 2.0,
        ..Default::default()
    };
    let older = EditRecipe {
        exposure: 1.0,
        ..Default::default()
    };
    assert!(c.save_recipe_if(id, &newer, || true).unwrap());
    assert!(!c.save_recipe_if(id, &older, || false).unwrap());
    assert_eq!(c.recipe(id).unwrap(), newer);
    assert!(matches!(
        c.save_recipe_if(PhotoId(99), &older, || true),
        Err(CatalogError::NotFound(99))
    ));
}

#[test]
fn a_short_busy_timeout_fails_fast_while_another_connection_writes() {
    let path = temp_dir("short-busy").join("catalog.db");
    let mut writer = Catalog::open(&path).unwrap();
    let (id, _) = writer.add(&new_photo("/p/a.ARW", None), None).unwrap();
    let ui = Catalog::open(&path).unwrap();
    ui.set_busy_timeout(Duration::from_millis(20)).unwrap();
    let edits = EditRecipe {
        exposure: 1.0,
        ..Default::default()
    };
    // The writer holds the write lock while its check runs; the UI's save meanwhile must give
    // up quickly instead of waiting out the default 5 s.
    let saved = writer.save_recipe_if(id, &EditRecipe::default(), || {
        let started = std::time::Instant::now();
        assert!(ui.save_recipe(id, &edits).is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
        true
    });
    assert!(saved.unwrap());
    ui.save_recipe(id, &edits).unwrap();
    assert_eq!(writer.recipe(id).unwrap(), edits);
}

fn photo_at(path: &Path) -> NewPhoto {
    NewPhoto {
        path: path.to_path_buf(),
        file_size: 1,
        ..Default::default()
    }
}

/// The path text as stored in the catalog file, read past `Catalog`.
fn stored_paths(catalog_file: &Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(catalog_file).unwrap();
    let mut stmt = conn.prepare("SELECT path FROM photos ORDER BY id").unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn photos_inside_the_library_follow_it_to_a_new_place() {
    let base = temp_dir("library-moves");
    let library = create_library(&base.join("SSD")).unwrap();
    let inside = library.join("Photos/2026/2026-12-14/_DSC0001.ARW");
    let outside = base.join("elsewhere/_DSC0002.ARW");
    {
        let mut c = open_library(&library).unwrap();
        c.add(&photo_at(&inside), None).unwrap();
        c.add(&photo_at(&outside), None).unwrap();
        assert_eq!(c.find(&inside).unwrap(), Some(PhotoId(1)));
    }
    assert_eq!(
        stored_paths(&catalog_file(&library)),
        [
            "Photos/2026/2026-12-14/_DSC0001.ARW".to_string(),
            outside.display().to_string()
        ]
    );
    // The drive mounts under another name on the next computer.
    let moved = base.join("SSD 1").join(LIBRARY_FOLDER_NAME);
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&library, &moved).unwrap();
    let c = open_library(&moved).unwrap();
    let moved = moved.canonicalize().unwrap();
    let photos = c.photos().unwrap();
    let paths: Vec<&Path> = photos.iter().map(|p| p.path.as_path()).collect();
    assert!(paths.contains(&moved.join("Photos/2026/2026-12-14/_DSC0001.ARW").as_path()));
    assert!(paths.contains(&outside.as_path()));
    assert_eq!(
        c.find(&moved.join("Photos/2026/2026-12-14/_DSC0001.ARW"))
            .unwrap(),
        Some(PhotoId(1))
    );
}

#[test]
fn absolute_paths_inside_the_library_are_made_relative_on_open() {
    let base = temp_dir("relativize");
    let library = create_library(&base).unwrap();
    let file = catalog_file(&library);
    let inside = library.join("Photos/a.ARW");
    Catalog::open(&file)
        .unwrap()
        .add(&photo_at(&inside), None)
        .unwrap();
    // A catalog from before libraries stored the absolute path.
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute("UPDATE photos SET path = ?1", [inside.to_str().unwrap()])
        .unwrap();
    let c = Catalog::open(&file).unwrap();
    assert_eq!(stored_paths(&file), ["Photos/a.ARW"]);
    assert_eq!(c.photos().unwrap()[0].path, inside);
}

#[test]
fn a_library_keeps_its_id_and_is_found_under_another_name() {
    let base = temp_dir("library-id");
    let library = create_library(&base.join("PhotoSSD")).unwrap();
    let id = open_library(&library).unwrap().library_id().unwrap();
    assert_eq!(id.len(), 32);
    assert_eq!(
        Catalog::read_library_id(&catalog_file(&library)).as_deref(),
        Some(id.as_str())
    );
    let other = create_library(&base.join("Other")).unwrap();
    assert_ne!(open_library(&other).unwrap().library_id().unwrap(), id);
    std::fs::rename(base.join("PhotoSSD"), base.join("PhotoSSD 1")).unwrap();
    let volumes = [base.join("Other"), base.join("PhotoSSD 1"), base.join("gone")];
    assert_eq!(
        find_library(&volumes, &id),
        Some(base.join("PhotoSSD 1").join(LIBRARY_FOLDER_NAME))
    );
    assert_eq!(find_library(&volumes, "nope"), None);
}

#[test]
fn a_catalog_from_before_libraries_gets_an_id() {
    let file = temp_dir("v1-catalog").join(CATALOG_FILE_NAME);
    Catalog::open(&file).unwrap();
    // Turn it back into a schema 1 catalog, as PR 14 wrote them.
    let conn = rusqlite::Connection::open(&file).unwrap();
    conn.execute_batch(
        "DROP TABLE collection_photos; DROP TABLE collections; DROP TABLE photo_keywords; DROP TABLE keywords; \
         ALTER TABLE photos DROP COLUMN label; DROP TABLE snapshots; DROP TABLE history; \
         ALTER TABLE photos DROP COLUMN flag; \
         ALTER TABLE photos DROP COLUMN rating; DROP INDEX photos_same; \
         ALTER TABLE photos DROP COLUMN source_name; DROP TABLE library; PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(conn);
    assert_eq!(Catalog::read_library_id(&file), None);
    let id = Catalog::open(&file).unwrap().library_id().unwrap();
    assert_eq!(Catalog::read_library_id(&file), Some(id));
}

#[test]
fn creating_a_library_never_touches_an_existing_one() {
    let base = temp_dir("create-library");
    let library = create_library(&base).unwrap();
    assert_eq!(library, base.canonicalize().unwrap().join(LIBRARY_FOLDER_NAME));
    assert!(library.join(PHOTOS_FOLDER_NAME).is_dir());
    assert!(is_library(&library));
    assert!(matches!(
        create_library(&base),
        Err(CatalogError::LibraryExists(_))
    ));
    // Picking an empty folder already named "rawlab Library" uses it as it is.
    let named = base.join("x").join(LIBRARY_FOLDER_NAME);
    std::fs::create_dir_all(&named).unwrap();
    assert_eq!(create_library(&named).unwrap(), named.canonicalize().unwrap());
}

#[test]
fn opening_a_folder_that_is_not_a_library_fails_without_creating_one() {
    let base = temp_dir("not-a-library");
    assert!(matches!(open_library(&base), Err(CatalogError::NotALibrary(_))));
    assert!(matches!(
        open_library(&base.join("unplugged")),
        Err(CatalogError::NotALibrary(_))
    ));
    assert!(!base.join("unplugged").exists());
    assert!(!catalog_file(&base).exists());
}

#[test]
fn the_library_lock_keeps_out_a_second_computer() {
    let folder = temp_dir("lock");
    let mut mine = LibraryLock::acquire(&folder, "Air", 1_000, false).unwrap();
    // Opening it again from this same process is fine (re-opening after a refresh).
    LibraryLock::acquire(&folder, "Air", 1_001, false).unwrap();
    mine = {
        drop(mine);
        LibraryLock::acquire(&folder, "Air", 1_002, false).unwrap()
    };
    match LibraryLock::acquire(&folder, "Studio", 1_010, false) {
        Err(LockError::Held(owner)) => {
            assert_eq!(owner.host, "Air");
            assert_eq!(owner.since, 1_002);
        }
        other => panic!("expected Held, got {other:?}"),
    }
    mine.refresh(1_030).unwrap();
    assert_eq!(mine.heartbeat(), 1_030);
    // Still refused before the lock goes stale, taken after.
    assert!(LibraryLock::acquire(&folder, "Studio", 1_030 + LOCK_STALE_SECS - 1, false).is_err());
    let theirs = LibraryLock::acquire(&folder, "Studio", 1_030 + LOCK_STALE_SECS, false).unwrap();
    // The first computer notices on its next refresh, and leaves their lock alone on close.
    assert!(matches!(mine.refresh(1_200), Err(LockError::Held(o)) if o.host == "Studio"));
    drop(mine);
    assert!(folder.join(".rawlab-lock").exists());
    drop(theirs);
    assert!(!folder.join(".rawlab-lock").exists());
}

#[test]
fn a_fresh_lock_can_be_taken_over_when_the_user_confirms() {
    let folder = temp_dir("lock-take-over");
    let _other = LibraryLock::acquire(&folder, "Air", 1_000, false).unwrap();
    assert!(LibraryLock::acquire(&folder, "Studio", 1_001, false).is_err());
    LibraryLock::acquire(&folder, "Studio", 1_001, true).unwrap();
}

#[test]
fn checkpoint_leaves_the_catalog_file_complete() {
    let library = create_library(&temp_dir("checkpoint")).unwrap();
    let mut c = open_library(&library).unwrap();
    c.add(&photo_at(&library.join("Photos/a.ARW")), None).unwrap();
    let wal = library.join(format!("{CATALOG_FILE_NAME}-wal"));
    assert!(std::fs::metadata(&wal).unwrap().len() > 0);
    c.checkpoint().unwrap();
    assert_eq!(std::fs::metadata(&wal).unwrap().len(), 0);
    // A copy of the catalog file alone, without its log, has the photo.
    let copy = library.join("copy.db");
    std::fs::copy(catalog_file(&library), &copy).unwrap();
    let conn = rusqlite::Connection::open(&copy).unwrap();
    let n: i64 = conn
        .query_row("SELECT count(*) FROM photos", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn two_computers_opening_at_the_same_moment_get_one_lock() {
    for round in 0..100 {
        let folder = temp_dir(&format!("lock-race-{round}"));
        let start = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = ["Air", "Studio"]
            .into_iter()
            .map(|host| {
                let (folder, start) = (folder.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    LibraryLock::acquire(&folder, host, 1_000, false)
                        .map(std::mem::forget)
                        .is_ok()
                })
            })
            .collect();
        let won: usize = handles.into_iter().map(|h| usize::from(h.join().unwrap())).sum();
        assert_eq!(won, 1, "round {round}");
    }
}

mod copy_import {
    use std::sync::atomic::Ordering;

    use super::*;

    #[test]
    fn photos_go_into_a_folder_per_shooting_day() {
        assert_eq!(
            date_folder(Some("2026:12:14 09:30:00"), "2027-01-01"),
            PathBuf::from("2026/2026-12-14")
        );
        // No capture time, or a camera with no clock set: the import day.
        assert_eq!(date_folder(None, "2027-01-01"), PathBuf::from("2027/2027-01-01"));
        assert_eq!(
            date_folder(Some("0000:00:00 00:00:00"), "2027-01-01"),
            PathBuf::from("2027/2027-01-01")
        );
        assert_eq!(
            date_folder(Some("garbage"), "2027-01-01"),
            PathBuf::from("2027/2027-01-01")
        );
        // Month and day must be two digits each.
        assert_eq!(
            date_folder(Some("2026::1234 09:30"), "2027-01-01"),
            PathBuf::from("2027/2027-01-01")
        );
    }

    #[test]
    fn day_of_unix_time() {
        assert_eq!(day_of(0), "1970-01-01");
        assert_eq!(day_of(951_782_400), "2000-02-29");
        assert_eq!(day_of(1_797_206_400 + 86_399), "2026-12-14");
        assert_eq!(day_of(-1), "1969-12-31");
    }

    #[test]
    fn name_clashes_get_a_number_and_never_replace_a_file() {
        let folder = Path::new("/lib/Photos/2026/2026-12-14");
        let taken = |names: &'static [&'static str]| move |p: &Path| names.iter().any(|n| p.ends_with(n));
        assert_eq!(
            free_name(folder, "_DSC0001.ARW", taken(&[])),
            folder.join("_DSC0001.ARW")
        );
        assert_eq!(
            free_name(folder, "_DSC0001.ARW", taken(&["_DSC0001.ARW", "_DSC0001-2.ARW"])),
            folder.join("_DSC0001-3.ARW")
        );
        assert_eq!(
            free_name(folder, "README", taken(&["README"])),
            folder.join("README-2")
        );
    }

    #[test]
    fn a_verified_copy_matches_and_leaves_no_partial_file() {
        let dir = temp_dir("copy-verified");
        let source = dir.join("card/a.ARW");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&source, &data).unwrap();
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        let dest = dir.join("lib/a.ARW");
        let progress = CopyProgress::default();
        assert_eq!(copy_verified(&source, &dest, &progress), Ok(data.len() as u64));
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(progress.bytes_done.load(Ordering::Relaxed), data.len() as u64);
        assert!(!dir.join("lib/.a.ARW.partial").exists());
        // An existing file is never replaced.
        std::fs::write(&dest, b"mine").unwrap();
        assert!(copy_verified(&source, &dest, &progress).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"mine");
        assert!(!dir.join("lib/.a.ARW.partial").exists());
        // The card is untouched.
        assert_eq!(std::fs::read(&source).unwrap(), data);
    }

    #[test]
    fn a_cancelled_copy_removes_its_partial_file() {
        let dir = temp_dir("copy-cancel");
        std::fs::write(dir.join("a.ARW"), vec![1u8; 10]).unwrap();
        let progress = CopyProgress::default();
        progress.cancel.store(true, Ordering::Relaxed);
        assert!(copy_verified(&dir.join("a.ARW"), &dir.join("out.ARW"), &progress).is_err());
        assert!(!dir.join("out.ARW").exists());
        assert!(!dir.join(".out.ARW.partial").exists());
    }

    /// A card with a DCIM folder holding fake RAW files (contents are their names).
    fn card(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
        let dcim = dir.join("CARD").join(CAMERA_FOLDER).join("100MSDCF");
        std::fs::create_dir_all(&dcim).unwrap();
        for n in names {
            std::fs::write(dcim.join(n), n.as_bytes()).unwrap();
        }
        collect_raw_files(&[dir.join("CARD")], &["arw"])
    }

    #[test]
    fn cards_are_found_by_their_dcim_folder() {
        let dir = temp_dir("cards");
        card(&dir, &["a.arw"]);
        std::fs::create_dir_all(dir.join("SSD/Photos")).unwrap();
        let volumes = [dir.join("CARD"), dir.join("SSD"), dir.join("gone")];
        assert_eq!(card_volumes(&volumes), [dir.join("CARD")]);
    }

    #[test]
    fn copy_import_files_by_day_skips_known_photos_and_reports_failures() {
        let dir = temp_dir("copy-import");
        let files = card(
            &dir,
            &["_DSC0001.arw", "d2_DSC0002.arw", "undated.arw", "bad.arw"],
        );
        let library = create_library(&dir).unwrap();
        let mut catalog = open_library(&library).unwrap();
        let (photos, unreadable) = scan_card(&catalog, &files, &FakeDecoder);
        assert_eq!(photos.len(), 3);
        assert_eq!(unreadable.len(), 1);
        assert!(
            photos
                .iter()
                .all(|p| !p.already_imported && p.thumbnail.is_some())
        );
        let target = CopyTarget::ByDate(library.join(PHOTOS_FOLDER_NAME));
        let progress = CopyProgress::default();
        let report = copy_photos(&mut catalog, &photos, &target, "2026-12-14", &progress);
        assert_eq!(report.photos.len(), 3);
        assert!(report.failed.is_empty() && !report.cancelled);
        assert_eq!(progress.files_done.load(Ordering::Relaxed), 3);
        for rel in [
            "2026/2026-01-01/_DSC0001.arw",
            "2026/2026-01-02/d2_DSC0002.arw",
            "2026/2026-12-14/undated.arw",
        ] {
            assert!(library.join("Photos").join(rel).is_file(), "{rel}");
        }
        assert_eq!(report.folders.len(), 3);
        assert_eq!(
            report.bytes,
            ("_DSC0001.arw".len() + "d2_DSC0002.arw".len() + "undated.arw".len()) as u64
        );
        // Stored relative to the library, so they travel with it.
        let listed: Vec<PathBuf> = catalog.photos().unwrap().into_iter().map(|p| p.path).collect();
        assert!(listed.iter().all(|p| p.starts_with(&library)));
        // The same card again: everything is already in the library.
        let (again, _) = scan_card(&catalog, &files, &FakeDecoder);
        assert!(again.iter().all(|p| p.already_imported));
        let report = copy_photos(
            &mut catalog,
            &again,
            &target,
            "2026-12-14",
            &CopyProgress::default(),
        );
        assert_eq!((report.photos.len(), report.skipped), (0, 3));
        assert_eq!(catalog.photos().unwrap().len(), 3);
    }

    #[test]
    fn a_different_photo_with_the_same_name_gets_a_new_name() {
        let dir = temp_dir("copy-clash");
        let files = card(&dir, &["_DSC0001.arw"]);
        let library = create_library(&dir).unwrap();
        let mut catalog = open_library(&library).unwrap();
        let day = library.join("Photos/2026/2026-01-01");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("_DSC0001.arw"), b"another camera").unwrap();
        let (photos, _) = scan_card(&catalog, &files, &FakeDecoder);
        let target = CopyTarget::ByDate(library.join(PHOTOS_FOLDER_NAME));
        let report = copy_photos(
            &mut catalog,
            &photos,
            &target,
            "2026-12-14",
            &CopyProgress::default(),
        );
        assert_eq!(report.photos.len(), 1);
        assert_eq!(
            std::fs::read(day.join("_DSC0001.arw")).unwrap(),
            b"another camera"
        );
        assert_eq!(
            std::fs::read(day.join("_DSC0001-2.arw")).unwrap(),
            b"_DSC0001.arw"
        );
    }

    #[test]
    fn a_photo_renamed_on_a_clash_is_still_known_when_the_card_comes_back() {
        let dir = temp_dir("copy-clash-again");
        let files = card(&dir, &["_DSC0001.arw"]);
        let library = create_library(&dir).unwrap();
        let mut catalog = open_library(&library).unwrap();
        // Another camera's _DSC0001.arw is already in the library, so ours becomes -2.
        let day = library.join("Photos/2026/2026-01-01");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("_DSC0001.arw"), b"another camera").unwrap();
        let target = CopyTarget::ByDate(library.join(PHOTOS_FOLDER_NAME));
        let (photos, _) = scan_card(&catalog, &files, &FakeDecoder);
        let progress = CopyProgress::default();
        let report = copy_photos(&mut catalog, &photos, &target, "2026-12-14", &progress);
        assert_eq!(report.photos.len(), 1);
        assert!(day.join("_DSC0001-2.arw").exists());

        let (again, _) = scan_card(&catalog, &files, &FakeDecoder);
        assert!(
            again.iter().all(|p| p.already_imported),
            "the -2 copy is recognised"
        );
        let report = copy_photos(&mut catalog, &again, &target, "2026-12-14", &progress);
        assert_eq!((report.photos.len(), report.skipped), (0, 1));
        assert!(!day.join("_DSC0001-3.arw").exists());
    }

    #[test]
    fn cancelling_keeps_the_photos_already_copied() {
        let dir = temp_dir("copy-cancel-batch");
        let files = card(&dir, &["a.arw", "b.arw"]);
        let library = create_library(&dir).unwrap();
        let mut catalog = open_library(&library).unwrap();
        let (photos, _) = scan_card(&catalog, &files, &FakeDecoder);
        let target = CopyTarget::Folder(library.join("Photos/trip"));
        let progress = CopyProgress::default();
        let first = copy_photos(&mut catalog, &photos[..1], &target, "2026-12-14", &progress);
        progress.cancel.store(true, Ordering::Relaxed);
        let rest = copy_photos(&mut catalog, &photos[1..], &target, "2026-12-14", &progress);
        assert_eq!(first.photos.len(), 1);
        assert!(rest.cancelled && rest.photos.is_empty());
        assert_eq!(catalog.photos().unwrap().len(), 1);
        let left: Vec<_> = std::fs::read_dir(library.join("Photos/trip"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, ["a.arw"]);
    }
}

#[test]
fn a_worker_refreshes_the_lock_and_learns_of_a_take_over() {
    let folder = temp_dir("lock-refresher");
    let lock = LibraryLock::acquire(&folder, "Air", 1_000, false).unwrap();
    let refresher = lock.refresher();
    std::thread::spawn(move || refresher.refresh(1_030))
        .join()
        .unwrap()
        .unwrap();
    // The fresh heartbeat keeps the other computer out until it goes stale.
    assert!(LibraryLock::acquire(&folder, "Studio", 1_030 + LOCK_STALE_SECS - 1, false).is_err());
    let _theirs = LibraryLock::acquire(&folder, "Studio", 1_100, true).unwrap();
    assert!(matches!(lock.refresher().refresh(1_200), Err(LockError::Held(o)) if o.host == "Studio"));
    // A drive that went away is an I/O error, not a take-over.
    let gone = temp_dir("lock-refresher-gone");
    let lock = LibraryLock::acquire(&gone, "Air", 1_000, false).unwrap();
    std::fs::remove_dir_all(&gone).unwrap();
    assert!(matches!(lock.refresher().refresh(1_030), Err(LockError::Io(_))));
}

#[test]
fn a_lock_is_claimed_whole_and_leaves_no_temporary_file() {
    let folder = temp_dir("lock-whole");
    let lock = LibraryLock::acquire(&folder, "Air M2", 1_000, false).unwrap();
    let names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, [LOCK_FILE_NAME]);
    let text = std::fs::read_to_string(folder.join(LOCK_FILE_NAME)).unwrap();
    assert!(text.starts_with("host=Air M2\n"), "{text}");
    drop(lock);
    assert!(std::fs::read_dir(&folder).unwrap().next().is_none());
}

#[test]
fn the_heartbeat_keeps_the_lock_fresh_until_stopped_or_taken() {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, Ordering};
    let folder = temp_dir("lock-heartbeat");
    let lock = LibraryLock::acquire(&folder, "Air", 0, false).unwrap();
    // A fake clock that a one-second wait moves on, and a stop after three refreshes.
    let clock = Cell::new(0);
    let stop = AtomicBool::new(false);
    let mut refreshed = Vec::new();
    lock.refresher().keep_fresh(
        &stop,
        || clock.get(),
        |_| clock.set(clock.get() + 1),
        |result| {
            assert!(result.is_ok());
            refreshed.push(clock.get());
            if refreshed.len() == 3 {
                stop.store(true, Ordering::SeqCst);
            }
        },
    );
    assert_eq!(refreshed, [30, 60, 90]);
    // Still fresh for another computer long after the window last drew a frame.
    assert!(LibraryLock::acquire(&folder, "Studio", 90 + LOCK_STALE_SECS - 1, false).is_err());

    // Taken over: one Held report, then the heartbeat ends by itself.
    let _theirs = LibraryLock::acquire(&folder, "Studio", 100, true).unwrap();
    let mut reports = Vec::new();
    let stop = AtomicBool::new(false);
    lock.refresher()
        .keep_fresh(&stop, || 200, |_| {}, |r| reports.push(r));
    assert!(matches!(reports.as_slice(), [Err(LockError::Held(o))] if o.host == "Studio"));
}

#[test]
fn a_drive_seen_through_two_mount_folders_is_listed_once() {
    let dir = temp_dir("volumes");
    std::fs::create_dir_all(dir.join("CARD")).unwrap();
    std::fs::create_dir_all(dir.join("SSD")).unwrap();
    std::fs::write(dir.join("file.txt"), b"x").unwrap();
    // On Linux with no USER set, /media/<user> and /media are the same folder.
    let found = volumes_in(&[dir.clone(), dir.join(""), dir.join("missing")]);
    assert_eq!(found, [dir.join("CARD"), dir.join("SSD")]);
}
