//! The Develop histogram: counts of each 8-bit output channel, and how much of the picture is
//! clipped at either end.

/// Long side, in pixels, of the small render the histogram is counted on.
pub const HISTOGRAM_RENDER_SIDE: u32 = 384;

/// Per-channel counts of 8-bit sRGB output values.
#[derive(Debug, Clone, PartialEq)]
pub struct Histogram {
    pub red: [u32; 256],
    pub green: [u32; 256],
    pub blue: [u32; 256],
    /// Pixels counted.
    pub total: u32,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            red: [0; 256],
            green: [0; 256],
            blue: [0; 256],
            total: 0,
        }
    }
}

impl Histogram {
    /// Count tightly packed RGBA8 pixels (alpha ignored).
    pub fn from_rgba8(px: &[u8]) -> Self {
        let mut h = Self::default();
        for p in px.as_chunks::<4>().0 {
            h.red[p[0] as usize] += 1;
            h.green[p[1] as usize] += 1;
            h.blue[p[2] as usize] += 1;
            h.total += 1;
        }
        h
    }

    fn share(&self, n: u32) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            n as f32 / self.total as f32
        }
    }

    /// Share of pixels (0..1) with at least one channel at 255, approximated per channel by
    /// the largest channel count (the counts do not say which pixels overlap).
    pub fn highlight_clipping(&self) -> f32 {
        self.share(self.red[255].max(self.green[255]).max(self.blue[255]))
    }

    /// Share of pixels with at least one channel at 0, approximated the same way.
    pub fn shadow_clipping(&self) -> f32 {
        self.share(self.red[0].max(self.green[0]).max(self.blue[0]))
    }

    /// Bar heights 0..1 per channel for drawing. Scaled to the tallest inner bin (the end bins
    /// hold clipped pixels and would flatten the rest), on a square-root scale so small counts
    /// stay visible; end bins are capped at 1.
    pub fn bars(&self) -> [[f32; 256]; 3] {
        let channels = [&self.red, &self.green, &self.blue];
        let peak = channels
            .iter()
            .flat_map(|c| c[1..255].iter())
            .copied()
            .max()
            .unwrap_or(0)
            .max(1) as f32;
        channels.map(|c| std::array::from_fn(|i| ((c[i] as f32 / peak).sqrt()).min(1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(pixels: &[[u8; 3]]) -> Vec<u8> {
        pixels.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect()
    }

    #[test]
    fn counts_each_channel() {
        let h = Histogram::from_rgba8(&rgba(&[[10, 20, 30], [10, 200, 30]]));
        assert_eq!(h.total, 2);
        assert_eq!(h.red[10], 2);
        assert_eq!((h.green[20], h.green[200]), (1, 1));
        assert_eq!(h.blue[30], 2);
    }

    #[test]
    fn clipping_shares() {
        let h = Histogram::from_rgba8(&rgba(&[
            [255, 100, 100],
            [100, 100, 100],
            [0, 0, 0],
            [50, 255, 255],
        ]));
        // Red and green/blue each have one pixel at 255: the larger count, 1 of 4.
        assert!((h.highlight_clipping() - 0.25).abs() < 1e-6);
        assert!((h.shadow_clipping() - 0.25).abs() < 1e-6);
        assert_eq!(Histogram::default().highlight_clipping(), 0.0);
    }

    #[test]
    fn bars_ignore_clipped_ends_when_scaling() {
        let mut px = vec![[255u8, 255, 255]; 100];
        px.extend(vec![[128u8, 128, 128]; 4]);
        px.push([64, 64, 64]);
        let b = Histogram::from_rgba8(&rgba(&px)).bars();
        assert_eq!(b[0][128], 1.0);
        assert!((b[0][64] - 0.5).abs() < 1e-6);
        assert_eq!(b[0][255], 1.0, "capped");
    }
}
