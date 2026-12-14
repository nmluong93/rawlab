//! What the Lens Corrections panel shows about the lens profile, decided without drawing.

use rawlab_core::lens::LENSFUN_ATTRIBUTION;
use rawlab_core::{LensCorrection, PhotoLens, ProfileSource};

/// Shown when the camera recorded no lens, as with manual and adapted lenses.
const NO_LENS_RECORDED: &str = "The camera recorded no lens (usual for manual or adapted \
     lenses), so it can't be detected automatically. Pick the lens below. Remove Chromatic \
     Aberration still works: it is measured from the photo.";

/// The profile line of the Lens Corrections panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LensSummary {
    /// Which profile is (or would be) applied, or why there is none.
    pub text: String,
    /// Whether a profile is available, so the Enable Profile Corrections box does something.
    pub available: bool,
    /// The license credit to show when a lensfun profile is in use.
    pub attribution: Option<&'static str>,
}

/// Describe the profile `lc` selects for a photo with lens facts `lens`.
pub fn lens_summary(lens: &PhotoLens, lc: &LensCorrection) -> LensSummary {
    match lens.profile(lc.profile_lens.as_ref()) {
        Some(p) => {
            let how = match (p.source, lc.profile_lens.is_some()) {
                (_, true) => "chosen by hand",
                (ProfileSource::SonyEmbedded, false) => p.source.label(),
                (ProfileSource::Lensfun, false) => "matched automatically",
            };
            let name = if p.name.is_empty() { "This lens" } else { &p.name };
            LensSummary {
                text: format!("{name} ({how})"),
                available: true,
                attribution: (p.source == ProfileSource::Lensfun).then_some(LENSFUN_ATTRIBUTION),
            }
        }
        None => LensSummary {
            text: match &lc.profile_lens {
                Some(l) => format!("No profile named {} {}", l.maker, l.model),
                None => match &lens.lens_model {
                    Some(m) => format!("No profile found for \"{m}\". Pick the lens below."),
                    None => NO_LENS_RECORDED.into(),
                },
            },
            available: false,
            attribution: None,
        },
    }
}

/// The maker the profile picker starts on: the hand-picked lens's, else the matched lens's.
pub fn picker_maker(lens: &PhotoLens, lc: &LensCorrection) -> Option<String> {
    lc.profile_lens
        .as_ref()
        .or(lens.matched.as_ref())
        .map(|l| l.maker.clone())
}
