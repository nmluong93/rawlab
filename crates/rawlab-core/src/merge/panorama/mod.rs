//! Panorama: overlapping frames shot by turning the camera become one wide photo.
//!
//! Each frame is projected onto a cylinder around the camera (so a turn becomes a plain shift),
//! neighbours are lined up by a translation found coarse to fine (normalized cross-correlation
//! on small brightness images), their exposures are matched on the overlap, and the frames are
//! blended with weights that fade towards each frame's edges. The result is cropped to the
//! rectangle every row and column of it covers, and returned as linear camera RGB.
//!
//! Frames are joined in the order given (the order they were shot), each to the one before.
//! The cylinder's radius is the lens's focal length in pixels; without a known focal length,
//! the frame's width is used (about a 50 degree view).

mod blend;
mod crop;
mod place;
mod projection;
mod stitch;

pub use self::stitch::{Panorama, stitch};

/// Linear camera RGB, row-major.
#[derive(Debug, Clone)]
pub(super) struct Image {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) rgb: Vec<[f32; 3]>,
}

#[cfg(test)]
mod tests;
