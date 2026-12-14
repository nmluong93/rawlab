//! Local adjustments: masks (linear gradient, radial gradient, brush) and the settings each
//! applies where it covers the photo. Positions are on the upright, uncropped photo, so a
//! later crop does not move a mask: `x` runs 0..1 across its width, `y` 0..1 down its
//! height. Radii are in photo heights, so circles stay round on any aspect ratio.

use serde::{Deserialize, Serialize};

use super::clamp_or;

/// The most masks one photo can have (the GPU uniform holds this many).
pub const MAX_MASKS: usize = 8;
/// The most brush dabs one photo can have, over all its brush masks.
pub const MAX_DABS: usize = 4096;

/// Ranges of the mask settings.
pub mod mask_limits {
    /// Mask exposure, in stops.
    pub const EXPOSURE: (f32, f32) = (-4.0, 4.0);
    /// Contrast, temperature, tint and saturation.
    pub const AMOUNT: (f32, f32) = (-100.0, 100.0);
    /// Feather, flow and hardness as fractions.
    pub const FRACTION: (f32, f32) = (0.0, 1.0);
    /// Radial and brush radii, in photo heights.
    pub const RADIUS: (f32, f32) = (0.002, 2.0);
}

/// What a mask changes where it covers the photo. All zero changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalAmounts {
    /// Stops, -4..+4.
    pub exposure: f32,
    /// -100..+100 each.
    pub contrast: f32,
    pub temperature: f32,
    pub tint: f32,
    pub saturation: f32,
}

/// One brush dab: a soft disc.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Dab {
    pub at: [f32; 2],
    /// Photo heights.
    pub radius: f32,
    /// 0 is a hard edge; 1 fades from the centre.
    pub feather: f32,
    /// 0..1: how much of the mask one dab paints.
    pub flow: f32,
    /// Erase dabs take coverage away.
    #[serde(default)]
    pub erase: bool,
}

/// Where a mask applies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MaskShape {
    /// Full effect before `start`, fading to none at `end`.
    Linear { start: [f32; 2], end: [f32; 2] },
    /// An ellipse: full effect inside, fading over `feather` (0..1 of the radius) to its edge.
    /// `invert` applies outside instead (a vignette).
    Radial {
        centre: [f32; 2],
        radius: [f32; 2],
        /// Degrees, clockwise.
        angle: f32,
        feather: f32,
        invert: bool,
    },
    /// Painted dabs, in the order painted.
    Brush { dabs: Vec<Dab> },
}

/// One local adjustment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub name: String,
    pub shape: MaskShape,
    #[serde(default)]
    pub amounts: LocalAmounts,
}

impl LocalAmounts {
    pub fn is_neutral(&self) -> bool {
        *self == LocalAmounts::default()
    }

    pub fn clamped(&self) -> Self {
        let a = |v: f32| clamp_or(v, mask_limits::AMOUNT, 0.0);
        Self {
            exposure: clamp_or(self.exposure, mask_limits::EXPOSURE, 0.0),
            contrast: a(self.contrast),
            temperature: a(self.temperature),
            tint: a(self.tint),
            saturation: a(self.saturation),
        }
    }
}

/// A position kept finite (positions may lie off the photo, for gradients that start outside).
fn point(p: [f32; 2]) -> [f32; 2] {
    p.map(|v| clamp_or(v, (-2.0, 3.0), 0.5))
}

impl Dab {
    pub fn clamped(&self) -> Self {
        let f = |v: f32, n: f32| clamp_or(v, mask_limits::FRACTION, n);
        Self {
            at: point(self.at),
            radius: clamp_or(self.radius, mask_limits::RADIUS, 0.05),
            feather: f(self.feather, 0.5),
            flow: f(self.flow, 1.0),
            erase: self.erase,
        }
    }
}

