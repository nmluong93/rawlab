//! XMP sidecars: which photos Save metadata to files works on, and what it did as a status
//! line.

use rawlab_core::PhotoId;
use rawlab_core::sidecar::SidecarReport;

use super::Module;

/// The photos Save metadata to files works on: the photo open in Develop (if it is in the
/// catalog), or the Library's selection.
pub fn metadata_targets(module: Module, open: Option<PhotoId>, selection: &[PhotoId]) -> Vec<PhotoId> {
    match module {
        Module::Develop => open.into_iter().collect(),
        Module::Library => selection.to_vec(),
    }
}

/// The status line for a finished run.
pub fn sidecar_status(r: &SidecarReport) -> String {
    let count = |n: usize, one: &str, many: &str| {
        if n == 1 {
            one.to_string()
        } else {
            format!("{n} {many}")
        }
    };
    let mut parts = vec![match r.written {
        0 => "Saved no XMP files".to_string(),
        n => format!("Saved metadata to {}", count(n, "1 XMP file", "XMP files")),
    }];
    if r.stopped {
        parts.push("stopped when the library closed".into());
    }
    if !r.kept_foreign.is_empty() {
        parts.push(format!(
            "left {} from another app alone ({})",
            count(r.kept_foreign.len(), "1 XMP file", "XMP files"),
            short_list(&r.kept_foreign)
        ));
    }
    if !r.other_original.is_empty() {
        parts.push(format!(
            "left alone the XMP file another original of the same name uses ({})",
            short_list(&r.other_original)
        ));
    }
    if !r.missing.is_empty() {
        parts.push(format!("originals not found: {}", short_list(&r.missing)));
    }
    if r.copies > 0 {
        parts.push(format!(
            "skipped {} (only the original gets a file)",
            count(r.copies, "1 virtual copy", "virtual copies")
        ));
    }
    if !r.failed.is_empty() {
        parts.push(format!("{} failed: {}", r.failed.len(), short_list(&r.failed)));
    }
    format!("{}.", parts.join("; "))
}

/// The first three entries, and how many more.
fn short_list(items: &[String]) -> String {
    let shown = items.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    match items.len() {
        n if n > 3 => format!("{shown} and {} more", n - 3),
        _ => shown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn develop_saves_the_open_photo_and_the_library_its_selection() {
        let sel = [PhotoId(3), PhotoId(1)];
        assert_eq!(
            metadata_targets(Module::Develop, Some(PhotoId(7)), &sel),
            vec![PhotoId(7)]
        );
        assert!(metadata_targets(Module::Develop, None, &sel).is_empty());
        assert_eq!(
            metadata_targets(Module::Library, Some(PhotoId(7)), &sel),
            sel.to_vec()
        );
    }

    #[test]
    fn the_status_says_what_was_written_kept_and_skipped() {
        let mut r = SidecarReport {
            written: 1,
            ..Default::default()
        };
        assert_eq!(sidecar_status(&r), "Saved metadata to 1 XMP file.");
        r.written = 3;
        r.copies = 1;
        r.kept_foreign = (1..=5).map(|i| format!("DSC0{i}.ARW")).collect();
        assert_eq!(
            sidecar_status(&r),
            "Saved metadata to 3 XMP files; left 5 XMP files from another app alone \
             (DSC01.ARW, DSC02.ARW, DSC03.ARW and 2 more); skipped 1 virtual copy (only the \
             original gets a file)."
        );
        let odd = SidecarReport {
            other_original: vec!["DSC01.DNG".into()],
            missing: vec!["GONE.ARW".into()],
            failed: vec!["DSC09.ARW: read-only folder".into()],
            stopped: true,
            ..Default::default()
        };
        assert_eq!(
            sidecar_status(&odd),
            "Saved no XMP files; stopped when the library closed; left alone the XMP file another \
             original of the same name uses (DSC01.DNG); originals not found: GONE.ARW; 1 failed: \
             DSC09.ARW: read-only folder."
        );
    }
}
