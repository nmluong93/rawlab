//! The Collections panel at the left of the Library: every photo or one collection, and
//! creating, renaming, deleting and filling collections.

use rawlab_core::catalog::{Collection, CollectionId, CollectionKind};

use crate::state::{CollectionAction, CollectionDraft};

/// The Collections panel. `total` is the catalog's photo count, `shown` the collection the
/// grid shows, `selected` how many photos are selected (what Add and Remove apply to).
pub fn collections_panel(
    ui: &mut egui::Ui,
    list: &[(Collection, usize)],
    shown: Option<CollectionId>,
    total: usize,
    selected: usize,
    draft: &mut CollectionDraft,
) -> Option<CollectionAction> {
    let mut action = None;
    ui.heading("Collections");
    ui.add_space(4.0);
    if ui
        .selectable_label(shown.is_none(), format!("All photographs ({total})"))
        .clicked()
    {
        action = Some(CollectionAction::Show(None));
    }
    for (c, n) in list {
        let mut item = ui.selectable_label(shown == Some(c.id), format!("{} ({n})", c.name));
        item = match c.kind {
            CollectionKind::Manual => item,
            CollectionKind::Smart(_) => item.on_hover_text("Smart collection: its rules pick the photos"),
            CollectionKind::Unreadable => item.on_hover_text(
                "Smart collection whose rules this version of rawlab cannot read (made by a newer version?)",
            ),
        };
        if item.clicked() {
            action = Some(CollectionAction::Show(Some(c.id)));
        }
        item.context_menu(|ui| {
            if let Some(a) = collection_menu(ui, c, selected, draft) {
                action = Some(a);
                ui.close();
            }
        });
    }
    ui.add_space(6.0);
    if let Some(a) = shown_collection_buttons(ui, list, shown, selected) {
        action = Some(a);
    }
    if let Some(a) = confirm_delete(ui, list, draft) {
        action = Some(a);
    }
    if let Some(a) = name_editor(ui, selected, draft) {
        action = Some(a);
    }
    action
}

/// The question before a collection is deleted (there is no undo for it).
fn confirm_delete(
    ui: &mut egui::Ui,
    list: &[(Collection, usize)],
    draft: &mut CollectionDraft,
) -> Option<CollectionAction> {
    let id = draft.deleting?;
    let name = list
        .iter()
        .find(|(c, _)| c.id == id)
        .map(|(c, _)| c.name.as_str())?;
    ui.label(format!("Delete \"{name}\"? Its photos stay in the catalog."));
    let mut action = None;
    ui.horizontal(|ui| {
        if ui.button("Delete").clicked() {
            action = Some(CollectionAction::Delete(id));
            draft.deleting = None;
        }
        if ui.button("Cancel").clicked() {
            draft.deleting = None;
        }
    });
    action
}

/// The right-click menu of one collection.
fn collection_menu(
    ui: &mut egui::Ui,
    c: &Collection,
    selected: usize,
    draft: &mut CollectionDraft,
) -> Option<CollectionAction> {
    let photos = if selected == 1 {
        "1 selected photo".to_string()
    } else {
        format!("{selected} selected photos")
    };
    match c.kind {
        CollectionKind::Manual => {
            if ui
                .add_enabled(selected > 0, egui::Button::new(format!("Add {photos}")))
                .clicked()
            {
                return Some(CollectionAction::AddSelected(c.id));
            }
            if ui
                .add_enabled(selected > 0, egui::Button::new(format!("Remove {photos}")))
                .clicked()
            {
                return Some(CollectionAction::RemoveSelected(c.id));
            }
        }
        CollectionKind::Smart(_) => {
            if ui.button("Edit rules...").clicked() {
                draft.start_smart(Some(c));
                ui.close();
            }
        }
        CollectionKind::Unreadable => {
            ui.weak("Rules this version cannot read");
        }
    }
    ui.separator();
    if ui.button("Rename...").clicked() {
        draft.start_rename(c);
        ui.close();
    }
    if ui
        .button("Delete...")
        .on_hover_text("Delete the collection; its photos stay in the catalog")
        .clicked()
    {
        draft.start_delete(c.id);
        ui.close();
    }
    None
}

/// While a hand-made collection is shown: take the selected photos out of it.
fn shown_collection_buttons(
    ui: &mut egui::Ui,
    list: &[(Collection, usize)],
    shown: Option<CollectionId>,
    selected: usize,
) -> Option<CollectionAction> {
    let id = shown.filter(|&id| {
        list.iter()
            .any(|(c, _)| c.id == id && c.kind == CollectionKind::Manual)
    })?;
    ui.add_enabled(selected > 0, egui::Button::new("Remove from collection"))
        .on_hover_text("Take the selected photos out of this collection")
        .clicked()
        .then_some(CollectionAction::RemoveSelected(id))
}

/// "New collection..." or, while typing, the name field with its buttons; also the rename
/// field.
fn name_editor(ui: &mut egui::Ui, selected: usize, draft: &mut CollectionDraft) -> Option<CollectionAction> {
    let mut action = None;
    if let Some((id, name)) = &mut draft.renaming {
        let id = *id;
        let label = ui.label("New name");
        let field = ui
            .add(egui::TextEdit::singleline(name).desired_width(160.0))
            .labelled_by(label.id);
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let mut cancel = false;
        ui.horizontal(|ui| {
            if ui.button("Rename").clicked() || enter {
                action = Some(CollectionAction::Rename(id, name.clone()));
            }
            cancel = ui.button("Cancel").clicked();
        });
        if cancel {
            draft.renaming = None;
        }
        return action;
    }
    let Some(name) = &mut draft.creating else {
        if ui.button("New collection...").clicked() {
            draft.start_create(selected);
        }
        if ui
            .button("New smart collection...")
            .on_hover_text("A collection that fills itself from rules")
            .clicked()
        {
            draft.start_smart(None);
        }
        return None;
    };
    let label = ui.label("Collection name");
    let field = ui
        .add(egui::TextEdit::singleline(name).desired_width(160.0))
        .labelled_by(label.id);
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if selected > 0 {
        let text = if selected == 1 {
            "Include the selected photo".to_string()
        } else {
            format!("Include the {selected} selected photos")
        };
        ui.checkbox(&mut draft.with_selection, text);
    }
    let mut cancel = false;
    ui.horizontal(|ui| {
        if ui.button("Create").clicked() || enter {
            action = Some(CollectionAction::Create {
                name: name.clone(),
                with_selection: draft.with_selection && selected > 0,
            });
        }
        cancel = ui.button("Cancel").clicked();
    });
    if cancel {
        draft.creating = None;
    }
    action
}
