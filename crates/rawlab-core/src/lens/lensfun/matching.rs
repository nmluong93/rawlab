//! Finding the lensfun camera and lens a file was shot with, from its EXIF names.
//!
//! Lens names are compared the way lensfun does: split into words of one character type
//! (digits, punctuation, everything else), case ignored, single punctuation marks and a lone
//! "f" dropped. A lens matches when every word of its lensfun name appears in the EXIF name, so
//! "FE 28-70mm F3.5-5.6 OSS" finds "FE 28-70mm f/3.5-5.6 OSS".

use crate::recipe::ProfileLens;

use super::db::{CameraEntry, db};

/// The camera's lensfun entry, matched on maker and model (case ignored).
fn camera(make: &str, model: &str) -> Option<&'static CameraEntry> {
    db().cameras
        .iter()
        .find(|c| c.0.eq_ignore_ascii_case(make) && c.1.eq_ignore_ascii_case(model))
}

/// Crop factor of the camera (1 for full frame), if lensfun knows it.
pub(crate) fn camera_crop_factor(make: &str, model: &str) -> Option<f32> {
    camera(make, model).map(|c| c.3)
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Digit,
    Punct,
    Other,
}

fn kind(c: char) -> Kind {
    if c.is_ascii_digit() {
        Kind::Digit
    } else if c.is_ascii_punctuation() {
        Kind::Punct
    } else {
        Kind::Other
    }
}

/// Lensfun's words of a lens name.
fn words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_kind = None;
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        let w = std::mem::take(cur).to_lowercase();
        let single_punct = w.chars().count() == 1 && w.chars().all(|c| kind(c) == Kind::Punct);
        if !w.is_empty() && !single_punct && w != "f" {
            out.push(w);
        }
    };
    for c in name.chars() {
        if c.is_whitespace() {
            flush(&mut cur, &mut out);
            cur_kind = None;
            continue;
        }
        let k = kind(c);
        if cur_kind.is_some_and(|ck| ck != k) {
            flush(&mut cur, &mut out);
        }
        cur.push(c);
        cur_kind = Some(k);
    }
    flush(&mut cur, &mut out);
    out
}

/// How many words of `candidate` appear in `exif`, or `None` if any is missing.
fn score(candidate: &[String], exif: &[String]) -> Option<usize> {
    let mut left: Vec<&String> = exif.iter().collect();
    for w in candidate {
        let i = left.iter().position(|e| *e == w)?;
        left.swap_remove(i);
    }
    Some(candidate.len())
}

/// The lensfun lens best matching the EXIF lens name `lens_model`, for the camera `make` and
/// `model`, at `focal` mm when known.
pub(crate) fn find_lens(
    make: &str,
    model: &str,
    lens_model: &str,
    focal: Option<f32>,
) -> Option<ProfileLens> {
    let exif = words(lens_model);
    if exif.len() < 2 {
        return None;
    }
    let mount = camera(make, model).map(|c| c.2.as_str());
    db().lenses
        .iter()
        .filter(|l| mount.is_none_or(|m| l.mounts.iter().any(|lm| lm == m)))
        .filter(|l| focal.is_none_or(|f| f >= l.focal[0] - 0.5 && f <= l.focal[1] + 0.5))
        .filter_map(|l| Some((score(&words(&l.model), &exif)?, l)))
        .max_by(|a, b| a.0.cmp(&b.0).then(b.1.model.len().cmp(&a.1.model.len())))
        .map(|(_, l)| ProfileLens {
            maker: l.maker.clone(),
            model: l.model.clone(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_follow_lensfun_rules() {
        assert_eq!(
            words("smc PENTAX-DA 12-24mm F4 ED AL [IF]"),
            ["smc", "pentax", "da", "12", "24", "mm", "4", "ed", "al", "if"]
        );
        assert_eq!(
            words("FE 28-70mm f/3.5-5.6 OSS"),
            ["fe", "28", "70", "mm", "3", "5", "5", "6", "oss"]
        );
        assert_eq!(words("----"), ["----"]);
    }

    #[test]
    fn finds_sony_kit_lens_from_exif_name() {
        let l = find_lens("Sony", "ILCE-7M2", "FE 28-70mm F3.5-5.6 OSS", Some(35.0)).expect("match");
        assert_eq!(
            (l.maker.as_str(), l.model.as_str()),
            ("Sony", "FE 28-70mm f/3.5-5.6 OSS")
        );
        // Outside the lens's focal range it is not that lens.
        assert_ne!(
            find_lens("Sony", "ILCE-7M2", "FE 28-70mm F3.5-5.6 OSS", Some(200.0)).map(|l| l.model),
            Some("FE 28-70mm f/3.5-5.6 OSS".into())
        );
    }

    #[test]
    fn unknown_or_empty_lens_names_do_not_match() {
        assert_eq!(find_lens("Sony", "ILCE-7M2", "----", None), None);
        assert_eq!(find_lens("Sony", "ILCE-7M2", "", None), None);
        assert_eq!(
            find_lens("Sony", "ILCE-7M2", "Totally Unknown 12-345mm", None),
            None
        );
    }

    #[test]
    fn camera_crop_factors() {
        assert_eq!(camera_crop_factor("SONY", "ilce-7m2"), Some(1.0));
        assert!(camera_crop_factor("Sony", "NEX-5").is_some_and(|c| c > 1.4));
        assert_eq!(camera_crop_factor("Synthetic", "1x1"), None);
    }
}
