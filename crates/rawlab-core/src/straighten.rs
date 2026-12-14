//! Auto straighten: estimate how far a photo's horizon or verticals lean, from the
//! directions of its strong edges.

/// Edges leaning more than this many degrees from level or plumb are not considered.
const MAX_TILT_DEG: f32 = 20.0;
/// Histogram bins per degree.
const BINS_PER_DEG: f32 = 10.0;
/// Share of all edge weight the winning direction must gather to be trusted.
const MIN_PEAK_SHARE: f32 = 0.03;

/// The straighten angle (degrees, positive turns the picture clockwise) that levels the
/// dominant near-horizontal or near-vertical lines of an RGBA8 image, or `None` when no clear
/// direction stands out.
pub fn estimate_angle(rgba: &[u8], width: u32, height: u32) -> Option<f32> {
    let (w, h) = (width as usize, height as usize);
    if w < 3 || h < 3 || rgba.len() < w * h * 4 {
        return None;
    }
    let luma: Vec<f32> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| 0.25 * p[0] as f32 + 0.5 * p[1] as f32 + 0.25 * p[2] as f32)
        .collect();
    let bins = (2.0 * MAX_TILT_DEG * BINS_PER_DEG) as usize + 1;
    let mut hist = vec![0f32; bins];
    let mut total = 0f32;
    let at = |x: usize, y: usize| luma[y * w + x];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            // Sobel gradient.
            let gx = at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x - 1, y)
                - at(x - 1, y + 1);
            let gy = at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1)
                - at(x - 1, y - 1)
                - 2.0 * at(x, y - 1)
                - at(x + 1, y - 1);
            let m2 = gx * gx + gy * gy;
            if m2 < 1.0 {
                continue;
            }
            total += m2;
            // The edge runs across the gradient; fold its direction to the nearest axis.
            let mut tilt = gy.atan2(gx).to_degrees() + 90.0;
            while tilt > 45.0 {
                tilt -= 90.0;
            }
            while tilt <= -45.0 {
                tilt += 90.0;
            }
            if tilt.abs() > MAX_TILT_DEG {
                continue;
            }
            let i = ((tilt + MAX_TILT_DEG) * BINS_PER_DEG).round() as usize;
            hist[i.min(bins - 1)] += m2;
        }
    }
    if total <= 0.0 {
        return None;
    }
    // Smooth over about half a degree so a slightly noisy line still gathers in one peak.
    let r = (BINS_PER_DEG / 2.0) as isize;
    let smooth: Vec<f32> = (0..bins as isize)
        .map(|i| {
            (-r..=r)
                .filter_map(|k| hist.get((i + k) as usize).filter(|_| i + k >= 0))
                .sum()
        })
        .collect();
    let (best, &peak) = smooth.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    if peak < MIN_PEAK_SHARE * total {
        return None;
    }
    // Centre of the edge weight inside the winning window.
    let (lo, hi) = (best.saturating_sub(r as usize), (best + r as usize).min(bins - 1));
    let (sum, weight) = (lo..=hi).fold((0f32, 0f32), |(s, w), j| (s + hist[j] * j as f32, w + hist[j]));
    let tilt = sum / weight / BINS_PER_DEG - MAX_TILT_DEG;
    // Turning by -tilt levels the line (screen y points down).
    Some(-tilt)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Smooth dark and light bands whose edges lean by `deg` (screen coordinates, y down).
    fn bands(w: u32, h: u32, deg: f32) -> Vec<u8> {
        let t = deg.to_radians().tan();
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let yy = y as f32 - (x as f32 - w as f32 / 2.0) * t;
                // Smooth bands, as a lens renders edges (hard steps would make a staircase).
                let v = (125.0 + 85.0 * (yy / 48.0 * std::f32::consts::TAU).sin()) as u8;
                px.extend([v, v, v, 255]);
            }
        }
        px
    }

    #[test]
    fn finds_the_lean_of_tilted_lines() {
        for deg in [-6.0f32, -2.5, 3.0, 8.0] {
            let a = estimate_angle(&bands(300, 200, deg), 300, 200).expect("clear lines");
            assert!((a + deg).abs() < 0.5, "lean {deg}: got {a}");
        }
    }

    #[test]
    fn level_lines_need_no_turn() {
        let a = estimate_angle(&bands(300, 200, 0.0), 300, 200).unwrap();
        assert!(a.abs() < 0.2, "{a}");
    }

    #[test]
    fn flat_image_has_no_answer() {
        let px = vec![128u8; 50 * 40 * 4];
        assert_eq!(estimate_angle(&px, 50, 40), None);
        assert_eq!(estimate_angle(&[], 0, 0), None);
    }
}
