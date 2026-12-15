//! Copy import: read a card, plan where each photo goes in the library (dated folders, no
//! name clashes, photos already imported skipped), and copy each file with a check, so the
//! catalog only ever lists photos that are fully on disk. The card is only read.

use std::collections::BTreeSet;
use std::hash::Hasher;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use rayon::prelude::*;

use crate::decode::RawDecoder;

use super::import::{in_import_pool, read_photo};
use super::{Catalog, NewPhoto, PhotoId};

/// One photo found on a card, read but not copied yet.
#[derive(Debug, Clone, PartialEq)]
pub struct CardPhoto {
    /// What the catalog will know about it; `path` is still the file on the card.
    pub photo: NewPhoto,
    /// Thumbnail (JPEG) from the camera's embedded preview.
    pub thumbnail: Option<Vec<u8>>,
    /// The library already has this shot (same name, size and capture time).
    pub already_imported: bool,
}

/// Read every file on a card (in parallel, previews only) and mark the photos the library
/// already has. Files that cannot be read are returned with the reason.
pub fn scan_card(
    catalog: &Catalog,
    files: &[PathBuf],
    decoder: &dyn RawDecoder,
) -> (Vec<CardPhoto>, Vec<(PathBuf, String)>) {
    let read: Vec<_> = in_import_pool(|| files.par_iter().map(|f| read_photo(f, decoder)).collect());
    let mut photos = Vec::new();
    let mut failed = Vec::new();
    for (file, result) in files.iter().zip(read) {
        match result {
            Ok((photo, thumbnail)) => {
                let name = file_name(&photo.path);
                let already_imported = catalog
                    .has_same_photo(&name, photo.file_size, photo.captured.as_deref())
                    .unwrap_or(false);
                photos.push(CardPhoto {
                    photo,
                    thumbnail,
                    already_imported,
                });
            }
            Err(e) => failed.push((file.clone(), e)),
        }
    }
    (photos, failed)
}

/// Where copied photos go.
#[derive(Debug, Clone, PartialEq)]
pub enum CopyTarget {
    /// Into `<folder>/<year>/<YYYY-MM-DD>/` by capture date (the library's `Photos` folder).
    ByDate(PathBuf),
    /// All into one folder.
    Folder(PathBuf),
}

/// The dated folder for a photo, relative to the photos folder: `2026/2026-12-14` from the
/// capture time the camera wrote (`2026:12:14 09:30:00`), or from `import_day` (`2026-12-14`)
/// when there is none.
pub fn date_folder(captured: Option<&str>, import_day: &str) -> PathBuf {
    let day = captured
        .and_then(|c| {
            let date = c.get(..10)?;
            let parts: Vec<&str> = date.split(':').collect();
            let ok = parts.len() == 3
                && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
                && parts.iter().map(|p| p.len()).eq([4, 2, 2])
                && parts[0] != "0000";
            ok.then(|| parts.join("-"))
        })
        .unwrap_or_else(|| import_day.to_string());
    let year = day.get(..4).unwrap_or("0000").to_string();
    PathBuf::from(year).join(day)
}

/// Today's date as `YYYY-MM-DD` (UTC) for Unix seconds `now`.
pub fn day_of(now: i64) -> String {
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = now.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// A path in `folder` for `name` that `taken` says is free: the name itself, else
/// `_DSC0001-2.ARW`, `_DSC0001-3.ARW`, and so on. An existing file is never replaced.
pub fn free_name(folder: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let first = folder.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..)
        .map(|n| folder.join(format!("{stem}-{n}{ext}")))
        .find(|p| !taken(p))
        .expect("an unused name exists")
}

/// Shared with the UI while a copy runs: how far it got, and a request to stop.
#[derive(Debug, Default)]
pub struct CopyProgress {
    pub files_done: AtomicUsize,
    pub bytes_done: AtomicU64,
    pub cancel: AtomicBool,
}

/// What a copy import did.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct CopyReport {
    /// The photos copied and added, in order.
    pub photos: Vec<PhotoId>,
    pub bytes: u64,
    /// The folders photos were copied into.
    pub folders: BTreeSet<PathBuf>,
    /// Photos the library already had, not copied again.
    pub skipped: usize,
    /// Files that could not be copied, with the reason; they can be imported again.
    pub failed: Vec<(PathBuf, String)>,
    /// Stopped by the user; every photo copied before that is kept.
    pub cancelled: bool,
}

