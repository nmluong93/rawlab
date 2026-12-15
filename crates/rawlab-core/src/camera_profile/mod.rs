//! The user's own camera profiles: DCP files read from the library's profiles folder.
//!
//! - `dcp`: reading one DCP file.
//! - `library`: the profiles folder, importing into it, and matching profiles to a camera.
//!
//! How a profile changes the picture is in `develop::profile`.

pub(crate) mod dcp;
mod library;

pub use dcp::{Dcp, DcpError, read_dcp, read_dcp_file};
pub use library::{PROFILES_DIR, camera_matches, import_profile, load_profiles, profiles_for_camera};
