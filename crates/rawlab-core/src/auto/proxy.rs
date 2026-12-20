//! The analysis proxy: a small linear copy of the photo that Auto reads instead of the full
//! sensor data, built once per photo while it is decoded.

use rayon::prelude::*;

use crate::decode::RawFrame;

/// Long edge of the proxy in pixels. About 512 x 341 for a 3:2 sensor: enough for stable
/// statistics, small enough to keep for every open photo (about 4 MB).
pub(crate) const PROXY_LONG_EDGE: u32 = 512;

/// A normalized sensor value at or above this counts as clipped.
const CLIP_LEVEL: f32 = 0.98;

/// One proxy pixel: the average of a block of Bayer tiles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ProxyPixel {
    /// Normalized camera RGB (0..1, before white balance), like the demosaiced base image.
    pub cam: [f32; 3],
    /// Share of the block's photosites that were clipped at the sensor's white level.
    pub clipped: f32,
    /// Centre of the block in source uv (0..1), for lens vignetting and centre weighting.
    pub uv: [f32; 2],
}

/// A downsampled, linear camera-RGB copy of one photo, for Auto's statistics.
#[derive(Debug, Clone, Default)]
pub struct AnalysisProxy {
    pub(crate) pixels: Vec<ProxyPixel>,
}

impl AnalysisProxy {
    /// Bin `frame`'s Bayer tiles into one camera-RGB pixel each (no demosaic needed), averaged
    /// down to about [`PROXY_LONG_EDGE`] pixels on the long edge. A frame without sensor data
    /// gives an empty proxy, for which Auto leaves the photo unchanged; so does a CFA with a
    /// fourth color.
    pub fn from_frame(frame: &RawFrame) -> Self {
        let (tiles_w, tiles_h) = (frame.width / 2, frame.height / 2);
        let rgb = frame.layout == crate::decode::SensorLayout::Rgb;
        let spp = frame.layout.samples();
        let expected = frame.width as usize * frame.height as usize * spp;
        // The decoder rejects non-RGB CFAs, but `RawFrame` is public: never index past blue.
        let rgb_cfa = frame.cfa.iter().all(|&c| c <= 2);
        if tiles_w == 0 || tiles_h == 0 || frame.data.len() < expected || !rgb_cfa {
            return Self::default();
        }
        let step = tiles_w.max(tiles_h).div_ceil(PROXY_LONG_EDGE).max(1);
        let (pw, ph) = ((tiles_w / step).max(1), (tiles_h / step).max(1));
        let range: [f32; 4] = std::array::from_fn(|i| (frame.white - frame.black[i]).max(1.0));
        let pixels = (0..ph)
            .into_par_iter()
            .flat_map_iter(|py| {
                (0..pw).map(move |px| {
                    let mut sum = [0.0f32; 3];
                    let mut count = [0u32; 3];
                    let mut clipped = 0u32;
                    let tx0 = px * step;
                    let ty0 = py * step;
                    let tx1 = (tx0 + step).min(tiles_w);
                    let ty1 = (ty0 + step).min(tiles_h);
                    for ty in ty0..ty1 {
                        for tx in tx0..tx1 {
                            for (i, &c) in frame.cfa.iter().enumerate() {
                                let x = tx * 2 + (i as u32 & 1);
                                let y = ty * 2 + (i as u32 >> 1);
                                // An RGB frame reads the tile's channel at each of its four
                                // pixels (one red, two green, one blue: the same weights).
                                let at = y as usize * frame.width as usize + x as usize;
                                let (raw, b) = if rgb {
                                    (frame.data[at * 3 + c as usize], c as usize)
                                } else {
                                    (frame.data[at], i)
                                };
                                let v = ((raw as f32 - frame.black[b]) / range[b]).max(0.0);
                                clipped += (v >= CLIP_LEVEL) as u32;
                                sum[c as usize] += v.min(1.0);
                                count[c as usize] += 1;
                            }
                        }
                    }
                    let sites = ((tx1 - tx0) * (ty1 - ty0) * 4).max(1);
                    let mid = |a: u32, b: u32| (a * 2 + b) as f32 / 2.0;
                    ProxyPixel {
                        cam: std::array::from_fn(|c| sum[c] / count[c].max(1) as f32),
                        clipped: clipped as f32 / sites as f32,
                        uv: [
                            mid(tx0, tx1 - tx0) * 2.0 / frame.width as f32,
                            mid(ty0, ty1 - ty0) * 2.0 / frame.height as f32,
                        ],
                    }
                })
            })
            .collect();
        Self { pixels }
    }

    pub fn is_empty(&self) -> bool {
        self.pixels.is_empty()
    }
}
