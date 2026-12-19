//! Reading a Lightroom Develop preset file (`.xmp`, or the older `.lrtemplate`) into a rawlab
//! [`Preset`]. The preset keeps the Lightroom settings it came from, so applying it changes
//! only the sliders the file names.

use std::path::Path;

use super::error::LightroomError;
use super::lua::{self, Lua};
use super::mapping::map_settings;
use super::settings::LrSettings;
use super::xmp::read_xmp;
use crate::presets::Preset;
use crate::recipe::EditRecipe;

/// File extensions of Lightroom Develop presets, lower case.
pub const PRESET_EXTENSIONS: [&str; 2] = ["xmp", "lrtemplate"];

/// Largest preset file read; real ones are a few kilobytes.
const MAX_PRESET_BYTES: u64 = 4 * 1024 * 1024;

/// A preset read from a Lightroom file, and the settings in it rawlab cannot use.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedPreset {
    pub preset: Preset,
    /// Lightroom keys that change something but were not imported, sorted.
    pub unmapped: Vec<String>,
}

/// Read the preset file at `path`. The file is only read.
pub fn read_preset(path: &Path) -> Result<ImportedPreset, LightroomError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !PRESET_EXTENSIONS.contains(&ext.as_str()) {
        return Err(LightroomError::UnknownKind);
    }
    if std::fs::metadata(path)?.len() > MAX_PRESET_BYTES {
        return Err(LightroomError::TooLarge);
    }
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported preset");
    read_preset_text(&text, &ext, stem)
}

/// Read a preset from its text. `ext` is `xmp` or `lrtemplate`; `fallback_name` names the
/// preset when the file does not.
pub fn read_preset_text(
    text: &str,
    ext: &str,
    fallback_name: &str,
) -> Result<ImportedPreset, LightroomError> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let (settings, name) = match ext {
        "xmp" => {
            let x = read_xmp(text).map_err(LightroomError::Malformed)?;
            match x.settings.text("PresetType") {
                Some("Look") => return Err(LightroomError::Profile),
                Some("Normal") | None => {}
                Some(_) => return Err(LightroomError::NotDevelop),
            }
            (x.settings, x.name)
        }
        "lrtemplate" => read_template(text)?,
        _ => return Err(LightroomError::UnknownKind),
    };
    if settings.is_empty() {
        return Err(LightroomError::Empty);
    }
    let mut mapped = map_settings(&settings, &EditRecipe::default());
    // A crop depends on each photo's shape, so presets do not carry one.
    if settings.number("HasCrop") == Some(1.0) {
        mapped.unmapped.push("Crop".into());
        mapped.unmapped.sort();
    }
    let name = name
        .map(|n| display_name(&n))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| fallback_name.trim().to_string());
    Ok(ImportedPreset {
        preset: Preset {
            name,
            groups: mapped.groups,
            settings: mapped.recipe,
            lightroom: Some(settings),
        },
        unmapped: mapped.unmapped,
    })
}

/// An `.lrtemplate`: `s = { title = ..., type = "Develop", value = { settings = {...} } }`.
fn read_template(text: &str) -> Result<(LrSettings, Option<String>), LightroomError> {
    let Lua::Table(t) = lua::parse(text).map_err(LightroomError::Malformed)? else {
        return Err(LightroomError::Malformed("not a table".into()));
    };
    if t.str("type").is_some_and(|k| k != "Develop") {
        return Err(LightroomError::NotDevelop);
    }
    let settings = t
        .table("value")
        .and_then(|v| v.table("settings"))
        .ok_or(LightroomError::Empty)?
        .to_settings();
    Ok((settings, t.str("title").map(str::to_string)))
}

