//! Auto: choose tone and color slider values, and white balance, from a photo's statistics.
//!
//! Works on an [`AnalysisProxy`] (a small linear copy built while decoding), never on the
//! full image. The tone sliders are solved on a luminance histogram with the pipeline's own tone
//! function, so the result lands where Auto predicts (before the tone curve and the local
//! Texture, Clarity and Dehaze, which stay applied on top). Auto only writes recipe values: the render
//! math does not change, so no process version is involved in what it produces.

mod color;
mod histogram;
mod proxy;
mod scene;
mod settings;
mod tone;
mod white_balance;

pub use proxy::AnalysisProxy;
pub use settings::{AutoSettings, auto_settings};
pub use white_balance::auto_white_balance;

#[cfg(test)]
mod tests;
