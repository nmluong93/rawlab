//! User presets: named groups of Develop settings, one JSON file each in the presets folder
//! next to the catalog (`~/Pictures/rawlab/Presets`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::recipe::{EditRecipe, ProcessVersion, SettingGroup, copy_settings};

/// Folder name beside the catalog.
pub const PRESETS_DIR: &str = "Presets";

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

/// A saved preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    /// The groups the preset sets; other settings of a photo are left alone.
    pub groups: Vec<SettingGroup>,
    pub settings: EditRecipe,
}

impl Preset {
    /// Apply to `recipe`: only the preset's groups change.
    pub fn apply(&self, recipe: &EditRecipe) -> EditRecipe {
        copy_settings(&self.settings, recipe, &self.groups)
    }
}

/// A file name for `name` that is safe on every platform.
fn file_name(name: &str) -> String {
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
pub fn save_preset(dir: &Path, preset: &Preset) -> Result<PathBuf, PresetError> {
    if preset.name.trim().is_empty() {
        return Err(PresetError::EmptyName);
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(file_name(&preset.name));
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(preset)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

/// Every readable preset in `dir`, sorted by name; unreadable files are skipped with a reason.
pub fn load_presets(dir: &Path) -> (Vec<Preset>, Vec<(PathBuf, String)>) {
    let mut presets = Vec::new();
    let mut errors = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (presets, errors);
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        match read_preset(&path) {
            Ok(p) => presets.push(p),
            Err(e) => errors.push((path, e.to_string())),
        }
    }
    presets.sort_by_key(|p| p.name.to_lowercase());
    (presets, errors)
}

fn read_preset(path: &Path) -> Result<Preset, PresetError> {
    let p: Preset = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    if ProcessVersion::from_number(p.settings.process_version).is_none() {
        return Err(PresetError::UnsupportedVersion(p.settings.process_version));
    }
    Ok(p)
}

/// Delete the preset called `name` from `dir`.
pub fn delete_preset(dir: &Path, name: &str) -> Result<(), PresetError> {
    std::fs::remove_file(dir.join(file_name(name)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "rawlab-presets-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn preset(name: &str) -> Preset {
        Preset {
            name: name.into(),
            groups: vec![SettingGroup::Presence],
            settings: EditRecipe {
                clarity: 25.0,
                exposure: 2.0,
                ..Default::default()
            },
        }
    }

    #[test]
    fn save_load_replace_and_delete() {
        let dir = temp_dir("roundtrip");
        save_preset(&dir, &preset("Punchy")).unwrap();
        save_preset(&dir, &preset("airy look")).unwrap();
        let mut changed = preset("Punchy");
        changed.settings.clarity = 40.0;
        save_preset(&dir, &changed).unwrap();
        let (list, errors) = load_presets(&dir);
        assert!(errors.is_empty());
        assert_eq!(
            list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["airy look", "Punchy"]
        );
        assert_eq!(list[1].settings.clarity, 40.0);
        delete_preset(&dir, "Punchy").unwrap();
        assert_eq!(load_presets(&dir).0.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn applying_changes_only_the_preset_groups() {
        let onto = EditRecipe {
            exposure: -1.0,
            ..Default::default()
        };
        let r = preset("x").apply(&onto);
        assert_eq!(r.clarity, 25.0);
        assert_eq!(r.exposure, -1.0);
    }

    #[test]
    fn names_become_safe_file_names_and_empty_is_refused() {
        assert_eq!(file_name("B/W: strong"), "B_W_ strong.json");
        let dir = temp_dir("empty");
        assert!(matches!(
            save_preset(&dir, &preset("  ")),
            Err(PresetError::EmptyName)
        ));
    }

    #[test]
    fn bad_and_future_files_are_reported_not_loaded() {
        let dir = temp_dir("bad");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("broken.json"), "{not json").unwrap();
        let mut future = preset("future");
        future.settings.process_version = 99;
        std::fs::write(dir.join("future.json"), serde_json::to_string(&future).unwrap()).unwrap();
        std::fs::write(dir.join("notes.txt"), "ignored").unwrap();
        let (list, errors) = load_presets(&dir);
        assert!(list.is_empty());
        assert_eq!(errors.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load_presets(&dir).0.len(), 0, "a missing folder is just empty");
    }
}
