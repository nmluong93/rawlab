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
    /// Mask amount and the range sliders, in percent.
    pub const PERCENT: (f32, f32) = (0.0, 100.0);
    /// Color range hue, in degrees.
    pub const HUE: (f32, f32) = (0.0, 360.0);
}

/// Narrows a mask to part of the picture's tones or colors, like Lightroom's Luminance Range
/// and Color Range masks intersected with the shape.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MaskRange {
    /// The whole shape.
    #[default]
    None,
    /// Only tones between `low` and `high` (0..100, perceptual brightness), fading over
    /// `smoothness` (0..100) on both sides.
    Luminance { low: f32, high: f32, smoothness: f32 },
    /// Only colors near `hue` (Oklab degrees, 0..360); `width` (0..100) says how near. Grays
    /// are left out.
    Color { hue: f32, width: f32 },
}

impl MaskRange {
    pub fn clamped(&self) -> Self {
        let p = |v: f32, n: f32| clamp_or(v, mask_limits::PERCENT, n);
        match *self {
            MaskRange::None => MaskRange::None,
            MaskRange::Luminance {
                low,
                high,
                smoothness,
            } => {
                let (low, high) = (p(low, 0.0), p(high, 100.0));
                MaskRange::Luminance {
                    low: low.min(high),
                    high: high.max(low),
                    smoothness: p(smoothness, 20.0),
                }
            }
            MaskRange::Color { hue, width } => MaskRange::Color {
                hue: clamp_or(hue, mask_limits::HUE, 0.0),
                width: p(width, 30.0),
            },
        }
    }

    /// A new luminance range: everything, with soft edges.
    pub const LUMINANCE: MaskRange = MaskRange::Luminance {
        low: 0.0,
        high: 100.0,
        smoothness: 20.0,
    };

    /// A new color range: reds, a medium width.
    pub const COLOR: MaskRange = MaskRange::Color {
        hue: 30.0,
        width: 30.0,
    };
}

/// How strongly a mask applies, and what part of the picture it is narrowed to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaskRefine {
    /// How much of the mask's settings apply, 0..100 (Lightroom's mask Amount).
    pub amount: f32,
    pub range: MaskRange,
}

impl Default for MaskRefine {
    fn default() -> Self {
        Self {
            amount: 100.0,
            range: MaskRange::None,
        }
    }
}

impl MaskRefine {
    pub fn clamped(&self) -> Self {
        Self {
            amount: clamp_or(self.amount, mask_limits::PERCENT, 100.0),
            range: self.range.clamped(),
        }
    }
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
    /// Darken (-) or brighten (+) the mask's bright and dark tones.
    pub highlights: f32,
    pub shadows: f32,
    /// Fine detail, midtone contrast and haze inside the mask, like the global sliders.
    pub texture: f32,
    pub clarity: f32,
    pub dehaze: f32,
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
    /// What an AI model found (the subject, the sky), kept as a coverage map so the edit looks
    /// the same with or without the add-on that made it.
    Ai {
        target: AiTarget,
        coverage: Coverage,
        #[serde(default)]
        invert: bool,
    },
}

/// What an AI mask selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiTarget {
    Subject,
    Sky,
}

impl AiTarget {
    pub const ALL: [AiTarget; 2] = [AiTarget::Subject, AiTarget::Sky];

    pub fn label(self) -> &'static str {
        match self {
            AiTarget::Subject => "Subject",
            AiTarget::Sky => "Sky",
        }
    }
}

/// How much a mask covers each cell of a small grid over the upright, uncropped photo, 0..255,
/// rows top first. Shown smoothly between cells.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Coverage {
    pub width: u32,
    pub height: u32,
    /// `width * height` values, stored as hex text.
    #[serde(with = "hex_bytes")]
    pub values: Vec<u8>,
}

/// Longest side of a coverage grid.
pub const MAX_COVERAGE_SIDE: u32 = 128;
/// Coverage values packed per brush-dab slot of the GPU buffer (two rows of four).
pub const COVERAGE_PER_SLOT: usize = 8;

