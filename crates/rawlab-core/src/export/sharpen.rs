//! Output sharpening: Lightroom's "Sharpen For" Screen, Matte Paper or Glossy Paper at a Low,
//! Standard or High amount, applied to the exported pixels after they are rendered at their
//! final size.
//!
//! It is an unsharp mask on luminance (Rec. 709 weights on the encoded values, in every output
//! space: the mask only needs to find edges, and the weights of Display P3 or Adobe RGB differ
//! too little to matter), so edges get crisper without colored fringes. Detail is added to each channel equally. It never shows in
//! the preview, like Lightroom's, because it only makes sense at the output's own resolution.
//! The radius is in output pixels: fixed for a screen, and for paper grown with the file's
//! pixels per inch, so a print gets the same sharpening on paper whatever its resolution.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// What the export is sharpened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharpenFor {
    #[default]
    Screen,
    MattePaper,
    GlossyPaper,
}

impl SharpenFor {
    pub const ALL: [SharpenFor; 3] = [
        SharpenFor::Screen,
        SharpenFor::MattePaper,
        SharpenFor::GlossyPaper,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SharpenFor::Screen => "Screen",
            SharpenFor::MattePaper => "Matte Paper",
            SharpenFor::GlossyPaper => "Glossy Paper",
        }
    }
}

/// How strongly the export is sharpened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharpenAmount {
    Low,
    #[default]
    Standard,
    High,
}

impl SharpenAmount {
    pub const ALL: [SharpenAmount; 3] = [SharpenAmount::Low, SharpenAmount::Standard, SharpenAmount::High];

    pub fn label(self) -> &'static str {
        match self {
            SharpenAmount::Low => "Low",
            SharpenAmount::Standard => "Standard",
            SharpenAmount::High => "High",
        }
    }
}

/// The export's Output Sharpening section. Off by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSharpening {
    pub on: bool,
    pub target: SharpenFor,
    pub amount: SharpenAmount,
}

/// The resolution the paper radii are tuned for; at another resolution they scale with it.
const PAPER_PPI: f32 = 240.0;

impl OutputSharpening {
    /// The Gaussian radius (sigma, in output pixels) and the strength of the unsharp mask, or
    /// `None` when output sharpening is off.
    fn mask(&self, ppi: u16) -> Option<(f32, f32)> {
        if !self.on {
            return None;
        }
        let level = match self.amount {
            SharpenAmount::Low => 0,
            SharpenAmount::Standard => 1,
            SharpenAmount::High => 2,
        };
        let paper = |base: f32| (base * f32::from(ppi.max(1)) / PAPER_PPI).clamp(0.5, 3.0);
        // Matte paper soaks up ink and softens most, so it gets the widest, strongest mask.
        let (radius, amounts) = match self.target {
            SharpenFor::Screen => (0.6, [0.4, 0.7, 1.0]),
            SharpenFor::GlossyPaper => (paper(0.8), [0.5, 0.8, 1.1]),
            SharpenFor::MattePaper => (paper(1.0), [0.6, 1.0, 1.4]),
        };
        Some((radius, amounts[level]))
    }

    /// Sharpen 8-bit RGBA pixels (`w` x `h`) in place. Alpha is left alone.
    pub fn apply_rgba8(&self, px: &mut [u8], w: u32, h: u32, ppi: u16) {
        if let Some((radius, amount)) = self.mask(ppi) {
            unsharp(px, w, h, radius, amount, BAND_ROWS);
        }
    }

    /// Sharpen 16-bit RGBA pixels (`w` x `h`) in place. Alpha is left alone.
    pub fn apply_rgba16(&self, px: &mut [u16], w: u32, h: u32, ppi: u16) {
        if let Some((radius, amount)) = self.mask(ppi) {
            unsharp(px, w, h, radius, amount, BAND_ROWS);
        }
    }
}

/// Rows each worker sharpens at a time, so each holds only a small blur scratch buffer.
const BAND_ROWS: usize = 64;

/// One channel value of an RGBA buffer.
trait Sample: Copy + Send + Sync {
    const MAX: f32;
    fn get(self) -> f32;
    fn put(v: f32) -> Self;
}

