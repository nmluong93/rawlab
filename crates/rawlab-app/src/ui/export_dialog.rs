//! The Export window, laid out like Lightroom's export dialog: presets, location, file
//! naming, file settings, image sizing, output sharpening and metadata.

use rawlab_core::export::{
    BitDepth, FileFormat, FileSettings, MEGAPIXELS_RANGE, MetadataInclude, OutputSharpening, OutputSpace,
    PERCENTAGE_RANGE, Resize, SharpenAmount, SharpenFor,
};
use rawlab_core::naming::{TEMPLATES, TOKENS};
use rawlab_core::presets::{ExportFolder, ExportOptions, ExportPreset};

use crate::state::{ResizeKind, batch_summary, can_start_export, export_summary, set_resize};

/// What the dialog shows about the export it would start.
pub struct ExportDialogInfo {
    /// How many photos are exported.
    pub count: usize,
    /// The full size of the one photo exported, when it is known.
    pub full: Option<(u32, u32)>,
    /// The naming example line.
    pub example: String,
    /// Another export is still running.
    pub busy: bool,
}

/// What the user asked for in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportDialogAction {
    Export,
    ChooseFolder,
    /// Save the options as a preset under the typed name.
    SavePreset,
    DeletePreset(usize),
}

/// Draw the export window while `open` is true. Choosing a preset copies its options in.
/// Cancel or the close button sets `open` to false.
pub fn export_dialog(
    ctx: &egui::Context,
    options: &mut ExportOptions,
    info: &ExportDialogInfo,
    presets: &[ExportPreset],
    preset_name: &mut String,
    open: &mut bool,
) -> Option<ExportDialogAction> {
    let mut window_open = *open;
    let mut action = None;
    let mut cancel = false;
    let title = if info.count > 1 {
        format!("Export {} photos", info.count)
    } else {
        "Export".to_string()
    };
    egui::Window::new(title)
        .id(egui::Id::unique("export-dialog"))
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Preset:");
                let _ = egui::ComboBox::from_id_salt("export preset")
                    .selected_text(
                        presets
                            .iter()
                            .find(|p| p.options == *options)
                            .map_or("Custom", |p| p.name.as_str()),
                    )
                    .show_ui(ui, |ui| {
                        for (i, p) in presets.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if ui.selectable_label(p.options == *options, &p.name).clicked() {
                                    *options = p.options.clone();
                                }
                                if ui.small_button("🗑").on_hover_text("Delete this preset").clicked() {
                                    action = Some(ExportDialogAction::DeletePreset(i));
                                }
                            });
                        }
                        if presets.is_empty() {
                            ui.weak("No export presets yet");
                        }
                    })
                    .response
                    .accessible_name("Preset");
                ui.add(
                    egui::TextEdit::singleline(preset_name)
                        .hint_text("New preset name")
                        .desired_width(120.0),
                );
                if ui
                    .add_enabled(!preset_name.trim().is_empty(), egui::Button::new("Save"))
                    .on_hover_text("Save these settings as an export preset")
                    .clicked()
                {
                    action = Some(ExportDialogAction::SavePreset);
                }
            });

            ui.separator();
            ui.heading("Export Location");
            let mut same = options.folder == ExportFolder::SameAsOriginal;
            ui.horizontal(|ui| {
                ui.radio_value(&mut same, true, "Same folder as the original");
                ui.radio_value(&mut same, false, "Folder:");
                if let ExportFolder::Folder(dir) = &options.folder {
                    let text = if dir.as_os_str().is_empty() {
                        "(choose)".to_string()
                    } else {
                        dir.display().to_string()
                    };
                    ui.label(egui::RichText::new(text).monospace());
                }
                if !same && ui.button("Choose...").clicked() {
                    action = Some(ExportDialogAction::ChooseFolder);
                }
            });
            match (&options.folder, same) {
                (ExportFolder::Folder(_), true) => options.folder = ExportFolder::SameAsOriginal,
                (ExportFolder::SameAsOriginal, false) => {
                    options.folder = ExportFolder::Folder(Default::default())
                }
                _ => {}
            }
            ui.label(
                egui::RichText::new("Existing files are never replaced: a number is added.")
                    .small()
                    .weak(),
            );

            ui.separator();
            ui.heading("File Naming");
            ui.horizontal(|ui| {
                ui.label("Template:");
                let _ = ui
                    .add(egui::TextEdit::singleline(&mut options.template).desired_width(180.0))
                    .accessible_name("File name template");
                let _ = egui::ComboBox::from_id_salt("naming templates")
                    .selected_text("Presets")
                    .show_ui(ui, |ui| {
                        for (t, label) in TEMPLATES {
                            if ui.selectable_label(options.template == *t, *label).clicked() {
                                options.template = t.to_string();
                            }
                        }
                    })
                    .response
                    .accessible_name("Naming templates");
            });
            ui.label(egui::RichText::new(format!("Tokens: {TOKENS}")).small().weak());
            ui.label(&info.example);

            ui.separator();
            file_settings(ui, &mut options.settings);
            let s = &mut options.settings;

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

            output_sharpening(ui, &mut options.settings.sharpening);
            metadata_section(ui, &mut options.metadata);

            ui.separator();
            let s = &options.settings;
            ui.label(match info.full {
                Some(full) if info.count == 1 => export_summary(s, full),
                _ => batch_summary(s, info.count),
            });
            ui.horizontal(|ui| {
                let ready = can_start_export(info.count > 0, info.busy);
                let export = ui
                    .add_enabled(ready, egui::Button::new("Export"))
                    .on_disabled_hover_text("Wait for the current export to finish");
                if export.clicked() {
                    action = Some(ExportDialogAction::Export);
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
    // Pressing Export does not close the window yet: it closes once the export starts.
    *open = window_open && !cancel;
    action
}

/// The File Settings section: format, bit depth (TIFF) or quality and size limit (JPEG), and
/// the color space.
fn file_settings(ui: &mut egui::Ui, s: &mut FileSettings) {
    ui.heading("File Settings");
    // Widgets are tied to their labels so screen readers and UI tests find them.
    ui.horizontal(|ui| {
        let label = ui.label("Image Format:");
        egui::ComboBox::from_id_salt("image format")
            .selected_text(s.format.label())
            .show_ui(ui, |ui| {
                for format in FileFormat::ALL {
                    ui.selectable_value(&mut s.format, format, format.label());
                }
            })
            .response
            .labelled_by(label.id);
    });
    match s.format {
        FileFormat::Jpeg => {
            ui.horizontal(|ui| {
                let label = ui.label("Quality:");
                ui.add(egui::Slider::new(&mut s.quality, 0..=100))
                    .labelled_by(label.id);
            });
        }
        FileFormat::Tiff => {
            ui.horizontal(|ui| {
                let label = ui.label("Bit Depth:");
                egui::ComboBox::from_id_salt("bit depth")
                    .selected_text(s.bit_depth.label())
                    .show_ui(ui, |ui| {
                        for depth in BitDepth::ALL {
                            ui.selectable_value(&mut s.bit_depth, depth, depth.label());
                        }
                    })
                    .response
                    .labelled_by(label.id);
            });
        }
    }
    ui.horizontal(|ui| {
        let label = ui.label("Color Space:");
        egui::ComboBox::from_id_salt("color space")
            .selected_text(s.color_space.label())
            .show_ui(ui, |ui| {
                for space in OutputSpace::ALL {
                    ui.selectable_value(&mut s.color_space, space, space.label());
                }
            })
            .response
            .labelled_by(label.id);
    });
    if s.format == FileFormat::Jpeg {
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
    }
}

/// The Output Sharpening section: whether to sharpen, for screen or which paper, and how much.
fn output_sharpening(ui: &mut egui::Ui, s: &mut OutputSharpening) {
    ui.separator();
    ui.heading("Output Sharpening");
    ui.horizontal(|ui| {
        let label = ui.checkbox(&mut s.on, "Sharpen For:");
        ui.add_enabled_ui(s.on, |ui| {
            egui::ComboBox::from_id_salt("sharpen for")
                .selected_text(s.target.label())
                .show_ui(ui, |ui| {
                    for target in SharpenFor::ALL {
                        ui.selectable_value(&mut s.target, target, target.label());
                    }
                })
                .response
                .labelled_by(label.id);
            let amount = ui.label("Amount:");
            egui::ComboBox::from_id_salt("sharpen amount")
                .selected_text(s.amount.label())
                .show_ui(ui, |ui| {
                    for level in SharpenAmount::ALL {
                        ui.selectable_value(&mut s.amount, level, level.label());
                    }
                })
                .response
                .labelled_by(amount.id);
        });
    });
}

/// The Metadata section: what the file keeps, and the creator and copyright it carries.
fn metadata_section(ui: &mut egui::Ui, m: &mut rawlab_core::export::MetadataOptions) {
    ui.separator();
    ui.heading("Metadata");
    ui.horizontal(|ui| {
        let label = ui.label("Include:");
        egui::ComboBox::from_id_salt("metadata include")
            .selected_text(m.include.label())
            .show_ui(ui, |ui| {
                for choice in MetadataInclude::ALL {
                    ui.selectable_value(&mut m.include, choice, choice.label());
                }
            })
            .response
            .labelled_by(label.id);
    });
    egui::Grid::new("metadata text").show(ui, |ui| {
        let label = ui.label("Creator:");
        ui.add(
            egui::TextEdit::singleline(&mut m.creator)
                .hint_text("From the camera")
                .desired_width(220.0),
        )
        .labelled_by(label.id);
        ui.end_row();
        let label = ui.label("Copyright:");
        ui.add(
            egui::TextEdit::singleline(&mut m.copyright)
                .hint_text("From the camera")
                .desired_width(220.0),
        )
        .labelled_by(label.id);
        ui.end_row();
    });
    ui.label(
        egui::RichText::new("Location data is never written. Files carry their color space's profile.")
            .small()
            .weak(),
    );
}

fn px_value(v: &mut u32) -> egui::DragValue<'_> {
    egui::DragValue::new(v).range(1..=65_535).suffix(" px")
}
