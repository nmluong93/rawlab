//! The bundled lensfun database, converted to JSON by `tools/lensfun/convert.py` and parsed the
//! first time it is needed.

use std::sync::OnceLock;

use serde::Deserialize;

/// Shown wherever a lensfun profile is in use, as the license asks.
pub const LENSFUN_ATTRIBUTION: &str = "Lens profiles from the lensfun project, CC BY-SA 3.0";

/// One camera: maker, model, mount and crop factor.
pub(crate) type CameraEntry = (String, String, String, f32);

/// One lens and its calibration, as `convert.py` writes it.
#[derive(Debug, Deserialize)]
pub(crate) struct LensEntry {
    pub maker: String,
    pub model: String,
    pub mounts: Vec<String>,
    /// Crop factor and aspect ratio (long / short side) of the calibration camera.
    pub crop: f32,
    pub aspect: f32,
    /// Shortest and longest focal length, in mm.
    pub focal: [f32; 2],
    /// Distortion per focal length: focal, model (`ptlens`, `poly3`, `poly5`), three parameters.
    pub dist: Vec<(f32, String, f32, f32, f32)>,
    /// TCA per focal length: focal, then b, c, v for red and for blue (`r * (b r^2 + c r + v)`).
    pub tca: Vec<[f32; 7]>,
    /// Vignetting: focal, f-number, k1, k2, k3 (`1 + k1 r^2 + k2 r^4 + k3 r^6`).
    pub vig: Vec<[f32; 5]>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Db {
    pub cameras: Vec<CameraEntry>,
    pub lenses: Vec<LensEntry>,
}

pub(crate) fn db() -> &'static Db {
    static DB: OnceLock<Db> = OnceLock::new();
    DB.get_or_init(|| {
        serde_json::from_str(include_str!("../../../data/lensfun/lensfun.json"))
            .expect("the bundled lensfun data parses")
    })
}

/// A lens by maker and model.
pub(crate) fn lens(maker: &str, model: &str) -> Option<&'static LensEntry> {
    db().lenses.iter().find(|l| l.maker == maker && l.model == model)
}

/// Lens makers with at least one profile, sorted, for the profile picker.
pub fn lens_makers() -> Vec<&'static str> {
    let mut m: Vec<&str> = db().lenses.iter().map(|l| l.maker.as_str()).collect();
    m.sort_unstable_by_key(|s| s.to_lowercase());
    m.dedup();
    m
}

/// Lens models of `maker`, sorted, for the profile picker.
pub fn lens_models(maker: &str) -> Vec<&'static str> {
    let mut m: Vec<&str> = db()
        .lenses
        .iter()
        .filter(|l| l.maker == maker)
        .map(|l| l.model.as_str())
        .collect();
    m.sort_unstable_by_key(|s| s.to_lowercase());
    m.dedup();
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_database_loads() {
        let d = db();
        assert!(d.lenses.len() > 1000, "{}", d.lenses.len());
        assert!(d.cameras.iter().any(|c| c.1 == "ILCE-7M2"));
        for l in &d.lenses {
            assert!(l.crop > 0.0 && l.aspect >= 1.0, "{} {}", l.maker, l.model);
            assert!(l.focal[0] <= l.focal[1], "{} {}", l.maker, l.model);
        }
        let fe = lens("Sony", "FE 28-70mm f/3.5-5.6 OSS").expect("Sony kit lens");
        assert!(!fe.dist.is_empty() && !fe.tca.is_empty() && !fe.vig.is_empty());
    }

    #[test]
    fn picker_lists_are_sorted_and_unique() {
        let makers = lens_makers();
        assert!(makers.contains(&"Sony") && makers.contains(&"Samyang"));
        let models = lens_models("Sony");
        assert!(models.contains(&"FE 28-70mm f/3.5-5.6 OSS"));
        assert!(
            models
                .windows(2)
                .all(|w| w[0].to_lowercase() <= w[1].to_lowercase())
        );
        assert!(lens_models("No such maker").is_empty());
    }
}
