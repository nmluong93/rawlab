//! [`LensProfile`]: how a lens distorts, fringes and darkens toward the corners, as curves over
//! the image radius.

/// Where a profile came from, shown in the Lens Corrections panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileSource {
    /// The correction data Sony cameras write into every ARW for the mounted lens.
    SonyEmbedded,
    /// A profile from the bundled lensfun database.
    Lensfun,
}

impl ProfileSource {
    pub fn label(self) -> &'static str {
        match self {
            ProfileSource::SonyEmbedded => "lens data from the camera",
            ProfileSource::Lensfun => "lensfun profile",
        }
    }
}

/// Radial correction curves for one photo. Radii are normalized so the image corner is 1 (half
/// the diagonal from the centre). Every curve is piecewise linear through `knots` and constant
/// beyond the first and last knot.
#[derive(Debug, Clone, PartialEq)]
pub struct LensProfile {
    pub source: ProfileSource,
    /// The lens, for the panel.
    pub name: String,
    pub knots: Vec<f32>,
    /// Geometry: radius to read from divided by the radius drawn, per knot.
    pub distortion: Vec<f32>,
    /// Extra radius factor for red and for blue, relative to green (lateral chromatic
    /// aberration). Empty when the file has no such data.
    pub ca_red: Vec<f32>,
    pub ca_blue: Vec<f32>,
    /// Brightness the lens delivers at each radius relative to the centre. The correction
    /// divides by it. Empty when the file has no such data.
    pub vignetting: Vec<f32>,
}

/// Most knots a Sony curve has (the tags hold up to 16).
const SONY_MAX_KNOTS: usize = 16;

impl LensProfile {
    /// Read Sony's DistortionCorrParams, ChromaticAberrationCorrParams and VignettingCorrParams.
    /// Each array starts with its value count (the CA array holds red then blue). Missing CA or
    /// vignetting arrays are allowed; inconsistent arrays give `None`.
    ///
    /// Scales follow the format as documented by darktable's embedded-metadata lens module:
    /// distortion `1 + v / 2^14`, CA `1 + v / 2^21`, vignetting brightness `2^(0.5 - 2^(v / 2^13 - 1))`,
    /// at knots `(i + 0.5) / (n - 1)`.
    pub fn from_sony(distortion: &[i32], ca: Option<&[i32]>, vignetting: Option<&[i32]>) -> Option<Self> {
        let n = usize::try_from(*distortion.first()?).ok()?;
        if !(2..=SONY_MAX_KNOTS).contains(&n) || distortion.len() < n + 1 {
            return None;
        }
        let values = |a: &[i32], count: usize| -> Option<Vec<i32>> {
            (usize::try_from(*a.first()?).ok()? == count && a.len() > count).then(|| a[1..=count].to_vec())
        };
        let (ca_red, ca_blue) = match ca {
            Some(a) => {
                let v = values(a, 2 * n)?;
                let scale = |v: &[i32]| v.iter().map(|&x| 1.0 + x as f32 / 2f32.powi(21)).collect();
                (scale(&v[..n]), scale(&v[n..]))
            }
            None => (Vec::new(), Vec::new()),
        };
        let vignetting = match vignetting {
            Some(a) => values(a, n)?
                .iter()
                .map(|&x| 2f32.powf(0.5 - 2f32.powf(x as f32 / 2f32.powi(13) - 1.0)))
                .collect(),
            None => Vec::new(),
        };
        Some(Self {
            source: ProfileSource::SonyEmbedded,
            name: String::new(),
            knots: (0..n).map(|i| (i as f32 + 0.5) / (n - 1) as f32).collect(),
            distortion: distortion[1..=n]
                .iter()
                .map(|&x| 1.0 + x as f32 / 2f32.powi(14))
                .collect(),
            ca_red,
            ca_blue,
            vignetting,
        })
    }

    pub fn has_ca(&self) -> bool {
        !self.ca_red.is_empty()
    }

