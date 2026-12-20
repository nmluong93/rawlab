//! Export presets: the JPEG settings, where files go and how they are named, saved under a
//! name in the export presets folder next to the catalog.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::store::NamedPreset;
use crate::export::{FileSettings, MetadataOptions};

/// Folder name beside the catalog.
pub const EXPORT_PRESETS_DIR: &str = "Export Presets";

/// Where exported files go.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFolder {
    /// Next to each original.
    #[default]
    SameAsOriginal,
    /// One chosen folder.
    Folder(PathBuf),
}

/// What the export dialog sets, beyond the photos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    pub settings: FileSettings,
    pub folder: ExportFolder,
    /// File naming template, see [`crate::naming`].
    pub template: String,
    /// What metadata goes into the file, and the creator and copyright.
    pub metadata: MetadataOptions,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            settings: FileSettings::default(),
            folder: ExportFolder::default(),
            template: "{name}".into(),
            metadata: MetadataOptions::default(),
        }
    }
}

/// A saved export preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPreset {
    pub name: String,
    #[serde(default)]
    pub options: ExportOptions,
}

impl NamedPreset for ExportPreset {
    fn name(&self) -> &str {
        &self.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::Resize;
    use crate::presets::{load_presets, save_preset};

    #[test]
    fn export_presets_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "rawlab-export-presets-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let preset = ExportPreset {
            name: "Web 2048".into(),
            options: ExportOptions {
                settings: FileSettings {
                    quality: 80,
                    resize: Resize::LongEdge(2048),
                    ..FileSettings::default()
                },
                folder: ExportFolder::Folder(PathBuf::from("/exports/web")),
                template: "{date}_{seq}".into(),
                metadata: MetadataOptions {
                    copyright: "© 2026".into(),
                    ..Default::default()
                },
            },
        };
        save_preset(&dir, &preset).unwrap();
        let (list, errors) = load_presets::<ExportPreset>(&dir);
        assert!(errors.is_empty());
        assert_eq!(list, vec![preset]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let p: ExportPreset = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
        assert_eq!(p.options, ExportOptions::default());
        assert_eq!(p.options.template, "{name}");
    }
}
