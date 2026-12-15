//! The library folder: one folder that holds the catalog file and the photos copied into it,
//! so it can live on any drive and be opened from any computer.

use std::path::{Path, PathBuf};

use super::{Catalog, CatalogError};

/// The folder name [`create_library`] makes, and looks for on each drive.
pub const LIBRARY_FOLDER_NAME: &str = "rawlab Library";
/// The catalog file inside a library folder.
pub const CATALOG_FILE_NAME: &str = "rawlab-catalog.db";
/// Where copied photos go inside a library folder.
pub const PHOTOS_FOLDER_NAME: &str = "Photos";

/// The catalog file of the library at `folder`.
pub fn catalog_file(folder: &Path) -> PathBuf {
    folder.join(CATALOG_FILE_NAME)
}

/// Whether `folder` holds a library (it has a catalog file).
pub fn is_library(folder: &Path) -> bool {
    catalog_file(folder).is_file()
}

/// Make a new, empty library inside `parent` (a folder named [`LIBRARY_FOLDER_NAME`]) and
/// return its folder. A `parent` that is itself an empty folder of that name is used as it
/// is. An existing library is never touched: that is an error, open it instead.
pub fn create_library(parent: &Path) -> Result<PathBuf, CatalogError> {
    let empty_named = parent.file_name().is_some_and(|n| n == LIBRARY_FOLDER_NAME)
        && std::fs::read_dir(parent).is_ok_and(|mut d| d.next().is_none());
    let folder = if empty_named {
        parent.to_path_buf()
    } else {
        parent.join(LIBRARY_FOLDER_NAME)
    };
    if is_library(&folder) {
        return Err(CatalogError::LibraryExists(folder.display().to_string()));
    }
    std::fs::create_dir_all(folder.join(PHOTOS_FOLDER_NAME))?;
    Catalog::open(&catalog_file(&folder))?;
    Ok(folder.canonicalize()?)
}

/// Open the library at `folder`. Unlike [`Catalog::open`] it never creates one: a folder
/// without a catalog file (a drive that is not plugged in, a wrong folder) is an error.
pub fn open_library(folder: &Path) -> Result<Catalog, CatalogError> {
    if !is_library(folder) {
        return Err(CatalogError::NotALibrary(folder.display().to_string()));
    }
    Catalog::open(&catalog_file(folder))
}

/// The library with ID `id` among `places`: each place is checked itself and for a
/// [`LIBRARY_FOLDER_NAME`] folder inside it. Finds a library whose drive mounted under another
/// name than last time.
pub fn find_library(places: &[PathBuf], id: &str) -> Option<PathBuf> {
    places
        .iter()
        .flat_map(|p| [p.clone(), p.join(LIBRARY_FOLDER_NAME)])
        .find(|folder| {
            is_library(folder) && Catalog::read_library_id(&catalog_file(folder)).as_deref() == Some(id)
        })
}

/// The folders where removable and external drives are mounted: `/Volumes/*` on macOS,
/// `/media/<user>/*` and `/run/media/<user>/*` on Linux. Empty elsewhere.
pub fn mounted_volumes() -> Vec<PathBuf> {
    let user = std::env::var("USER").unwrap_or_default();
    let parents: Vec<PathBuf> = if cfg!(target_os = "macos") {
        vec![PathBuf::from("/Volumes")]
    } else if cfg!(target_os = "linux") {
        let mut parents = vec![PathBuf::from("/media"), PathBuf::from("/mnt")];
        if !user.is_empty() {
            parents.push(Path::new("/media").join(&user));
            parents.push(Path::new("/run/media").join(&user));
        }
        parents
    } else {
        Vec::new()
    };
    volumes_in(&parents)
}

/// The folders inside `parents`, each listed once even when two parents are the same folder.
pub(super) fn volumes_in(parents: &[PathBuf]) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = parents
        .iter()
        .filter_map(|p| std::fs::read_dir(p).ok())
        .flat_map(|entries| entries.flatten().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .map(|p| p.components().collect())
        .collect();
    folders.sort();
    folders.dedup();
    folders
}
