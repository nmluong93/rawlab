//! Background work. Each job runs on its own thread and reports back over one channel, which
//! the UI drains once per frame; the UI thread never blocks on decoding or export.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use rawlab_core::catalog::{CardPhoto, CopyReport, ImportReport, Thumbnail};
use rawlab_core::develop::Demosaic;
use rawlab_core::{AnalysisProxy, EditHistory, EditRecipe, Histogram, PhotoId, RawFrame};

use crate::state::{AutoResult, AutoTarget, HistogramKey, ThumbLoad};

/// A photo to open in Develop: its original, its catalog entry (none when the catalog could not
/// be opened) and the edits to start from.
pub struct OpenRequest {
    pub path: PathBuf,
    pub id: Option<PhotoId>,
    pub recipe: EditRecipe,
    /// The photo's stored edit history, resumed when it ends at `recipe`.
    pub history: Option<EditHistory>,
}

/// A decoded photo: its frame, its Auto analysis proxy, and how long both took.
pub type Decoded = (Box<RawFrame>, Arc<AnalysisProxy>, Duration);

/// The result of one piece of background work.
pub enum Job {
    /// The photo asked for, decoded, with the number of the open request that asked for it.
    Decoded(u64, Box<OpenRequest>, Result<Decoded, String>),
    /// The open photo (by generation) loaded on the GPU again with another demosaic.
    Reloaded(u64, Demosaic, Result<Arc<rawlab_gpu::GpuImage>, String>),
    /// A photo decoded ahead of time, in case it is opened next.
    Prefetched(PathBuf, Result<Decoded, String>),
    /// An Auto result for the photo at the path, requested at a recipe revision.
    Auto {
        path: PathBuf,
        revision: u64,
        target: AutoTarget,
        result: AutoResult,
    },
    /// One photo of an export: its original's file name, then the written file and the
    /// encoder quality used when a size limit lowered it.
    Exported(String, Result<(PathBuf, Option<u8>), String>),
    /// An import finished; `open_first` asks to open its first photo in Develop.
    Imported {
        open_first: bool,
        result: Result<ImportReport, String>,
    },
    /// A Lightroom catalog import finished.
    LightroomImported(Result<rawlab_core::lightroom::CatalogImport, String>),
    /// Decoded grid thumbnails; `None` for one that could not be read.
    Thumbnails(Vec<(ThumbLoad, Option<Thumbnail>)>),
    /// A thumbnail rendered from the developed photo, as JPEG bytes for the catalog.
    ThumbnailRendered(PhotoId, Result<Vec<u8>, String>),
    /// Edits saved by a worker after the catalog was busy, with the hand-off's ticket;
    /// `Ok(Some(edited))` on success, `Ok(None)` when a newer save of the photo overtook it.
    RecipeSaved(PhotoId, u64, Result<Option<bool>, String>),
    /// A photo rendered with its edits for the compare view (RGBA8 width, height, pixels).
    CompareRendered(ThumbLoad, Result<(u32, u32, Vec<u8>), String>),
    /// A histogram counted on a small render of the developed photo.
    Histogram(HistogramKey, Result<Box<Histogram>, String>),
    /// Auto straighten's angle for the photo of this generation, if it found one.
    Straightened(u64, Option<f32>),
    /// Sync finished: photos written (with whether they now have edits), and failures.
    Synced(Vec<(PhotoId, bool)>, Vec<String>),
    /// The lock of the library in this folder was refreshed (or could not be).
    LockRefreshed(PathBuf, Result<(), rawlab_core::catalog::LockError>),
    /// Save metadata to files finished.
    SidecarsWritten {
        /// Which run this was, counted per app run.
        run: u64,
        report: rawlab_core::sidecar::SidecarReport,
    },
    /// A catalog backup of the library in `folder` finished; `manual` when the user asked
    /// for it. The backup file, or why it failed.
    BackedUp {
        /// Which backup this was, counted per app run.
        run: u64,
        folder: PathBuf,
        manual: bool,
        result: Result<PathBuf, String>,
    },
    /// A card or folder was read for the import window: its photos and the files that could
    /// not be read.
    CardScanned(PathBuf, Result<CardScan, String>),
    /// A copy import finished (or was cancelled).
    Copied(Box<CopyReport>),
    /// A merge finished: the new DNG and its photo in the catalog, or why it failed.
    Merged(crate::state::MergeKind, Result<(PathBuf, PhotoId), String>),
    /// An AI mask for the open photo (by generation): its coverage, or why there is none.
    AiMasked(
        u64,
        rawlab_core::recipe::AiTarget,
        Result<rawlab_core::recipe::Coverage, String>,
    ),
}