/// Copy `photos` (those the user ticked) into the library and add each one once its copy is
/// verified. Photos marked `already_imported` are skipped. `import_day` dates photos without a
/// capture time.
pub fn copy_photos(
    catalog: &mut Catalog,
    photos: &[CardPhoto],
    target: &CopyTarget,
    import_day: &str,
    progress: &CopyProgress,
) -> CopyReport {
    let mut report = CopyReport::default();
    for card in photos {
        if progress.cancel.load(Ordering::Relaxed) {
            report.cancelled = true;
            break;
        }
        if card.already_imported {
            report.skipped += 1;
            continue;
        }
        let source = &card.photo.path;
        let folder = match target {
            CopyTarget::ByDate(root) => root.join(date_folder(card.photo.captured.as_deref(), import_day)),
            CopyTarget::Folder(folder) => folder.clone(),
        };
        let result = copy_one(catalog, card, &folder, progress);
        progress.files_done.fetch_add(1, Ordering::Relaxed);
        match result {
            Ok((id, bytes)) => {
                report.photos.push(id);
                report.bytes += bytes;
                report.folders.insert(folder);
            }
            // Stopped part way: the partial file is gone and this photo was not added.
            Err(_) if progress.cancel.load(Ordering::Relaxed) => {
                report.cancelled = true;
                break;
            }
            Err(e) => report.failed.push((source.clone(), e)),
        }
    }
    report
}

fn copy_one(
    catalog: &mut Catalog,
    card: &CardPhoto,
    folder: &Path,
    progress: &CopyProgress,
) -> Result<(PhotoId, u64), String> {
    let source = &card.photo.path;
    std::fs::create_dir_all(folder).map_err(|e| format!("could not create {}: {e}", folder.display()))?;
    let dest = free_name(folder, &file_name(source), |p| p.exists());
    let bytes = copy_verified(source, &dest, progress)?;
    let added = dest.canonicalize().map_err(|e| e.to_string()).and_then(|path| {
        let photo = NewPhoto {
            path,
            ..card.photo.clone()
        };
        let thumbnail = card.thumbnail.as_deref();
        catalog
            .add_copy(&photo, thumbnail, &file_name(source))
            .map_err(|e| e.to_string())
    });
    match added {
        Ok((id, _)) => Ok((id, bytes)),
        Err(e) => {
            // Our own copy, not an original: do not leave a photo the catalog does not list.
            let _ = std::fs::remove_file(&dest);
            Err(e)
        }
    }
}

/// Copy `source` to `dest` (which must not exist): write a hidden `.name.partial` beside it
/// while hashing, flush it to disk, read it back and compare (this catches a short or
/// mangled write; the read may come from the OS cache, so not a bad sector), and only then
/// give it its name. The name is given by hard link, which never replaces a file that
/// appeared meanwhile; drives without hard links (FAT, exFAT) rename after a last check.
/// Any failure, or a cancel, removes the partial file. Returns the bytes copied.
pub fn copy_verified(source: &Path, dest: &Path, progress: &CopyProgress) -> Result<u64, String> {
    let name = file_name(dest);
    let partial = dest.with_file_name(format!(".{name}.partial"));
    let result = write_and_check(source, &partial, progress).and_then(|bytes| {
        let exists = || format!("{} already exists", dest.display());
        match std::fs::hard_link(&partial, dest) {
            Ok(()) => {
                let _ = std::fs::remove_file(&partial);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(exists()),
            Err(_) if dest.exists() => return Err(exists()),
            Err(_) => std::fs::rename(&partial, dest).map_err(|e| e.to_string())?,
        }
        Ok(bytes)
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

const CHUNK: usize = 1 << 20;

fn write_and_check(source: &Path, partial: &Path, progress: &CopyProgress) -> Result<u64, String> {
    let read_err = |e: std::io::Error| format!("could not read {}: {e}", source.display());
    let write_err = |e: std::io::Error| format!("could not write {}: {e}", partial.display());
    let mut input = std::fs::File::open(source).map_err(read_err)?;
    let mut output = std::fs::File::create(partial).map_err(write_err)?;
    let mut hash = std::hash::DefaultHasher::new();
    let mut buf = vec![0u8; CHUNK];
    let mut bytes = 0u64;
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let n = input.read(&mut buf).map_err(read_err)?;
        if n == 0 {
            break;
        }
        hash.write(&buf[..n]);
        output.write_all(&buf[..n]).map_err(write_err)?;
        bytes += n as u64;
        progress.bytes_done.fetch_add(n as u64, Ordering::Relaxed);
    }
    output.sync_all().map_err(write_err)?;
    drop(output);
    if hash_file(partial).map_err(write_err)? != (hash.finish(), bytes) {
        return Err(format!("the copy of {} did not match the card", source.display()));
    }
    Ok(bytes)
}

fn hash_file(path: &Path) -> std::io::Result<(u64, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = std::hash::DefaultHasher::new();
    let mut buf = vec![0u8; CHUNK];
    let mut bytes = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok((hash.finish(), bytes));
        }
        hash.write(&buf[..n]);
        bytes += n as u64;
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
