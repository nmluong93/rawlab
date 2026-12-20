//! Catalog backups: a checked copy of the catalog file in the library's `Backups` folder,
//! made on a schedule (daily, weekly, monthly) or on request. The newest [`KEEP_BACKUPS`]
//! are kept. A backup is written with SQLite's `VACUUM INTO` (a consistent copy even while
//! the catalog is in use), checked with `PRAGMA quick_check`, synced to disk, and only then
//! given its name, so a backup that is listed is always whole. A backup can be stopped while
//! it runs (the library is closing); it then leaves nothing behind.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use super::{Catalog, CatalogError, day_of, free_name};

/// The folder inside a library that holds catalog backups.
const BACKUPS_FOLDER_NAME: &str = "Backups";
/// How many backups are kept; older ones are removed after a new one is made.
pub const KEEP_BACKUPS: usize = 10;

const PREFIX: &str = "rawlab-catalog-";
const EXTENSION: &str = ".db";
/// A backup being written; never listed, and removed by the next backup.
const PARTIAL: &str = ".partial";

/// How often the catalog is backed up when a library opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupSchedule {
    Never,
    Daily,
    #[default]
    Weekly,
    Monthly,
}

impl BackupSchedule {
    pub const ALL: [BackupSchedule; 4] = [
        BackupSchedule::Daily,
        BackupSchedule::Weekly,
        BackupSchedule::Monthly,
        BackupSchedule::Never,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BackupSchedule::Never => "Never",
            BackupSchedule::Daily => "Once a day",
            BackupSchedule::Weekly => "Once a week",
            BackupSchedule::Monthly => "Once a month",
        }
    }

    fn interval_secs(self) -> Option<i64> {
        const DAY: i64 = 86_400;
        match self {
            BackupSchedule::Never => None,
            BackupSchedule::Daily => Some(DAY),
            BackupSchedule::Weekly => Some(7 * DAY),
            BackupSchedule::Monthly => Some(30 * DAY),
        }
    }
}

/// Whether a backup is due at Unix seconds `now`, the last one made at `last` (`None`: never).
/// A last backup dated in the future (a clock that was wrong) counts as due, so backups never
/// stop because of it.
pub fn backup_due(schedule: BackupSchedule, last: Option<i64>, now: i64) -> bool {
    match (schedule.interval_secs(), last) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(every), Some(last)) => last > now || now - last >= every,
    }
}

/// The backups folder of the library at `library`.
fn backups_folder(library: &Path) -> PathBuf {
    library.join(BACKUPS_FOLDER_NAME)
}

/// The library's backups, oldest first, with the Unix time each was made. Two made in the
/// same second are in the order they were made (`…031500.db`, then `…031500-2.db`).
pub fn list_backups(library: &Path) -> Vec<(PathBuf, i64)> {
    let Ok(entries) = std::fs::read_dir(backups_folder(library)) else {
        return Vec::new();
    };
    let mut backups: Vec<(PathBuf, (i64, u32))> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            Some((e.path(), parse_name(&name)?))
        })
        .collect();
    backups.sort_by_key(|a| a.1);
    backups
        .into_iter()
        .map(|(path, (time, _))| (path, time))
        .collect()
}

/// When the library's newest backup up to Unix seconds `now` was made. Backups dated later
/// (made while a clock was wrong) do not count, so they never stop backups.
pub fn last_backup(library: &Path, now: i64) -> Option<i64> {
    list_backups(library)
        .into_iter()
        .map(|b| b.1)
        .filter(|&t| t <= now)
        .max()
}

impl Catalog {
    /// Back the catalog up into its library's `Backups` folder at Unix seconds `now`, then
    /// remove all but the newest [`KEEP_BACKUPS`]. Returns the new backup's path.
    pub fn back_up(&self, now: i64) -> Result<PathBuf, CatalogError> {
        self.back_up_while(now, || true)
    }

