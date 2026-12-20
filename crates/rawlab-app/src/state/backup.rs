//! Catalog backups: which one to start, and what the status bar says when one finishes.

use std::path::Path;

/// Which backup to start, if any: `Some(true)` for one the user asked for, `Some(false)` for
/// the scheduled one. `requested` is File > Back up catalog now; `check` is set when a library
/// opens. A library without photos has nothing to lose, so it gets no scheduled backup.
/// `due` (reading the Backups folder) is asked only when the answer depends on it.
pub fn next_backup(requested: bool, check: bool, photos: usize, due: impl FnOnce() -> bool) -> Option<bool> {
    if requested {
        Some(true)
    } else if check && photos > 0 && due() {
        Some(false)
    } else {
        None
    }
}

/// The status line for a finished backup, or `None` for a scheduled one that worked (it
/// runs quietly; only a failure, or a backup the user asked for, is reported).
pub fn backup_status(manual: bool, result: &Result<std::path::PathBuf, String>) -> Option<String> {
    match result {
        Ok(path) if manual => Some(format!(
            "Catalog backed up to {}.",
            path.parent().map_or(path.as_path(), Path::new).display()
        )),
        Ok(_) => None,
        Err(e) => Some(format!("Could not back up the catalog: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_request_always_backs_up_and_the_schedule_only_when_due_with_photos() {
        let never = || panic!("not asked");
        assert_eq!(next_backup(true, false, 0, never), Some(true));
        assert_eq!(next_backup(true, true, 5, never), Some(true));
        assert_eq!(next_backup(false, true, 5, || true), Some(false));
        assert_eq!(next_backup(false, true, 5, || false), None);
        assert_eq!(next_backup(false, true, 0, never), None);
        assert_eq!(next_backup(false, false, 5, never), None);
    }

    #[test]
    fn only_a_requested_backup_or_a_failure_is_reported() {
        let made = Ok(PathBuf::from("/lib/Backups/rawlab-catalog-2026-12-20-031500.db"));
        assert_eq!(backup_status(false, &made), None);
        assert_eq!(
            backup_status(true, &made).as_deref(),
            Some("Catalog backed up to /lib/Backups.")
        );
        let failed = Err("disk full".to_string());
        assert_eq!(
            backup_status(false, &failed).as_deref(),
            Some("Could not back up the catalog: disk full")
        );
    }
}
