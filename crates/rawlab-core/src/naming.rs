//! Export file naming: templates such as `{date}_{seq}` turned into file names, and the
//! target paths of a batch, which never overwrite a file (an original least of all).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Templates offered in the export dialog, with what each gives.
pub const TEMPLATES: &[(&str, &str)] = &[
    ("{name}", "Original name"),
    ("{name}-edit", "Original name with -edit"),
    ("{date}_{seq}", "Capture date and sequence"),
    ("{date}_{name}", "Capture date and original name"),
    ("{seq}", "Sequence number"),
];

/// The tokens a template may use, for the dialog's help text.
pub const TOKENS: &str = "{name} {seq} {date} {time} {camera} {rating}";

/// Why a template cannot name a file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NamingError {
    #[error("unknown token {{{0}}}; use {TOKENS}")]
    UnknownToken(String),
    #[error("a {{ has no closing }}")]
    Unclosed,
    #[error("the template gives an empty file name")]
    Empty,
}

/// What a template can say about one photo of a batch.
#[derive(Debug, Clone, PartialEq)]
pub struct NameFacts<'a> {
    /// The original's path.
    pub original: &'a Path,
    /// Position in the batch, from 1.
    pub seq: usize,
    /// How many photos the batch has (sets the sequence's width).
    pub total: usize,
    /// Capture time as the camera wrote it (`YYYY:MM:DD HH:MM:SS`).
    pub captured: Option<&'a str>,
    pub camera: Option<&'a str>,
    pub rating: u8,
}

/// The file name (without extension) `template` gives for a photo. Characters that are not
/// allowed in file names become `_`.
pub fn render_name(template: &str, facts: &NameFacts) -> Result<String, NamingError> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let close = after.find('}').ok_or(NamingError::Unclosed)?;
        out.push_str(&token(&after[..close], facts)?);
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    let name = sanitize(&out);
    if name.is_empty() {
        return Err(NamingError::Empty);
    }
    Ok(name)
}

fn token(name: &str, f: &NameFacts) -> Result<String, NamingError> {
    let (date, time) = split_capture(f.captured);
    Ok(match name.trim() {
        "name" => f
            .original
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        "seq" => {
            let width = f.total.max(f.seq).to_string().len().max(3);
            format!("{:0width$}", f.seq)
        }
        "date" => date.unwrap_or_else(|| "undated".into()),
        "time" => time.unwrap_or_default(),
        "camera" => f.camera.unwrap_or("").to_string(),
        "rating" => f.rating.to_string(),
        other => return Err(NamingError::UnknownToken(other.to_string())),
    })
}

/// `YYYY:MM:DD HH:MM:SS` as (`YYYY-MM-DD`, `HHMMSS`).
fn split_capture(captured: Option<&str>) -> (Option<String>, Option<String>) {
    let Some((d, t)) = captured.and_then(|c| c.trim().split_once(' ')) else {
        return (None, None);
    };
    let date = d.split(':').collect::<Vec<_>>();
    let date = (date.len() == 3 && date.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())))
        .then(|| date.join("-"));
    let time: String = t.chars().filter(char::is_ascii_digit).collect();
    (date, (!time.is_empty()).then_some(time))
}

fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    cleaned.trim().trim_matches('.').trim().to_string()
}

