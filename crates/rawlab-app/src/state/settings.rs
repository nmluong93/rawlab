//! Settings that belong to this computer, not to a library: which library was open
//! last, the recent ones, how the grid is sorted and how often catalogs are backed up. Kept in the user's settings folder, never inside the app bundle (an update
//! replaces it) and never inside a library (another computer has other settings).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rawlab_core::catalog::BackupSchedule;
use serde::{Deserialize, Serialize};

/// Recent libraries kept for the File menu.
pub const RECENT_LIBRARIES: usize = 5;

/// This computer's settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The library open when rawlab last quit; `None` after closing it or on first launch.
    pub last_library: Option<PathBuf>,
    /// Its ID, to find it again when its drive mounts under another name.
    pub last_library_id: Option<String>,
    /// Recently opened libraries, newest first.
    pub recent: Vec<PathBuf>,
    /// The folder copies went to last time, if the user picked one instead of the library's
    /// dated folders.
    pub copy_to: Option<PathBuf>,
    /// The Library grid's order. One this build cannot read (from a newer build) falls back
    /// to the default alone, keeping the other settings.
    #[serde(deserialize_with = "lenient")]
    pub library_sort: super::LibrarySort,
    /// How often the open library's catalog is backed up when it opens. A choice from a newer
    /// build falls back to the default alone.
    #[serde(deserialize_with = "lenient")]
    pub backup: BackupSchedule,
    /// The keys the user gave commands (only those changed).
    #[serde(deserialize_with = "lenient")]
    pub shortcuts: super::Keymap,
    /// The panels shown around the photo.
    #[serde(deserialize_with = "lenient")]
    pub panels: super::PanelLayout,
}

/// Read a value, or its default when this build cannot read it.
fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

impl Settings {
    /// Read settings; anything unreadable starts from the defaults rather than failing.
    pub fn from_json(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// A library was opened: open it again next launch and list it first in the recent ones.
    pub fn remember(&mut self, folder: &Path, id: Option<String>) {
        self.last_library = Some(folder.to_path_buf());
        self.last_library_id = id;
        self.recent.retain(|p| p != folder);
        self.recent.insert(0, folder.to_path_buf());
        self.recent.truncate(RECENT_LIBRARIES);
    }

    /// The library was closed on purpose: ask which one to open next launch.
    pub fn forget_last(&mut self) {
        self.last_library = None;
        self.last_library_id = None;
    }
}

/// Where this computer's settings file lives, for a home folder `home` on `os`
/// (`std::env::consts::OS`); `env` reads an environment variable.
pub fn settings_file(home: &Path, os: &str, env: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    let dir = match os {
        "macos" => home.join("Library/Application Support"),
        "windows" => env("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Roaming")),
        _ => env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config")),
    };
    dir.join("rawlab").join("settings.json")
}

/// Where the catalog lived before libraries (`~/Pictures/rawlab`). That folder already has
/// the shape of a library, so it is opened as one.
pub fn legacy_library_folder(home: &Path) -> PathBuf {
    home.join("Pictures").join("rawlab")
}

/// The folder suggested for a new library (`~/Pictures`; the library is a folder inside it).
pub fn suggested_library_parent(home: &Path) -> PathBuf {
    home.join("Pictures")
}

/// What to do at launch.
#[derive(Debug, Clone, PartialEq)]
pub enum Startup {
    /// Open this library.
    Open(PathBuf),
    /// The last library is not where it was (its drive is not plugged in, or mounted under
    /// another name): look for it by ID, else say so.
    Missing { folder: PathBuf, id: Option<String> },
    /// First launch: ask where the library should live.
    Choose,
}

/// Decide what to open at launch. `is_library` tells whether a folder holds a library.
pub fn startup(settings: &Settings, legacy: &Path, is_library: impl Fn(&Path) -> bool) -> Startup {
    match &settings.last_library {
        Some(folder) if is_library(folder) => Startup::Open(folder.clone()),
        Some(folder) => Startup::Missing {
            folder: folder.clone(),
            id: settings.last_library_id.clone(),
        },
        // Someone who used rawlab before libraries keeps their catalog without a question.
        None if settings.recent.is_empty() && is_library(legacy) => Startup::Open(legacy.to_path_buf()),
        None => Startup::Choose,
    }
}
