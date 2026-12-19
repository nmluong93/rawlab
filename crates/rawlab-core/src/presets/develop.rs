//! Develop presets: named groups of Develop settings, kept in the presets folder next to the
//! catalog (`~/Pictures/rawlab/Presets`).

use serde::{Deserialize, Serialize};

use super::store::{NamedPreset, PresetError};
use crate::lightroom::{LrSettings, map_settings};
use crate::recipe::{EditRecipe, ProcessVersion, SettingGroup, copy_settings};

/// Folder name beside the catalog.
pub const PRESETS_DIR: &str = "Presets";

/// A saved preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    /// The groups the preset sets; other settings of a photo are left alone.
    pub groups: Vec<SettingGroup>,
    pub settings: EditRecipe,
    /// For a preset imported from Lightroom, the settings it was made from. Applying it then
    /// changes only the sliders those settings name, as in Lightroom, not whole groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightroom: Option<LrSettings>,
}

impl Preset {
    /// Apply to `recipe`: only the preset's groups change (for an imported preset, only the
    /// sliders it names).
    pub fn apply(&self, recipe: &EditRecipe) -> EditRecipe {
        match &self.lightroom {
            Some(lr) => map_settings(lr, recipe).recipe,
            None => copy_settings(&self.settings, recipe, &self.groups),
        }
    }
}

impl NamedPreset for Preset {
    fn name(&self) -> &str {
        &self.name
    }

    /// A preset saved by a newer build may use math this one does not have.
    fn check(&self) -> Result<(), PresetError> {
        match ProcessVersion::from_number(self.settings.process_version) {
            Some(_) => Ok(()),
            None => Err(PresetError::UnsupportedVersion(self.settings.process_version)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::presets::{delete_preset, load_presets, save_preset};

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
            lightroom: None,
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
        let (list, errors) = load_presets::<Preset>(&dir);
        assert!(errors.is_empty());
        assert_eq!(
            list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["airy look", "Punchy"]
        );
        assert_eq!(list[1].settings.clarity, 40.0);
        delete_preset(&dir, "Punchy").unwrap();
        assert_eq!(load_presets::<Preset>(&dir).0.len(), 1);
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
    fn an_imported_preset_survives_saving_and_still_applies_key_by_key() {
        let dir = temp_dir("imported");
        let src = r#"<rdf:RDF><rdf:Description crs:Exposure2012="+1.00"/></rdf:RDF>"#;
        let mut imported = crate::lightroom::read_preset_text(src, "xmp", "Bright")
            .unwrap()
            .preset;
        save_preset(&dir, &imported).unwrap();
        let loaded = load_presets::<Preset>(&dir).0.remove(0);
        assert_eq!(loaded, imported);
        let onto = EditRecipe {
            contrast: 20.0,
            ..Default::default()
        };
        let r = loaded.apply(&onto);
        assert_eq!((r.exposure, r.contrast), (1.0, 20.0));
        // A preset saved before imports existed has no Lightroom settings and reads as before.
        imported.lightroom = None;
        let json = serde_json::to_string(&imported).unwrap();
        assert!(!json.contains("lightroom"));
        assert_eq!(serde_json::from_str::<Preset>(&json).unwrap(), imported);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_names_are_refused() {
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
        let (list, errors) = load_presets::<Preset>(&dir);
        assert!(list.is_empty());
        assert_eq!(errors.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            load_presets::<Preset>(&dir).0.len(),
            0,
            "a missing folder is just empty"
        );
    }
}
