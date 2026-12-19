//! The output color space of an exported file (sRGB, Display P3 or Adobe RGB): the matrix from
//! linear sRGB, where the pipeline ends, and the transfer curve the file is encoded with.
//! Previews always use sRGB.

use serde::{Deserialize, Serialize};

use crate::color::{self, Mat3};

/// The color space an export is written in, as in Lightroom's "Color Space" menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputSpace {
    #[default]
    Srgb,
    /// The wide gamut of Apple displays: DCI-P3 primaries, D65 white, the sRGB curve.
    DisplayP3,
    /// Adobe RGB (1998): wider greens and cyans for print, D65 white, gamma 563/256.
    AdobeRgb,
}

/// Chromaticities (x, y) of the D65 white point.
const D65_XY: [f32; 2] = [0.3127, 0.3290];

/// The gamma of Adobe RGB (1998), 2.19921875.
pub const ADOBE_RGB_GAMMA: f32 = 563.0 / 256.0;

impl OutputSpace {
    pub const ALL: [OutputSpace; 3] = [OutputSpace::Srgb, OutputSpace::DisplayP3, OutputSpace::AdobeRgb];

    pub fn label(self) -> &'static str {
        match self {
            OutputSpace::Srgb => "sRGB",
            OutputSpace::DisplayP3 => "Display P3",
            OutputSpace::AdobeRgb => "Adobe RGB (1998)",
        }
    }

    /// Linear RGB of this space (D65) to CIE XYZ.
    pub fn to_xyz(self) -> Mat3 {
        match self {
            OutputSpace::Srgb => color::SRGB_TO_XYZ,
            OutputSpace::DisplayP3 => {
                color::rgb_to_xyz([[0.680, 0.320], [0.265, 0.690], [0.150, 0.060]], D65_XY)
            }
            OutputSpace::AdobeRgb => color::rgb_to_xyz([[0.64, 0.33], [0.21, 0.71], [0.15, 0.06]], D65_XY),
        }
    }

    /// The power the file is encoded with, or `None` for the sRGB curve.
    pub fn gamma(self) -> Option<f32> {
        match self {
            OutputSpace::Srgb | OutputSpace::DisplayP3 => None,
            OutputSpace::AdobeRgb => Some(ADOBE_RGB_GAMMA),
        }
    }
}

/// The output stage, resolved: what the shader and the CPU pipeline read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputParams {
    pub space: OutputSpace,
    /// Linear sRGB to linear output RGB (identity for sRGB).
    pub from_srgb: Mat3,
}

impl Default for OutputParams {
    fn default() -> Self {
        Self::resolve(OutputSpace::Srgb)
    }
}

impl OutputParams {
    pub fn resolve(space: OutputSpace) -> Self {
        let from_srgb = match space {
            OutputSpace::Srgb => color::IDENTITY,
            other => color::mul(
                &color::invert3(&other.to_xyz()).expect("primaries span the plane"),
                &color::SRGB_TO_XYZ,
            ),
        };
        Self { space, from_srgb }
    }

    /// Whether the space is wider than sRGB, so colors outside sRGB are kept: the pipeline
    /// then clamps in the output space instead of in sRGB.
    pub fn wide(&self) -> bool {
        self.space != OutputSpace::Srgb
    }

    /// Encode one linear channel (0..1) with the space's transfer curve.
    pub fn encode(&self, x: f32) -> f32 {
        match self.space.gamma() {
            None => color::srgb_encode(x),
            Some(g) => x.clamp(0.0, 1.0).powf(1.0 / g),
        }
    }

