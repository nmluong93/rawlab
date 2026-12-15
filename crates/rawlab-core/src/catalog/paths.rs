//! Photo paths in the catalog: inside the library folder they are stored relative to it, so
//! the library still finds its photos when its drive mounts under another name.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, Transaction, TransactionBehavior, params};

use super::store::path_text;
use super::{Catalog, CatalogError};

impl Catalog {
    /// Store photos inside the library folder by their path relative to it. Catalogs made
    /// before libraries kept absolute paths; this rewrites the ones now under the folder. A
    /// library folder whose path is not valid UTF-8 is left as it is: its photos keep
    /// absolute paths, so it opens only where it was made.
    pub(super) fn make_paths_relative(&mut self) -> Result<(), CatalogError> {
        let Some(root) = self.root.clone() else {
            return Ok(());
        };
        let Some(prefix) = root.to_str().map(|r| {
            format!(
                "{}{}",
                r.trim_end_matches(std::path::MAIN_SEPARATOR),
                std::path::MAIN_SEPARATOR
            )
        }) else {
            return Ok(());
        };
        // Usually nothing to do, so look before taking the write lock.
        let under_root = |conn: &Connection| -> rusqlite::Result<Vec<(i64, String)>> {
            let mut stmt = conn.prepare("SELECT id, path FROM photos WHERE substr(path, 1, ?1) = ?2")?;
            stmt.query_map(params![prefix.chars().count() as i64, prefix], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect()
        };
        if under_root(&self.conn)?.is_empty() {
            return Ok(());
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        for (id, path) in under_root(&tx)? {
            if let Some(relative) = relative_to(&root, Path::new(&path)) {
                tx.execute("UPDATE photos SET path = ?1 WHERE id = ?2", params![relative, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// How `path` (absolute) is written in the catalog: relative inside the library folder.
    pub(super) fn stored_path(&self, path: &Path) -> Result<String, CatalogError> {
        let text = path_text(path)?;
        Ok(self
            .root
            .as_deref()
            .and_then(|root| relative_to(root, path))
            .unwrap_or_else(|| text.to_string()))
    }

    /// The absolute path of a stored one.
    pub(super) fn resolved_path(&self, stored: &str) -> PathBuf {
        let path = Path::new(stored);
        match &self.root {
            Some(root) if path.is_relative() => stored.split('/').fold(root.clone(), |p, c| p.join(c)),
            _ => path.to_path_buf(),
        }
    }
}

/// `path` relative to `root`, with `/` between components on every system, if it is inside.
fn relative_to(root: &Path, path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let rest = path.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = rest.components().map(|c| c.as_os_str().to_str()).collect();
    let parts = parts?;
    (!parts.is_empty()).then(|| parts.join("/"))
}