    /// [`Catalog::back_up`] that stops as soon as `keep_going` turns false (it is asked about
    /// every few milliseconds while the copy is written). A stopped backup leaves no file.
    pub fn back_up_while(
        &self,
        now: i64,
        keep_going: impl Fn() -> bool + Sync,
    ) -> Result<PathBuf, CatalogError> {
        let root = self
            .root
            .as_deref()
            .ok_or_else(|| CatalogError::Backup("an in-memory catalog has no library folder".into()))?;
        let folder = backups_folder(root);
        std::fs::create_dir_all(&folder)?;
        remove_partials(&folder);
        let name = format!("{PREFIX}{}{EXTENSION}", stamp(now));
        let target = free_name(&folder, &name, |p| p.exists());
        let partial = folder.join(format!("{PARTIAL}-{name}"));
        let _ = std::fs::remove_file(&partial);
        let path = partial
            .to_str()
            .ok_or_else(|| CatalogError::NonUtf8Path(partial.display().to_string()))?;
        let stopped = || CatalogError::Backup("stopped".into());
        let written = self
            .vacuum_into_while(path, &keep_going)
            .and_then(|()| check(&partial))
            .and_then(|()| Ok(std::fs::File::open(&partial)?.sync_all()?))
            .and_then(|()| if keep_going() { Ok(()) } else { Err(stopped()) })
            .and_then(|()| std::fs::rename(&partial, &target).map_err(CatalogError::from));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&partial);
            return Err(e);
        }
        if let Ok(dir) = std::fs::File::open(&folder) {
            // Makes the new name last through a power cut; not every system can sync a folder.
            let _ = dir.sync_all();
        }
        prune(root, KEEP_BACKUPS, &target, now);
        Ok(target)
    }

    /// `VACUUM INTO path`, interrupted when `keep_going` turns false.
    fn vacuum_into_while(
        &self,
        path: &str,
        keep_going: &(impl Fn() -> bool + Sync),
    ) -> Result<(), CatalogError> {
        if !keep_going() {
            return Err(CatalogError::Backup("stopped".into()));
        }
        let interrupt = self.conn.get_interrupt_handle();
        let finished = AtomicBool::new(false);
        let stopped = AtomicBool::new(false);
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !finished.load(Ordering::SeqCst) {
                    if !keep_going() {
                        stopped.store(true, Ordering::SeqCst);
                        interrupt.interrupt();
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
            let result = self.conn.execute("VACUUM INTO ?1", [path]);
            finished.store(true, Ordering::SeqCst);
            result
        });
        match result {
            Ok(_) => Ok(()),
            Err(_) if stopped.load(Ordering::SeqCst) => Err(CatalogError::Backup("stopped".into())),
            Err(e) => Err(e.into()),
        }
    }
}

/// Fail unless the backup at `path` reads back as a whole database.
fn check(path: &Path) -> Result<(), CatalogError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let result: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if result == "ok" {
        Ok(())
    } else {
        Err(CatalogError::Backup(format!(
            "the copy did not check out: {result}"
        )))
    }
}

/// Remove all but the newest `keep` backups of the library at `library`, never `made` (the one
/// just made). Backups dated after `now` (a clock that was wrong) count as the oldest, so they
/// cannot crowd out new ones.
fn prune(library: &Path, keep: usize, made: &Path, now: i64) {
    let mut backups = list_backups(library);
    backups.retain(|(path, _)| path != made);
    // Stable: the order within the past and within the future stays.
    backups.sort_by_key(|&(_, time)| time <= now);
    let extra = (backups.len() + 1).saturating_sub(keep);
    for (path, _) in &backups[..extra.min(backups.len())] {
        // One that cannot be removed now is removed by a later backup.
        let _ = std::fs::remove_file(path);
    }
}

