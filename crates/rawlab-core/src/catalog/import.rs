//! Import: find the RAW files the user picked (files, or folders searched recursively) and add
//! them to a catalog with a thumbnail from the camera's embedded preview. Nothing is decoded
//! in full and the originals are only read.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::decode::{Orientation, PhotoSummary, RawDecoder};
use crate::export::PixelLayout;

use super::thumbnail::{THUMBNAIL_SIDE, encode_thumbnail, preview_thumbnail};
use super::{Catalog, CatalogError, NewPhoto, PhotoId};

/// Files read at once during import.
const IMPORT_THREADS: usize = 4;

/// What an import did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ImportReport {
    /// Every imported or already-present photo, in the order of the files given.
    pub photos: Vec<PhotoId>,
    /// How many of `photos` were added now (the rest were already in the catalog).
    pub added: usize,
    /// Files that could not be imported, with the reason.
    pub failed: Vec<(PathBuf, String)>,
}

/// The RAW files among `inputs`: files whose extension is in `extensions` (lowercase, any case
/// on disk), and such files inside folders, searched recursively. Hidden files and folders are
/// skipped and symbolic links to folders are not followed (no loops). Paths come back
/// canonical, sorted and without duplicates.
pub fn collect_raw_files(inputs: &[PathBuf], extensions: &[&str]) -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    for input in inputs {
        let Ok(path) = input.canonicalize() else { continue };
        if path.is_dir() {
            walk(&path, extensions, &mut found);
        } else if has_extension(&path, extensions) {
            found.insert(path);
        }
    }
    found.into_iter().collect()
}

fn walk(dir: &Path, extensions: &[&str], found: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        // `file_type` does not follow symbolic links.
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, extensions, found);
        } else if has_extension(&path, extensions) {
            // A link to a RAW file is imported under the file's real path.
            if let Ok(real) = path.canonicalize()
                && real.is_file()
            {
                found.insert(real);
            }
        }
    }
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.contains(&e.to_ascii_lowercase().as_str()))
}

/// Add `files` (canonical paths, as [`collect_raw_files`] returns them) to `catalog`. Files
/// already in the catalog keep their edits. Files are read in parallel; one that fails is
/// reported and the rest still import.
pub fn import_files(catalog: &mut Catalog, files: &[PathBuf], decoder: &dyn RawDecoder) -> ImportReport {
    import_files_while(catalog, files, decoder, || true)
}

/// [`import_files`], but nothing more is written once `keep_going` turns false (the library
/// was taken over by another computer): the remaining files are left out of the report.
pub fn import_files_while(
    catalog: &mut Catalog,
    files: &[PathBuf],
    decoder: &dyn RawDecoder,
    keep_going: impl Fn() -> bool,
) -> ImportReport {
    let mut report = ImportReport::default();
    // Look up existing photos first, so re-importing a folder reads only the new files.
    let found: Vec<Found> = files
        .iter()
        .map(|f| match catalog.find(f) {
            Ok(Some(id)) => Found::Known(id),
            Ok(None) => Found::New,
            // A catalog that cannot be searched fails the file now, before it is read.
            Err(e) => Found::Read(Err(e.to_string())),
        })
        .collect();
    let read = || -> Vec<Found> {
        files
            .par_iter()
            .zip(found)
            .map(|(file, found)| match found {
                Found::New => Found::Read(read_photo(file, decoder)),
                known => known,
            })
            .collect()
    };
    let found = in_import_pool(read);
    for (file, found) in files.iter().zip(found) {
        if !keep_going() {
            break;
        }
        let result = match found {
            Found::Known(id) => Ok((id, false)),
            Found::Read(Ok((photo, thumb))) => {
                catalog.add(&photo, thumb.as_deref()).map_err(|e| e.to_string())
            }
            Found::Read(Err(e)) => Err(e),
            Found::New => Err("the file was not read".into()),
        };
        match result {
            Ok((id, added)) => {
                report.photos.push(id);
                report.added += usize::from(added);
            }
            Err(e) => report.failed.push((file.clone(), e)),
        }
    }
    report
}

impl Catalog {
    /// Run `work` so that all its writes land together or none do: a failure part way rolls
    /// back what it wrote. Used to add a photo with its marks and edits as one step.
    pub(crate) fn atomically<T>(
        &mut self,
        work: impl FnOnce(&mut Catalog) -> Result<T, CatalogError>,
    ) -> Result<T, CatalogError> {
        self.conn.execute_batch("SAVEPOINT atomically")?;
        match work(self) {
            Ok(v) => {
                self.conn.execute_batch("RELEASE atomically")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self
                    .conn
                    .execute_batch("ROLLBACK TO atomically; RELEASE atomically");
                Err(e)
            }
        }
    }

    /// Run SQL on the catalog, for tests that need to make a write fail.
    #[cfg(test)]
    pub(crate) fn execute_for_test(&self, sql: &str) {
        self.conn.execute_batch(sql).expect("test SQL");
    }
}

/// Run `work` on the import thread pool: a few files at a time, since each read holds the
/// whole RAW and its decoded preview in memory.
pub(crate) fn in_import_pool<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    match rayon::ThreadPoolBuilder::new()
        .num_threads(IMPORT_THREADS)
        .build()
    {
        Ok(pool) => pool.install(work),
        Err(_) => work(),
    }
}

/// One file during import: already in the catalog, not yet read, or read.
enum Found {
    Known(PhotoId),
    New,
    Read(Result<ReadPhoto, String>),
}

/// Catalog facts and an encoded thumbnail (JPEG) for one file.
pub(crate) type ReadPhoto = (NewPhoto, Option<Vec<u8>>);

/// How a photo's stored image lies: its orientation and its width / height before turning
/// (from the embedded preview; `None` without one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PhotoShape {
    pub orientation: Orientation,
    pub aspect: Option<f32>,
}

pub(super) fn read_photo(file: &Path, decoder: &dyn RawDecoder) -> Result<ReadPhoto, String> {
    read_photo_shaped(file, decoder).map(|(photo, _)| photo)
}

/// [`read_photo`], and the photo's [`PhotoShape`] from the same read.
pub(crate) fn read_photo_shaped(
    file: &Path,
    decoder: &dyn RawDecoder,
) -> Result<(ReadPhoto, PhotoShape), String> {
    let file_size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    let mut summary = decoder.read_summary(file).map_err(|e| e.to_string())?;
    let shape = PhotoShape {
        orientation: summary.orientation,
        aspect: summary
            .preview
            .as_ref()
            .filter(|p| p.width > 0 && p.height > 0)
            .map(|p| p.width as f32 / p.height as f32),
    };
    let thumb = summary_thumbnail(&mut summary);
    let camera = Some(summary.camera_name()).filter(|c| !c.is_empty());
    Ok((
        (
            NewPhoto {
                path: file.to_path_buf(),
                file_size,
                camera,
                lens: summary.lens,
                captured: summary.captured,
            },
            thumb,
        ),
        shape,
    ))
}

/// The embedded preview as a stored thumbnail. A file without a usable preview gets none; the
/// app renders one when the photo is first opened.
fn summary_thumbnail(summary: &mut PhotoSummary) -> Option<Vec<u8>> {
    let preview = summary.preview.take()?;
    let t = preview_thumbnail(preview, summary.orientation, THUMBNAIL_SIDE);
    if t.width == 0 {
        return None;
    }
    encode_thumbnail(t.width, t.height, &t.rgb, PixelLayout::Rgb8).ok()
}
