//! Exporting several photos: where each file goes and what it is called, and the progress of
//! a running batch.

use std::path::{Path, PathBuf};

use rawlab_core::naming::{NameFacts, render_name, unique_targets};
use rawlab_core::presets::{ExportFolder, ExportOptions};
use rawlab_core::{CatalogPhoto, PhotoId};

/// One photo to export, with what file naming may use.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSource {
    pub id: Option<PhotoId>,
    pub path: PathBuf,
    pub captured: Option<String>,
    pub camera: Option<String>,
    pub rating: u8,
}

impl ExportSource {
    pub fn of(photo: &CatalogPhoto) -> Self {
        Self {
            id: Some(photo.id),
            path: photo.path.clone(),
            captured: photo.captured.clone(),
            camera: photo.camera.clone(),
            rating: photo.rating,
        }
    }

    /// A photo opened outside the catalog: only its path is known.
    pub fn file(path: &Path) -> Self {
        Self {
            id: None,
            path: path.to_path_buf(),
            captured: None,
            camera: None,
            rating: 0,
        }
    }
}

/// The file each source is written to, in order. Fails when no folder is chosen or the
/// naming template is invalid. `exists` keeps a batch from overwriting any file.
pub fn plan_targets(
    sources: &[ExportSource],
    options: &ExportOptions,
    exists: impl Fn(&Path) -> bool,
) -> Result<Vec<PathBuf>, String> {
    let names = sources
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let dir = match &options.folder {
                ExportFolder::SameAsOriginal => s.path.parent().unwrap_or(Path::new(".")).to_path_buf(),
                ExportFolder::Folder(d) if d.as_os_str().is_empty() => {
                    return Err("Choose a folder to export to.".to_string());
                }
                ExportFolder::Folder(d) => d.clone(),
            };
            let facts = NameFacts {
                original: &s.path,
                seq: i + 1,
                total: sources.len(),
                captured: s.captured.as_deref(),
                camera: s.camera.as_deref(),
                rating: s.rating,
            };
            let stem = render_name(&options.template, &facts).map_err(|e| format!("File naming: {e}"))?;
            Ok((dir, stem))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(unique_targets(
        &names,
        options.settings.format.extension(),
        exists,
    ))
}

/// The dialog's naming example: the first photo's file name, or why the template fails.
pub fn naming_example(first: Option<&ExportSource>, template: &str, extension: &str) -> String {
    let Some(s) = first else { return String::new() };
    let facts = NameFacts {
        original: &s.path,
        seq: 1,
        total: 1,
        captured: s.captured.as_deref(),
        camera: s.camera.as_deref(),
        rating: s.rating,
    };
    match render_name(template, &facts) {
        Ok(stem) => format!("Example: {stem}.{extension}"),
        Err(e) => format!("Cannot name files: {e}"),
    }
}

/// A running export batch.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BatchProgress {
    pub total: usize,
    pub done: usize,
    /// File name and reason of each photo that failed.
    pub failed: Vec<(String, String)>,
    /// Photos whose quality was lowered to meet the size limit.
    pub lowered: usize,
    /// The last file written.
    pub last: Option<PathBuf>,
    /// The size limit, which can take several encodes per photo.
    pub limit_kb: Option<u32>,
}

impl BatchProgress {
    pub fn new(total: usize, limit_kb: Option<u32>) -> Self {
        Self {
            total,
            limit_kb,
            ..Self::default()
        }
    }

    /// Record one photo's result.
    pub fn finished(&mut self, name: &str, result: &Result<(PathBuf, Option<u8>), String>) {
        self.done += 1;
        match result {
            Ok((path, lowered)) => {
                self.last = Some(path.clone());
                self.lowered += usize::from(lowered.is_some());
            }
            Err(e) => self.failed.push((name.to_string(), e.clone())),
        }
    }

    /// Toolbar text while running.
    pub fn running(&self) -> String {
        let n = (self.done + 1).min(self.total);
        match self.limit_kb {
            Some(kb) => format!(
                "Exporting {n} of {}, finding the best quality under {kb} KB...",
                self.total
            ),
            None => format!("Exporting {n} of {}...", self.total),
        }
    }