/// Paths for a batch: `dir/stem.extension` for each `(dir, stem)`, with `-1`, `-2`... added where a
/// file already exists (`exists`) or an earlier photo of the batch took the name. An export
/// never overwrites a file. Names in the batch are compared case-insensitively, because macOS
/// volumes are case-insensitive by default.
pub fn unique_targets(
    names: &[(PathBuf, String)],
    extension: &str,
    exists: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    let mut taken: HashSet<String> = HashSet::new();
    names
        .iter()
        .map(|(dir, stem)| {
            let mut candidate = dir.join(format!("{stem}.{extension}"));
            let mut n = 1;
            while exists(&candidate) || taken.contains(&key(&candidate)) {
                candidate = dir.join(format!("{stem}-{n}.{extension}"));
                n += 1;
            }
            taken.insert(key(&candidate));
            candidate
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(path: &Path) -> NameFacts<'_> {
        NameFacts {
            original: path,
            seq: 7,
            total: 12,
            captured: Some("2024:05:31 18:04:09"),
            camera: Some("ILCE-7M2"),
            rating: 4,
        }
    }

    #[test]
    fn tokens_fill_in() {
        let p = PathBuf::from("/shoot/DSC01234.ARW");
        let f = facts(&p);
        assert_eq!(render_name("{name}", &f).unwrap(), "DSC01234");
        assert_eq!(render_name("{date}_{seq}", &f).unwrap(), "2024-05-31_007");
        assert_eq!(
            render_name("{time} {camera} r{rating}", &f).unwrap(),
            "180409 ILCE-7M2 r4"
        );
        assert_eq!(render_name("trip-{ name }", &f).unwrap(), "trip-DSC01234");
    }

    #[test]
    fn sequence_widens_for_large_batches() {
        let p = PathBuf::from("/a.arw");
        let f = NameFacts {
            seq: 42,
            total: 1500,
            ..facts(&p)
        };
        assert_eq!(render_name("{seq}", &f).unwrap(), "0042");
    }

    #[test]
    fn missing_capture_time_is_marked() {
        let p = PathBuf::from("/a.arw");
        let f = NameFacts {
            captured: None,
            ..facts(&p)
        };
        assert_eq!(render_name("{date}_{name}", &f).unwrap(), "undated_a");
    }

    #[test]
    fn bad_templates_are_refused() {
        let p = PathBuf::from("/a.arw");
        let f = facts(&p);
        assert_eq!(
            render_name("{nmae}", &f),
            Err(NamingError::UnknownToken("nmae".into()))
        );
        assert_eq!(render_name("{name", &f), Err(NamingError::Unclosed));
        assert_eq!(render_name("  ", &f), Err(NamingError::Empty));
        assert_eq!(render_name("..", &f), Err(NamingError::Empty));
    }

    #[test]
    fn unsafe_characters_are_replaced() {
        let p = PathBuf::from("/a.arw");
        let f = NameFacts {
            camera: Some("Cam/Model: X?"),
            ..facts(&p)
        };
        assert_eq!(render_name("{camera}", &f).unwrap(), "Cam_Model_ X_");
        assert_eq!(render_name("../{name}", &f).unwrap(), "_a");
    }

    #[test]
    fn every_offered_template_works() {
        let p = PathBuf::from("/a.arw");
        for (t, label) in TEMPLATES {
            assert!(render_name(t, &facts(&p)).is_ok(), "{t}");
            assert!(!label.is_empty());
        }
    }

    #[test]
    fn targets_never_overwrite_or_collide() {
        let dir = PathBuf::from("/out");
        let names = vec![
            (dir.clone(), "a".to_string()),
            (dir.clone(), "a".to_string()),
            (dir.clone(), "b".to_string()),
        ];
        let existing = [dir.join("b.jpg"), dir.join("a-1.jpg")];
        let targets = unique_targets(&names, "jpg", |p| existing.iter().any(|e| e == p));
        assert_eq!(
            targets,
            vec![dir.join("a.jpg"), dir.join("a-2.jpg"), dir.join("b-1.jpg")]
        );
    }

    #[test]
    fn targets_differing_only_in_case_do_not_collide() {
        // macOS volumes are case-insensitive by default: `A.jpg` and `a.jpg` are one file.
        let dir = PathBuf::from("/o");
        let names = vec![(dir.clone(), "A".to_string()), (dir.clone(), "a".to_string())];
        let targets = unique_targets(&names, "jpg", |_| false);
        assert_eq!(targets, vec![dir.join("A.jpg"), dir.join("a-1.jpg")]);
    }
}