impl MaskShape {
    pub fn clamped(&self, dabs_left: &mut usize) -> Self {
        match self {
            MaskShape::Linear { start, end } => MaskShape::Linear {
                start: point(*start),
                end: point(*end),
            },
            MaskShape::Radial {
                centre,
                radius,
                angle,
                feather,
                invert,
            } => MaskShape::Radial {
                centre: point(*centre),
                radius: radius.map(|r| clamp_or(r, mask_limits::RADIUS, 0.25)),
                angle: clamp_or(*angle, (-180.0, 180.0), 0.0),
                feather: clamp_or(*feather, mask_limits::FRACTION, 0.5),
                invert: *invert,
            },
            MaskShape::Brush { dabs } => {
                let keep = dabs.len().min(*dabs_left);
                *dabs_left -= keep;
                MaskShape::Brush {
                    dabs: dabs[..keep].iter().map(Dab::clamped).collect(),
                }
            }
        }
    }

    /// The name a new mask of this kind gets.
    pub fn kind_label(&self) -> &'static str {
        match self {
            MaskShape::Linear { .. } => "Linear Gradient",
            MaskShape::Radial { .. } => "Radial Gradient",
            MaskShape::Brush { .. } => "Brush",
        }
    }
}

/// `masks` within the limits: at most [`MAX_MASKS`], at most [`MAX_DABS`] dabs in all (the
/// newest are dropped), every value in range.
pub fn clamp_masks(masks: &[Mask]) -> Vec<Mask> {
    let mut dabs_left = MAX_DABS;
    masks
        .iter()
        .take(MAX_MASKS)
        .map(|m| Mask {
            name: m.name.clone(),
            shape: m.shape.clamped(&mut dabs_left),
            amounts: m.amounts.clamped(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brush(n: usize) -> Mask {
        let dab = Dab {
            at: [0.5, 0.5],
            radius: 0.05,
            feather: 0.5,
            flow: 1.0,
            erase: false,
        };
        Mask {
            name: "Brush".into(),
            shape: MaskShape::Brush { dabs: vec![dab; n] },
            amounts: LocalAmounts::default(),
        }
    }

    #[test]
    fn clamping_limits_counts_and_values() {
        let mut masks = vec![brush(MAX_DABS - 10), brush(50)];
        masks[0].amounts.exposure = 9.0;
        masks[1].amounts.saturation = f32::NAN;
        let c = clamp_masks(&masks);
        assert_eq!(c[0].amounts.exposure, 4.0);
        assert_eq!(c[1].amounts.saturation, 0.0);
        let MaskShape::Brush { dabs } = &c[1].shape else {
            panic!()
        };
        assert_eq!(dabs.len(), 10, "dabs past the total limit are dropped");
        let many: Vec<Mask> = (0..MAX_MASKS + 3).map(|_| brush(1)).collect();
        assert_eq!(clamp_masks(&many).len(), MAX_MASKS);
    }

    #[test]
    fn shapes_are_clamped() {
        let radial = MaskShape::Radial {
            centre: [f32::INFINITY, 0.2],
            radius: [0.0, 5.0],
            angle: 400.0,
            feather: 2.0,
            invert: true,
        };
        let mut left = MAX_DABS;
        assert_eq!(
            radial.clamped(&mut left),
            MaskShape::Radial {
                centre: [0.5, 0.2],
                radius: [mask_limits::RADIUS.0, mask_limits::RADIUS.1],
                angle: 180.0,
                feather: 1.0,
                invert: true,
            }
        );
    }

    #[test]
    fn masks_round_trip_through_json() {
        let m = Mask {
            name: "Sky".into(),
            shape: MaskShape::Linear {
                start: [0.5, 0.0],
                end: [0.5, 0.4],
            },
            amounts: LocalAmounts {
                exposure: -0.7,
                ..LocalAmounts::default()
            },
        };
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.contains("\"type\":\"linear\""));
        assert_eq!(serde_json::from_str::<Mask>(&json).unwrap(), m);
        assert_eq!(m.shape.kind_label(), "Linear Gradient");
        assert!(!m.amounts.is_neutral());
    }
}