    /// Distortion ratio at radius `r`.
    pub fn distortion_at(&self, r: f32) -> f32 {
        interpolate(&self.knots, &self.distortion, r)
    }

    /// Red and blue radius factors at `r`; 1 without CA data.
    pub fn ca_at(&self, r: f32) -> [f32; 2] {
        [
            interpolate(&self.knots, &self.ca_red, r),
            interpolate(&self.knots, &self.ca_blue, r),
        ]
    }

    /// Relative brightness at `r`; 1 without vignetting data.
    pub fn vignetting_at(&self, r: f32) -> f32 {
        interpolate(&self.knots, &self.vignetting, r)
    }
}

/// Piecewise linear through (`xs`, `ys`), constant outside; 1 when `ys` is empty.
fn interpolate(xs: &[f32], ys: &[f32], x: f32) -> f32 {
    let (Some(&first), Some(&last)) = (ys.first(), ys.last()) else {
        return 1.0;
    };
    if x <= xs[0] {
        return first;
    }
    for i in 1..ys.len() {
        if x <= xs[i] {
            let t = (x - xs[i - 1]) / (xs[i] - xs[i - 1]);
            return ys[i - 1] + (ys[i] - ys[i - 1]) * t;
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sony_arrays() {
        let dist = [4, 0, -16384, 16384, 0];
        let ca = [8, 0, 2048, 0, 0, 0, -2048, 0, 0];
        let vig = [4, 0, 8192, 0, 0];
        let p = LensProfile::from_sony(&dist, Some(&ca), Some(&vig)).unwrap();
        assert_eq!(p.knots, vec![0.5 / 3.0, 1.5 / 3.0, 2.5 / 3.0, 3.5 / 3.0]);
        assert_eq!(p.distortion, vec![1.0, 0.0, 2.0, 1.0]);
        assert_eq!(p.ca_red[1], 1.0 + 2048.0 / 2f32.powi(21));
        assert_eq!(p.ca_blue[1], 1.0 - 2048.0 / 2f32.powi(21));
        assert_eq!(p.vignetting[0], 1.0, "a zero value means no vignetting");
        assert!(
            p.vignetting[1] < 1.0,
            "positive values darken: {}",
            p.vignetting[1]
        );
        assert!(p.has_ca());
    }

    #[test]
    fn interpolates_between_knots_and_holds_outside() {
        let p = LensProfile::from_sony(&[3, 0, 16384, 0], None, None).unwrap();
        // knots 0.25, 0.75, 1.25; ratios 1, 2, 1
        assert_eq!(p.distortion_at(0.0), 1.0);
        assert!((p.distortion_at(0.5) - 1.5).abs() < 1e-6);
        assert_eq!(p.distortion_at(0.75), 2.0);
        assert_eq!(p.distortion_at(5.0), 1.0);
        assert_eq!(p.ca_at(0.6), [1.0, 1.0]);
        assert_eq!(p.vignetting_at(0.6), 1.0);
        assert!(!p.has_ca());
    }

    #[test]
    fn rejects_inconsistent_arrays() {
        assert!(LensProfile::from_sony(&[], None, None).is_none());
        assert!(LensProfile::from_sony(&[1, 0], None, None).is_none(), "one knot");
        assert!(
            LensProfile::from_sony(&[17; 18], None, None).is_none(),
            "too many knots"
        );
        assert!(
            LensProfile::from_sony(&[4, 0, 0], None, None).is_none(),
            "truncated"
        );
        assert!(LensProfile::from_sony(&[-3, 0, 0, 0], None, None).is_none());
        let dist = [2, 0, 0];
        assert!(
            LensProfile::from_sony(&dist, Some(&[2, 0, 0]), None).is_none(),
            "CA needs 2n values"
        );
        assert!(LensProfile::from_sony(&dist, None, Some(&[3, 0, 0, 0])).is_none());
        assert!(LensProfile::from_sony(&dist, Some(&[4, 0, 0, 0, 0]), Some(&[2, 0, 0])).is_some());
    }
}
