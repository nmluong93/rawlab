//! Photos made from several originals: Merge to HDR (bracketed exposures) and Panorama
//! (overlapping frames). The result is a new sensor frame, written as a DNG beside the
//! originals, which stay untouched.
//!
//! - `align`: exposure-independent translation between frames.
//! - `hdr`: [`merge_hdr`].
//! - `panorama`: [`stitch`].

mod align;
mod hdr;
mod panorama;

pub use hdr::{HdrMerge, merge_hdr};
pub use panorama::{Panorama, stitch};

use crate::decode::RawFrame;

/// Why frames could not be merged.
#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    #[error("select at least two photos to merge")]
    TooFew,
    #[error("the photos cannot be merged: {0}")]
    Mismatch(String),
}

/// The smallest frame side that can be merged.
const MIN_SIDE: u32 = 16;

/// Frames to merge must have the same size and sensor layout, and not be tiny.
fn check_alike(frames: &[RawFrame]) -> Result<(), MergeError> {
    let [first, rest @ ..] = frames else {
        return Err(MergeError::TooFew);
    };
    if rest.is_empty() {
        return Err(MergeError::TooFew);
    }
    if first.width.min(first.height) < MIN_SIDE {
        return Err(MergeError::Mismatch("the photos are too small".into()));
    }
    for f in rest {
        if (f.width, f.height) != (first.width, first.height) {
            return Err(MergeError::Mismatch(format!(
                "sizes differ ({}x{} and {}x{})",
                first.width, first.height, f.width, f.height
            )));
        }
        if f.layout != first.layout || f.cfa != first.cfa {
            return Err(MergeError::Mismatch("they come from different sensors".into()));
        }
    }
    Ok(())
}
