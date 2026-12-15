//! The Develop module's left panel: Snapshots and History, as in Lightroom.

use rawlab_core::catalog::Snapshot;

use crate::state::EditorState;

/// What the user did in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryAction {
    /// Go to a History step.
    Jump(usize),
    /// Apply a snapshot as a new History step.
    ApplySnapshot(usize),
    /// Save the current recipe as a snapshot under the typed name.
    CreateSnapshot,
    DeleteSnapshot(usize),
}

/// Snapshots, then the History list (newest at the top, current step highlighted).
/// `snapshot_name` is the text field for a new snapshot's name.
pub fn history_panel(
    ui: &mut egui::Ui,
    st: &EditorState,
    snapshots: &[Snapshot],
    snapshot_name: &mut String,
    can_snapshot: bool,
) -> Option<HistoryAction> {
    let mut action = None;
    egui::CollapsingHeader::new("Snapshots")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(snapshot_name)
                        .hint_text("Name")
                        .desired_width(110.0),
                );
                if ui
                    .add_enabled(can_snapshot, egui::Button::new("+"))
                    .on_hover_text("Save the current settings as a snapshot")
                    .on_disabled_hover_text("Snapshots need the photo to be in the catalog")
                    .clicked()
                {
                    action = Some(HistoryAction::CreateSnapshot);
                }
            });
            if snapshots.is_empty() {
                ui.weak("None yet");
            }
            for (i, s) in snapshots.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(*st.recipe() == s.recipe, &s.name)
                        .on_hover_text("Apply this snapshot")
                        .clicked()
                    {
                        action = Some(HistoryAction::ApplySnapshot(i));
                    }
                    if ui
                        .small_button("🗑")
                        .on_hover_text("Delete this snapshot")
                        .clicked()
                    {
                        action = Some(HistoryAction::DeleteSnapshot(i));
                    }
                });
            }
        });
    ui.separator();
    egui::CollapsingHeader::new("History")
        .default_open(true)
        .show(ui, |ui| {
            let history = st.history();
            egui::ScrollArea::vertical()
                .id_salt("history-steps")
                .show(ui, |ui| {
                    for (i, step) in history.steps().iter().enumerate().rev() {
                        let current = i == history.current();
                        let text = if i > history.current() {
                            egui::RichText::new(&step.label).weak()
                        } else {
                            egui::RichText::new(&step.label)
                        };
                        if ui.selectable_label(current, text).clicked() {
                            action = Some(HistoryAction::Jump(i));
                        }
                    }
                });
        });
    action
}