impl Coverage {
    /// Slots of the dab buffer the grid takes.
    pub fn slots(&self) -> usize {
        self.values.len().div_ceil(COVERAGE_PER_SLOT)
    }

    /// The grid if it is well formed and within the limits, else an empty one (covers nothing).
    fn clamped(&self, slots_left: &mut usize) -> Self {
        let ok = self.width > 0
            && self.height > 0
            && self.width.max(self.height) <= MAX_COVERAGE_SIDE
            && self.values.len() == (self.width * self.height) as usize
            && self.slots() <= *slots_left;
        if !ok {
            return Coverage::default();
        }
        *slots_left -= self.slots();
        self.clone()
    }
}

/// Bytes as lowercase hex text in JSON.
mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        s.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        let bytes = text.as_bytes();
        if bytes.len() % 2 != 0 {
            return Err(D::Error::custom("odd hex length"));
        }
        // Byte by byte, so any other character is an error, never a bad slice.
        let digit = |b: u8| {
            (b as char)
                .to_digit(16)
                .ok_or_else(|| D::Error::custom("not a hex digit"))
        };
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[hi, lo]| Ok((digit(*hi)? * 16 + digit(*lo)?) as u8))
            .collect()
    }
}

/// One local adjustment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub name: String,
    pub shape: MaskShape,
    #[serde(default)]
    pub amounts: LocalAmounts,
    /// Amount and range. A mask saved before these existed applies fully, to every tone.
    #[serde(default)]
    pub refine: MaskRefine,
}

impl LocalAmounts {
    pub fn is_neutral(&self) -> bool {
        *self == LocalAmounts::default()
    }

    /// True when the mask needs the local guide images (Texture, Clarity or Dehaze).
    pub fn needs_guides(&self) -> bool {
        self.texture != 0.0 || self.clarity != 0.0 || self.dehaze != 0.0
    }

    pub fn clamped(&self) -> Self {
        let a = |v: f32| clamp_or(v, mask_limits::AMOUNT, 0.0);
        Self {
            exposure: clamp_or(self.exposure, mask_limits::EXPOSURE, 0.0),
            contrast: a(self.contrast),
            temperature: a(self.temperature),
            tint: a(self.tint),
            saturation: a(self.saturation),
            highlights: a(self.highlights),
            shadows: a(self.shadows),
            texture: a(self.texture),
            clarity: a(self.clarity),
            dehaze: a(self.dehaze),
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
            // A coverage grid takes dab slots too.
            MaskShape::Ai {
                target,
                coverage,
                invert,
            } => MaskShape::Ai {
                target: *target,
                coverage: coverage.clamped(dabs_left),
                invert: *invert,
            },
        }
    }

    /// The name a new mask of this kind gets.
    pub fn kind_label(&self) -> &'static str {
        match self {
            MaskShape::Linear { .. } => "Linear Gradient",
            MaskShape::Radial { .. } => "Radial Gradient",
            MaskShape::Brush { .. } => "Brush",
            MaskShape::Ai { target, .. } => target.label(),
        }
    }
}