    /// The last steps of a pixel: from unclamped linear sRGB `lin` to clamped linear output
    /// RGB, with `effects` (vignetting and grain) applied where the space asks. For sRGB the
    /// effects run on the clamped picture, as always; for a wide space they run before the
    /// matrix, on unclamped sRGB, so colors outside sRGB survive.
    pub fn finish(&self, lin: [f32; 3], effects: Option<&dyn Fn([f32; 3]) -> [f32; 3]>) -> [f32; 3] {
        let clamp = |v: [f32; 3]| v.map(|c| c.clamp(0.0, 1.0));
        if self.wide() {
            let v = effects.map_or(lin, |e| e(lin));
            clamp(color::mul_vec(&self.from_srgb, v))
        } else {
            let v = clamp(lin);
            effects.map_or(v, |e| clamp(e(v)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_white_maps_to_white_in_every_space() {
        for space in OutputSpace::ALL {
            let o = OutputParams::resolve(space);
            let w = color::mul_vec(&o.from_srgb, [1.0, 1.0, 1.0]);
            assert!(w.iter().all(|c| (c - 1.0).abs() < 1e-3), "{space:?}: {w:?}");
        }
    }

    #[test]
    fn known_conversions_match_published_matrices() {
        // sRGB red in Display P3: (0.8225, 0.0332, 0.0171) linear.
        let p3 = OutputParams::resolve(OutputSpace::DisplayP3).from_srgb;
        assert!(
            (p3[0][0] - 0.8225).abs() < 2e-3 && (p3[1][0] - 0.0332).abs() < 2e-3,
            "{p3:?}"
        );
        // sRGB red in Adobe RGB: 0.7152 linear red.
        let adobe = OutputParams::resolve(OutputSpace::AdobeRgb).from_srgb;
        assert!((adobe[0][0] - 0.7152).abs() < 2e-3, "{adobe:?}");
        assert_eq!(OutputParams::default().from_srgb, color::IDENTITY);
    }

    #[test]
    fn a_wide_space_keeps_colors_outside_srgb() {
        // A saturated green outside sRGB (negative red in linear sRGB).
        let green = [-0.05, 0.7, 0.1];
        let srgb = OutputParams::resolve(OutputSpace::Srgb).finish(green, None);
        assert_eq!(srgb[0], 0.0, "sRGB clips it");
        let p3 = OutputParams::resolve(OutputSpace::DisplayP3);
        let out = p3.finish(green, None);
        assert!(out.iter().all(|c| (0.0..=1.0).contains(c)));
        // Back in sRGB it is still the same color, not the clipped one.
        let back = color::mul_vec(&color::invert3(&p3.from_srgb).unwrap(), out);
        for c in 0..3 {
            assert!((back[c] - green[c]).abs() < 1e-3, "{back:?}");
        }
    }

    #[test]
    fn effects_run_before_the_wide_matrix_and_after_the_srgb_clamp() {
        let half = |v: [f32; 3]| v.map(|c| c * 0.5);
        let srgb = OutputParams::default();
        assert_eq!(srgb.finish([2.0, 0.5, -1.0], Some(&half)), [0.5, 0.25, 0.0]);
        let p3 = OutputParams::resolve(OutputSpace::DisplayP3);
        let a = p3.finish([0.4, 0.6, 0.2], Some(&half));
        let b = p3.finish([0.2, 0.3, 0.1], None);
        for c in 0..3 {
            assert!((a[c] - b[c]).abs() < 1e-6);
        }
    }

    #[test]
    fn encode_uses_the_spaces_curve() {
        let srgb = OutputParams::default();
        assert!((srgb.encode(0.18) - color::srgb_encode(0.18)).abs() < 1e-6);
        let adobe = OutputParams::resolve(OutputSpace::AdobeRgb);
        assert!((adobe.encode(0.18) - 0.18f32.powf(256.0 / 563.0)).abs() < 1e-6);
        assert_eq!(adobe.encode(2.0), 1.0);
        assert_eq!(adobe.encode(-1.0), 0.0);
    }

    #[test]
    fn spaces_are_stored_by_name() {
        assert_eq!(
            serde_json::to_string(&OutputSpace::DisplayP3).unwrap(),
            "\"display_p3\""
        );
        assert_eq!(
            serde_json::from_str::<OutputSpace>("\"adobe_rgb\"").unwrap(),
            OutputSpace::AdobeRgb
        );
    }
}
