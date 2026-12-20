//! Merge to HDR: bracketed exposures of one scene become one sensor frame with the range of
//! all of them. The merge happens on the sensor samples (before demosaic), so the result is
//! an ordinary RAW the pipeline develops like any other, saved as a DNG.
//!
//! Frames are sorted from dark to bright, and each is lined up with the next by a translation
//! (`align`), in whole 2x2 cells so a Bayer pattern keeps its phase; the shifts add up to each
//! frame's place against the darkest. Exposure ratios are measured between neighbours the same
//! way and multiplied, so even a wide bracket (8 EV and more) has well exposed pixels to
//! compare at every step, and no metadata is needed. Each sample is the weighted mean of the frames' values scaled to the
//! darkest exposure: a frame counts more the longer its exposure (less noise) and not at all
//! where it is clipped.

use rayon::prelude::*;

use super::MergeError;
use super::align::{Plane, normalized, translation};
use crate::decode::RawFrame;

/// The merged frame, and the exposure change (in EV) that brings it back to the brightness of
/// the middle bracket: the merge is scaled to the darkest frame, so it opens dark.
#[derive(Debug)]
pub struct HdrMerge {
    pub frame: RawFrame,
    pub exposure_ev: f32,
}

/// A sample above this share of the range counts as clipped.
const CLIPPED: f32 = 0.95;
/// Weights fall off from here to [`CLIPPED`], so a frame fades out before it clips.
const FADE: f32 = 0.85;
/// The farthest frames are moved to line up, in pixels.
const MAX_SHIFT: usize = 128;

/// Merge bracketed `frames` of one scene. They must come from the same camera at the same
/// size; any order.
pub fn merge_hdr(frames: &[RawFrame]) -> Result<HdrMerge, MergeError> {
    super::check_alike(frames)?;
    let planes: Vec<Plane> = frames.iter().map(Plane::of_frame).collect();
    let mean = |p: &Plane| p.v.iter().sum::<f32>() / p.v.len().max(1) as f32;
    let mut order: Vec<usize> = (0..frames.len()).collect();
    order.sort_by(|&a, &b| mean(&planes[a]).total_cmp(&mean(&planes[b])));
    let reference = order[0];
    // Shifts against the darkest frame in full-size pixels (always even), and exposure
    // against it, chained from neighbour to neighbour.
    let mut shifts = vec![(0i32, 0i32); frames.len()];
    let mut ratios = vec![1.0f32; frames.len()];
    for pair in order.windows(2) {
        let (prev, cur) = (pair[0], pair[1]);
        let (dx, dy) = translation(&planes[prev], &planes[cur], MAX_SHIFT / 2);
        let step = (dx * 2, dy * 2);
        shifts[cur] = (shifts[prev].0 + step.0, shifts[prev].1 + step.1);
        ratios[cur] = ratios[prev] * exposure_ratio(&frames[prev], &frames[cur], step);
    }

    let base = &frames[reference];
    let (w, h) = (base.width as usize, base.height as usize);
    let spp = base.layout.samples();
    let mut data = vec![0u16; w * h * spp];
    data.par_chunks_mut(w * spp).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            for c in 0..spp {
                let (mut sum, mut weight) = (0.0f32, 0.0f32);
                for (i, f) in frames.iter().enumerate() {
                    let Some((sx, sy)) = shifted(x, y, shifts[i], w, h) else {
                        continue;
                    };
                    let v = normalized(f, sx, sy, c);
                    let wt = hat(v) * ratios[i];
                    sum += wt * v / ratios[i];
                    weight += wt;
                }
                let radiance = if weight > 0.0 {
                    sum / weight
                } else {
                    // Clipped in every frame (or only the reference covers it).
                    normalized(base, x, y, c)
                };
                row[x * spp + c] = (radiance * 65535.0).round().clamp(0.0, 65535.0) as u16;
            }
        }
    });

    let mut sorted = ratios.clone();
    sorted.sort_by(f32::total_cmp);
    let middle = sorted[sorted.len() / 2];
    let frame = RawFrame {
        make: base.make.clone(),
        model: base.model.clone(),
        width: base.width,
        height: base.height,
        layout: base.layout,
        cfa: base.cfa,
        black: [0.0; 4],
        white: 65535.0,
        as_shot_wb: base.as_shot_wb,
        xyz_to_cam: base.xyz_to_cam,
        orientation: base.orientation,
        lens: base.lens.clone(),
        camera_profiles: Vec::new(),
        data,
    };
    Ok(HdrMerge {
        frame,
        exposure_ev: middle.max(1.0).log2(),
    })
}

/// How much a sample counts by its level: fully up to [`FADE`], nothing once clipped.
fn hat(v: f32) -> f32 {
    if v >= CLIPPED {
        0.0
    } else if v > FADE {
        (CLIPPED - v) / (CLIPPED - FADE)
    } else {
        1.0
    }
}

/// Where (x, y) of the reference lands in a frame moved by `shift`, if inside it.
fn shifted(x: usize, y: usize, shift: (i32, i32), w: usize, h: usize) -> Option<(usize, usize)> {
    let (sx, sy) = (x as i64 + shift.0 as i64, y as i64 + shift.1 as i64);
    (sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h).then_some((sx as usize, sy as usize))
}

