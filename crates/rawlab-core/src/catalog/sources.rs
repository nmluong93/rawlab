//! Where photos are imported from: memory cards and other camera drives among the mounted
//! volumes, recognised by their `DCIM` folder.

use std::path::{Path, PathBuf};

/// The folder cameras write photos into, on every card.
pub const CAMERA_FOLDER: &str = "DCIM";

/// The volumes among `volumes` that look like camera cards (they have a `DCIM` folder).
pub fn card_volumes(volumes: &[PathBuf]) -> Vec<PathBuf> {
    volumes.iter().filter(|v| is_card(v)).cloned().collect()
}

/// Whether `volume` looks like a camera card.
pub fn is_card(volume: &Path) -> bool {
    volume.join(CAMERA_FOLDER).is_dir()
}
