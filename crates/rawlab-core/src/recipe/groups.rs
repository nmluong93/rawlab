//! Groups of Develop settings, for Copy / Paste, Sync and presets: which parts of a recipe to
//! take from another one.

use serde::{Deserialize, Serialize};

use super::EditRecipe;

/// A group of settings, as listed in the Copy Settings dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingGroup {
    /// The camera color profile.
    Profile,
    WhiteBalance,
    /// Exposure, Contrast, Highlights, Shadows, Whites, Blacks.
    Tone,
    /// Texture, Clarity, Dehaze, Vibrance, Saturation.
    Presence,
    ToneCurve,
    ColorMixer,
    /// The Color Grading wheels, Blending and Balance.
    ColorGrading,
    /// The Calibration panel.
    Calibration,
    /// Post-crop vignetting and grain.
    Effects,
    /// Sharpening and noise reduction.
    Detail,
    LensCorrections,
    /// Crop and straighten angle.
    Crop,
    /// Local adjustments.
    Masks,
    /// Spot removal.
    SpotRemoval,
}

impl SettingGroup {
    pub const ALL: [SettingGroup; 14] = [
        SettingGroup::Profile,
        SettingGroup::WhiteBalance,
        SettingGroup::Tone,
        SettingGroup::Presence,
        SettingGroup::ToneCurve,
        SettingGroup::ColorMixer,
        SettingGroup::ColorGrading,
        SettingGroup::Calibration,
        SettingGroup::Effects,
        SettingGroup::Detail,
        SettingGroup::LensCorrections,
        SettingGroup::Crop,
        SettingGroup::Masks,
        SettingGroup::SpotRemoval,
    ];

    /// Groups ticked by default: everything except those that belong to one photo's framing
    /// and white balance light, as Lightroom's Copy dialog does.
    pub fn default_selection() -> Vec<SettingGroup> {
        Self::ALL
            .into_iter()
            .filter(|g| {
                !matches!(
                    g,
                    SettingGroup::Crop
                        | SettingGroup::WhiteBalance
                        | SettingGroup::Masks
                        | SettingGroup::SpotRemoval
                )
            })
            .collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            SettingGroup::Profile => "Profile",
            SettingGroup::WhiteBalance => "White Balance",
            SettingGroup::Tone => "Tone",
            SettingGroup::Presence => "Presence",
            SettingGroup::ToneCurve => "Tone Curve",
            SettingGroup::ColorMixer => "Color Mixer",
            SettingGroup::ColorGrading => "Color Grading",
            SettingGroup::Calibration => "Calibration",
            SettingGroup::Effects => "Effects",
            SettingGroup::Detail => "Detail",
            SettingGroup::LensCorrections => "Lens Corrections",
            SettingGroup::Crop => "Crop & Straighten",
            SettingGroup::Masks => "Masks",
            SettingGroup::SpotRemoval => "Spot Removal",
        }
    }
}

/// `onto` with the settings in `groups` taken from `from`. Everything else stays as it was in
/// `onto`, including its process version.
pub fn copy_settings(from: &EditRecipe, onto: &EditRecipe, groups: &[SettingGroup]) -> EditRecipe {
    let mut r = onto.clone();
    for g in groups {
        match g {
            SettingGroup::Profile => r.profile = from.profile.clone(),
            SettingGroup::WhiteBalance => r.white_balance = from.white_balance,
            SettingGroup::Tone => {
                r.exposure = from.exposure;
                r.contrast = from.contrast;
                r.highlights = from.highlights;
                r.shadows = from.shadows;
                r.whites = from.whites;
                r.blacks = from.blacks;
            }
            SettingGroup::Presence => {
                r.texture = from.texture;
                r.clarity = from.clarity;
                r.dehaze = from.dehaze;
                r.vibrance = from.vibrance;
                r.saturation = from.saturation;
            }
            SettingGroup::ToneCurve => r.tone_curve = from.tone_curve.clone(),
            SettingGroup::ColorMixer => r.hsl = from.hsl,
            SettingGroup::ColorGrading => r.color_grading = from.color_grading,
            SettingGroup::Calibration => r.calibration = from.calibration,
            SettingGroup::Effects => r.effects = from.effects,
            SettingGroup::Detail => {
                r.sharpening = from.sharpening;
                r.noise_reduction = from.noise_reduction;
            }
            SettingGroup::LensCorrections => r.lens = from.lens.clone(),
            SettingGroup::Crop => r.crop = from.crop,
            SettingGroup::Masks => r.masks = from.masks.clone(),
            SettingGroup::SpotRemoval => r.spots = from.spots.clone(),
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::{Crop, WhiteBalance};

    fn edited() -> EditRecipe {
        let mut r = EditRecipe {
            white_balance: WhiteBalance::Custom {
                temperature: 4000.0,
                tint: 5.0,
            },
            exposure: 1.0,
            clarity: 30.0,
            crop: Crop {
                left: 0.2,
                ..Default::default()
            },
            ..Default::default()
        };
        r.hsl[2].saturation = 40.0;
        r.tone_curve.lights = 10.0;
        r.color_grading.shadows.saturation = 25.0;
        r.calibration.red_hue = -15.0;
        r.effects.grain_amount = 20.0;
        r.sharpening.amount = 50.0;
        r.lens.remove_ca = true;
        r.spots.push(crate::recipe::Spot::default());
        r
    }

    #[test]
    fn copies_only_the_chosen_groups() {
        let from = edited();
        let onto = EditRecipe {
            contrast: -20.0,
            ..Default::default()
        };
        let r = copy_settings(&from, &onto, &[SettingGroup::Presence, SettingGroup::Detail]);
        assert_eq!(r.clarity, 30.0);
        assert_eq!(r.sharpening.amount, 50.0);
        assert_eq!(r.exposure, 0.0, "tone not copied");
        assert_eq!(r.contrast, -20.0, "kept from the target");
        assert!(r.crop.is_identity());
        assert_eq!(r.white_balance, WhiteBalance::AsShot);
    }

    #[test]
    fn all_groups_copy_every_setting() {
        let from = edited();
        let r = copy_settings(&from, &EditRecipe::default(), &SettingGroup::ALL);
        assert_eq!(r, from);
    }

    #[test]
    fn default_selection_leaves_out_crop_and_white_balance() {
        let d = SettingGroup::default_selection();
        assert!(!d.contains(&SettingGroup::Crop) && !d.contains(&SettingGroup::WhiteBalance));
        assert!(
            !d.contains(&SettingGroup::Masks),
            "masks belong to one photo's content"
        );
        assert!(!d.contains(&SettingGroup::SpotRemoval), "so do spots");
        assert_eq!(d.len(), SettingGroup::ALL.len() - 4);
    }

    #[test]
    fn groups_serialize_by_name() {
        let json = serde_json::to_string(&[SettingGroup::ToneCurve, SettingGroup::LensCorrections]).unwrap();
        assert_eq!(json, r#"["tone_curve","lens_corrections"]"#);
    }
}
