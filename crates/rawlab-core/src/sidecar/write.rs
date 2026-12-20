//! Writing sidecars: one beside one original, and those of a list of catalog photos.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::document::{SidecarData, is_own_sidecar, sidecar_original, sidecar_xml};
use crate::catalog::{Catalog, PhotoId};
use crate::export::write_replacing;
use crate::recipe::EditRecipe;

/// The sidecar file name extension.
const SIDECAR_EXTENSION: &str = "xmp";

/// What happened when a sidecar was to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidecarWrite {
    /// The sidecar at this path was written (new, or replacing rawlab's own older one).
    Written(PathBuf),
    /// Another app's sidecar (or one of rawlab's another app changed) is here; left alone.
    KeptForeign(PathBuf),
    /// rawlab's sidecar here belongs to another original of the same name (`DSC01.DNG`
    /// beside `DSC01.ARW`); left alone.
    OtherOriginal(PathBuf),
    /// The original is not there (moved, or its drive is unplugged); nothing was written.
    MissingOriginal,
}

#[derive(Debug, thiserror::Error)]
pub enum SidecarError {
    #[error("{0} has no file name to put a sidecar beside")]
    NoFileName(String),
    #[error("could not write the sidecar {0}: {1}")]
    Io(String, std::io::Error),
}

/// The sidecar path of the original at `original`: the same name with `.xmp`.
pub fn sidecar_path(original: &Path) -> PathBuf {
    original.with_extension(SIDECAR_EXTENSION)
}

/// Write (or replace rawlab's own unchanged) sidecar beside `original`. Never writes to the
/// original, and never replaces a sidecar another app wrote or changed.
pub fn write_sidecar(original: &Path, data: &SidecarData) -> Result<SidecarWrite, SidecarError> {
    let path = sidecar_path(original);
    let named = original.file_stem().is_some() && original.file_name().is_some();
    if !named || path == original {
        return Err(SidecarError::NoFileName(original.display().to_string()));
    }
    if !original.is_file() {
        return Ok(SidecarWrite::MissingOriginal);
    }
    match std::fs::read(&path) {
        Ok(old) => {
            let old = String::from_utf8_lossy(&old);
            if !is_own_sidecar(&old) {
                return Ok(SidecarWrite::KeptForeign(path));
            }
            if sidecar_original(&old).as_deref() != Some(data.original) {
                return Ok(SidecarWrite::OtherOriginal(path));
            }
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(SidecarError::Io(path.display().to_string(), e));
        }
        Err(_) => {}
    }
    write_replacing(&path, sidecar_xml(data).as_bytes())
        .map_err(|e| SidecarError::Io(path.display().to_string(), e))?;
    Ok(SidecarWrite::Written(path))
}

/// What writing the sidecars of a list of photos did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SidecarReport {
    /// Sidecars written.
    pub written: usize,
    /// Photos whose `.xmp` is another app's, left alone, by file name.
    pub kept_foreign: Vec<String>,
    /// Photos whose `.xmp` is rawlab's for another original of the same name, by file name.
    pub other_original: Vec<String>,
    /// Photos whose original is not there, by file name.
    pub missing: Vec<String>,
    /// Virtual copies, which share their original's sidecar and are left out.
    pub copies: usize,
    /// Photos that failed, with why.
    pub failed: Vec<String>,
    /// The run stopped before the end (the library was closed).
    pub stopped: bool,
}

/// Write the sidecar of each catalog photo in `ids` while `keep_going`. `newer` holds edits
/// newer than the catalog's (not saved yet), which the sidecars carry instead.
pub fn write_for_photos(
    catalog: &Catalog,
    ids: &[PhotoId],
    newer: &HashMap<PhotoId, EditRecipe>,
    keep_going: impl Fn() -> bool,
) -> SidecarReport {
    let mut report = SidecarReport::default();
    for &id in ids {
        if !keep_going() {
            report.stopped = true;
            break;
        }
        let photo = match catalog.photo(id) {
            Ok(p) => p,
            Err(e) => {
                report.failed.push(e.to_string());
                continue;
            }
        };
        if photo.copy.is_some() {
            report.copies += 1;
            continue;
        }
        let recipe = match newer.get(&id) {
            Some(r) => Ok(Some(r.clone())),
            None => photo.edited.then(|| catalog.recipe(id)).transpose(),
        };
        let recipe = match recipe {
            Ok(r) => r.filter(|r| *r != EditRecipe::default()),
            Err(e) => {
                report.failed.push(format!("{}: {e}", photo.file_name));
                continue;
            }
        };
        let data = SidecarData {
            original: &photo.file_name,
            rating: photo.rating,
            flag: photo.flag,
            label: photo.label,
            keywords: &photo.keywords,
            recipe: recipe.as_ref(),
        };
        let name = photo.file_name.clone();
        match write_sidecar(&photo.path, &data) {
            Ok(SidecarWrite::Written(_)) => report.written += 1,
            Ok(SidecarWrite::KeptForeign(_)) => report.kept_foreign.push(name),
            Ok(SidecarWrite::OtherOriginal(_)) => report.other_original.push(name),
            Ok(SidecarWrite::MissingOriginal) => report.missing.push(name),
            Err(e) => report.failed.push(format!("{name}: {e}")),
        }
    }
    report
}
