//! The export size: how "Resize to fit" turns the full picture size into the file's size.

use super::{ExportError, FileFormat, FileSettings};

/// How the exported image is resized, as in Lightroom's Image Sizing section.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resize {
    /// Full size.
    None,
    /// Fit inside a width by height box, keeping the aspect ratio.
    WidthHeight {
        width: u32,
        height: u32,
    },
    /// Fit inside a box of these two sizes, whichever way the photo is oriented.
    Dimensions {
        long: u32,
        short: u32,
    },
    LongEdge(u32),
    ShortEdge(u32),
    /// Total pixel count, in megapixels.
    Megapixels(f32),
    /// Percentage of the full size.
    Percentage(f32),
}

/// Allowed "Megapixels" values. [`output_size`] clamps to this range, and the dialog uses it.
pub const MEGAPIXELS_RANGE: std::ops::RangeInclusive<f32> = 0.1..=200.0;
/// Allowed "Percentage" values. [`output_size`] clamps to this range, and the dialog uses it.
pub const PERCENTAGE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=400.0;

/// Clamp `v` into `range`. NaN (only possible from a hand-edited settings file) becomes the
/// range's start, so a bad value gives a small file rather than a surprise full-size one.
fn clamp_to(v: f32, range: &std::ops::RangeInclusive<f32>) -> f64 {
    if v.is_nan() {
        *range.start() as f64
    } else {
        v.clamp(*range.start(), *range.end()) as f64
    }
}

/// Output size for `resize`, from the full display size `src`. Keeps the aspect ratio and never
/// returns 0. With `dont_enlarge`, never larger than `src`. Megapixels and percentage are
/// clamped to [`MEGAPIXELS_RANGE`] and [`PERCENTAGE_RANGE`].
pub fn output_size(src: (u32, u32), resize: Resize, dont_enlarge: bool) -> (u32, u32) {
    let (w, h) = (src.0.max(1) as f64, src.1.max(1) as f64);
    let (long, short) = (w.max(h), w.min(h));
    let scale = match resize {
        Resize::None => 1.0,
        // Pixel sizes of 0 act as 1, so a bad value gives a tiny file, never a full-size one.
        Resize::WidthHeight { width, height } => (width.max(1) as f64 / w).min(height.max(1) as f64 / h),
        Resize::Dimensions { long: a, short: b } => {
            let (a, b) = (a.max(b).max(1) as f64, a.min(b).max(1) as f64);
            (a / long).min(b / short)
        }
        Resize::LongEdge(n) => n.max(1) as f64 / long,
        Resize::ShortEdge(n) => n.max(1) as f64 / short,
        Resize::Megapixels(mp) => (clamp_to(mp, &MEGAPIXELS_RANGE) * 1e6 / (w * h)).sqrt(),
        Resize::Percentage(p) => clamp_to(p, &PERCENTAGE_RANGE) / 100.0,
    };
    let scale = if dont_enlarge { scale.min(1.0) } else { scale };
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        ((w * scale).round() as u32).max(1),
        ((h * scale).round() as u32).max(1),
    )
}

/// The size `settings` will export at, from the full display size `src`, or an error when it
/// does not fit in the file: 65535 pixels a side, and for a TIFF 4 GB of pixels. Call it
/// before rendering, so an impossible size fails at once instead of after a full render.
pub fn export_size(src: (u32, u32), settings: &FileSettings) -> Result<(u32, u32), ExportError> {
    let (w, h) = output_size(src, settings.resize, settings.dont_enlarge);
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err(ExportError::TooLarge(w, h));
    }
    if settings.format == FileFormat::Tiff {
        let bytes = w as u64 * h as u64 * 3 * settings.bit_depth.bits() as u64 / 8;
        if bytes > u32::MAX as u64 - (1 << 20) {
            return Err(ExportError::TooLargeForTiff(w, h));
        }
    }
    Ok((w, h))
}
