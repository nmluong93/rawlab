//! The library lock: a small file in the library folder naming the computer that has the
//! library open, refreshed while it stays open, so a second computer (or a second rawlab)
//! does not write to the same catalog at the same time.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The lock file inside a library folder.
pub const LOCK_FILE_NAME: &str = ".rawlab-lock";
/// How often an open library refreshes its lock.
pub const LOCK_REFRESH_SECS: i64 = 30;
/// How soon a refresh is tried again after the library's drive went away.
pub const LOCK_RETRY_SECS: i64 = 5;
/// A lock not refreshed for this long was left by a crash or a pulled drive and can be taken.
/// The heartbeat is the other computer's clock compared with this one's, so clocks that
/// disagree by more than about a minute (no automatic time on one of them) can make a live
/// lock look stale; computers normally set their time automatically.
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
        let owner = LockOwner {
            host: host.to_string(),
            pid: std::process::id(),
            since: now,
            heartbeat: now,
        };
        // No lock yet: claim it by creating the file, which only one computer can do.
        match create_owner(&file, &owner) {
            Ok(()) => return Ok(Self { file, owner }),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        if let Some(other) = read_owner_settled(&file)
            && !other.same_process(host, owner.pid)
            && !other.is_stale(now)
            && !take_over
        {
            return Err(LockError::Held(other));
        }
        // Ours already, stale, or taken over: replace it, then check that no one else
        // replaced it at the same moment.
        write_owner(&file, &owner)?;
        match read_owner(&file) {
            Some(o) if o == owner => Ok(Self { file, owner }),
            Some(other) => Err(LockError::Held(other)),
            None => Err(LockError::Io(std::io::Error::other(
                "the lock file could not be read back",
            ))),
        }
    }

    /// Refresh the lock; call every [`LOCK_REFRESH_SECS`]. Fails with [`LockError::Held`]
    /// when another computer took the library over meanwhile.
    pub fn refresh(&mut self, now: i64) -> Result<(), LockError> {
        self.refresher().refresh(now)?;
        self.owner.heartbeat = now;
        Ok(())
    }

    /// What a background worker needs to refresh this lock, so a slow drive never holds up
    /// the window.
    pub fn refresher(&self) -> LockRefresher {
        LockRefresher {
            file: self.file.clone(),
            owner: self.owner.clone(),
        }
    }

    /// When the lock was last refreshed (Unix seconds).
    pub fn heartbeat(&self) -> i64 {
        self.owner.heartbeat
    }
}

/// Refreshes a [`LibraryLock`] from another thread.
#[derive(Debug, Clone)]
pub struct LockRefresher {
    file: PathBuf,
    owner: LockOwner,
}

impl LockRefresher {
    /// Keep the lock fresh until `stop` is set or another computer takes it: refresh every
    /// [`LOCK_REFRESH_SECS`] (every [`LOCK_RETRY_SECS`] while the drive is gone) and hand each
    /// result to `report`. Meant for a thread of its own, so the lock stays fresh while the
    /// window is hidden and draws nothing. `wait` sleeps; `stop` is checked every second.
    pub fn keep_fresh(
        &self,
        stop: &AtomicBool,
        now: impl Fn() -> i64,
        wait: impl Fn(Duration),
        mut report: impl FnMut(Result<(), LockError>),
    ) {
        let mut next = LOCK_REFRESH_SECS;
        loop {
            for _ in 0..next {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                wait(Duration::from_secs(1));
            }
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let result = self.refresh(now());
            let taken = matches!(result, Err(LockError::Held(_)));
            next = if result.is_ok() || taken {
                LOCK_REFRESH_SECS
            } else {
                LOCK_RETRY_SECS
            };
            report(result);
            if taken {
                return;
            }
        }
    }

    /// Write a fresh heartbeat. Fails with [`LockError::Held`] when another computer took the
    /// library over meanwhile, and with [`LockError::Io`] when the drive is gone. Read, then
    /// write: a take-over landing in between is overwritten, and the computer that took over
    /// finds our lock at its own next refresh and stops, so only one keeps writing.
    pub fn refresh(&self, now: i64) -> Result<(), LockError> {
        if let Some(other) = read_owner(&self.file)
            && !other.same_process(&self.owner.host, self.owner.pid)
        {
            return Err(LockError::Held(other));
        }
        let owner = LockOwner {
            heartbeat: now,
            ..self.owner.clone()
        };
        write_owner(&self.file, &owner)?;
        Ok(())
    }
}

impl Drop for LibraryLock {
    // Read, then remove: a take-over landing between the two would lose its fresh lock. That
    // window is a few microseconds against a take-over the user confirms by hand, and the
    // other computer's next refresh writes its lock again.
    fn drop(&mut self) {
        if read_owner(&self.file).is_some_and(|o| o.same_process(&self.owner.host, self.owner.pid)) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

fn read_owner(file: &Path) -> Option<LockOwner> {
    LockOwner::from_text(&std::fs::read_to_string(file).ok()?)
}

/// Read a lock that another computer may be writing right now. Locks made by hard link
/// are complete the moment they appear; on drives without hard links (FAT, exFAT) the file
/// can exist before its content, so wait up to 2 s for a slow drive to finish writing.
fn read_owner_settled(file: &Path) -> Option<LockOwner> {
    for _ in 0..40 {
        if let Some(owner) = read_owner(file) {
            return Some(owner);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// Claim a free lock: write the owner to a file of our own, then hard-link it into place,
/// which fails if a lock exists and never shows a half-written one. Drives without hard
/// links fall back to creating the file exclusively and writing into it.
fn create_owner(file: &Path, owner: &LockOwner) -> std::io::Result<()> {
    let tmp = own_temp_file(file, owner);
    write_synced(&tmp, owner, false)?;
    let linked = std::fs::hard_link(&tmp, file);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => write_synced(file, owner, true),
        result => result,
    }
}

/// A temporary file name that no other computer or process uses at the same time.
fn own_temp_file(file: &Path, owner: &LockOwner) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let host: String = owner
        .host
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(32)
        .collect();
    file.with_file_name(format!("{LOCK_FILE_NAME}.{host}.{}.{nanos}.tmp", owner.pid))
}

fn write_synced(file: &Path, owner: &LockOwner, create_new: bool) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if create_new {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    let mut f = options.open(file)?;
    f.write_all(owner.to_text().as_bytes())?;
    f.sync_all()
}

/// Write to a temporary file and rename it over the lock, so a reader never sees half a lock.
fn write_owner(file: &Path, owner: &LockOwner) -> std::io::Result<()> {
    let tmp = own_temp_file(file, owner);
    std::fs::write(&tmp, owner.to_text())?;
    std::fs::rename(&tmp, file)
}
