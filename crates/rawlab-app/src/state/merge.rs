//! Merge to HDR and Panorama from the Library: which originals go in, in which order, where the
//! new DNG goes, and the status line.

use std::path::{Path, PathBuf};

use rawlab_core::CatalogPhoto;

/// What several photos are merged into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeKind {
    Hdr,
    Panorama,
}

impl MergeKind {
    /// The menu item.
    pub fn label(self) -> &'static str {
        match self {
            Self::Hdr => "Merge to HDR",
            Self::Panorama => "Merge to Panorama",
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Hdr => "HDR",
            Self::Panorama => "Pano",
        }
    }
}

/// The originals to merge: each file once (virtual copies share their original), in shooting
/// order (capture time, then file name), which is the order a panorama was turned in.
pub fn merge_sources(photos: &[&CatalogPhoto]) -> Vec<PathBuf> {
    let mut sorted: Vec<&CatalogPhoto> = photos.to_vec();
    sorted.sort_by(|a, b| {
        (a.captured.as_deref().unwrap_or(""), &a.file_name)
            .cmp(&(b.captured.as_deref().unwrap_or(""), &b.file_name))
    });
    let mut out: Vec<PathBuf> = Vec::new();
    for p in sorted {
        if !out.contains(&p.path) {
            out.push(p.path.clone());
        }
    }
    out
}

/// Where the merged DNG is written: beside the first original, named after it
/// (`DSC01234-HDR.dng`), with a number added when that name is taken. Never an existing file.
pub fn merged_path(first: &Path, kind: MergeKind, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let stem = first
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = first.parent().unwrap_or(Path::new(""));
    (1..)
        .map(|n| {
            let name = match n {
                1 => format!("{stem}-{}.dng", kind.suffix()),
                n => format!("{stem}-{}-{n}.dng", kind.suffix()),
            };
            dir.join(name)
        })
        .find(|p| !exists(p))
        .expect("some name is free")
}

/// The lens's focal length in sensor pixels, for the panorama's projection. The sensor's long
/// side is 36 mm divided by the camera's crop factor (from lensfun); without one, full frame
/// is assumed, which is right for the Sony A7 series.
pub fn focal_px(focal_mm: Option<f32>, long_side_px: u32, crop_factor: Option<f32>) -> Option<f32> {
    let sensor_mm = 36.0 / crop_factor.filter(|c| *c > 0.0).unwrap_or(1.0);
    focal_mm
        .filter(|f| *f > 0.0)
        .map(|f| f / sensor_mm * long_side_px as f32)
}

/// Run a merge so that a panic becomes an error: the app must hear back from every merge, or
/// no merge could start again.
pub fn guarded<T>(merge: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(merge))
        .unwrap_or_else(|_| Err("the merge failed unexpectedly".to_string()))
}

/// The status line after a merge.
pub fn merge_status(kind: MergeKind, result: &Result<PathBuf, String>) -> String {
    let what = match kind {
        MergeKind::Hdr => "HDR",
        MergeKind::Panorama => "panorama",
    };
    match result {
        Ok(path) => format!(
            "Made the {what} {}. The originals are unchanged.",
            path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
        ),
        Err(e) => format!("Could not make the {what}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rawlab_core::PhotoId;

    fn photo(id: i64, path: &str, captured: Option<&str>) -> CatalogPhoto {
        CatalogPhoto {
            id: PhotoId(id),
            path: PathBuf::from(path),
            file_name: Path::new(path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            camera: None,
            lens: None,
            captured: captured.map(str::to_string),
            edited: false,
            has_thumbnail: false,
            rating: 0,
            flag: Default::default(),
            label: Default::default(),
            keywords: vec![],
            collections: vec![],
            copy: None,
        }
    }

    #[test]
    fn sources_come_once_each_in_shooting_order() {
        let a = photo(1, "/p/DSC3.ARW", Some("2026:01:01 10:00:02"));
        let b = photo(2, "/p/DSC1.ARW", Some("2026:01:01 10:00:00"));
        let c = photo(3, "/p/DSC2.ARW", Some("2026:01:01 10:00:01"));
        let mut copy = photo(4, "/p/DSC1.ARW", Some("2026:01:01 10:00:00"));
        copy.copy = Some((PhotoId(2), "Copy 1".into()));
        let got = merge_sources(&[&a, &b, &c, &copy]);
        let names: Vec<_> = got
            .iter()
            .map(|p| p.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["DSC1.ARW", "DSC2.ARW", "DSC3.ARW"]);
    }

    #[test]
    fn the_merged_file_never_takes_an_existing_name() {
        let first = Path::new("/p/DSC1.ARW");
        assert_eq!(
            merged_path(first, MergeKind::Hdr, |_| false),
            Path::new("/p/DSC1-HDR.dng")
        );
        let taken = [
            PathBuf::from("/p/DSC1-Pano.dng"),
            PathBuf::from("/p/DSC1-Pano-2.dng"),
        ];
        assert_eq!(
            merged_path(first, MergeKind::Panorama, |p| taken.iter().any(|t| t == p)),
            Path::new("/p/DSC1-Pano-3.dng")
        );
    }

    #[test]
    fn focal_length_becomes_pixels_on_a_full_frame_sensor() {
        assert_eq!(focal_px(Some(36.0), 6000, None), Some(6000.0));
        assert_eq!(focal_px(Some(18.0), 6000, Some(1.0)), Some(3000.0));
        // APS-C: a 24 mm sensor across, so the same lens spans more pixels.
        assert_eq!(focal_px(Some(18.0), 6000, Some(1.5)), Some(4500.0));
        assert_eq!(focal_px(None, 6000, None), None);
        assert_eq!(focal_px(Some(0.0), 6000, None), None);
    }

    #[test]
    fn status_names_the_file_or_the_reason() {
        let ok = merge_status(MergeKind::Hdr, &Ok(PathBuf::from("/p/DSC1-HDR.dng")));
        assert_eq!(ok, "Made the HDR DSC1-HDR.dng. The originals are unchanged.");
        let err = merge_status(
            MergeKind::Panorama,
            &Err("two neighbouring photos do not overlap".into()),
        );
        assert_eq!(
            err,
            "Could not make the panorama: two neighbouring photos do not overlap"
        );
    }

    #[test]
    fn a_panicking_merge_still_reports_back() {
        let result: Result<(), String> = guarded(|| panic!("boom"));
        assert_eq!(result, Err("the merge failed unexpectedly".to_string()));
        assert_eq!(guarded(|| Ok::<_, String>(3)), Ok(3));
    }
}
