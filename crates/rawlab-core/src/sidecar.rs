//! XMP sidecars: a `.xmp` file beside a photo's original (`DSC01.ARW` -> `DSC01.xmp`) that
//! carries its star rating, color label, pick or reject flag, keywords and rawlab edits. Other
//! photo apps read the rating, label and keywords from it, and the edits travel with the
//! original even without the catalog.
//!
//! A sidecar is written only when the user asks, as a separate file next to the original,
//! which is never opened for writing. An `.xmp` that rawlab did not write (one from Lightroom
//! or another app) is never replaced: it is left alone and reported. The edits are stored as
//! the recipe's own versioned JSON in rawlab's namespace, so they read back exactly; no
//! Camera Raw (`crs:`) settings are written, so other apps do not take rawlab's edits for
//! their own.

use std::path::{Path, PathBuf};

use crate::catalog::{ColorLabel, Flag};
use crate::export::{is_raw_path, write_replacing};
use crate::lightroom::decode_entities;
use crate::recipe::{EditRecipe, RecipeError};

/// The sidecar file name extension.
pub const SIDECAR_EXTENSION: &str = "xmp";
/// rawlab's XMP namespace. Only an identifier: nothing is ever fetched from it.
const NAMESPACE: &str = "http://rawlab.invalid/ns/1.0/";
/// What marks a sidecar as rawlab's own, so it may be replaced.
const MARKER: &str = "xmlns:rawlab=\"http://rawlab.invalid/ns/1.0/\"";
const RECIPE_OPEN: &str = "<rawlab:Recipe>";
const RECIPE_CLOSE: &str = "</rawlab:Recipe>";

/// What a sidecar says about one photo.
#[derive(Debug, Clone, Copy)]
pub struct SidecarData<'a> {
    /// Stars, 0 to 5.
    pub rating: u8,
    pub flag: Flag,
    pub label: ColorLabel,
    pub keywords: &'a [String],
    /// The photo's edits; `None` when it has none.
    pub recipe: Option<&'a EditRecipe>,
}

/// What happened when a sidecar was to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidecarWrite {
    /// The sidecar at this path was written (new, or replacing rawlab's older one).
    Written(PathBuf),
    /// Another app's sidecar is at this path; it was left alone.
    KeptForeign(PathBuf),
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

/// Write (or replace rawlab's own) sidecar beside `original`. Never writes to the original,
/// and never replaces a sidecar another app wrote.
pub fn write_sidecar(original: &Path, data: &SidecarData) -> Result<SidecarWrite, SidecarError> {
    let path = sidecar_path(original);
    if original.file_stem().is_none() || path == original || is_raw_path(&path) {
        return Err(SidecarError::NoFileName(original.display().to_string()));
    }
    match std::fs::read(&path) {
        Ok(old) if !is_rawlab_sidecar(&String::from_utf8_lossy(&old)) => {
            return Ok(SidecarWrite::KeptForeign(path));
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(SidecarError::Io(path.display().to_string(), e));
        }
        _ => {}
    }
    write_replacing(&path, sidecar_xml(data).as_bytes())
        .map_err(|e| SidecarError::Io(path.display().to_string(), e))?;
    Ok(SidecarWrite::Written(path))
}

/// Whether the XMP document `text` is a sidecar rawlab wrote.
pub fn is_rawlab_sidecar(text: &str) -> bool {
    text.contains(MARKER)
}

/// The edits stored in a rawlab sidecar: `None` when it holds none (or is not rawlab's), an
/// error when they cannot be read (from a newer rawlab, or damaged).
pub fn sidecar_recipe(text: &str) -> Option<Result<EditRecipe, RecipeError>> {
    if !is_rawlab_sidecar(text) {
        return None;
    }
    let start = text.find(RECIPE_OPEN)? + RECIPE_OPEN.len();
    let len = text[start..].find(RECIPE_CLOSE)?;
    Some(EditRecipe::from_json(&decode_entities(&text[start..start + len])))
}

/// The sidecar document for `data`.
pub fn sidecar_xml(data: &SidecarData) -> String {
    // A rejected photo is rated -1, as Bridge and other apps read it; rawlab keeps its stars.
    let xmp_rating = match data.flag {
        Flag::Reject => -1,
        _ => i32::from(data.rating),
    };
    let flag = match data.flag {
        Flag::Unflagged => "none",
        Flag::Pick => "pick",
        Flag::Reject => "reject",
    };
    let mut x = String::new();
    x.push_str("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    x.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"rawlab\">\n");
    x.push_str(" <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    x.push_str("  <rdf:Description rdf:about=\"\"\n");
    x.push_str("    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n");
    x.push_str("    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n");
    x.push_str(&format!("    xmlns:rawlab=\"{NAMESPACE}\"\n"));
    x.push_str("    xmp:CreatorTool=\"rawlab\"\n");
    x.push_str(&format!("    xmp:Rating=\"{xmp_rating}\"\n"));
    if data.label != ColorLabel::None {
        x.push_str(&format!("    xmp:Label=\"{}\"\n", data.label.name()));
    }
    x.push_str(&format!("    rawlab:Rating=\"{}\"\n", data.rating));
    x.push_str(&format!("    rawlab:Flag=\"{flag}\">\n"));
    if !data.keywords.is_empty() {
        x.push_str("   <dc:subject>\n    <rdf:Bag>\n");
        for k in data.keywords {
            x.push_str(&format!("     <rdf:li>{}</rdf:li>\n", escape(k)));
        }
        x.push_str("    </rdf:Bag>\n   </dc:subject>\n");
    }
    if let Some(recipe) = data.recipe {
        x.push_str(&format!(
            "   {RECIPE_OPEN}{}{RECIPE_CLOSE}\n",
            escape(&recipe.to_json())
        ));
    }
    x.push_str("  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n");
    x
}