impl Sample for u8 {
    const MAX: f32 = 255.0;
    fn get(self) -> f32 {
        f32::from(self)
    }
    fn put(v: f32) -> Self {
        v.round().clamp(0.0, 255.0) as u8
    }
}

impl Sample for u16 {
    const MAX: f32 = 65535.0;
    fn get(self) -> f32 {
        f32::from(self)
    }
    fn put(v: f32) -> Self {
        v.round().clamp(0.0, 65535.0) as u16
    }
}

/// A normalized 1-D Gaussian of the given sigma, from `-k` to `k`.
fn kernel(sigma: f32) -> Vec<f32> {
    let k = (sigma * 2.5).ceil().clamp(1.0, 8.0) as i32;
    let weights: Vec<f32> = (-k..=k)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = weights.iter().sum();
    weights.into_iter().map(|w| w / sum).collect()
}

/// Unsharp mask on luminance, in bands of `band_rows` rows that run in parallel. The
/// luminance of the whole image is taken first (16 bits per pixel), so a band reads its
/// neighbours' rows unchanged while they are being sharpened.
fn unsharp<T: Sample>(px: &mut [T], w: u32, h: u32, radius: f32, amount: f32, band_rows: usize) {
    let (w, h) = (w as usize, h as usize);
    // The engine's readback always matches; a release build exports unsharpened rather than
    // failing if it ever did not.
    debug_assert_eq!(px.len(), w * h * 4, "pixel buffer does not match {w}x{h}");
    if w == 0 || h == 0 || px.len() != w * h * 4 {
        return;
    }
    let luma: Vec<u16> = px
        .par_chunks(4)
        .map(|p| {
            let y = (0.2126 * p[0].get() + 0.7152 * p[1].get() + 0.0722 * p[2].get()) / T::MAX;
            (y * 65535.0).round().clamp(0.0, 65535.0) as u16
        })
        .collect();
    let taps = kernel(radius);
    let k = (taps.len() / 2) as isize;
    let band_rows = band_rows.max(1);
    px.par_chunks_mut(band_rows * w * 4)
        .enumerate()
        .for_each(|(band, out)| {
            let y0 = band * band_rows;
            let rows = out.len() / (w * 4);
            // Horizontal blur of the band's rows and `k` rows of halo either side.
            let top = y0 as isize - k;
            let span = rows + 2 * k as usize;
            let mut blur_h = vec![0f32; span * w];
            for (r, dst) in blur_h.chunks_mut(w).enumerate() {
                let y = (top + r as isize).clamp(0, h as isize - 1) as usize;
                let src = &luma[y * w..(y + 1) * w];
                for (x, d) in dst.iter_mut().enumerate() {
                    *d = taps
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            let sx = (x as isize + i as isize - k).clamp(0, w as isize - 1) as usize;
                            t * f32::from(src[sx])
                        })
                        .sum();
                }
            }
            // Vertical blur, then add the detail to each channel.
            for (r, row) in out.chunks_mut(w * 4).enumerate() {
                let y = y0 + r;
                for x in 0..w {
                    let blurred: f32 = taps
                        .iter()
                        .enumerate()
                        .map(|(i, t)| t * blur_h[(r + i) * w + x])
                        .sum();
                    let detail = (f32::from(luma[y * w + x]) - blurred) / 65535.0 * T::MAX * amount;
                    for c in &mut row[x * 4..x * 4 + 3] {
                        *c = T::put(c.get() + detail);
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(target: SharpenFor, amount: SharpenAmount) -> OutputSharpening {
        OutputSharpening {
            on: true,
            target,
            amount,
        }
    }

    /// A vertical edge: dark on the left half, light on the right.
    fn edge8(w: u32, h: u32) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                let v = if i % w < w / 2 { 60 } else { 180 };
                [v, v, v, 255]
            })
            .collect()
    }

    #[test]
    fn off_leaves_the_pixels_alone() {
        let mut px = edge8(16, 4);
        let before = px.clone();
        OutputSharpening::default().apply_rgba8(&mut px, 16, 4, 240);
        assert_eq!(px, before);
        assert_eq!(OutputSharpening::default().mask(240), None);
    }

    #[test]
    fn a_flat_image_does_not_change() {
        let mut px: Vec<u16> = [30_000, 20_000, 10_000, 65_535].repeat(12 * 9);
        let before = px.clone();
        on(SharpenFor::MattePaper, SharpenAmount::High).apply_rgba16(&mut px, 12, 9, 300);
        assert_eq!(px, before);
    }

    #[test]
    fn an_edge_gets_more_contrast_and_alpha_is_kept() {
        let (w, h) = (16, 6);
        let mut px = edge8(w, h);
        on(SharpenFor::Screen, SharpenAmount::Standard).apply_rgba8(&mut px, w, h, 72);
        let at = |x: u32| px[((2 * w + x) * 4) as usize];
        // Just left of the edge gets darker, just right of it lighter; far away is unchanged.
        assert!(at(w / 2 - 1) < 60, "{}", at(w / 2 - 1));
        assert!(at(w / 2) > 180, "{}", at(w / 2));
        assert_eq!(at(0), 60);
        assert_eq!(at(w - 1), 180);
        assert!(px.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn more_amount_sharpens_more() {
        let (w, h) = (16, 4);
        let overshoot = |amount| {
            let mut px = edge8(w, h);
            on(SharpenFor::GlossyPaper, amount).apply_rgba8(&mut px, w, h, 240);
            px[((w + w / 2) * 4) as usize]
        };
        let (low, std, high) = (
            overshoot(SharpenAmount::Low),
            overshoot(SharpenAmount::Standard),
            overshoot(SharpenAmount::High),
        );
        assert!(180 < low && low < std && std < high, "{low} {std} {high}");
    }

    #[test]
    fn paper_radius_grows_with_resolution_and_screen_does_not() {
        let radius = |s: OutputSharpening, ppi| s.mask(ppi).unwrap().0;
        let matte = on(SharpenFor::MattePaper, SharpenAmount::Standard);
        let glossy = on(SharpenFor::GlossyPaper, SharpenAmount::Standard);
        let screen = on(SharpenFor::Screen, SharpenAmount::Standard);
        assert!(radius(matte, 360) > radius(matte, 240));
        assert!(radius(matte, 240) > radius(glossy, 240));
        assert_eq!(radius(screen, 72), radius(screen, 600));
        // Extremes stay in a sensible range.
        assert_eq!(radius(matte, 1), 0.5);
        assert_eq!(radius(matte, 2400), 3.0);
    }

    #[test]
    fn eight_and_sixteen_bits_agree() {
        let (w, h) = (20, 5);
        let mut px8 = edge8(w, h);
        let mut px16: Vec<u16> = px8.iter().map(|&v| u16::from(v) * 257).collect();
        let s = on(SharpenFor::MattePaper, SharpenAmount::High);
        s.apply_rgba8(&mut px8, w, h, 240);
        s.apply_rgba16(&mut px16, w, h, 240);
        for (a, b) in px8.iter().zip(&px16) {
            assert!((f32::from(*a) - f32::from(*b) / 257.0).abs() <= 1.0, "{a} {b}");
        }
    }

    #[test]
    fn bands_do_not_show() {
        // A diagonal pattern, so every row differs; one band and bands of 3 rows must match.
        let (w, h) = (13u32, 11u32);
        let px: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let v = (((i % w) * 37 + (i / w) * 53) % 256) as u8;
                [v, 255 - v, v / 2, 255]
            })
            .collect();
        let mut whole = px.clone();
        let mut banded = px;
        unsharp(&mut whole, w, h, 1.2, 1.0, h as usize);
        unsharp(&mut banded, w, h, 1.2, 1.0, 3);
        assert_eq!(whole, banded);
    }

    #[test]
    #[cfg(not(debug_assertions))]
    fn a_wrong_buffer_size_is_left_alone() {
        let mut px = vec![10u8; 7];
        unsharp(&mut px, 2, 2, 1.0, 1.0, 64);
        assert_eq!(px, vec![10u8; 7]);
    }

    #[test]
    fn settings_saved_before_sharpening_read_as_off() {
        let s: OutputSharpening = serde_json::from_str("{}").unwrap();
        assert_eq!(s, OutputSharpening::default());
        assert!(!s.on);
    }
}
