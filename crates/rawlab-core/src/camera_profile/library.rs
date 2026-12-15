//! The profiles folder of a library: DCP files the user added, read once, and which of them
//! fit a camera.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::dcp::{Dcp, DcpError, read_dcp_file};

/// Folder inside the library folder that holds the user's DCP profiles.
pub const PROFILES_DIR: &str = "Profiles";

/// Read every `.dcp` file in `dir`, sorted by file name. Files that cannot be read are
/// returned with their error instead. A missing folder has no profiles.
pub fn load_profiles(dir: &Path) -> (Vec<Arc<Dcp>>, Vec<(PathBuf, DcpError)>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return (Vec::new(), Vec::new());
    };
    let mut paths: Vec<PathBuf> = read
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| is_dcp(p))
        .collect();
    paths.sort();
    let (mut ok, mut errors) = (Vec::new(), Vec::new());
    for path in paths {
        match read_dcp_file(&path) {
            Ok(p) => ok.push(Arc::new(p)),
            Err(e) => errors.push((path, e)),
        }
    }
    (ok, errors)
}

fn is_dcp(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dcp"))
}

/// Copy a DCP file into `dir` after checking that it reads. The copy keeps the file's name,
/// replacing an earlier copy of the same name.
pub fn import_profile(src: &Path, dir: &Path) -> Result<Arc<Dcp>, DcpError> {
    let profile = read_dcp_file(src)?;
    let name = src.file_name().ok_or(DcpError::NotDcp)?;
    std::fs::create_dir_all(dir)?;
    let dest = dir.join(name);
    if dest != src {
        std::fs::copy(src, &dest)?;
    }
    Ok(Arc::new(profile))
}

/// Profiles made for this camera, one per name (the first by file name wins).
pub fn profiles_for_camera(profiles: &[Arc<Dcp>], make: &str, model: &str) -> Vec<Arc<Dcp>> {
    let mut out: Vec<Arc<Dcp>> = Vec::new();
    for p in profiles {
        if camera_matches(&p.camera, make, model) && !out.iter().any(|o| o.name == p.name) {
            out.push(p.clone());
        }
    }
    out
}

/// Whether a profile's camera name (such as "Sony ILCE-7M2") names this camera. Case,
/// spaces and punctuation are ignored, and the make may be missing or spelled differently.
pub fn camera_matches(profile_camera: &str, make: &str, model: &str) -> bool {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (cam, make, model) = (norm(profile_camera), norm(make), norm(model));
    if model.is_empty() {
        return false;
    }
    let full = if model.starts_with(&make) {
        model.clone()
    } else {
        format!("{make}{model}")
    };
    cam == full || cam == model || (cam.ends_with(&model) && model.len() >= 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(test: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rawlab-profiles-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn profile_bytes(name: &str, camera: &str) -> Vec<u8> {
        crate::synthetic::profile_dcp(name, camera)
    }

    #[test]
    fn camera_names_match_across_spellings() {
        assert!(camera_matches("Sony ILCE-7M2", "SONY", "ILCE-7M2"));
        assert!(camera_matches("Sony ILCE-7M2", "Sony", "ILCE-7M2"));
        assert!(camera_matches("SONY ILCE-7M2", "Sony Corporation", "ILCE-7M2"));
        assert!(camera_matches("Canon EOS R5", "Canon", "Canon EOS R5"));
        assert!(!camera_matches("Sony ILCE-7M3", "SONY", "ILCE-7M2"));
        assert!(!camera_matches("Sony ILCE-7M2", "SONY", ""));
        assert!(!camera_matches("Nikon Z 6", "Nikon", "Z 6_2"));
    }

    #[test]
    fn loads_dcp_files_reports_bad_ones_and_picks_the_cameras() {
        let dir = temp_dir("load");
        std::fs::write(
            dir.join("b vivid.dcp"),
            profile_bytes("Camera Vivid", "Sony ILCE-7M2"),
        )
        .unwrap();
        std::fs::write(
            dir.join("a neutral.DCP"),
            profile_bytes("Camera Neutral", "Sony ILCE-7M2"),
        )
        .unwrap();
        std::fs::write(
            dir.join("other.dcp"),
            profile_bytes("Camera Vivid", "Sony ILCE-7M3"),
        )
        .unwrap();
        std::fs::write(
            dir.join("dup.dcp"),
            profile_bytes("Camera Vivid", "Sony ILCE-7M2"),
        )
        .unwrap();
        std::fs::write(dir.join("broken.dcp"), b"not a profile").unwrap();
        std::fs::write(dir.join("notes.txt"), b"ignored").unwrap();
        let (all, errors) = load_profiles(&dir);
        assert_eq!(all.len(), 4);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].0.ends_with("broken.dcp"));
        let mine = profiles_for_camera(&all, "SONY", "ILCE-7M2");
        let names: Vec<_> = mine.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Camera Neutral", "Camera Vivid"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_has_no_profiles() {
        let (all, errors) = load_profiles(Path::new("/no/such/rawlab/folder"));
        assert!(all.is_empty() && errors.is_empty());
    }

    #[test]
    fn import_checks_the_file_and_copies_it_into_the_folder() {
        let dir = temp_dir("import");
        let src = dir.join("Sony A7 II Vivid.dcp");
        std::fs::write(&src, profile_bytes("Camera Vivid", "Sony ILCE-7M2")).unwrap();
        let lib = dir.join(PROFILES_DIR);
        let p = import_profile(&src, &lib).unwrap();
        assert_eq!(p.name, "Camera Vivid");
        assert!(lib.join("Sony A7 II Vivid.dcp").is_file());
        assert!(src.is_file(), "the original stays where it was");
        let bad = dir.join("bad.dcp");
        std::fs::write(&bad, b"nope").unwrap();
        assert!(import_profile(&bad, &lib).is_err());
        assert!(
            !lib.join("bad.dcp").exists(),
            "a file that does not read is not copied"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
