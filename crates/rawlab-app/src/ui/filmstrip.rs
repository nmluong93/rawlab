//! The filmstrip under the Develop photo: every catalog photo as a small thumbnail; a click
//! opens it.

use rawlab_core::PhotoId;

use crate::state::{LibraryState, ThumbCache};

const STRIP_THUMB: f32 = 72.0;

/// What the filmstrip asks for: a photo to open, and the thumbnails on screen not loaded yet.
#[derive(Default)]
pub struct FilmstripOutput {
    pub open: Option<PhotoId>,
    pub want_thumbs: Vec<PhotoId>,
}

pub fn filmstrip(
    ui: &mut egui::Ui,
    library: &LibraryState,
    thumbs: &mut ThumbCache<egui::TextureHandle>,
    current: Option<PhotoId>,
) -> FilmstripOutput {
    let mut out = FilmstripOutput::default();
    egui::ScrollArea::horizontal()
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for photo in library.photos() {
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(STRIP_THUMB + 8.0, STRIP_THUMB + 8.0),
                        egui::Sense::click(),
                    );
                    // Named by its file, for screen readers and UI tests.
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, &photo.file_name)
                    });
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let painter = ui.painter_at(rect);
                    let frame = rect.shrink(2.0);
                    let fill = if current == Some(photo.id) {
                        ui.visuals().selection.bg_fill
                    } else if response.hovered() {
                        ui.visuals().widgets.hovered.bg_fill
                    } else {
                        ui.visuals().faint_bg_color
                    };
                    painter.rect_filled(frame, 3.0, fill);
                    match photo.has_thumbnail.then(|| thumbs.get(photo.id)).flatten() {
                        Some(tex) => {
                            let [w, h] = tex.resolution().map(|v| v.max(1) as f32);
                            let k = (STRIP_THUMB / w).min(STRIP_THUMB / h);
                            let r = egui::Rect::from_center_size(frame.center(), egui::vec2(w * k, h * k));
                            painter.image(
                                tex.id(),
                                r,
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                        }
                        None if photo.has_thumbnail => out.want_thumbs.push(photo.id),
                        None => {}
                    }
                    if response.on_hover_text(photo.display_name()).clicked() && current != Some(photo.id) {
                        out.open = Some(photo.id);
                    }
                }
            });
        });
    out
}
