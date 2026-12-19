//! [`PhotoMetadata`]: how a photo was taken (camera, lens, exposure, capture time) and who
//! owns it, as the camera wrote them. Export copies these into the exported file.

/// A rational number as EXIF stores it: numerator over a nonzero denominator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ratio<T> {
    pub num: T,
    pub den: T,
}

impl Ratio<u32> {
    /// `None` for a zero denominator or a zero value (a camera's "unknown").
    pub fn positive(num: u32, den: u32) -> Option<Self> {
        (num > 0 && den > 0).then_some(Self { num, den })
    }

    pub fn value(self) -> f64 {
        self.num as f64 / self.den as f64
    }
}

impl Ratio<i32> {
    /// `None` for a zero denominator.
    pub fn signed(num: i32, den: i32) -> Option<Self> {
        (den != 0).then_some(Self { num, den })
    }
}

/// Facts about how a photo was taken, read from the RAW file's EXIF data. Every field is
/// optional: a camera that leaves one out still exports.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhotoMetadata {
    pub make: String,
    pub model: String,
    pub lens: Option<String>,
    /// Capture time as the camera wrote it (EXIF `YYYY:MM:DD HH:MM:SS`).
    pub captured: Option<String>,
    /// Shutter time in seconds.
    pub exposure_time: Option<Ratio<u32>>,
    pub f_number: Option<Ratio<u32>>,
    /// Focal length in millimetres.
    pub focal_length: Option<Ratio<u32>>,
    /// Exposure compensation in EV.
    pub exposure_bias: Option<Ratio<i32>>,
    pub iso: Option<u32>,
    /// The photographer, when the camera was set up with a name.
    pub artist: Option<String>,
    /// The copyright notice, when the camera was set up with one.
    pub copyright: Option<String>,
}

/// Trimmed text, or `None` when nothing is left.
pub(crate) fn text(v: Option<String>) -> Option<String> {
    v.map(|s| {
        s.trim_matches(|c: char| c.is_whitespace() || c == '\0')
            .to_string()
    })
    .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_values_are_none() {
        assert_eq!(Ratio::positive(0, 1), None);
        assert_eq!(Ratio::positive(1, 0), None);
        assert_eq!(Ratio::positive(1, 250).map(Ratio::value), Some(0.004));
        assert_eq!(Ratio::signed(-1, 3), Some(Ratio { num: -1, den: 3 }));
        assert_eq!(Ratio::signed(1, 0), None);
        assert_eq!(text(Some("  \0".into())), None);
        assert_eq!(text(Some(" Jane \0".into())), Some("Jane".into()));
    }
}
