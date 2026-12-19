//! Collections in the Library: reading them from the catalog and storing what the user did
//! in the Collections panel.

use super::RawlabApp;
use crate::state::{CollectionAction, collection_status};
use crate::ui::{SmartEditorAnswer, smart_editor};

impl RawlabApp {
    /// Read the collection list again (after opening a library or a change).
    pub(super) fn refresh_collections(&mut self) {
        let Some(catalog) = &self.catalog else { return };
        match catalog.collections() {
            Ok(list) => self.library.set_collections(list),
            Err(e) => self.status = format!("Could not read the collections: {e}"),
        }
    }

    /// Do what the user asked in the Collections panel: store it in the catalog, then show it.
    pub(super) fn collection_action(&mut self, action: CollectionAction) {
        if let CollectionAction::Show(id) = action {
            self.library.set_source(id);
            return;
        }
        let Some(catalog) = &mut self.catalog else {
            self.status = "There is no catalog, so collections cannot be kept.".into();
            return;
        };
        let targets = self.library.mark_targets();
        let name_of = |id| {
            self.library
                .collection(id)
                .map(|c| c.name.clone())
                .unwrap_or_default()
        };
        // The collection's name and id, and the photos that went in or out.
        let mut added_count = None;
        let done = match &action {
            CollectionAction::Show(_) => unreachable!("handled above"),
            CollectionAction::Create { name, with_selection } => {
                let ids = if *with_selection { targets } else { Vec::new() };
                catalog.create_collection(name, &ids).map(|c| (c.name, c.id, ids))
            }
            CollectionAction::Rename(id, name) => catalog
                .rename_collection(*id, name)
                .map(|c| (c.name, *id, Vec::new())),
            CollectionAction::Delete(id) => catalog
                .delete_collection(*id)
                .map(|()| (name_of(*id), *id, Vec::new())),
            CollectionAction::AddSelected(id) => catalog.add_to_collection(*id, &targets).map(|added| {
                added_count = Some(added);
                (name_of(*id), *id, targets)
            }),
            CollectionAction::RemoveSelected(id) => catalog
                .remove_from_collection(*id, &targets)
                .map(|()| (name_of(*id), *id, targets)),
            CollectionAction::CreateSmart { name, rules } => catalog
                .create_smart_collection(name, rules)
                .map(|c| (c.name, c.id, Vec::new())),
            CollectionAction::SetRules(id, rules) => catalog
                .set_collection_rules(*id, rules)
                .map(|c| (c.name, *id, Vec::new())),
        };
        let (name, id, ids) = match done {
            Ok(done) => done,
            Err(e) => {
                // The typed name stays, so it can be corrected.
                self.status = format!("Could not change the collection: {e}");
                return;
            }
        };
        match &action {
            CollectionAction::Create { .. } => {
                self.library.collection_draft_mut().creating = None;
                self.refresh_collections();
                self.library.set_in_collection(id, &ids, true);
                self.library.set_source(Some(id));
            }
            CollectionAction::Rename(..) => {
                self.library.collection_draft_mut().renaming = None;
                self.refresh_collections();
            }
            CollectionAction::Delete(_) => {
                self.library.forget_collection(id);
                self.refresh_collections();
            }
            CollectionAction::AddSelected(_) => self.library.set_in_collection(id, &ids, true),
            CollectionAction::RemoveSelected(_) => self.library.set_in_collection(id, &ids, false),
            CollectionAction::CreateSmart { .. } | CollectionAction::SetRules(..) => {
                self.library.collection_draft_mut().smart = None;
                self.refresh_collections();
                self.library.set_source(Some(id));
                // A smart collection's count is what its rules match.
                added_count = Some(self.library.collection_count(id));
            }
            CollectionAction::Show(_) => {}
        }
        // Photos already in the collection are not counted as added.
        self.status = collection_status(&action, &name, added_count.unwrap_or(ids.len()));
    }

    /// The smart collection editor, while it is open.
    pub(super) fn smart_editor_window(&mut self, ctx: &egui::Context) {
        let Some(draft) = self.library.collection_draft_mut().smart.as_mut() else {
            return;
        };
        let title = if draft.editing.is_some() {
            "Smart collection rules"
        } else {
            "New smart collection"
        };
        let answer = egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| smart_editor(ui, draft))
            .and_then(|r| r.inner.flatten());
        match answer {
            Some(SmartEditorAnswer::Save) => {
                let action = draft.action();
                self.collection_action(action);
            }
            Some(SmartEditorAnswer::Cancel) => self.library.collection_draft_mut().smart = None,
            None => {}
        }
    }
}
