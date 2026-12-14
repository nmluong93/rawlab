//! The Export JPEG settings window, laid out like Lightroom's export dialog.

use rawlab_core::export::{JpegSettings, MEGAPIXELS_RANGE, PERCENTAGE_RANGE, Resize};

use crate::state::{ResizeKind, can_start_export, export_summary, set_resize};

/// Draw the export settings window while `open` is true. `full` is the photo's full size and
/// `busy` whether an export is still running. Returns true when the user pressed Export;
/// Cancel or the close button sets `open` to false.
pub fn export_dialog(
    ctx: &egui::Context,
    s: &mut JpegSettings,
    full: (u32, u32),
    busy: bool,
    open: &mut bool,
) -> bool {
    let mut window_open = *open;
    let mut go = false;
    let mut cancel = false;
    egui::Window::new("Export JPEG")
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.heading("File Settings");
            ui.horizontal(|ui| {
                // Widgets are tied to their labels so screen readers and UI tests find them.
                let label = ui.label("Quality:");
                ui.add(egui::Slider::new(&mut s.quality, 0..=100))
                    .labelled_by(label.id);
            });
            ui.horizontal(|ui| {
                let mut limit = s.limit_kb.is_some();
                let label = ui.checkbox(&mut limit, "Limit File Size To:");
                let mut kb = s.limit_kb.unwrap_or(100);
                ui.add_enabled(
                    limit,
                    egui::DragValue::new(&mut kb).range(1..=100_000).suffix(" K"),
                )
                .labelled_by(label.id);
                s.limit_kb = limit.then_some(kb);
            });

            ui.separator();
            ui.heading("Image Sizing");
            ui.horizontal(|ui| {
                let mut on = s.resize != Resize::None;
                let label = ui.checkbox(&mut on, "Resize to Fit:");
                let mut kind = ResizeKind::of(s.resize).unwrap_or(ResizeKind::LongEdge);
                ui.add_enabled_ui(on, |ui| {
                    egui::ComboBox::from_id_salt("resize kind")
                        .selected_text(kind.label())
                        .show_ui(ui, |ui| {
                            for k in ResizeKind::ALL {
                                ui.selectable_value(&mut kind, k, k.label());
                            }
                        })
                        .response
                        .labelled_by(label.id);
                });
                s.resize = set_resize(s.resize, on.then_some(kind));
            });
            ui.horizontal(|ui| {
                match &mut s.resize {
                    Resize::None => {}
                    Resize::WidthHeight { width, height } => {
                        ui.label("W:");
                        ui.add(px_value(width));
                        ui.label("H:");
                        ui.add(px_value(height));
                    }
                    Resize::Dimensions { long, short } => {
                        ui.add(px_value(long));
                        ui.label("x");
                        ui.add(px_value(short));
                    }
                    Resize::LongEdge(n) | Resize::ShortEdge(n) => {
                        ui.add(px_value(n));
                    }
                    Resize::Megapixels(mp) => {
                        ui.add(
                            egui::DragValue::new(mp)
                                .range(MEGAPIXELS_RANGE)
                                .speed(0.1)
                                .suffix(" MP"),
                        );
                    }
                    Resize::Percentage(p) => {
                        ui.add(egui::DragValue::new(p).range(PERCENTAGE_RANGE).suffix(" %"));
                    }
                }
                if s.resize != Resize::None {
                    ui.checkbox(&mut s.dont_enlarge, "Don't Enlarge");
                }
            });
            ui.horizontal(|ui| {
                ui.label("Resolution:");
                ui.add(
                    egui::DragValue::new(&mut s.ppi)
                        .range(1..=2400)
                        .suffix(" pixels per inch"),
                );
            });

            ui.separator();
            ui.label(export_summary(s, full));
            ui.horizontal(|ui| {
                let ready = can_start_export(true, busy);
                let export = ui
                    .add_enabled(ready, egui::Button::new("Export..."))
                    .on_disabled_hover_text("Wait for the current export to finish");
                if export.clicked() {
                    go = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
    // Pressing Export does not close the window yet: it closes once the export starts.
    *open = window_open && !cancel;
    go
}

fn px_value(v: &mut u32) -> egui::DragValue<'_> {
    egui::DragValue::new(v).range(1..=65_535).suffix(" px")
}
