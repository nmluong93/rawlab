//! What the window shows while no library is open: the first-launch choice, a library that
//! is not found, one that another computer has open, or one that failed to open.

use std::path::PathBuf;

use rawlab_core::catalog::LockOwner;

/// Why no library is open.
#[derive(Debug, Clone, PartialEq)]
pub enum Gate {
    /// First launch, or the library was closed: create or open one.
    Choose,
    /// The library's folder is not there (its drive is not plugged in).
    Missing(PathBuf),
    /// Another computer, or another rawlab, has the library open.
    Locked(PathBuf, LockOwner),
    /// The library could not be opened.
    Failed(PathBuf, String),
}

/// The title and explanation shown for `gate`. `now` is in Unix seconds.
pub fn gate_text(gate: &Gate, this_host: &str, now: i64) -> (String, String) {
    match gate {
        Gate::Choose => (
            "Choose a library".into(),
            "A library is one folder that holds your catalog (edits, thumbnails) and the photos \
             copied into it. Put it on an external SSD to work on any computer."
                .into(),
        ),
        Gate::Missing(folder) => (
            "Library not found".into(),
            format!(
                "rawlab looked for your library at {}. If it is on an external drive, plug the \
                 drive in and try again.",
                folder.display()
            ),
        ),
        Gate::Locked(folder, owner) => {
            let who = if owner.host == this_host {
                "another rawlab window on this computer".to_string()
            } else {
                owner.host.clone()
            };
            (
                "Library in use".into(),
                format!(
                    "The library at {} is open on {who} (opened {}, last active {}). Close it \
                     there first. If that computer is off or crashed, you can take it over.",
                    folder.display(),
                    ago(now - owner.since),
                    ago(now - owner.heartbeat)
                ),
            )
        }
        Gate::Failed(folder, error) => (
            "Library could not be opened".into(),
            format!("{}: {error}", folder.display()),
        ),
    }
}

/// The status line after `host` took the open library over. `unsaved`: the open photo had
/// edits that could not be saved before it was closed.
pub fn taken_over_status(host: &str, unsaved: bool) -> String {
    let mut text = format!("{host} opened this library, so rawlab stopped using it.");
    if unsaved {
        text.push_str(" Your last edits were not saved.");
    }
    text
}

/// "just now", "5 minutes ago", "3 hours ago", "2 days ago".
pub fn ago(seconds: i64) -> String {
    let plural = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match seconds.max(0) {
        s if s < 60 => "just now".into(),
        s if s < 3_600 => plural(s / 60, "minute"),
        s if s < 86_400 => plural(s / 3_600, "hour"),
        s => plural(s / 86_400, "day"),
    }
}
