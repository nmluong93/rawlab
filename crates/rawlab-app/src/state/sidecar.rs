//! XMP sidecars: what Save metadata to files did, as a status line.

/// What one run of Save metadata to files did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SidecarReport {
    /// Sidecars written.
    pub written: usize,
    /// Originals whose folder already holds another app's sidecar (left alone), by file name.
    pub kept_foreign: Vec<String>,
    /// Virtual copies, which share their original's sidecar and are left out.
    pub copies: usize,
    /// Photos that failed, with why.
    pub failed: Vec<String>,
}

/// The status line for a finished run.
pub fn sidecar_status(r: &SidecarReport) -> String {
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 {
            one.to_string()
        } else {
            format!("{n} {many}")
        }
    };
    let mut parts = vec![format!(
        "Saved metadata to {}",
        plural(r.written, "1 XMP file", "XMP files")
    )];
    if r.written == 0 {
        parts[0] = "Saved no XMP files".into();
    }
    if !r.kept_foreign.is_empty() {
        parts.push(format!(
            "left {} from another app alone ({})",
            plural(r.kept_foreign.len(), "1 XMP file", "XMP files"),
            short_list(&r.kept_foreign)
        ));
    }
    if r.copies > 0 {
        parts.push(format!(
            "skipped {} (only the original gets a file)",
            plural(r.copies, "1 virtual copy", "virtual copies")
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
        let failed = SidecarReport {
            failed: vec!["DSC09.ARW: read-only folder".into()],
            ..Default::default()
        };
        assert_eq!(
            sidecar_status(&failed),
            "Saved no XMP files; 1 failed: DSC09.ARW: read-only folder."
        );
    }
}
