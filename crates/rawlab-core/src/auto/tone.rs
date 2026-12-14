//! Auto Exposure, Contrast, Highlights, Shadows, Whites and Blacks, solved on the luminance
//! histogram with the same tone function the pipeline runs.

use crate::decode::RawFrame;
use crate::develop::{DevelopParams, TONE_GAMMA, tone_v1};
use crate::recipe::{EditRecipe, LensCorrection, ProcessVersion, ToneCurve};

use super::histogram::LogHistogram;
use super::scene::Scene;
use super::settings::AutoSettings;

/// Linear luminance the centre-weighted log-average is brought to: middle gray.
const KEY_TARGET: f32 = 0.18;
/// Positive exposure stops before the 99.5th percentile of unclipped pixels passes this
/// (linear): white. Letting it go further made a Sony A7 II sunset look like daylight, with
/// Whites pulled hard to compensate.
const BRIGHT_CAP: f32 = 1.0;
/// The 99.5th percentile should reach at least this (linear) after exposure.
const BRIGHT_FLOOR: f32 = 0.6;
/// Where the bright and dark percentiles should land after Auto (perceptual, 0..1).
const WHITE_TARGET: f32 = 0.95;
const BLACK_TARGET: f32 = 0.03;
/// Wanted spread between the 10th and 90th percentiles of the result (perceptual).
const SPREAD_TARGET: f32 = 0.55;

/// The tone function of `version`, on perceptual luminance.
fn tone(version: ProcessVersion, v: f32, p: &DevelopParams) -> f32 {
    match version {
        ProcessVersion::V1 => tone_v1(v, p),
    }
}

/// Solves the tone sliders for one photo. Holds the recipe it starts from with the tone
/// sliders zeroed, so earlier tone edits never compound.
pub(super) struct ToneSolver<'a> {
    frame: &'a RawFrame,
    base: EditRecipe,
    version: ProcessVersion,
}

impl<'a> ToneSolver<'a> {
    pub fn new(frame: &'a RawFrame, recipe: &EditRecipe) -> Self {
        let mut base = recipe.clone();
        AutoSettings::default().write(&mut base);
        // Only the tone numbers are read from these params: skip baking curve and lens tables.
        base.tone_curve = ToneCurve::default();
        base.lens = LensCorrection::default();
        Self {
            frame,
            version: recipe.process(),
            base,
        }
    }

    fn params(&self, s: &AutoSettings) -> DevelopParams {
        let mut r = self.base.clone();
        s.write(&mut r);
        DevelopParams::resolve(self.frame, &r)
    }

    /// Perceptual input values and weights of `h` at exposure `ev`.
    fn exposed(h: &LogHistogram, ev: f32) -> Vec<(f32, f32)> {
        let gain = ev.exp2();
        h.iter()
            .map(|(l, w)| ((l * gain).powf(1.0 / TONE_GAMMA), w))
            .collect()
    }

    /// Percentiles `ps` (ascending, 0..1) of the tone-mapped result of `bins` under `s`.
    fn result_percentiles<const N: usize>(
        &self,
        bins: &[(f32, f32)],
        s: &AutoSettings,
        ps: [f32; N],
    ) -> [f32; N] {
        let p = self.params(s);
        let mut out: Vec<(f32, f32)> = bins
            .iter()
            .map(|&(v, w)| (tone(self.version, v, &p), w))
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        let total: f32 = out.iter().map(|b| b.1).sum();
        let mut res = [0.0; N];
        let (mut acc, mut k) = (0.0, 0);
        for &(v, w) in &out {
            acc += w;
            while k < N && acc >= ps[k] * total {
                res[k] = v;
                k += 1;
            }
        }
        for r in res.iter_mut().skip(k) {
            *r = out.last().map_or(0.0, |b| b.0);
        }
        res
    }

    /// The value in `lo..hi` where `f` (increasing) reaches `target`, to the nearest whole step.
    fn bisect(lo: f32, hi: f32, target: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        if f(lo) >= target {
            return lo;
        }
        if f(hi) <= target {
            return hi;
        }
        let (mut a, mut b) = (lo, hi);
        for _ in 0..12 {
            let m = 0.5 * (a + b);
            if f(m) < target { a = m } else { b = m }
        }
        (0.5 * (a + b)).round()
    }

    pub fn solve(&self, scene: &Scene, s: &mut AutoSettings) {
        if scene.all.total() <= 0.0 {
            return;
        }
        // Exposure: centre-weighted log-average to middle gray, without blowing the brights.
        let key = scene.all.log_mean_between(0.01, 0.99);
        let mut ev = KEY_TARGET.log2() - key;
        let bright = scene.unclipped.percentile(0.995).max(1e-6);
        if ev > 0.0 {
            ev = ev.min((BRIGHT_CAP / bright).log2()).max(0.0);
        }
        // A low-range photo (fog, overcast) whose brightest part stays dull: lift it, by at
        // most one more stop, so Whites and Contrast have something to work with.
        let lift = (BRIGHT_FLOOR / (bright * ev.exp2())).log2();
        if lift > 0.0 {
            ev += lift.min(1.0);
        }
        s.exposure = ((ev.clamp(-4.0, 4.0) / 0.05).round() * 0.05).clamp(-4.0, 4.0);

        // Highlights and Shadows: by how much of the frame sits in the bright and dark zones.
        let all = Self::exposed(&scene.all, s.exposure);
        let unclipped = Self::exposed(&scene.unclipped, s.exposure);
        let total: f32 = all.iter().map(|b| b.1).sum();
        let share =
            |pred: fn(f32) -> bool| all.iter().filter(|b| pred(b.0)).map(|b| b.1).sum::<f32>() / total;
        let bright_share = share(|v| v > 0.75);
        let over_share = share(|v| v > 1.0);
        let dark_share = share(|v| v < 0.25);
        s.highlights = -(bright_share * 150.0 + over_share * 150.0).min(80.0).round();
        s.shadows = (dark_share * 150.0).min(60.0).round();

        // Contrast: flat photos get more, punchy ones a little less.
        let [p10, p90] = self.result_percentiles(&all, s, [0.10, 0.90]);
        s.contrast = ((SPREAD_TARGET - (p90 - p10)) * 120.0).clamp(-20.0, 40.0).round();

        // Whites and Blacks: put the ends of the histogram just inside black and white. Blacks
        // only lifts a little, so a photo with true black does not turn gray.
        for _ in 0..2 {
            let mut t = *s;
            s.whites = Self::bisect(-50.0, 60.0, WHITE_TARGET, |w| {
                t.whites = w;
                self.result_percentiles(&unclipped, &t, [0.995])[0]
            });
            let mut t = *s;
            s.blacks = Self::bisect(-60.0, 15.0, BLACK_TARGET, |b| {
                t.blacks = b;
                self.result_percentiles(&all, &t, [0.005])[0]
            });
        }
    }
}