    /// Status line once the batch is done.
    pub fn summary(&self) -> String {
        let ok = self.done - self.failed.len();
        let mut parts = vec![match (ok, &self.last) {
            (1, Some(p)) if self.total == 1 => format!("Exported {}", p.display()),
            (n, Some(p)) => format!(
                "Exported {n} photo{} to {}",
                if n == 1 { "" } else { "s" },
                p.parent().unwrap_or(Path::new("")).display()
            ),
            (_, None) => "Nothing was exported".to_string(),
        }];
        if self.lowered > 0 {
            parts.push(format!(
                "quality lowered on {} to fit the size limit",
                self.lowered
            ));
        }
        if let Some((name, why)) = self.failed.first() {
            parts.push(match self.failed.len() {
                1 => format!("{name} failed: {why}"),
                n => format!("{n} failed (first: {name}: {why})"),
            });
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(path: &str, captured: Option<&str>) -> ExportSource {
        ExportSource {
            id: None,
            path: PathBuf::from(path),
            captured: captured.map(str::to_string),
            camera: None,
            rating: 0,
        }
    }

    fn options(folder: ExportFolder, template: &str) -> ExportOptions {
        ExportOptions {
            folder,
            template: template.into(),
            ..ExportOptions::default()
        }
    }

    #[test]
    fn a_tiff_export_names_tif_files() {
        let sources = [source("/a/one.arw", None)];
        let mut o = options(ExportFolder::SameAsOriginal, "{name}");
        o.settings.format = rawlab_core::export::FileFormat::Tiff;
        let taken = |p: &Path| p == Path::new("/a/one.tif");
        assert_eq!(
            plan_targets(&sources, &o, taken).unwrap(),
            vec![PathBuf::from("/a/one-1.tif")]
        );
    }

    #[test]
    fn same_folder_names_each_file_beside_its_original() {
        let sources = [source("/a/one.arw", None), source("/b/two.arw", None)];
        let targets = plan_targets(&sources, &options(ExportFolder::SameAsOriginal, "{name}"), |_| {
            false
        })
        .unwrap();
        assert_eq!(
            targets,
            vec![PathBuf::from("/a/one.jpg"), PathBuf::from("/b/two.jpg")]
        );
    }

    #[test]
    fn chosen_folder_with_sequence_never_collides() {
        let sources = [
            source("/a/x.arw", Some("2024:01:02 10:00:00")),
            source("/a/y.arw", Some("2024:01:02 11:00:00")),
        ];
        let o = options(ExportFolder::Folder("/out".into()), "{date}");
        let targets = plan_targets(&sources, &o, |p| p == Path::new("/out/2024-01-02.jpg")).unwrap();
        assert_eq!(
            targets,
            vec![
                PathBuf::from("/out/2024-01-02-1.jpg"),
                PathBuf::from("/out/2024-01-02-2.jpg")
            ]
        );
        let o = options(ExportFolder::Folder("/out".into()), "{date}_{seq}");
        let targets = plan_targets(&sources, &o, |_| false).unwrap();
        assert_eq!(targets[1], PathBuf::from("/out/2024-01-02_002.jpg"));
    }

    #[test]
    fn missing_folder_or_bad_template_stops_the_export() {
        let sources = [source("/a/x.arw", None)];
        let o = options(ExportFolder::Folder(PathBuf::new()), "{name}");
        assert_eq!(
            plan_targets(&sources, &o, |_| false),
            Err("Choose a folder to export to.".into())
        );
        let o = options(ExportFolder::SameAsOriginal, "{nope}");
        assert!(
            plan_targets(&sources, &o, |_| false)
                .unwrap_err()
                .starts_with("File naming:")
        );
    }

    #[test]
    fn naming_example_shows_the_first_file_or_the_error() {
        let s = source("/a/DSC1.arw", None);
        assert_eq!(
            naming_example(Some(&s), "{name}-web", "jpg"),
            "Example: DSC1-web.jpg"
        );
        assert!(naming_example(Some(&s), "{name", "jpg").starts_with("Cannot name files"));
        assert_eq!(naming_example(None, "{name}", "jpg"), "");
        assert_eq!(naming_example(Some(&s), "{name}", "tif"), "Example: DSC1.tif");
    }

    #[test]
    fn progress_counts_results_and_summarizes() {
        let mut p = BatchProgress::new(3, None);
        assert_eq!(p.running(), "Exporting 1 of 3...");
        p.finished("a.arw", &Ok((PathBuf::from("/out/a.jpg"), None)));
        p.finished("b.arw", &Ok((PathBuf::from("/out/b.jpg"), Some(70))));
        assert_eq!(p.running(), "Exporting 3 of 3...");
        p.finished("c.arw", &Err("decode failed".into()));
        assert_eq!(
            p.summary(),
            "Exported 2 photos to /out · quality lowered on 1 to fit the size limit · c.arw failed: decode failed"
        );
    }

    #[test]
    fn running_text_mentions_the_size_limit_search() {
        let p = BatchProgress::new(2, Some(500));
        assert_eq!(
            p.running(),
            "Exporting 1 of 2, finding the best quality under 500 KB..."
        );
    }

    #[test]
    fn single_export_names_the_file() {
        let mut p = BatchProgress::new(1, None);
        p.finished("a.arw", &Ok((PathBuf::from("/out/a.jpg"), None)));
        assert_eq!(p.summary(), "Exported /out/a.jpg");
        let mut p = BatchProgress::new(1, None);
        p.finished("a.arw", &Err("disk full".into()));
        assert_eq!(p.summary(), "Nothing was exported · a.arw failed: disk full");
    }
}
