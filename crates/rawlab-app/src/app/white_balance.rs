//! The white balance eyedropper: a click on the photo reads the camera colour there and sets
//! the white balance that makes it neutral.

use rawlab_core::WhiteBalance;
use rawlab_core::develop::{EYEDROPPER_HALF, neutral_temp_tint, picture_to_source};

use super::RawlabApp;
use crate::state::wb_step_label;

impl RawlabApp {
    /// Pick the white balance at `at`, a point of the cropped picture (0..1 each way). The
    /// eyedropper closes after a pick that worked and stays open after one that did not.
    pub(super) fn pick_white_balance(&mut self, at: (f32, f32)) {
        let Some(photo) = &mut self.photo else { return };
        let frame = &photo.frame;
        let Some(uv) = picture_to_source(
            frame.orientation,
            frame.display_size(),
            &photo.state.recipe().crop,
            at,
        ) else {
            self.status = "That point is outside the photo.".into();
            return;
        };
        let rgb = match self.engine.sample_camera_rgb(&photo.image, uv, EYEDROPPER_HALF) {
            Ok(rgb) => rgb,
            Err(e) => {
                self.status = format!("Could not read the photo there: {e}");
                return;
            }
        };
        match neutral_temp_tint(&frame.xyz_to_cam, rgb) {
            Some((temperature, tint)) => {
                photo.state.set_white_balance(
                    WhiteBalance::Custom { temperature, tint },
                    &wb_step_label("Eyedropper"),
                );
                self.panel.picking_wb = false;
                self.status = format!("White balance {temperature:.0} K, tint {tint:+.0}.");
            }
            None => {
                self.status = "That spot is too dark or too bright to judge; click a mid grey.".into();
            }
        }
    }
}
