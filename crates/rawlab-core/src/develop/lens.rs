//! Lens corrections as numbers for the pipeline: where each output pixel reads the image
//! (distortion, and per channel for chromatic aberration) and a brightness gain (vignetting).
//! Must match the `lens_*` functions in `develop.wgsl`.
//!
//! Everything is radial about the image centre, with the radius normalized so the corner is 1.
//! [`resolve_lens`] bakes the profile, the CA fit and the manual sliders into small tables
//! indexed by radius, so the shader does two table lookups per pixel however many corrections
//! are on.

use crate::decode::RawFrame;
use crate::recipe::LensCorrection;

use super::smoothstep;

/// Entries in each radius table, from radius 0 to 1.
pub const LENS_TABLE: usize = 64;
/// Manual Distortion at +100 reads the corner from this much nearer the centre.
const MANUAL_DISTORTION: f32 = 0.15;
/// Manual Vignetting at +-100 changes the corners by this many stops.
const MANUAL_VIGNETTE_STOPS: f32 = 1.5;
/// Manual vignetting fades in from `midpoint / 100 * MIDPOINT_REACH` of the radius.
const MIDPOINT_REACH: f32 = 0.9;
/// Radii checked when choosing the zoom that hides the empty border.
const AUTOSCALE_SAMPLES: usize = 200;
/// Zoom range searched (beyond it the data is not a plausible lens) and bisection steps.
const MIN_ZOOM: f32 = 0.5;
const MAX_ZOOM: f32 = 2.0;
const ZOOM_ITERATIONS: usize = 24;

/// Resolved lens corrections.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensParams {
    /// False when no correction is set: the pipeline then reads the image as before.
    pub on: bool,
    /// True when red and blue read from other positions than green (chromatic aberration), so
    /// the GPU must sample three times instead of once.
    pub ca_on: bool,
    /// Turns a source offset from the centre in uv units into the normalized radius:
    /// `r = |(uv - 0.5) * aspect|`.
    pub aspect: [f32; 2],
    /// By output radius: read radius / output radius for red, green and blue, and the manual
    /// vignetting gain.
    pub remap: [[f32; 4]; LENS_TABLE],
    /// By source radius: the profile's vignetting gain.
    pub vignette: [f32; LENS_TABLE],
}

impl Default for LensParams {
    fn default() -> Self {
        Self {
            on: false,
            ca_on: false,
            aspect: [1.0, 1.0],
            remap: [[1.0; 4]; LENS_TABLE],
            vignette: [1.0; LENS_TABLE],
        }
    }
}