/// Lightroom's own presets are named by a translation key, `$$$/Path/Key=Name`: keep the name.
fn display_name(raw: &str) -> String {
    let name = match raw.strip_prefix("$$$/") {
        Some(rest) => rest.split_once('=').map_or(rest, |(_, n)| n),
        None => raw,
    };
    name.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::SettingGroup;

    const XMP: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    crs:PresetType="Normal" crs:Version="15.0" crs:ProcessVersion="11.0"
    crs:Exposure2012="+0.30" crs:Highlights2012="-45" crs:ConvertToGrayscale="True">
   <crs:Name><rdf:Alt><rdf:li xml:lang="x-default">Film Fade</rdf:li></rdf:Alt></crs:Name>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#;

    #[test]
    fn an_xmp_preset_becomes_a_rawlab_preset() {
        let p = read_preset_text(XMP, "xmp", "file name").unwrap();
        assert_eq!(p.preset.name, "Film Fade");
        assert_eq!(p.preset.groups, [SettingGroup::Tone]);
        assert_eq!(
            (p.preset.settings.exposure, p.preset.settings.highlights),
            (0.3, -45.0)
        );
        assert_eq!(p.unmapped, ["ConvertToGrayscale"]);
    }

    #[test]
    fn applying_an_imported_preset_changes_only_its_sliders() {
        let p = read_preset_text(XMP, "xmp", "x").unwrap().preset;
        let onto = EditRecipe {
            contrast: 25.0,
            shadows: 10.0,
            ..Default::default()
        };
        let r = p.apply(&onto);
        assert_eq!((r.exposure, r.highlights), (0.3, -45.0));
        assert_eq!(
            (r.contrast, r.shadows),
            (25.0, 10.0),
            "same group, not in the preset"
        );
    }

    #[test]
    fn an_lrtemplate_preset_is_read_and_named_by_its_title() {
        let src = r#"s = { title = "$$$/Presets/Grit=Grit", type = "Develop",
            value = { settings = { Clarity2012 = 30, Vibrance = -10 } }, version = 0 }"#;
        let p = read_preset_text(src, "lrtemplate", "fallback").unwrap();
        assert_eq!(p.preset.name, "Grit");
        assert_eq!(
            (p.preset.settings.clarity, p.preset.settings.vibrance),
            (30.0, -10.0)
        );
        assert_eq!(p.preset.groups, [SettingGroup::Presence]);
    }

    #[test]
    fn a_crop_in_a_preset_is_reported_not_applied() {
        let src = r#"<rdf:RDF><rdf:Description crs:HasCrop="True" crs:CropLeft="0.1"
            crs:CropTop="0" crs:CropRight="1" crs:CropBottom="1" crs:Exposure2012="1"/></rdf:RDF>"#;
        let p = read_preset_text(src, "xmp", "x").unwrap();
        assert_eq!(p.unmapped, ["Crop"]);
        assert!(p.preset.settings.crop.is_identity());
    }

    #[test]
    fn a_byte_order_mark_is_skipped() {
        let src = "\u{FEFF}s = { type = \"Develop\", value = { settings = { Dehaze = 5 } } }";
        assert_eq!(
            read_preset_text(src, "lrtemplate", "x")
                .unwrap()
                .preset
                .settings
                .dehaze,
            5.0
        );
    }

    #[test]
    fn a_preset_with_odd_curve_values_still_saves_and_loads() {
        let src = r#"<rdf:RDF><rdf:Description crs:Exposure2012="1"><crs:ToneCurvePV2012>
            <rdf:Seq><rdf:li>0, NaN</rdf:li><rdf:li>255, 255</rdf:li></rdf:Seq>
            </crs:ToneCurvePV2012></rdf:Description></rdf:RDF>"#;
        let p = read_preset_text(src, "xmp", "x").unwrap();
        assert_eq!(p.unmapped, ["ToneCurvePV2012"]);
        let json = serde_json::to_string(&p.preset).unwrap();
        assert_eq!(serde_json::from_str::<Preset>(&json).unwrap(), p.preset);
    }

    #[test]
    fn a_preset_without_a_name_takes_the_file_name() {
        let src = r#"<rdf:RDF><rdf:Description crs:Dehaze="12"/></rdf:RDF>"#;
        assert_eq!(
            read_preset_text(src, "xmp", " Haze ").unwrap().preset.name,
            "Haze"
        );
    }

    #[test]
    fn profiles_other_kinds_and_empty_files_are_refused() {
        let look = r#"<rdf:RDF><rdf:Description crs:PresetType="Look" crs:Contrast2012="5"/></rdf:RDF>"#;
        assert!(matches!(
            read_preset_text(look, "xmp", "x"),
            Err(LightroomError::Profile)
        ));
        let other = r#"<rdf:RDF><rdf:Description crs:PresetType="Other" crs:Contrast2012="5"/></rdf:RDF>"#;
        assert!(matches!(
            read_preset_text(other, "xmp", "x"),
            Err(LightroomError::NotDevelop)
        ));
        let empty = r#"<rdf:RDF><rdf:Description rdf:about=""/></rdf:RDF>"#;
        assert!(matches!(
            read_preset_text(empty, "xmp", "x"),
            Err(LightroomError::Empty)
        ));
        let filter = r#"s = { type = "Filter", value = { settings = { Exposure2012 = 1 } } }"#;
        assert!(matches!(
            read_preset_text(filter, "lrtemplate", "x"),
            Err(LightroomError::NotDevelop)
        ));
        assert!(matches!(
            read_preset_text("s = {", "lrtemplate", "x"),
            Err(LightroomError::Malformed(_))
        ));
    }

    #[test]
    fn files_are_read_by_extension_and_left_unchanged() {
        let dir = std::env::temp_dir().join(format!(
            "rawlab-lr-preset-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Film Fade.XMP");
        std::fs::write(&path, XMP).unwrap();
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(read_preset(&path).unwrap().preset.name, "Film Fade");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), XMP);
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), before);
        let txt = dir.join("notes.txt");
        std::fs::write(&txt, "x").unwrap();
        assert!(matches!(read_preset(&txt), Err(LightroomError::UnknownKind)));
        assert!(matches!(
            read_preset(&dir.join("missing.xmp")),
            Err(LightroomError::Io(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
