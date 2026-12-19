//! The preset file store: one pretty JSON file per named preset in a folder, written
//! atomically, listed by name, with unreadable files reported instead of loaded.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

#[derive(Debug, thiserror::Error)]
pub enum PresetError {
    #[error("preset file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid preset: {0}")]
    Json(#[from] serde_json::Error),
    #[error("a preset needs a name")]
    EmptyName,
    #[error("preset uses process version {0}, which this build does not know")]
    UnsupportedVersion(u32),
}

/// A preset kind the store can keep.
pub trait NamedPreset: Serialize + DeserializeOwned {
    fn name(&self) -> &str;

    /// Refuse a preset this build cannot use (checked on load).
    fn check(&self) -> Result<(), PresetError> {
        Ok(())
    }
}

/// The file a preset named `name` is saved in: safe on every platform. Two names with the
/// same file name are the same preset.
pub fn preset_file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{}.json", clean.trim())
}

/// Save `preset` in `dir` (created if needed), replacing a preset of the same name.
pub fn save_preset<P: NamedPreset>(dir: &Path, preset: &P) -> Result<PathBuf, PresetError> {
    if preset.name().trim().is_empty() {
        return Err(PresetError::EmptyName);
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(preset_file_name(preset.name()));
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(preset)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

/// Every readable preset in `dir`, sorted by name; unreadable files are skipped with a reason.
pub fn load_presets<P: NamedPreset>(dir: &Path) -> (Vec<P>, Vec<(PathBuf, String)>) {
    let mut presets: Vec<P> = Vec::new();
    let mut errors = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (presets, errors);
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        match read_preset::<P>(&path) {
            Ok(p) => presets.push(p),
            Err(e) => errors.push((path, e.to_string())),
        }
    }
    presets.sort_by_key(|p| p.name().to_lowercase());
    (presets, errors)
}

fn read_preset<P: NamedPreset>(path: &Path) -> Result<P, PresetError> {
    let p: P = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    p.check()?;
    Ok(p)
}

/// Delete the preset called `name` from `dir`.
pub fn delete_preset(dir: &Path, name: &str) -> Result<(), PresetError> {
    std::fs::remove_file(dir.join(preset_file_name(name)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_safe_file_names() {
        assert_eq!(preset_file_name("B/W: strong"), "B_W_ strong.json");
    }
}
