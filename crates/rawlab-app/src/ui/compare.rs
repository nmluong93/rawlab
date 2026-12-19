//! The Library compare view's bar, keys and panes. The renders come from the app.

use rawlab_core::{CatalogPhoto, PhotoId};

use super::LibraryAction;
use super::library_filter::label_color;
use crate::state::stars;

/// What the compare bar or keys ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareAction {
    /// Previous (-1) or next (1) photo as the candidate.
    Step(isize),
    /// The select and the candidate change places.
    Swap,
    /// Keep the candidate instead, and compare it with the next photo.
    Promote,
    /// Something the grid also does (open in Develop, back to the grid).
    Library(LibraryAction),
}

/// What a pane has to show for its photo.
pub enum PaneImage<'a> {
    Ready(&'a egui::TextureHandle),
    /// Still rendering.
    Pending,
    /// The render failed (the original is missing or unreadable).
    Failed,
}

/// The bar above the panes: the way back to the grid, and the pair's buttons.
pub fn compare_bar(
    ui: &mut egui::Ui,
    select: Option<&CatalogPhoto>,
    candidate: Option<&CatalogPhoto>,
) -> Option<CompareAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        if ui
            .button("Grid")
            .on_hover_text("Back to the grid (G, C or Esc)")
            .clicked()
        {
            action = Some(CompareAction::Library(LibraryAction::Grid));
        }
        ui.separator();
        let both = select.is_some() && candidate.is_some();
        if ui
            .add_enabled(both, egui::Button::new("Swap"))
            .on_hover_text("Swap the select and the candidate (Up)")
            .clicked()
        {
            action = Some(CompareAction::Swap);
        }
        if ui
            .add_enabled(candidate.is_some(), egui::Button::new("Make select"))
            .on_hover_text("Keep the candidate and compare it with the next photo (Down)")
            .clicked()
        {
            action = Some(CompareAction::Promote);
        }
        ui.separator();
        ui.label("Left / Right: another candidate. Click a photo to rate or flag it.");
    });
    action
}

/// Keys of the compare view: Left and Right change the candidate, Up swaps, Down keeps the
/// candidate, Enter opens the active photo in Develop, Esc goes back to the grid.
pub fn compare_keys(ui: &egui::Ui, active: Option<PhotoId>) -> Option<CompareAction> {
    if ui.ctx().egui_wants_keyboard_input() {
        return None;
    }
    ui.input_mut(|i| {
        use egui::{Key, Modifiers};
        let mut key = |k| i.consume_key(Modifiers::NONE, k);
        if key(Key::Escape) {
            Some(CompareAction::Library(LibraryAction::Grid))
        } else if key(Key::Enter) {
            active.map(|id| CompareAction::Library(LibraryAction::Open(id)))
        } else if key(Key::ArrowLeft) {
            Some(CompareAction::Step(-1))
        } else if key(Key::ArrowRight) {
            Some(CompareAction::Step(1))
        } else if key(Key::ArrowUp) {
            Some(CompareAction::Swap)
        } else if key(Key::ArrowDown) {
            Some(CompareAction::Promote)
        } else {
            None
        }
    })
}

/// One pane: its title and the photo's marks above the render, outlined when it is the active
/// photo (the one marks apply to). Returns true when it was clicked.
pub fn compare_pane(
    ui: &mut egui::Ui,
    title: &str,
    photo: Option<&CatalogPhoto>,
    image: PaneImage<'_>,
    active: bool,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).strong());
        if let Some(p) = photo {
            ui.label(p.display_name());
            ui.label(egui::RichText::new(stars(p.rating)).color(egui::Color32::from_rgb(240, 200, 80)));
            if let Some(color) = label_color(p.label) {
                ui.colored_label(color, p.label.name());
            }
        }
    });
    let size = ui.available_size();
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let name = format!("{title} photo");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &name));
    let painter = ui.painter_at(rect);
    let note = match (photo, image) {
        (None, _) => "No photo",
        (Some(_), PaneImage::Pending) => "Rendering...",
        (Some(_), PaneImage::Failed) => "This photo cannot be shown. Its original may be missing.",
        (Some(_), PaneImage::Ready(tex)) => {
            let [w, h] = tex.resolution().map(|v| v.max(1) as f32);
            let scale = (rect.width() / w).min(rect.height() / h);
            let r = egui::Rect::from_center_size(rect.center(), egui::vec2(w * scale, h * scale));
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(tex.id(), r, uv, egui::Color32::WHITE);
            ""
        }
    };
    if !note.is_empty() {
        // A label rather than painted text, so screen readers (and tests) find it.
        let text = egui::RichText::new(note).weak();
        ui.put(rect, egui::Label::new(text).selectable(false));
    }
    if active {
        painter.rect_stroke(
            rect.shrink(1.0),
            0.0,
            egui::Stroke::new(2.0, ui.visuals().selection.stroke.color),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}
