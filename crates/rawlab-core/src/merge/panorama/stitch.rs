//! Raw frames in, a raw frame out: demosaic the frames, stitch them, and pack the result as a
//! linear sensor frame scaled to fit the GPU.

use super::Image;
use super::blend::stitch_images;
use super::crop::fit_within;
use crate::decode::{Orientation, RawFrame, SensorLayout};
use crate::develop::{Demosaic, demosaic};
use crate::merge::MergeError;

/// The stitched frame, three samples per pixel.
#[derive(Debug)]
pub struct Panorama {
    pub frame: RawFrame,
}

/// Stitch `frames`, shot in order, into one panorama. `focal_px` is the lens's focal length in
/// sensor pixels, if known. The result is scaled down to fit `max_side` (the largest image the
/// GPU can develop), so it can always be opened.
pub fn stitch(frames: &[RawFrame], focal_px: Option<f32>, max_side: u32) -> Result<Panorama, MergeError> {
    crate::merge::check_alike(frames)?;
    let first = &frames[0];
    let images: Vec<Image> = frames
        .iter()
        .map(|f| Image {
            w: f.width as usize,
            h: f.height as usize,
            rgb: demosaic(f, Demosaic::GradientCorrected),
        })
        .collect();
    let along_x = pans_along_x(first.orientation);
    let focal = focal_px
        .filter(|f| *f > 1.0)
        .unwrap_or(first.width.max(first.height) as f32);
    let (image, _) = stitch_images(&images, focal, along_x)?;
    drop(images);
    let image = fit_within(image, max_side.max(1) as usize);
    let data = image
        .rgb
        .iter()
        .flat_map(|px| px.map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16))
        .collect();
    Ok(Panorama {
        frame: RawFrame {
            make: first.make.clone(),
            model: first.model.clone(),
            width: image.w as u32,
            height: image.h as u32,
            layout: SensorLayout::Rgb,
            cfa: [0, 1, 1, 2],
            black: [0.0; 4],
            white: 65535.0,
            as_shot_wb: first.as_shot_wb,
            xyz_to_cam: first.xyz_to_cam,
            orientation: first.orientation,
            lens: Default::default(),
            camera_profiles: Vec::new(),
            data,
        },
    })
}

/// A camera turned left to right moves along the sensor's x axis, unless the photo is shown
/// turned a quarter (shot in portrait).
pub(super) fn pans_along_x(o: Orientation) -> bool {
    !matches!(
        o,
        Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Transpose | Orientation::Transverse
    )
}
