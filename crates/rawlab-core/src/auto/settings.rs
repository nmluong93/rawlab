//! [`AutoSettings`], the values Auto chooses, and [`auto_settings`], the entry point that
//! chooses them.

use crate::decode::RawFrame;
use crate::develop::DevelopParams;
use crate::recipe::EditRecipe;

use super::color::{mean_chroma, vibrance_saturation};
use super::proxy::AnalysisProxy;
use super::scene::Scene;
use super::tone::ToneSolver;

/// The slider values Auto chooses for one photo, in the recipe's units.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AutoSettings {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub vibrance: f32,
    pub saturation: f32,
}

impl AutoSettings {
    /// Write every value into `recipe`, leaving all other settings alone.
    pub fn write(&self, recipe: &mut EditRecipe) {
        recipe.exposure = self.exposure;
        recipe.contrast = self.contrast;
        recipe.highlights = self.highlights;
        recipe.shadows = self.shadows;
        recipe.whites = self.whites;
        recipe.blacks = self.blacks;
        recipe.vibrance = self.vibrance;
        recipe.saturation = self.saturation;
    }
}

/// Choose Exposure, Contrast, Highlights, Shadows, Whites, Blacks, Vibrance and Saturation for
/// the photo `proxy` was built from. Starts from `recipe` with those sliders at zero, keeping its
/// white balance and lens vignetting, so the result does not depend on earlier tone edits. The
/// tone sliders are solved before the tone curve and without Texture, Clarity or Dehaze, as the
/// Basic panel's targets; those stay applied on top. Vibrance and Saturation are measured after
/// the tone curve and color mixer. An empty proxy gives all zeros.
pub fn auto_settings(proxy: &AnalysisProxy, frame: &RawFrame, recipe: &EditRecipe) -> AutoSettings {
    let mut s = AutoSettings::default();
    if proxy.is_empty() {
        return s;
    }
    let mut base = recipe.clone();
    s.write(&mut base);
    let scene = Scene::measure(proxy, &DevelopParams::resolve(frame, &base));
    ToneSolver::new(frame, recipe).solve(&scene, &mut s);

    s.write(&mut base);
    if let Some(chroma) = mean_chroma(proxy, &DevelopParams::resolve(frame, &base)) {
        (s.vibrance, s.saturation) = vibrance_saturation(chroma);
    }
    s
}
