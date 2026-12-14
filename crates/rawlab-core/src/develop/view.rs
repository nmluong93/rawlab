//! Preview-only choices that are not part of the recipe: the zoomed window and the clipping
//! overlay. Export always renders with [`ViewOptions::default`].

use crate::color;

/// How a preview is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewOptions {
    /// The part `[x0, y0, x1, y1]` (0..1 of the cropped picture) the preview shows.
    pub window: [f32; 4],
    /// Paint clipped highlights red and clipped shadows blue.
    pub show_clipping: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            window: [0.0, 0.0, 1.0, 1.0],
            show_clipping: false,
        }
    }
}

/// Linear value at or above which a channel encodes to 255 in 8-bit sRGB.
pub fn highlight_clip_level() -> f32 {
    color::srgb_decode(254.5 / 255.0)
}

/// Linear value below which a channel encodes to 0 in 8-bit sRGB.
pub const SHADOW_CLIP_LEVEL: f32 = 0.5 / 255.0 / 12.92;

/// Lightroom-style clipping warning for one output pixel (linear sRGB 0..1): any channel at
/// white paints the pixel red, any channel at black paints it blue.
pub fn clip_overlay(out: [f32; 3]) -> [f32; 3] {
    if out.iter().any(|&c| c >= highlight_clip_level()) {
        [1.0, 0.0, 0.0]
    } else if out.iter().any(|&c| c < SHADOW_CLIP_LEVEL) {
        [0.0, 0.0, 1.0]
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_levels_match_8_bit_encoding() {
        let enc = |v: f32| (color::srgb_encode(v) * 255.0 + 0.5) as u8;
        assert_eq!(enc(highlight_clip_level()), 255);
        assert_eq!(enc(highlight_clip_level() * 0.999), 254);
        assert_eq!(enc(SHADOW_CLIP_LEVEL * 0.99), 0);
        assert_eq!(enc(SHADOW_CLIP_LEVEL * 1.01), 1);
    }

    #[test]
    fn overlay_marks_only_clipped_pixels() {
        assert_eq!(clip_overlay([1.0, 0.4, 0.4]), [1.0, 0.0, 0.0]);
        assert_eq!(clip_overlay([0.3, 0.0, 0.3]), [0.0, 0.0, 1.0]);
        assert_eq!(clip_overlay([0.3, 0.5, 0.2]), [0.3, 0.5, 0.2]);
        // A pixel clipped at both ends counts as a highlight.
        assert_eq!(clip_overlay([1.0, 0.0, 0.5]), [1.0, 0.0, 0.0]);
    }
}
