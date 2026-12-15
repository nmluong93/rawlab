//! The library's camera profiles (DCP files in its Profiles folder): reading them, importing
//! a file into the folder, and giving each decoded photo the profiles made for its camera.

use std::path::PathBuf;
use std::sync::Arc;

use rawlab_core::RawFrame;
use rawlab_core::camera_profile::{Dcp, PROFILES_DIR, import_profile, load_profiles, profiles_for_camera};

use super::RawlabApp;

/// Give `frame` the profiles in `all` that were made for its camera.
pub(super) fn attach_camera_profiles(all: &[Arc<Dcp>], frame: &mut RawFrame) {
    frame.camera_profiles = profiles_for_camera(all, &frame.make, &frame.model);
}

impl RawlabApp {
    fn profiles_dir(&self) -> Option<PathBuf> {
        Some(self.library_folder.as_ref()?.join(PROFILES_DIR))
    }

    /// Read the open library's Profiles folder again, and refresh the open photo's list.
    pub(super) fn reload_camera_profiles(&mut self) {
        let Some(dir) = self.profiles_dir() else {
            self.camera_profiles = Arc::default();
            return;
        };
        let (profiles, errors) = load_profiles(&dir);
        if let Some((path, e)) = errors.first() {
            self.status = format!("Could not read the profile {}: {e}", path.display());
        }
        self.camera_profiles = Arc::new(profiles);
        if let Some(photo) = &mut self.photo {
            attach_camera_profiles(&self.camera_profiles, &mut photo.frame);
            self.rendered = None;
        }
    }

    /// Import Profile: pick a DCP file and copy it into the library's Profiles folder.
    pub(super) fn import_camera_profile(&mut self) {
        let Some(dir) = self.profiles_dir() else {
            self.status = "Open a library first to add profiles to it.".into();
            return;
        };
        let Some(src) = rfd::FileDialog::new()
            .add_filter("DCP camera profile", &["dcp", "DCP"])
            .pick_file()
        else {
            return;
        };
        self.import_camera_profile_from(&src, &dir);
    }

    /// Copy the DCP at `src` into `dir` and make it available to the open photo.
    pub(super) fn import_camera_profile_from(&mut self, src: &std::path::Path, dir: &std::path::Path) {
        match import_profile(src, dir) {
            Ok(p) => {
                self.reload_camera_profiles();
                let fits = self
                    .photo
                    .as_ref()
                    .is_none_or(|ph| ph.frame.camera_profiles.iter().any(|c| c.name == p.name));
                self.status = if fits {
                    format!("Added the profile \"{}\".", p.name)
                } else {
                    format!(
                        "Added the profile \"{}\". It is for the {}, so this photo does not list it.",
                        p.name, p.camera
                    )
                };
            }
            Err(e) => self.status = format!("Could not add {}: {e}", src.display()),
        }
    }
}
