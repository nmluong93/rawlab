//! Turning a lensfun calibration into a [`LensProfile`] for one photo: interpolate it to the
//! photo's focal length and aperture, and convert from lensfun's coordinates to ours (radius 1
//! at the image corner).
//!
//! Lensfun's distortion and TCA models measure the radius in units of half the short side of the
//! calibration camera's sensor; vignetting measures it in units of that sensor's half diagonal.
//! A lens used on a camera with another crop factor sees a smaller or larger part of the image
//! circle, which the conversion accounts for.

use crate::lens::profile::{LensProfile, ProfileSource};

use super::db::{LensEntry, lens};

/// Knots of the converted curves, spread over radius 0..`KNOT_REACH`; past 1 so read positions
/// slightly beyond the corner still find data.
const KNOTS: usize = 34;
const KNOT_REACH: f32 = 1.1;
/// F-number assumed when the file does not record one (a manual lens): wide open usually shows
/// the most vignetting, so assume a middle value rather than over-correcting.
const DEFAULT_F_NUMBER: f32 = 4.0;

/// The profile of lensfun lens `maker` / `model` for a photo from a camera with `crop` factor,
/// shot at `focal` mm and `f_number` when known.
pub(crate) fn profile_for(
    maker: &str,
    model: &str,
    crop: f32,
    focal: Option<f32>,
    f_number: Option<f32>,
) -> Option<LensProfile> {
    let l = lens(maker, model)?;
    Some(build(l, crop, focal, f_number))
}

fn build(l: &LensEntry, crop: f32, focal: Option<f32>, f_number: Option<f32>) -> LensProfile {
    let focal = focal.filter(|f| *f > 0.0).unwrap_or(l.focal[0]);
    let aperture = f_number.filter(|a| *a > 0.0).unwrap_or(DEFAULT_F_NUMBER);
    let crop = if crop > 0.0 { crop } else { 1.0 };
    // Our radius 1 (this photo's half diagonal) in lensfun's units.
    let to_hugin = l.aspect.hypot(1.0) * l.crop / crop;
    let to_vignette = l.crop / crop;

    let dist = interpolate_by_focal(&l.dist, focal, |e| e.0, |e| [e.2, e.3, e.4])
        .map(|(p, i)| (l.dist[i].1.as_str(), p));
    let tca = interpolate_by_focal(&l.tca, focal, |e| e[0], |e| [e[1], e[2], e[3], e[4], e[5], e[6]]);
    let vig = vignetting_at(&l.vig, focal, aperture);

    let distortion = |x: f32| -> f32 {
        match dist {
            Some(("ptlens", [a, b, c])) => a * x * x * x + b * x * x + c * x + 1.0 - a - b - c,
            Some(("poly3", [k1, _, _])) => 1.0 - k1 + k1 * x * x,
            Some(("poly5", [k1, k2, _])) => 1.0 + k1 * x * x + k2 * x.powi(4),
            _ => 1.0,
        }
    };
    let knots: Vec<f32> = (0..KNOTS)
        .map(|i| KNOT_REACH * i as f32 / (KNOTS - 1) as f32)
        .collect();
    let mut ca_red = Vec::new();
    let mut ca_blue = Vec::new();
    if let Some((t, _)) = tca {
        for &k in &knots {
            // TCA acts on the distorted position.
            let x = k * to_hugin;
            let xd = x * distortion(x);
            ca_red.push(t[0] * xd * xd + t[1] * xd + t[2]);
            ca_blue.push(t[3] * xd * xd + t[4] * xd + t[5]);
        }
    }
    LensProfile {
        source: ProfileSource::Lensfun,
        name: format!("{} {}", l.maker, l.model),
        distortion: knots.iter().map(|&k| distortion(k * to_hugin)).collect(),
        ca_red,
        ca_blue,
        vignetting: match vig {
            Some([k1, k2, k3]) => knots
                .iter()
                .map(|&k| {
                    let r2 = (k * to_vignette).powi(2);
                    (1.0 + r2 * (k1 + r2 * (k2 + r2 * k3))).max(0.05)
                })
                .collect(),
            None => Vec::new(),
        },
        knots,
    }
}

/// Parameters at `focal`, linear between the two nearest calibrated focal lengths (entries are
/// sorted by focal length). Returns the parameters and the index of the nearer entry. Entries
/// of different models are not blended: the nearer one is used.
fn interpolate_by_focal<E, const N: usize>(
    entries: &[E],
    focal: f32,
    focal_of: impl Fn(&E) -> f32,
    params: impl Fn(&E) -> [f32; N],
) -> Option<([f32; N], usize)>
where
    E: SameModel,
{
    let hi = entries.iter().position(|e| focal_of(e) >= focal);
    match hi {
        None => entries.len().checked_sub(1).map(|i| (params(&entries[i]), i)),
        Some(0) => Some((params(&entries[0]), 0)),
        Some(i) => {
            let (a, b) = (&entries[i - 1], &entries[i]);
            let (fa, fb) = (focal_of(a), focal_of(b));
            let t = if fb > fa { (focal - fa) / (fb - fa) } else { 0.0 };
            let nearer = if t < 0.5 { i - 1 } else { i };
            if !a.same_model(b) {
                return Some((params(&entries[nearer]), nearer));
            }
            let (pa, pb) = (params(a), params(b));
            Some((std::array::from_fn(|k| pa[k] + (pb[k] - pa[k]) * t), nearer))
        }
    }
}

