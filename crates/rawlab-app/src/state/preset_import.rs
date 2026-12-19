//! Import Lightroom presets: which read presets to save under which names (never replacing a
//! preset already there), and the status line that reports what could not be imported.

use std::collections::BTreeSet;
use std::path::PathBuf;

use rawlab_core::lightroom::{ImportedPreset, LightroomError};
use rawlab_core::presets::{Preset, preset_file_name};

/// Unmapped settings named in the status line before "and N more".
const LISTED_SETTINGS: usize = 5;

/// What an import did, for the status line.
#[derive(Debug, Default, PartialEq)]
pub struct PresetImport {
    /// The presets to save, renamed where a name was taken.
    pub presets: Vec<Preset>,
    /// Files that could not be read, by file name, with the reason.
    pub failed: Vec<(String, String)>,
    /// Lightroom settings found in the presets that rawlab cannot use.
    pub unmapped: BTreeSet<String>,
}

/// Turn the files read into presets to save. A name already used, by a saved preset or an
/// earlier file of this import, gets a number: "Moody (2)". Names compare by the file they
/// are saved in, ignoring case as macOS does, so "B/W" and "B&W" (both `B_W.json`) clash.
pub fn plan_preset_import(
    read: Vec<(PathBuf, Result<ImportedPreset, LightroomError>)>,
    existing: &[&str],
) -> PresetImport {
    let mut taken: BTreeSet<String> = existing.iter().map(|n| file_key(n)).collect();
    let mut out = PresetImport::default();
    for (path, result) in read {
        match result {
            Ok(imported) => {
                let mut preset = imported.preset;
                preset.name = unique_name(&preset.name, &taken);
                taken.insert(file_key(&preset.name));
                out.unmapped.extend(imported.unmapped);
                out.presets.push(preset);
            }
            Err(e) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                out.failed.push((name, e.to_string()));
            }
        }
    }
    out
}

/// What decides whether two preset names are the same preset.
fn file_key(name: &str) -> String {
    preset_file_name(name).to_lowercase()
}

fn unique_name(name: &str, taken: &BTreeSet<String>) -> String {
    if !taken.contains(&file_key(name)) {
        return name.to_string();
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|candidate| !taken.contains(&file_key(candidate)))
        .expect("some number is free")
}

/// The status line after an import; `saved` presets were written.
pub fn preset_import_status(import: &PresetImport, saved: usize) -> String {
    let mut parts = Vec::new();
    parts.push(match saved {
        0 => "No presets were imported.".to_string(),
        1 => "Imported 1 Lightroom preset.".to_string(),
        n => format!("Imported {n} Lightroom presets."),
    });
    if !import.unmapped.is_empty() {
        let names: Vec<&str> = import
            .unmapped
            .iter()
            .take(LISTED_SETTINGS)
            .map(String::as_str)
            .collect();
        let more = import.unmapped.len().saturating_sub(LISTED_SETTINGS);
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        parts.push(format!(
            "Settings rawlab does not have were left out: {}{more}.",
            names.join(", ")
        ));
    }
    if let Some((file, reason)) = import.failed.first() {
        let others = import.failed.len() - 1;
        let others = match others {
            0 => String::new(),
            1 => " (and 1 other file)".to_string(),
            n => format!(" (and {n} other files)"),
        };
        parts.push(format!("Could not import {file}{others}: {reason}."));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use rawlab_core::lightroom::read_preset_text;

    use super::*;

    fn read(name: &str, extra: &str) -> (PathBuf, Result<ImportedPreset, LightroomError>) {
        let src = format!(
            r#"s = {{ title = "{name}", type = "Develop", value = {{ settings = {{ Exposure2012 = 1, {extra} }} }} }}"#
        );
        (
            PathBuf::from(format!("{name}.lrtemplate")),
            read_preset_text(&src, "lrtemplate", name),
        )
    }

    #[test]
    fn taken_names_get_a_number() {
        let plan = plan_preset_import(
            vec![read("Moody", ""), read("moody", ""), read("Clean", "")],
            &["Moody", "Moody (2)"],
        );
        let names: Vec<&str> = plan.presets.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Moody (3)", "moody (4)", "Clean"]);
    }

    #[test]
    fn names_saved_to_the_same_file_clash() {
        let plan = plan_preset_import(vec![read("B/W", ""), read("B:W", "")], &["B&W"]);
        let names: Vec<&str> = plan.presets.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["B/W (2)", "B:W (3)"]);
    }

    #[test]
    fn failures_and_left_out_settings_are_reported() {
        let bad = (
            PathBuf::from("/presets/broken.xmp"),
            read_preset_text("<rdf:RDF>", "xmp", "broken"),
        );
        let plan = plan_preset_import(
            vec![
                read("A", "Exposure = 1, FillLight = 20"),
                bad,
                read("B", "FillLight = 5"),
            ],
            &[],
        );
        assert_eq!(plan.presets.len(), 2);
        assert_eq!(plan.failed.len(), 1);
        assert_eq!(plan.failed[0].0, "broken.xmp");
        let status = preset_import_status(&plan, 2);
        assert!(status.starts_with("Imported 2 Lightroom presets."), "{status}");
        assert!(status.contains("left out: Exposure, FillLight."), "{status}");
        assert!(status.contains("Could not import broken.xmp: "), "{status}");
    }

    #[test]
    fn long_lists_are_shortened() {
        let import = PresetImport {
            unmapped: (0..8).map(|i| format!("Key{i}")).collect(),
            failed: vec![("a.xmp".into(), "bad".into()); 3],
            ..Default::default()
        };
        let status = preset_import_status(&import, 0);
        assert_eq!(
            status,
            "No presets were imported. Settings rawlab does not have were left out: \
             Key0, Key1, Key2, Key3, Key4 and 3 more. \
             Could not import a.xmp (and 2 other files): bad."
        );
        assert_eq!(
            preset_import_status(&PresetImport::default(), 1),
            "Imported 1 Lightroom preset."
        );
    }
}
