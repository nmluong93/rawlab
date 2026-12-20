//! Catalog backups: what the status bar says when one finishes.

use std::path::Path;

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