/// What reading a card found.
pub type CardScan = (Vec<CardPhoto>, Vec<(PathBuf, String)>);

/// Spawns background jobs and collects their results.
pub struct Jobs {
    tx: Sender<Job>,
    rx: Receiver<Job>,
    /// How many [`Jobs::spawn`] threads are still running. Tests wait for it to reach zero
    /// before they end ([`Jobs::wait_idle`]): a job that still holds the GPU when the test
    /// process exits can crash Mesa's software driver (see CLAUDE.md, Testing).
    running: Arc<AtomicUsize>,
}

/// Counts a running job down when its thread ends, also when the job panics.
struct RunningGuard(Arc<AtomicUsize>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Jobs {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx,
            running: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Run `work` on a new thread. Its result is queued for [`Jobs::finished`] and the UI is
    /// asked to repaint so it picks the result up.
    pub fn spawn(&self, ctx: &egui::Context, work: impl FnOnce() -> Job + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.running.fetch_add(1, Ordering::SeqCst);
        let guard = RunningGuard(self.running.clone());
        std::thread::spawn(move || {
            let _guard = guard;
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    /// Wait until every [`Jobs::spawn`] job has ended, at most `timeout`. True when they all
    /// did. Reporting jobs (the lock heartbeat) are not counted: they run until told to stop.
    #[cfg(test)]
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        while self.running.load(Ordering::SeqCst) > 0 {
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Results of jobs that have finished since the last call, without waiting.
    /// Run `work` on a thread of its own that reports any number of results through the
    /// function it is given, each waking the UI. For long-running work such as the lock
    /// heartbeat; `work` returns when it is done.
    pub fn spawn_reporting(&self, ctx: &egui::Context, work: impl FnOnce(&dyn Fn(Job)) + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            work(&|job| {
                let _ = tx.send(job);
                ctx.request_repaint();
            })
        });
    }

    pub fn finished(&self) -> impl Iterator<Item = Job> + '_ {
        self.rx.try_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_idle_waits_for_running_jobs_even_one_that_panics() {
        let jobs = Jobs::new();
        let ctx = egui::Context::default();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        jobs.spawn(&ctx, move || {
            let _ = wait.recv();
            Job::Straightened(1, None)
        });
        jobs.spawn(&ctx, || panic!("a job that fails"));
        assert!(
            !jobs.wait_idle(Duration::from_millis(50)),
            "one job is still waiting"
        );
        go.send(()).unwrap();
        assert!(jobs.wait_idle(Duration::from_secs(5)));
        assert!(jobs.finished().any(|j| matches!(j, Job::Straightened(1, None))));
    }

    #[test]
    fn a_reporting_job_can_report_many_times() {
        let jobs = Jobs::new();
        let ctx = egui::Context::default();
        jobs.spawn_reporting(&ctx, |report| {
            for n in 0..3 {
                report(Job::Exported(
                    format!("{n}.ARW"),
                    Ok((PathBuf::from(format!("{n}.jpg")), None)),
                ));
            }
        });
        let mut got = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while got.len() < 3 && std::time::Instant::now() < deadline {
            got.extend(jobs.finished().filter_map(|j| match j {
                Job::Exported(_, Ok((p, _))) => Some(p),
                _ => None,
            }));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got, ["0.jpg", "1.jpg", "2.jpg"].map(PathBuf::from));
    }

    #[test]
    fn spawned_job_result_arrives() {
        let jobs = Jobs::new();
        let ctx = egui::Context::default();
        jobs.spawn(&ctx, || {
            Job::Exported("a.arw".into(), Ok((PathBuf::from("out.jpg"), None)))
        });
        let job = jobs
            .rx
            .recv_timeout(Duration::from_secs(10))
            .expect("job finished");
        assert!(
            matches!(job, Job::Exported(_, Ok((p, None))) if p.as_path() == std::path::Path::new("out.jpg"))
        );
        assert!(jobs.finished().next().is_none());
    }
}
