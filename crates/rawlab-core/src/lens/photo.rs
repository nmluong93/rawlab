//! [`PhotoLens`]: what a decoded photo knows about its lens, and which profile applies.

use crate::recipe::ProfileLens;

use super::lensfun;
use super::profile::LensProfile;

/// Lens facts read when a photo is decoded. Kept with the frame's metadata, so lens corrections
/// resolve without the sensor data.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhotoLens {
    /// Correction data stored in the file (Sony ARW).
    pub embedded: Option<LensProfile>,
    /// Lens name, focal length (mm) and f-number from EXIF, when recorded. Manual lenses
    /// usually record none.
    pub lens_model: Option<String>,
    pub focal_mm: Option<f32>,
    pub f_number: Option<f32>,
    /// Camera crop factor from the lensfun camera list (1 = full frame).
    pub crop_factor: Option<f32>,
    /// The lensfun lens matched to `lens_model`.
    pub matched: Option<ProfileLens>,
    /// Measured lateral chromatic aberration (red and blue radius factors), for files whose
    /// lens data has no CA.
    pub auto_ca: Option<[f32; 2]>,
}

/// The EXIF lens name `raw`, or `None` when it is a placeholder rather than a name. Cameras
/// write placeholders such as `----` (Sony) or `0` when the lens has no electronics, as with
/// manual and most adapted lenses.
pub(crate) fn lens_name(raw: &str) -> Option<String> {
    let name = raw.trim().trim_matches(char::from(0)).trim();
    let placeholder = ["unknown", "none", "n/a", "na", "0"];
    (name.chars().any(|c| c.is_alphanumeric()) && !placeholder.contains(&name.to_ascii_lowercase().as_str()))
        .then(|| name.to_string())
}

impl PhotoLens {
    /// Match the lens against lensfun for a camera `make` / `model`. Called once at decode.
    pub(crate) fn match_lensfun(&mut self, make: &str, model: &str) {
        self.crop_factor = lensfun::camera_crop_factor(make, model);
        self.matched = self
            .lens_model
            .as_deref()
            .and_then(|m| lensfun::find_lens(make, model, m, self.focal_mm));
    }

    /// The profile to apply: the hand-picked `chosen` lens if any, else the file's own data,
    /// else the matched lensfun lens.
    pub fn profile(&self, chosen: Option<&ProfileLens>) -> Option<LensProfile> {
        let lensfun = |l: &ProfileLens| {
            lensfun::profile_for(
                &l.maker,
                &l.model,
                self.crop_factor.unwrap_or(1.0),
                self.focal_mm,
                self.f_number,
            )
        };
        if let Some(c) = chosen {
            return lensfun(c);
        }
        if let Some(e) = &self.embedded {
            let mut p = e.clone();
            p.name = self.lens_model.clone().unwrap_or_default();
            return Some(p);
        }
        self.matched.as_ref().and_then(lensfun)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lens::ProfileSource;

    #[test]
    fn lens_name_drops_placeholders_of_manual_lenses() {
        for raw in ["----", "", "  ", "0", "Unknown", "N/A", "\0\0"] {
            assert_eq!(lens_name(raw), None, "{raw:?}");
        }
        assert_eq!(
            lens_name(" FE 28-70mm F3.5-5.6 OSS ").as_deref(),
            Some("FE 28-70mm F3.5-5.6 OSS")
        );
        assert_eq!(lens_name("E 16mm F2.8").as_deref(), Some("E 16mm F2.8"));
    }

    fn kit_lens() -> ProfileLens {
        ProfileLens {
            maker: "Sony".into(),
            model: "FE 28-70mm f/3.5-5.6 OSS".into(),
        }
    }

    #[test]
    fn matches_from_exif_and_picks_by_priority() {
        let mut l = PhotoLens {
            lens_model: Some("FE 28-70mm F3.5-5.6 OSS".into()),
            focal_mm: Some(28.0),
            ..Default::default()
        };
        l.match_lensfun("Sony", "ILCE-7M2");
        assert_eq!(l.crop_factor, Some(1.0));
        assert_eq!(l.matched, Some(kit_lens()));
        assert_eq!(l.profile(None).map(|p| p.source), Some(ProfileSource::Lensfun));

        // The camera's own data wins over the lensfun match.
        l.embedded = LensProfile::from_sony(&[2, 0, -100], None, None);
        let p = l.profile(None).unwrap();
        assert_eq!(p.source, ProfileSource::SonyEmbedded);
        assert_eq!(p.name, "FE 28-70mm F3.5-5.6 OSS");
        // A hand-picked profile wins over both.
        assert_eq!(
            l.profile(Some(&kit_lens())).map(|p| p.source),
            Some(ProfileSource::Lensfun)
        );
    }

    #[test]
    fn manual_lens_has_no_profile_until_one_is_picked() {
        let mut l = PhotoLens {
            lens_model: Some("----".into()),
            ..Default::default()
        };
        l.match_lensfun("Sony", "ILCE-7M2");
        assert_eq!(l.matched, None);
        assert!(l.profile(None).is_none());
        assert!(l.profile(Some(&kit_lens())).is_some());
        let unknown = ProfileLens {
            maker: "Nobody".into(),
            model: "Nothing".into(),
        };
        assert!(l.profile(Some(&unknown)).is_none());
    }
}
