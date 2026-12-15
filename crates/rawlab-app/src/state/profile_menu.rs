//! The Profile menu: which profiles it lists for the open photo, and the note shown when the
//! photo's DCP profile is missing.

use rawlab_core::Profile;

/// The built-in profiles, then the user's DCP profiles for this camera (by name).
pub fn profile_choices(dcp_names: &[String]) -> Vec<Profile> {
    Profile::BUILT_IN
        .into_iter()
        .chain(dcp_names.iter().map(|name| Profile::Dcp { name: name.clone() }))
        .collect()
}

/// A note when `current` is a DCP profile this photo cannot find (the file was removed, or
/// the library is on another computer without it): it renders as Standard meanwhile.
pub fn missing_profile_note(current: &Profile, dcp_names: &[String]) -> Option<String> {
    match current {
        Profile::Dcp { name } if !dcp_names.contains(name) => Some(format!(
            "Profile \"{name}\" is not in this library's Profiles folder. Showing Standard."
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_built_in_profiles_then_this_cameras_dcps() {
        let names = vec!["Camera Neutral".to_string(), "Camera Vivid".to_string()];
        let labels: Vec<String> = profile_choices(&names)
            .iter()
            .map(|p| p.label().to_string())
            .collect();
        assert_eq!(
            labels,
            ["Standard", "Camera Matrix", "Camera Neutral", "Camera Vivid"]
        );
        assert_eq!(profile_choices(&[]).len(), 2);
    }

    #[test]
    fn notes_a_missing_dcp_only() {
        let names = vec!["Camera Vivid".to_string()];
        let vivid = Profile::Dcp {
            name: "Camera Vivid".into(),
        };
        let gone = Profile::Dcp {
            name: "Camera Faithful".into(),
        };
        assert_eq!(missing_profile_note(&vivid, &names), None);
        assert_eq!(missing_profile_note(&Profile::Standard, &[]), None);
        let note = missing_profile_note(&gone, &names).unwrap();
        assert!(
            note.contains("Camera Faithful") && note.contains("Standard"),
            "{note}"
        );
    }
}
