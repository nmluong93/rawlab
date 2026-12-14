//! The library lock: a small file in the library folder naming the computer that has the
//! library open, refreshed while it stays open, so a second computer (or a second rawlab)
//! does not write to the same catalog at the same time.

use std::path::{Path, PathBuf};

/// The lock file inside a library folder.
pub const LOCK_FILE_NAME: &str = ".rawlab-lock";
/// How often an open library refreshes its lock.
pub const LOCK_REFRESH_SECS: i64 = 30;
/// A lock not refreshed for this long was left by a crash or a pulled drive and can be taken.
pub const LOCK_STALE_SECS: i64 = 120;

/// Who holds a library open. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockOwner {
    pub host: String,
    pub pid: u32,
    pub since: i64,
    pub heartbeat: i64,
}

impl LockOwner {
    fn to_text(&self) -> String {
        format!(
            "host={}\npid={}\nsince={}\nheartbeat={}\n",
            self.host.replace('\n', " "),
            self.pid,
            self.since,
            self.heartbeat
        )
    }

    fn from_text(text: &str) -> Option<Self> {
        let field = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
        Some(Self {
            host: field("host")?.to_string(),
            pid: field("pid")?.parse().ok()?,
            since: field("since")?.parse().ok()?,
            heartbeat: field("heartbeat")?.parse().ok()?,
        })
    }

    fn is_stale(&self, now: i64) -> bool {
        now - self.heartbeat >= LOCK_STALE_SECS
    }

    fn same_process(&self, host: &str, pid: u32) -> bool {
        self.host == host && self.pid == pid
    }
}

/// Why a library could not be locked.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("the library is open on {} (process {})", .0.host, .0.pid)]
    Held(LockOwner),
    #[error("could not write the library lock: {0}")]
    Io(#[from] std::io::Error),
}

/// A held library lock. Dropping it removes the lock file, if it is still this process's.
#[derive(Debug)]
pub struct LibraryLock {
    file: PathBuf,
    owner: LockOwner,
}

impl LibraryLock {
    /// Lock the library at `folder` for this process on `host`. A lock held by someone else
    /// and refreshed within [`LOCK_STALE_SECS`] is refused unless `take_over` is set (the user
    /// confirmed the other computer is no longer using it).
    pub fn acquire(folder: &Path, host: &str, now: i64, take_over: bool) -> Result<Self, LockError> {
        let file = folder.join(LOCK_FILE_NAME);
        let pid = std::process::id();
        if let Some(other) = read_owner(&file)
            && !other.same_process(host, pid)
            && !other.is_stale(now)
            && !take_over
        {
            return Err(LockError::Held(other));
        }
        let owner = LockOwner {
            host: host.to_string(),
            pid,
            since: now,
            heartbeat: now,
        };
        write_owner(&file, &owner)?;
        Ok(Self { file, owner })
    }

    /// Refresh the lock; call every [`LOCK_REFRESH_SECS`]. Fails with [`LockError::Held`]
    /// when another computer took the library over meanwhile.
    pub fn refresh(&mut self, now: i64) -> Result<(), LockError> {
        if let Some(other) = read_owner(&self.file)
            && !other.same_process(&self.owner.host, self.owner.pid)
        {
            return Err(LockError::Held(other));
        }
        self.owner.heartbeat = now;
        write_owner(&self.file, &self.owner)?;
        Ok(())
    }

    /// When the lock was last refreshed (Unix seconds).
    pub fn heartbeat(&self) -> i64 {
        self.owner.heartbeat
    }
}

impl Drop for LibraryLock {
    fn drop(&mut self) {
        if read_owner(&self.file).is_some_and(|o| o.same_process(&self.owner.host, self.owner.pid)) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

fn read_owner(file: &Path) -> Option<LockOwner> {
    LockOwner::from_text(&std::fs::read_to_string(file).ok()?)
}

/// Write to a temporary file and rename it over the lock, so a reader never sees half a lock.
fn write_owner(file: &Path, owner: &LockOwner) -> std::io::Result<()> {
    let tmp = file.with_file_name(format!("{LOCK_FILE_NAME}.{}.tmp", owner.pid));
    std::fs::write(&tmp, owner.to_text())?;
    std::fs::rename(&tmp, file)
}