/// `s` with the characters XML gives a meaning to replaced by entities.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rawlab-sidecar-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn keywords() -> Vec<String> {
        vec!["Tom & Jerry".into(), "<city>".into()]
    }

    #[test]
    fn the_sidecar_sits_beside_the_original_with_xmp() {
        assert_eq!(
            sidecar_path(Path::new("/p/DSC01.ARW")),
            PathBuf::from("/p/DSC01.xmp")
        );
        assert_eq!(sidecar_path(Path::new("/p/a.b.NEF")), PathBuf::from("/p/a.b.xmp"));
    }

    #[test]
    fn marks_keywords_and_edits_are_written_and_the_edits_read_back() {
        let recipe = EditRecipe {
            exposure: 0.75,
            contrast: -20.0,
            ..EditRecipe::default()
        };
        let kw = keywords();
        let xml = sidecar_xml(&SidecarData {
            rating: 4,
            flag: Flag::Pick,
            label: ColorLabel::Red,
            keywords: &kw,
            recipe: Some(&recipe),
        });
        assert!(xml.contains("xmp:Rating=\"4\""), "{xml}");
        assert!(xml.contains("xmp:Label=\"Red\""));
        assert!(xml.contains("rawlab:Flag=\"pick\""));
        assert!(xml.contains("<rdf:li>Tom &amp; Jerry</rdf:li>"));
        assert!(xml.contains("<rdf:li>&lt;city&gt;</rdf:li>"));
        assert!(!xml.contains("crs:"), "no Camera Raw settings");
        assert!(is_rawlab_sidecar(&xml));
        assert_eq!(sidecar_recipe(&xml).unwrap().unwrap(), recipe);
    }

    #[test]
    fn a_rejected_photo_is_rated_minus_one_and_keeps_its_stars() {
        let xml = sidecar_xml(&SidecarData {
            rating: 3,
            flag: Flag::Reject,
            label: ColorLabel::None,
            keywords: &[],
            recipe: None,
        });
        assert!(xml.contains("xmp:Rating=\"-1\""));
        assert!(xml.contains("rawlab:Rating=\"3\""));
        assert!(!xml.contains("xmp:Label"));
        assert!(!xml.contains("dc:subject"));
        assert!(sidecar_recipe(&xml).is_none(), "no edits, no recipe");
    }

    #[test]
    fn writing_replaces_rawlabs_own_sidecar_but_never_another_apps() {
        let dir = folder("write");
        let original = dir.join("DSC01.ARW");
        std::fs::write(&original, b"raw bytes").unwrap();
        let data = |rating| SidecarData {
            rating,
            flag: Flag::Unflagged,
            label: ColorLabel::Green,
            keywords: &[],
            recipe: None,
        };
        let path = dir.join("DSC01.xmp");
        assert_eq!(
            write_sidecar(&original, &data(2)).unwrap(),
            SidecarWrite::Written(path.clone())
        );
        assert_eq!(
            write_sidecar(&original, &data(5)).unwrap(),
            SidecarWrite::Written(path.clone())
        );
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("xmp:Rating=\"5\"")
        );
        assert_eq!(
            std::fs::read(&original).unwrap(),
            b"raw bytes",
            "the original is untouched"
        );

        let other = dir.join("DSC02.ARW");
        let foreign = dir.join("DSC02.xmp");
        let lightroom = "<x:xmpmeta xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\"/>";
        std::fs::write(&foreign, lightroom).unwrap();
        assert_eq!(
            write_sidecar(&other, &data(1)).unwrap(),
            SidecarWrite::KeptForeign(foreign.clone())
        );
        assert_eq!(std::fs::read_to_string(&foreign).unwrap(), lightroom);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_path_without_a_name_or_that_is_itself_xmp_is_refused() {
        let data = SidecarData {
            rating: 0,
            flag: Flag::Unflagged,
            label: ColorLabel::None,
            keywords: &[],
            recipe: None,
        };
        assert!(write_sidecar(Path::new("/"), &data).is_err());
        let dir = folder("self");
        let xmp = dir.join("photo.xmp");
        std::fs::write(&xmp, b"mine").unwrap();
        assert!(write_sidecar(&xmp, &data).is_err());
        assert_eq!(std::fs::read(&xmp).unwrap(), b"mine");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_recipe_is_an_error_not_a_panic() {
        let xml = format!("<a {MARKER}>{RECIPE_OPEN}{{not json{RECIPE_CLOSE}</a>");
        assert!(sidecar_recipe(&xml).unwrap().is_err());
        assert!(sidecar_recipe("<a>{RECIPE_OPEN}{}{RECIPE_CLOSE}</a>").is_none());
    }
}