/// The exposure of `frame` relative to `reference`, from the samples well exposed in both
/// (every 7th sample, which is plenty).
fn exposure_ratio(reference: &RawFrame, frame: &RawFrame, shift: (i32, i32)) -> f32 {
    let (w, h) = (reference.width as usize, reference.height as usize);
    let spp = reference.layout.samples();
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for i in (0..w * h * spp).step_by(7) {
        let (c, p) = (i % spp, i / spp);
        let (x, y) = (p % w, p / w);
        let Some((sx, sy)) = shifted(x, y, shift, w, h) else {
            continue;
        };
        let r = normalized(reference, x, y, c);
        let v = normalized(frame, sx, sy, c);
        if (0.01..FADE).contains(&r) && (0.01..FADE).contains(&v) {
            a += r as f64;
            b += v as f64;
        }
    }
    if a > 0.0 { (b / a).max(1e-3) as f32 } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::SensorLayout;
    use crate::synthetic;

    /// A scene with a range far wider than one exposure: 0.002 to 8 (in units where 1 clips
    /// the darkest frame at gain 1).
    fn scene(x: u32, y: u32) -> [f32; 3] {
        let t = (x as f32 / 95.0 + y as f32 / 300.0).min(1.0);
        let v = 0.002 * (4000.0f32).powf(t);
        [v, v * 0.8, v * 0.6]
    }

    /// A Bayer frame of the scene at `gain`, seen from (ox, oy).
    fn bracket(gain: f32, ox: u32, oy: u32) -> RawFrame {
        synthetic::pattern_frame(96, 64, |x, y| scene(x + ox, y + oy).map(|v| v * gain))
    }

    fn radiance(f: &RawFrame, x: usize, y: usize) -> f32 {
        normalized(f, x, y, 0)
    }

    #[test]
    fn brackets_merge_into_one_wide_range_frame() {
        // Two stops apart, darkest first in the list or not.
        let frames = [bracket(4.0, 0, 0), bracket(0.25, 0, 0), bracket(1.0, 0, 0)];
        let merged = merge_hdr(&frames).unwrap();
        assert_eq!(merged.frame.layout, SensorLayout::Bayer);
        assert_eq!((merged.frame.black, merged.frame.white), ([0.0; 4], 65535.0));
        assert!((merged.exposure_ev - 2.0).abs() < 0.1, "{}", merged.exposure_ev);
        // Every red site follows the scene at the darkest gain, from deep shadow (where only
        // the brightest frame has signal) to the highlights the brighter ones clip.
        let mut worst = 0.0f32;
        for y in (0..64).step_by(2) {
            for x in (0..96).step_by(2) {
                let want = (scene(x as u32, y as u32)[0] * 0.25).min(1.0);
                let got = radiance(&merged.frame, x, y);
                worst = worst.max((got - want).abs() / want.max(0.002));
            }
        }
        assert!(worst < 0.05, "worst relative error {worst}");
    }

    #[test]
    fn a_wide_bracket_chains_its_exposures() {
        // Five frames two stops apart (8 EV): the darkest and brightest share almost no well
        // exposed pixels, so their ratio must come through the frames between.
        let wide = |x: u32, y: u32| {
            let t = (x as f32 / 95.0 + y as f32 / 300.0).min(1.0);
            let v = 0.002 * 8000f32.powf(t);
            [v, v * 0.8, v * 0.6]
        };
        let gains = [1.0, 16.0, 1.0 / 16.0, 4.0, 0.25];
        let frames: Vec<RawFrame> = gains
            .iter()
            .map(|&g| synthetic::pattern_frame(96, 64, |x, y| wide(x, y).map(|v| v * g)))
            .collect();
        let merged = merge_hdr(&frames).unwrap();
        assert!((merged.exposure_ev - 4.0).abs() < 0.15, "{}", merged.exposure_ev);
        let mut worst = 0.0f32;
        for y in (0..64).step_by(2) {
            for x in (0..96).step_by(2) {
                let want = (wide(x as u32, y as u32)[0] / 16.0).min(1.0);
                let got = radiance(&merged.frame, x, y);
                worst = worst.max((got - want).abs() / want.max(0.002));
            }
        }
        assert!(worst < 0.08, "worst relative error {worst}");
    }

    #[test]
    fn a_shifted_bracket_is_lined_up() {
        // The second frame looks 6 pixels further right and 4 down.
        let frames = [bracket(0.25, 10, 10), bracket(1.0, 16, 14)];
        let merged = merge_hdr(&frames).unwrap();
        // In the area both frames cover, the merge matches the darkest frame's view.
        for y in (8..40).step_by(2) {
            for x in (8..60).step_by(2) {
                let want = (scene(x as u32 + 10, y as u32 + 10)[0] * 0.25).min(1.0);
                let got = radiance(&merged.frame, x, y);
                assert!(
                    (got - want).abs() / want.max(0.002) < 0.05,
                    "({x},{y}) {got} vs {want}"
                );
            }
        }
    }

    #[test]
    fn clipping_everywhere_keeps_the_reference() {
        let frames = [
            synthetic::flat_frame(16, 16, [1.0; 3]),
            synthetic::flat_frame(16, 16, [1.0; 3]),
        ];
        let merged = merge_hdr(&frames).unwrap();
        assert!(merged.frame.data.iter().all(|&v| v == 65535));
    }

    #[test]
    fn frames_that_differ_are_refused() {
        assert!(matches!(
            merge_hdr(&[bracket(1.0, 0, 0)]),
            Err(MergeError::TooFew)
        ));
        let other = synthetic::flat_frame(32, 32, [0.5; 3]);
        assert!(matches!(
            merge_hdr(&[bracket(1.0, 0, 0), other]),
            Err(MergeError::Mismatch(_))
        ));
    }

    #[test]
    fn frames_too_small_to_align_are_refused() {
        for side in [1, 2, 15] {
            let tiny = || synthetic::flat_frame(side, side, [0.5; 3]);
            assert!(
                matches!(merge_hdr(&[tiny(), tiny()]), Err(MergeError::Mismatch(_))),
                "{side} px"
            );
        }
    }
}
