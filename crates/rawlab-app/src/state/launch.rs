//! Command-line arguments: a RAW file to open, and the `--smoke-test` launch check.

use std::ffi::OsString;
use std::path::PathBuf;

/// Frames the window draws in a smoke test before it closes itself.
pub const SMOKE_TEST_FRAMES: u32 = 10;

/// What the command line asked for.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LaunchArgs {
    /// A RAW file to open at start.
    pub file: Option<PathBuf>,
    /// Draw a few frames, print a line and quit: lets CI check that the real window starts.
    pub smoke_test: bool,
}

impl LaunchArgs {
    /// Parse the arguments after the program name. An unknown `--flag` is an error, so a
    /// mistyped flag is never taken for a file name.
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut out = Self::default();
        for a in args {
            if a == "--smoke-test" {
                out.smoke_test = true;
            } else if a.to_string_lossy().starts_with("--") {
                return Err(format!("unknown option {}", a.to_string_lossy()));
            } else if out.file.is_none() {
                out.file = Some(PathBuf::from(a));
            }
        }
        Ok(out)
    }
}

/// Whether a smoke test should close the window after `frames` drawn frames.
pub fn smoke_test_done(frames: u32) -> bool {
    frames >= SMOKE_TEST_FRAMES
}