/// Bake `lc` for `frame` into tables.
pub(super) fn resolve_lens(frame: &RawFrame, lc: &LensCorrection) -> LensParams {
    let lens_profile = (lc.profile || lc.remove_ca)
        .then(|| frame.lens.profile(lc.profile_lens.as_ref()))
        .flatten();
    let profile = lens_profile.as_ref().filter(|_| lc.profile);
    // Remove CA uses the profile's CA data when it has some, the measured fit otherwise.
    let ca: Option<Box<dyn Fn(f32) -> [f32; 2]>> = match (lc.remove_ca, lens_profile.as_ref()) {
        (false, _) => None,
        (true, Some(p)) if p.has_ca() => Some(Box::new(|r| p.ca_at(r))),
        (true, _) => frame
            .lens
            .auto_ca
            .map(|k| Box::new(move |_| k) as Box<dyn Fn(f32) -> [f32; 2]>),
    };
    if profile.is_none() && ca.is_none() && lc.distortion == 0.0 && lc.vignetting == 0.0 {
        return LensParams::default();
    }

    let manual = lc.distortion / 100.0 * MANUAL_DISTORTION;
    let amount_d = lc.profile_distortion / 100.0;
    let amount_v = lc.profile_vignetting / 100.0;
    // Read radius / output radius per channel before zooming. The manual distortion acts on the
    // corrected image, so the profile is evaluated where the manual step reads.
    let ratios = |r: f32| -> [f32; 3] {
        let m = 1.0 - manual * r * r;
        let r1 = r * m;
        let p = profile.map_or(1.0, |p| 1.0 + amount_d * (p.distortion_at(r1) - 1.0));
        let g = m * p;
        let [cr, cb] = ca.as_ref().map_or([1.0, 1.0], |f| f(r1));
        [g * cr, g, g * cb]
    };

    // Zoom in by the least factor `z` at which no output pixel reads outside the image: for
    // every output radius from the inscribed circle out to the corner (the radii the border
    // has), the read radius must not pass the output radius, `ratio(r / z) / z <= 1`.
    let (w, h) = (frame.width.max(1) as f32, frame.height.max(1) as f32);
    let diag = w.hypot(h);
    let inner = w.min(h) / diag;
    let overshoot = |z: f32| {
        (0..AUTOSCALE_SAMPLES)
            .map(|i| inner + (1.0 - inner) * i as f32 / (AUTOSCALE_SAMPLES - 1) as f32)
            .flat_map(|r| ratios(r / z))
            .fold(0.0f32, f32::max)
            / z
    };
    let (mut lo, mut hi) = (MIN_ZOOM, MAX_ZOOM);
    for _ in 0..ZOOM_ITERATIONS {
        let mid = 0.5 * (lo + hi);
        if overshoot(mid) > 1.0 { lo = mid } else { hi = mid }
    }
    let zoom = hi;

    let midpoint_start = lc.vignette_midpoint / 100.0 * MIDPOINT_REACH;
    let manual_vignette = lc.vignetting / 100.0 * MANUAL_VIGNETTE_STOPS;
    let radius = |i: usize| i as f32 / (LENS_TABLE - 1) as f32;
    LensParams {
        on: true,
        ca_on: ca.is_some(),
        aspect: [2.0 * w / diag, 2.0 * h / diag],
        remap: std::array::from_fn(|i| {
            let r = radius(i);
            let f = ratios(r / zoom);
            let gain = if manual_vignette == 0.0 {
                1.0
            } else {
                (manual_vignette * smoothstep(midpoint_start, 1.0, r)).exp2()
            };
            [f[0] / zoom, f[1] / zoom, f[2] / zoom, gain]
        }),
        vignette: std::array::from_fn(|i| match profile {
            Some(p) if amount_v != 0.0 => p.vignetting_at(radius(i)).max(1e-3).powf(-amount_v),
            _ => 1.0,
        }),
    }
}

/// Linear interpolation in a radius table, clamped to radius 0..1.
fn lookup(at: impl Fn(usize) -> f32, r: f32) -> f32 {
    let x = r.clamp(0.0, 1.0) * (LENS_TABLE - 1) as f32;
    let i = (x as usize).min(LENS_TABLE - 2);
    let t = x - i as f32;
    at(i) + (at(i + 1) - at(i)) * t
}

/// Where the output pixel whose source position is (`u`, `v`) reads red, green and blue, and
/// the brightness gain for it.
pub(crate) fn lens_map(p: &LensParams, u: f32, v: f32) -> ([[f32; 2]; 3], f32) {
    let (du, dv) = (u - 0.5, v - 0.5);
    let r = (du * p.aspect[0]).hypot(dv * p.aspect[1]);
    let t: [f32; 4] = std::array::from_fn(|c| lookup(|i| p.remap[i][c], r));
    let uv = |k: f32| [0.5 + du * k, 0.5 + dv * k];
    let gain = t[3] * lookup(|i| p.vignette[i], r * t[1]);
    ([uv(t[0]), uv(t[1]), uv(t[2])], gain)
}