/// Remove backups left half written by a backup that was interrupted.
fn remove_partials(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for e in entries.flatten() {
        if e.file_name().to_string_lossy().starts_with(PARTIAL) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// `2026-12-20-031500` (UTC) for Unix seconds `now`; sorts in time order.
fn stamp(now: i64) -> String {
    let secs = now.rem_euclid(86_400);
    format!(
        "{}-{:02}{:02}{:02}",
        day_of(now),
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// The Unix time in a backup file name `rawlab-catalog-2026-12-20-031500.db`.
#[cfg(test)]
fn parse_stamp(name: &str) -> Option<i64> {
    parse_name(name).map(|(time, _)| time)
}

/// The Unix time and same-second number (1, or `n` for `-n` before the extension) of a backup
/// file name `rawlab-catalog-2026-12-20-031500.db`.
fn parse_name(name: &str) -> Option<(i64, u32)> {
    let rest = name.strip_prefix(PREFIX)?.strip_suffix(EXTENSION)?;
    // Byte positions below are only characters in ASCII.
    if !rest.is_ascii() {
        return None;
    }
    let digits = |s: &str| {
        s.parse::<i64>()
            .ok()
            .filter(|_| s.bytes().all(|b| b.is_ascii_digit()))
    };
    let (year, month, day, time) = (
        digits(rest.get(0..4)?)?,
        digits(rest.get(5..7)?)?,
        digits(rest.get(8..10)?)?,
        rest.get(11..17)?,
    );
    let ok_seps = [4, 7, 10].iter().all(|&i| rest.as_bytes().get(i) == Some(&b'-'));
    let tail = &rest[17..];
    let number = match tail {
        "" => Some(1),
        _ => tail
            .strip_prefix('-')
            .and_then(digits)
            .and_then(|n| u32::try_from(n).ok()),
    };
    let (h, m, s) = (digits(&time[0..2])?, digits(&time[2..4])?, digits(&time[4..6])?);
    let valid = ok_seps && (1..=12).contains(&month) && (1..=31).contains(&day) && h < 24 && m < 60 && s < 60;
    let time = days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + s;
    valid.then_some((time, number?))
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm), the inverse of
/// [`day_of`].
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh library folder for one test.
    fn library(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rawlab-backup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const NOW: i64 = 1_797_736_500; // 2026-12-20 03:15:00 UTC

    #[test]
    fn the_schedule_says_when_a_backup_is_due() {
        let day = 86_400;
        assert!(!backup_due(BackupSchedule::Never, None, NOW));
        assert!(backup_due(BackupSchedule::Weekly, None, NOW));
        assert!(!backup_due(BackupSchedule::Weekly, Some(NOW - 6 * day), NOW));
        assert!(backup_due(BackupSchedule::Weekly, Some(NOW - 7 * day), NOW));
        assert!(!backup_due(BackupSchedule::Daily, Some(NOW - day + 1), NOW));
        assert!(backup_due(BackupSchedule::Daily, Some(NOW - day), NOW));
        assert!(!backup_due(BackupSchedule::Monthly, Some(NOW - 29 * day), NOW));
        assert!(backup_due(BackupSchedule::Monthly, Some(NOW - 30 * day), NOW));
        // A backup dated after now (the clock was wrong) does not stop backups.
        assert!(backup_due(BackupSchedule::Monthly, Some(NOW + day), NOW));
        assert_eq!(BackupSchedule::default(), BackupSchedule::Weekly);
    }

    #[test]
    fn stamps_read_back_to_their_time() {
        assert_eq!(stamp(NOW), "2026-12-20-031500");
        for t in [0, NOW, NOW + 86_399, 951_782_400 /* 2000-02-29 */] {
            let name = format!("{PREFIX}{}{EXTENSION}", stamp(t));
            assert_eq!(parse_stamp(&name), Some(t), "{name}");
        }
        assert_eq!(parse_stamp("rawlab-catalog-2026-12-20-031500-2.db"), Some(NOW));
        for bad in [
            "rawlab-catalog-2026-12-20-031500.db-wal",
            "rawlab-catalog-2026-13-20-031500.db",
            "rawlab-catalog-2026-12-20-251500.db",
            "rawlab-catalog-2026-12-20.db",
            "rawlab-catalog-2026-12-20-031500-x.db",
            "rawlab-catalog-2026-12-20-03150a.db",
            ".partial-rawlab-catalog-2026-12-20-031500.db",
            "rawlab-catalog-2026-12-20-0é150.db",
            "rawlab-catalog-2026-12-é0-031500.db",
            "other.db",
        ] {
            assert_eq!(parse_stamp(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_backup_is_a_whole_catalog_that_opens() {
        let dir = library("whole");
        let catalog = Catalog::open(&dir.join("rawlab-catalog.db")).unwrap();
        let id = catalog.library_id().unwrap();
        let path = catalog.back_up(NOW).unwrap();
        assert_eq!(
            path,
            dir.canonicalize()
                .unwrap()
                .join("Backups/rawlab-catalog-2026-12-20-031500.db")
        );
        assert_eq!(Catalog::read_library_id(&path), Some(id));
        assert_eq!(last_backup(&dir, NOW), Some(NOW));
        // More in the same second get their own names, and list in the order they were made.
        let made: Vec<PathBuf> = (0..10).map(|_| catalog.back_up(NOW).unwrap()).collect();
        assert!(made.iter().all(|p| p != &path && p.exists()));
        // By name: the folder may be listed under another spelling (/var and /private/var).
        let names = |paths: Vec<PathBuf>| -> Vec<String> {
            paths
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        };
        let listed = names(list_backups(&dir).into_iter().map(|b| b.0).collect());
        assert_eq!(
            listed,
            names(made),
            "in the order made; the first went when 11 were made"
        );
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_newest_backups_are_kept_and_partials_go() {
        let dir = library("prune");
        let catalog = Catalog::open(&dir.join("rawlab-catalog.db")).unwrap();
        let folder = backups_folder(&dir);
        std::fs::create_dir_all(&folder).unwrap();
        let leftover = folder.join(".partial-rawlab-catalog-2026-01-01-000000.db");
        std::fs::write(&leftover, b"half").unwrap();
        let other = folder.join("notes.txt");
        std::fs::write(&other, b"mine").unwrap();
        for day in 0..KEEP_BACKUPS as i64 + 3 {
            catalog.back_up(NOW + day * 86_400).unwrap();
        }
        let kept = list_backups(&dir);
        assert_eq!(kept.len(), KEEP_BACKUPS);
        assert_eq!(kept[0].1, NOW + 3 * 86_400, "the oldest went first");
        assert!(!leftover.exists());
        assert!(other.exists(), "files that are not backups are left alone");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_in_memory_catalog_cannot_be_backed_up() {
        let catalog = Catalog::open_in_memory().unwrap();
        assert!(matches!(catalog.back_up(NOW), Err(CatalogError::Backup(_))));
    }

    #[test]
    fn a_library_without_backups_lists_none() {
        let dir = library("none");
        assert!(list_backups(&dir).is_empty());
        assert_eq!(last_backup(&dir, NOW), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;

    fn library(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rawlab-backup2-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const NOW: i64 = 1_797_736_500;
    const YEAR: i64 = 365 * 86_400;

    #[test]
    fn backups_dated_in_the_future_do_not_crowd_out_new_ones() {
        let dir = library("future");
        let catalog = Catalog::open(&dir.join("rawlab-catalog.db")).unwrap();
        for day in 0..KEEP_BACKUPS as i64 {
            catalog.back_up(NOW + YEAR + day * 86_400).unwrap();
        }
        // The clock was a year ahead; those do not count as the last backup.
        assert_eq!(last_backup(&dir, NOW), None);
        let made = catalog.back_up(NOW).unwrap();
        assert!(made.exists(), "the new backup is kept");
        assert_eq!(last_backup(&dir, NOW), Some(NOW));
        assert_eq!(list_backups(&dir).len(), KEEP_BACKUPS);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stopped_backup_leaves_nothing() {
        let dir = library("stopped");
        let catalog = Catalog::open(&dir.join("rawlab-catalog.db")).unwrap();
        let err = catalog.back_up_while(NOW, || false).unwrap_err();
        assert!(matches!(err, CatalogError::Backup(_)), "{err}");
        let left: Vec<_> = std::fs::read_dir(backups_folder(&dir))
            .unwrap()
            .flatten()
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_backup_stopped_while_it_copies_leaves_nothing() {
        let dir = library("interrupted");
        let catalog = Catalog::open(&dir.join("rawlab-catalog.db")).unwrap();
        // Enough rows that the copy takes a while.
        catalog
            .conn
            .execute_batch(
                "CREATE TABLE filler(x BLOB);
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
                 INSERT INTO filler SELECT randomblob(4096) FROM n;",
            )
            .unwrap();
        let asked = std::sync::atomic::AtomicUsize::new(0);
        // Yes at the first question (before the copy), no from then on.
        let result = catalog.back_up_while(NOW, || asked.fetch_add(1, Ordering::SeqCst) == 0);
        assert!(result.is_err(), "{result:?}");
        let left: Vec<_> = std::fs::read_dir(backups_folder(&dir))
            .unwrap()
            .flatten()
            .collect();
        assert!(left.is_empty(), "{left:?}");
        // The catalog still works.
        assert!(catalog.back_up(NOW).unwrap().exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