/// Whether two calibration entries use the same model, so their parameters can be blended.
trait SameModel {
    fn same_model(&self, other: &Self) -> bool;
}

impl SameModel for (f32, String, f32, f32, f32) {
    fn same_model(&self, other: &Self) -> bool {
        self.1 == other.1
    }
}

impl SameModel for [f32; 7] {
    fn same_model(&self, _: &Self) -> bool {
        true
    }
}

/// Vignetting at `focal` and `aperture`: for each calibrated focal length, interpolate between
/// apertures in stops, then interpolate between focal lengths.
fn vignetting_at(entries: &[[f32; 5]], focal: f32, aperture: f32) -> Option<[f32; 3]> {
    let mut focals: Vec<f32> = entries.iter().map(|e| e[0]).collect();
    focals.dedup();
    let stops = aperture.max(0.5).log2();
    let per_focal: Vec<[f32; 3]> = focals
        .iter()
        .map(|&f| {
            let rows: Vec<&[f32; 5]> = entries.iter().filter(|e| e[0] == f).collect();
            let keys: Vec<f32> = rows.iter().map(|e| e[1].max(0.5).log2()).collect();
            let values: Vec<[f32; 3]> = rows.iter().map(|e| [e[2], e[3], e[4]]).collect();
            blend(&keys, &values, stops)
        })
        .collect();
    (!focals.is_empty()).then(|| blend(&focals, &per_focal, focal))
}

/// Linear blend of `values` over sorted `keys` at `x`, held constant outside.
fn blend(keys: &[f32], values: &[[f32; 3]], x: f32) -> [f32; 3] {
    match keys.iter().position(|&k| k >= x) {
        None => values[values.len() - 1],
        Some(0) => values[0],
        Some(i) => {
            let t = (x - keys[i - 1]) / (keys[i] - keys[i - 1]).max(1e-6);
            std::array::from_fn(|k| values[i - 1][k] + (values[i][k] - values[i - 1][k]) * t)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> LensEntry {
        LensEntry {
            maker: "Test".into(),
            model: "24-70mm".into(),
            mounts: vec![],
            crop: 1.0,
            aspect: 1.5,
            focal: [24.0, 70.0],
            dist: vec![
                (24.0, "poly3".into(), -0.02, 0.0, 0.0),
                (70.0, "poly3".into(), 0.02, 0.0, 0.0),
            ],
            tca: vec![[24.0, 0.0, 0.0, 1.001, 0.0, 0.0, 0.999]],
            vig: vec![[24.0, 2.8, -0.6, 0.0, 0.0], [24.0, 8.0, -0.2, 0.0, 0.0]],
        }
    }

    #[test]
    fn interpolates_distortion_by_focal_and_converts_radius() {
        let l = entry();
        let mid = build(&l, 1.0, Some(47.0), Some(2.8));
        assert!(
            mid.distortion.iter().all(|d| (d - 1.0).abs() < 1e-6),
            "k1 blends to 0 at 47 mm"
        );
        let wide = build(&l, 1.0, Some(24.0), Some(2.8));
        // poly3 at the corner: x = hypot(1.5, 1) = 1.80, ratio = 1 - k1 + k1 x^2.
        let x = 1.5f32.hypot(1.0);
        assert!((wide.distortion_at(1.0) - (1.02 - 0.02 * x * x)).abs() < 1e-3);
        assert!(
            wide.distortion_at(1.0) < 1.0,
            "barrel: corners read nearer the centre"
        );
        assert_eq!(wide.source, ProfileSource::Lensfun);
    }

    #[test]
    fn vignetting_interpolates_aperture_in_stops() {
        let l = entry();
        let open = build(&l, 1.0, Some(24.0), Some(2.8)).vignetting_at(1.0);
        let closed = build(&l, 1.0, Some(24.0), Some(8.0)).vignetting_at(1.0);
        let between = build(&l, 1.0, Some(24.0), Some(4.7)).vignetting_at(1.0);
        assert!(
            (open - 0.4).abs() < 1e-4 && (closed - 0.8).abs() < 1e-4,
            "{open} {closed}"
        );
        assert!(open < between && between < closed);
    }

    #[test]
    fn crop_camera_sees_less_of_the_lens() {
        let l = entry();
        let full = build(&l, 1.0, Some(24.0), Some(2.8));
        let apsc = build(&l, 1.5, Some(24.0), Some(2.8));
        assert!((apsc.vignetting_at(1.0) - full.vignetting_at(1.0 / 1.5)).abs() < 1e-3);
        assert!(apsc.vignetting_at(1.0) > full.vignetting_at(1.0));
    }

    #[test]
    fn tca_is_read_from_the_calibration() {
        let p = build(&entry(), 1.0, Some(50.0), None);
        assert!(p.has_ca());
        assert!((p.ca_at(0.5)[0] - 1.001).abs() < 1e-6 && (p.ca_at(0.5)[1] - 0.999).abs() < 1e-6);
    }

    #[test]
    fn real_sony_profile_is_plausible() {
        let p = profile_for("Sony", "FE 28-70mm f/3.5-5.6 OSS", 1.0, Some(28.0), Some(5.6)).unwrap();
        assert!(
            p.distortion_at(1.0) < 1.0,
            "28 mm is barrel distorted: {}",
            p.distortion_at(1.0)
        );
        assert!(
            (0.3..0.9).contains(&p.vignetting_at(1.0)),
            "{}",
            p.vignetting_at(1.0)
        );
        assert!(p.has_ca());
        assert!(profile_for("Sony", "No such lens", 1.0, None, None).is_none());
    }
}
