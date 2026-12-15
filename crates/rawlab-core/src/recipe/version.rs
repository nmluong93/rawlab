//! Process versions: which develop math a recipe was made with.

/// Current processing math. Bump only together with a new code path for the new math;
/// recipes keep the version they were made with so their look never changes silently.
pub const CURRENT_PROCESS_VERSION: u32 = ProcessVersion::CURRENT.number();

/// The develop math a recipe asks for. Code that depends on the math matches on this enum
/// (never on the raw number), so adding a version is a compile error at every place that must
/// handle it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessVersion {
    V1,
}

impl ProcessVersion {
    /// The version new edits are made with.
    pub const CURRENT: Self = Self::V1;

    /// The version stored as `n` in a recipe, if this build knows it.
    pub const fn from_number(n: u32) -> Option<Self> {
        match n {
            1 => Some(Self::V1),
            _ => None,
        }
    }

    /// The number stored in recipes.
    pub const fn number(self) -> u32 {
        match self {
            Self::V1 => 1,
        }
    }
}