/// Bilinear read of channel `c` of a `w` x `h` image at `uv` (texel centres at (i + 0.5) / size),
/// clamped at the edges, like the GPU's linear sampler.
pub(super) fn sample_bilinear(img: &[[f32; 3]], w: u32, h: u32, uv: [f32; 2], c: usize) -> f32 {
    let x = uv[0] * w as f32 - 0.5;
    let y = uv[1] * h as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let cx = |v: f32| v.clamp(0.0, (w - 1) as f32) as usize;
    let cy = |v: f32| v.clamp(0.0, (h - 1) as f32) as usize;
    let at = |xi: usize, yi: usize| img[yi * w as usize + xi][c];
    let (a, b, ya, yb) = (cx(x0), cx(x0 + 1.0), cy(y0), cy(y0 + 1.0));
    let top = at(a, ya) + (at(b, ya) - at(a, ya)) * fx;
    let bottom = at(a, yb) + (at(b, yb) - at(a, yb)) * fx;
    top + (bottom - top) * fy
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lens::LensProfile;
    use crate::synthetic::flat_frame;

    fn frame_with_profile() -> RawFrame {
        let mut f = flat_frame(300, 200, [0.5; 3]);
        // Barrel distortion growing to 3 % at the corner, a little CA, 1 stop of vignetting.
        let d = [4, 0, -100, -300, -500];
        let ca = [8, 0, 200, 400, 600, 0, -200, -400, -600];
        let v = [4, 0, 4000, 8192, 10000];
        f.lens.embedded = LensProfile::from_sony(&d, Some(&ca), Some(&v));
        f
    }

    #[test]
    fn nothing_set_is_off_and_identity() {
        let p = resolve_lens(&frame_with_profile(), &LensCorrection::default());
        assert_eq!(p, LensParams::default());
        let (uv, gain) = lens_map(&p, 0.2, 0.9);
        for c in uv {
            assert!((c[0] - 0.2).abs() < 1e-6 && (c[1] - 0.9).abs() < 1e-6, "{uv:?}");
        }
        assert_eq!(gain, 1.0);
    }

    #[test]
    fn profile_without_data_in_the_file_is_off() {
        let lc = LensCorrection {
            profile: true,
            remove_ca: true,
            ..Default::default()
        };
        assert!(!resolve_lens(&flat_frame(30, 20, [0.5; 3]), &lc).on);
    }

    #[test]
    fn zoom_keeps_every_read_inside_the_image() {
        let f = frame_with_profile();
        for lc in [
            LensCorrection {
                profile: true,
                remove_ca: true,
                ..Default::default()
            },
            LensCorrection {
                distortion: -100.0,
                ..Default::default()
            },
            LensCorrection {
                distortion: 100.0,
                ..Default::default()
            },
            LensCorrection {
                profile: true,
                profile_distortion: 200.0,
                distortion: 60.0,
                ..Default::default()
            },
        ] {
            let p = resolve_lens(&f, &lc);
            assert!(p.on);
            assert_eq!(p.ca_on, lc.remove_ca);
            let mut widest = 0.0f32;
            for i in 0..=40 {
                for (u, v) in [
                    (i as f32 / 40.0, 0.0),
                    (i as f32 / 40.0, 1.0),
                    (0.0, i as f32 / 40.0),
                    (1.0, i as f32 / 40.0),
                ] {
                    for uv in lens_map(&p, u, v).0 {
                        assert!(
                            uv.iter().all(|x| (-1e-4..=1.0001).contains(x)),
                            "{lc:?} reads {uv:?}"
                        );
                        widest = widest.max((uv[0] - 0.5).abs()).max((uv[1] - 0.5).abs());
                    }
                }
            }
            // And the zoom does not throw away more than it must: some read reaches the edge.
            assert!(widest > 0.49, "{lc:?} only reaches {widest}");
        }
    }

    #[test]
    fn profile_vignetting_brightens_corners_by_amount() {
        let f = frame_with_profile();
        let gain_at_corner = |amount: f32| {
            let lc = LensCorrection {
                profile: true,
                profile_distortion: 0.0,
                profile_vignetting: amount,
                ..Default::default()
            };
            lens_map(&resolve_lens(&f, &lc), 0.999, 0.999).1
        };
        let full = gain_at_corner(100.0);
        assert!(full > 1.4, "{full}");
        assert!(
            (gain_at_corner(200.0) - full * full).abs() < 1e-3,
            "200 doubles the stops"
        );
        assert_eq!(gain_at_corner(0.0), 1.0);
        let centre = {
            let lc = LensCorrection {
                profile: true,
                ..Default::default()
            };
            lens_map(&resolve_lens(&f, &lc), 0.5, 0.5).1
        };
        assert!((centre - 1.0).abs() < 1e-3, "{centre}");
    }

    #[test]
    fn manual_vignetting_follows_sign_and_midpoint() {
        let f = flat_frame(300, 200, [0.5; 3]);
        let gain = |amount: f32, mid: f32, u: f32| {
            let lc = LensCorrection {
                vignetting: amount,
                vignette_midpoint: mid,
                ..Default::default()
            };
            lens_map(&resolve_lens(&f, &lc), u, 0.5).1
        };
        assert!(gain(100.0, 50.0, 0.0) > 1.5);
        assert!(gain(-100.0, 50.0, 0.0) < 0.75);
        assert!((gain(100.0, 50.0, 0.5) - 1.0).abs() < 1e-6, "centre unchanged");
        // A lower midpoint reaches further toward the centre.
        assert!(gain(100.0, 0.0, 0.3) > gain(100.0, 100.0, 0.3));
    }

    #[test]
    fn manual_distortion_direction() {
        let f = flat_frame(300, 200, [0.5; 3]);
        let reads = |amount: f32, u: f32| {
            let lc = LensCorrection {
                distortion: amount,
                ..Default::default()
            };
            lens_map(&resolve_lens(&f, &lc), u, 0.5).0[1][0]
        };
        // Straightening barrel distortion pulls mid-radius reads inward relative to the edge.
        let mid_pos = reads(100.0, 0.75) - 0.5;
        let edge_pos = reads(100.0, 1.0) - 0.5;
        assert!(mid_pos / edge_pos > 0.5, "{mid_pos} {edge_pos}");
        let mid_neg = reads(-100.0, 0.75) - 0.5;
        let edge_neg = reads(-100.0, 1.0) - 0.5;
        assert!(mid_neg / edge_neg < 0.5, "{mid_neg} {edge_neg}");
    }

    #[test]
    fn remove_ca_uses_file_data_then_measured_fit() {
        let lc = LensCorrection {
            remove_ca: true,
            ..Default::default()
        };
        let f = frame_with_profile();
        let p = resolve_lens(&f, &lc);
        assert!(p.ca_on);
        let (uv, _) = lens_map(&p, 1.0, 1.0);
        assert!(uv[0][0] > uv[1][0] && uv[2][0] < uv[1][0], "{uv:?}");

        let mut g = flat_frame(300, 200, [0.5; 3]);
        g.lens.auto_ca = Some([1.002, 0.999]);
        let p = resolve_lens(&g, &lc);
        let (uv, _) = lens_map(&p, 0.9, 0.5);
        let ratio = (uv[0][0] - 0.5) / (uv[1][0] - 0.5);
        assert!((ratio - 1.002).abs() < 1e-5, "{ratio}");
    }

    #[test]
    fn bilinear_matches_texel_centres_and_clamps() {
        let img: Vec<[f32; 3]> = (0..6).map(|i| [i as f32, 0.0, 0.0]).collect(); // 3 x 2
        assert_eq!(sample_bilinear(&img, 3, 2, [0.5 / 3.0, 0.25], 0), 0.0);
        assert_eq!(sample_bilinear(&img, 3, 2, [2.5 / 3.0, 0.75], 0), 5.0);
        assert!((sample_bilinear(&img, 3, 2, [1.0 / 3.0, 0.25], 0) - 0.5).abs() < 1e-6);
        assert_eq!(sample_bilinear(&img, 3, 2, [-1.0, -1.0], 0), 0.0);
        assert_eq!(sample_bilinear(&img, 3, 2, [2.0, 2.0], 0), 5.0);
    }
}