/// `masks` within the limits: at most [`MAX_MASKS`], at most [`MAX_DABS`] dabs in all (the
/// newest are dropped; an AI mask's coverage grid counts as [`Coverage::slots`] dabs, and is
/// left empty if it does not fit), every value in range.
pub fn clamp_masks(masks: &[Mask]) -> Vec<Mask> {
    let mut dabs_left = MAX_DABS;
    masks
        .iter()
        .take(MAX_MASKS)
        .map(|m| Mask {
            name: m.name.clone(),
            shape: m.shape.clamped(&mut dabs_left),
            amounts: m.amounts.clamped(),
            refine: m.refine.clamped(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ai(width: u32, height: u32, values: Vec<u8>) -> Mask {
        Mask {
            refine: Default::default(),
            name: "Subject".into(),
            shape: MaskShape::Ai {
                target: AiTarget::Subject,
                coverage: Coverage {
                    width,
                    height,
                    values,
                },
                invert: false,
            },
            amounts: LocalAmounts::default(),
        }
    }

    #[test]
    fn an_ai_mask_keeps_its_coverage_as_hex_in_json() {
        let m = ai(2, 1, vec![0, 255]);
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.contains("\"values\":\"00ff\""), "{json}");
        assert!(json.contains("\"target\":\"subject\""), "{json}");
        let back: Mask = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
        assert!(serde_json::from_str::<Mask>(&json.replace("00ff", "0ff")).is_err());
        // Not hex, and a two-byte character where digits belong: errors, never panics.
        assert!(serde_json::from_str::<Mask>(&json.replace("00ff", "zz00")).is_err());
        assert!(serde_json::from_str::<Mask>(&json.replace("00ff", "a\u{e9}0")).is_err());
    }

    #[test]
    fn a_bad_or_too_large_coverage_is_left_empty() {
        let empty =
            |m: &Mask| matches!(&m.shape, MaskShape::Ai { coverage, .. } if coverage.values.is_empty());
        // Wrong length, too large, and one that does not fit after the brush dabs.
        assert!(empty(&clamp_masks(&[ai(2, 2, vec![1, 2, 3])])[0]));
        let side = MAX_COVERAGE_SIDE + 1;
        assert!(empty(&clamp_masks(&[ai(side, 1, vec![0; side as usize])])[0]));
        let c = clamp_masks(&[brush(MAX_DABS - 1), ai(4, 4, vec![9; 16])]);
        assert!(empty(&c[1]), "16 values need 2 slots, 1 is left");
        let c = clamp_masks(&[ai(4, 4, vec![9; 16])]);
        assert!(!empty(&c[0]));
    }

    fn brush(n: usize) -> Mask {
        let dab = Dab {
            at: [0.5, 0.5],
            radius: 0.05,
            feather: 0.5,
            flow: 1.0,
            erase: false,
        };
        Mask {
            refine: Default::default(),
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
    fn tone_and_detail_amounts_default_to_zero_and_are_clamped() {
        let old: LocalAmounts = serde_json::from_str(r#"{"exposure":0.5,"saturation":10}"#).unwrap();
        assert_eq!(
            (old.highlights, old.shadows, old.texture, old.clarity, old.dehaze),
            (0.0, 0.0, 0.0, 0.0, 0.0)
        );
        assert!(!old.needs_guides());
        let wild = LocalAmounts {
            highlights: -300.0,
            shadows: 250.0,
            clarity: f32::NAN,
            dehaze: 40.0,
            ..LocalAmounts::default()
        }
        .clamped();
        assert_eq!(
            (wild.highlights, wild.shadows, wild.clarity),
            (-100.0, 100.0, 0.0)
        );
        assert!(wild.needs_guides(), "dehaze reads the guides");
    }

    #[test]
    fn refine_defaults_to_the_whole_mask_and_is_clamped() {
        let old: Mask = serde_json::from_str(r#"{"name":"A","shape":{"type":"brush","dabs":[]}}"#).unwrap();
        assert_eq!(old.refine, MaskRefine::default());
        assert_eq!(old.refine.amount, 100.0);
        let r = MaskRefine {
            amount: 150.0,
            range: MaskRange::Luminance {
                low: 80.0,
                high: 20.0,
                smoothness: f32::NAN,
            },
        }
        .clamped();
        assert_eq!(r.amount, 100.0);
        assert_eq!(
            r.range,
            MaskRange::Luminance {
                low: 20.0,
                high: 80.0,
                smoothness: 20.0
            },
            "low and high swap into order"
        );
        let c = MaskRange::Color {
            hue: 400.0,
            width: -1.0,
        }
        .clamped();
        assert_eq!(
            c,
            MaskRange::Color {
                hue: 360.0,
                width: 0.0
            }
        );
        let json = serde_json::to_string(&MaskRange::COLOR).unwrap();
        assert!(json.contains("\"type\":\"color\""));
    }

    #[test]
    fn masks_round_trip_through_json() {
        let m = Mask {
            refine: Default::default(),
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
