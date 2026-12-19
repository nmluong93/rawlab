//! Process versions: which develop math a recipe was made with.

/// Current processing math. Bump only together with a new code path for the new math;
/// recipes keep the version they were made with so their look never changes silently.
pub const CURRENT_PROCESS_VERSION: u32 = ProcessVersion::CURRENT.number();

/// The develop math a recipe asks for. Code that depends on the math matches on this enum
/// (never on the raw number), so adding a version is a compile error at every place that must
/// handle it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessVersion {
    /// The first math. Blacks is weak, and the highlight shoulder only approaches white.
    V1,
    /// Stronger Blacks (can crush or lift the black point) and Whites, and a highlight
    /// shoulder that reaches pure white.
    V2,
    /// V2 plus highlight reconstruction: red and blue keep their data above the green clip,
    /// and only pixels near the sensor's clip blend toward neutral.
    V3,
    /// V3 plus a gradient-corrected demosaic: sharper, with much less false color.
    V4,
    /// V4 plus local Highlights and Shadows: they move the edge-aware local brightness and
    /// keep fine detail, instead of bending one global curve.
    V5,
    /// V5 plus two-scale noise reduction: Color also evens out larger color blotches (from a
    /// blurred color guide, steered by Smoothness), and Luminance smooths over a wider area.
    V6,
}

impl ProcessVersion {
    /// The version new edits are made with.
    pub const CURRENT: Self = Self::V6;

    /// The version stored as `n` in a recipe, if this build knows it.
    pub const fn from_number(n: u32) -> Option<Self> {
        match n {
            1 => Some(Self::V1),
            2 => Some(Self::V2),
            3 => Some(Self::V3),
            4 => Some(Self::V4),
            5 => Some(Self::V5),
            6 => Some(Self::V6),
            _ => None,
        }
    }

    /// Whether Highlights and Shadows act on the local brightness (`develop::local_tone`)
    /// rather than in the global tone function.
    pub const fn local_highlights_shadows(self) -> bool {
        match self {
            Self::V1 | Self::V2 | Self::V3 | Self::V4 => false,
            Self::V5 | Self::V6 => true,
        }
    }

    /// Whether noise reduction works at two scales (`develop::detail`, the chroma guide).
    pub const fn two_scale_noise_reduction(self) -> bool {
        match self {
            Self::V1 | Self::V2 | Self::V3 | Self::V4 | Self::V5 => false,
            Self::V6 => true,
        }
    }

    /// The number stored in recipes.
    pub const fn number(self) -> u32 {
        match self {
            Self::V1 => 1,
            Self::V2 => 2,
            Self::V3 => 3,
            Self::V4 => 4,
            Self::V5 => 5,
            Self::V6 => 6,
        }
    }
}
