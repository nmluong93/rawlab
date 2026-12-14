//! The open photo's History and Snapshots: keeping the history in the catalog so undo
//! survives closing the photo, and creating, applying and deleting snapshots.

use rawlab_core::PhotoId;
use rawlab_core::catalog::Snapshot;

use super::RawlabApp;
use crate::state::snapshot_name;
use crate::ui::HistoryAction;

impl RawlabApp {
    /// The photo's snapshots, or none when it is not in the catalog or they cannot be read.
    pub(super) fn load_snapshots(&self, id: Option<PhotoId>) -> Vec<Snapshot> {
        let (Some(catalog), Some(id)) = (&self.catalog, id) else {
            return Vec::new();
        };
        catalog.snapshots(id).unwrap_or_else(|e| {
            log::warn!("snapshots of photo {} not read: {e}", id.0);
            Vec::new()
        })
    }

    /// Store the open photo's history when it changed since it was last stored. A failure
    /// (the catalog busy) only loses undo steps, never edits, so it is logged and skipped.
    pub(super) fn save_history(&mut self) {
        let (Some(catalog), Some(photo)) = (&self.catalog, &mut self.photo) else {
            return;
        };
        let Some(id) = photo.id else { return };
        let revision = photo.state.revision();
        if photo.history_saved == Some(revision) {
            return;
        }
        match catalog.save_history(id, photo.state.history()) {
            Ok(()) => photo.history_saved = Some(revision),
            Err(e) => log::warn!("history of {} not saved: {e}", photo.path.display()),
        }
    }

    pub(super) fn history_action(&mut self, action: HistoryAction) {
        let Some(photo) = &mut self.photo else { return };
        match action {
            HistoryAction::Jump(step) => photo.state.jump(step),
            HistoryAction::ApplySnapshot(i) => {
                if let Some(s) = photo.snapshots.get(i) {
                    photo
                        .state
                        .apply_recipe(s.recipe.clone(), &format!("Snapshot: {}", s.name));
                }
            }
            HistoryAction::CreateSnapshot => {
                let (Some(catalog), Some(id)) = (&self.catalog, photo.id) else {
                    return;
                };
                let name = snapshot_name(&self.snapshot_name, photo.snapshots.len());
                let recipe = photo.state.recipe().clone();
                match catalog.add_snapshot(id, &name, &recipe) {
                    Ok(sid) => {
                        photo.snapshots.push(Snapshot {
                            id: sid,
                            name: name.clone(),
                            recipe,
                        });
                        self.snapshot_name.clear();
                        self.status = format!("Saved the snapshot {name}.");
                    }
                    Err(e) => self.status = format!("Could not save the snapshot: {e}"),
                }
            }
            HistoryAction::DeleteSnapshot(i) => {
                let (Some(catalog), Some(s)) = (&self.catalog, photo.snapshots.get(i)) else {
                    return;
                };
                match catalog.remove_snapshot(s.id) {
                    Ok(()) => {
                        photo.snapshots.remove(i);
                    }
                    Err(e) => self.status = format!("Could not delete the snapshot: {e}"),
                }
            }
        }
    }
}
