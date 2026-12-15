//! The camera color profile a recipe renders with.

use serde::{Deserialize, Serialize};

/// How camera color becomes the picture's starting look, before any slider.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// The camera's color matrix alone: accurate but flat. Recipes saved before profiles
    /// existed render with this, so their look does not change.
    CameraMatrix,
    /// rawlab's own look: a gentle base contrast curve and richer, still natural color.
    #[default]
    Standard,
    /// A DCP profile from the library's profiles folder, by its profile name. When the file
    /// is missing the photo renders with Standard until it is back.
    Dcp { name: String },
}

impl Profile {
    /// The built-in profiles, in the order the picker lists them.
    pub const BUILT_IN: [Profile; 2] = [Profile::Standard, Profile::CameraMatrix];

    /// What a stored recipe without a profile renders with: the look it was edited with.
    pub fn legacy() -> Self {
        Profile::CameraMatrix
    }

    pub fn label(&self) -> &str {
        match self {
            Profile::CameraMatrix => "Camera Matrix",
            Profile::Standard => "Standard",
            Profile::Dcp { name } => name,
        }
    }
}
