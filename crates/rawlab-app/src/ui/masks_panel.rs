//! The Masks section of the Develop panel: add gradients and brushes, pick a mask, and set
//! what it changes. Drawing and painting on the photo is in `app/masks.rs`.

use rawlab_core::recipe::{AiTarget, MaskShape, mask_limits};

use rawlab_core::recipe::MaskRefine;

use crate::state::{
    EditorState, MaskMode, MaskParam, MaskTool, RangeKind, RefineParam, can_add_mask, new_mask,
};

/// One labelled slider; returns the new value and whether it starts an edit.
fn value_row(
    ui: &mut egui::Ui,
    label: &str,
    v: f32,
    range: (f32, f32),
    decimals: usize,
    reset: f32,
) -> Option<(f32, bool)> {
    let mut out = None;
    ui.horizontal(|ui| {
        super::slider_row::fit_slider(ui);
        let l = ui
            .add_sized(
                [crate::state::SLIDER_LABEL_WIDTH, 18.0],
                egui::Label::new(label).sense(egui::Sense::click()),
            )
            .on_hover_text("Double-click to reset");
        let mut x = v;
        let r = ui
            .add(egui::Slider::new(&mut x, range.0..=range.1).fixed_decimals(decimals))
            .labelled_by(l.id);
        if r.changed() {
            out = Some((x, r.drag_started() || !r.dragged()));
        }
        if l.double_clicked() || r.double_clicked() {
            out = Some((reset, true));
        }
    });
    out
}

/// Draw the section.
pub fn masks_section(ui: &mut egui::Ui, st: &mut EditorState, tool: &mut MaskTool) {
    egui::CollapsingHeader::new("Masks")
        .default_open(false)
        .show(ui, |ui| {
            ui.checkbox(&mut tool.active, "Edit masks on the photo (M)");
            let masks = st.recipe().masks.clone();
            tool.fit(masks.len());
            let can_add = can_add_mask(&masks);
            ui.horizontal(|ui| {
                for (mode, text, tip) in [
                    (
                        MaskMode::NewLinear,
                        "+ Linear",
                        "Drag on the photo: full effect where you start",
                    ),
                    (MaskMode::NewRadial, "+ Radial", "Drag from the centre outwards"),
                ] {
                    if ui
                        .add_enabled(can_add, egui::Button::selectable(tool.mode == mode, text))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        tool.active = true;
                        tool.mode = mode;
                    }
                }
                if ui
                    .add_enabled(can_add, egui::Button::new("+ Brush"))
                    .on_hover_text("Paint where the mask applies")
                    .clicked()
                {
                    let mut next = masks.clone();
                    next.push(new_mask(MaskShape::Brush { dabs: Vec::new() }, &masks));
                    st.set_masks(next, true);
                    tool.selected = Some(masks.len());
                    tool.mode = MaskMode::Paint;
                    tool.active = true;
                }
            });
            ui.horizontal(|ui| {
                for target in AiTarget::ALL {
                    let tip = match target {
                        AiTarget::Subject => "Let the AI add-on find the main subject",
                        AiTarget::Sky => "Let the AI add-on find the sky",
                    };
                    let free = can_add && tool.ai_running.is_none();
                    if ui
                        .add_enabled(free, egui::Button::new(format!("+ {}", target.label())))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        tool.ai_request = Some(target);
                        // The app starts it at the top of the next frame.
                        ui.ctx().request_repaint();
                    }
                }
                if let Some(t) = tool.ai_running {
                    ui.spinner();
                    ui.weak(format!("Finding the {}...", t.label().to_lowercase()));
                }
            });
            if !can_add {
                ui.weak("Eight masks is the most a photo can have.");
            }
            let hint = match tool.mode {
                MaskMode::NewLinear => "Drag on the photo to draw the gradient.",
                MaskMode::NewRadial => "Drag on the photo from the centre outwards.",
                MaskMode::Paint => "Paint on the photo. Tick Erase to take paint away.",
                MaskMode::Edit => "Drag a handle on the photo to move it.",
            };
            if tool.active {
                ui.small(hint);
            }

            let mut delete = None;
            for (i, m) in masks.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.selectable_label(tool.selected == Some(i), &m.name).clicked() {
                        tool.selected = Some(i);
                        tool.mode = match m.shape {
                            MaskShape::Brush { .. } => MaskMode::Paint,
                            _ => MaskMode::Edit,
                        };
                    }
                    if ui.small_button("🗑").on_hover_text("Delete this mask").clicked() {
                        delete = Some(i);
                    }
                });
            }
            if let Some(i) = delete {
                let mut next = masks.clone();
                next.remove(i);
                st.set_masks(next, true);
                tool.fit(masks.len() - 1);
                return;
            }

            let Some(i) = tool.selected else { return };
            let Some(mask) = masks.get(i) else { return };
            ui.separator();
            ui.label(egui::RichText::new(&mask.name).strong());
            for p in MaskParam::ALL {
                if let Some((v, begin)) =
                    value_row(ui, p.label(), p.get(&mask.amounts), p.range(), p.decimals(), 0.0)
                {
                    st.set_mask_amount(i, p, v, begin);
                }
            }
            refine_rows(ui, st, i, &mask.refine);
            match &mask.shape {
                MaskShape::Radial {
                    centre,
                    radius,
                    angle,
                    feather,
                    invert,
                } => {
                    let set = |st: &mut EditorState, shape: MaskShape, begin: bool| {
                        let mut next = masks.clone();
                        next[i].shape = shape;
                        st.set_masks(next, begin);
                    };
                    let radial = |angle: f32, feather: f32, invert: bool| MaskShape::Radial {
                        centre: *centre,
                        radius: *radius,
                        angle,
                        feather,
                        invert,
                    };
                    if let Some((f, begin)) = value_row(ui, "Feather", feather * 100.0, (0.0, 100.0), 0, 50.0)
                    {
                        set(st, radial(*angle, f / 100.0, *invert), begin);
                    }
                    if let Some((a, begin)) = value_row(ui, "Angle", *angle, (-180.0, 180.0), 0, 0.0) {
                        set(st, radial(a, *feather, *invert), begin);
                    }
                    let mut inv = *invert;
                    if ui.checkbox(&mut inv, "Invert (apply outside)").changed() {
                        set(st, radial(*angle, *feather, inv), true);
                    }
                }
                MaskShape::Brush { .. } => {
                    let b = &mut tool.brush;
                    ui.horizontal(|ui| {
                        ui.label("Brush size");
                        ui.add(
                            egui::Slider::new(&mut b.size, mask_limits::RADIUS.0..=0.3)
                                .logarithmic(true)
                                .fixed_decimals(3),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Feather");
                        ui.add(egui::Slider::new(&mut b.feather, 0.0..=1.0).fixed_decimals(2));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Flow");
                        ui.add(egui::Slider::new(&mut b.flow, 0.05..=1.0).fixed_decimals(2));
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut b.erase, "Erase");
                        if ui
                            .add(egui::Button::selectable(tool.mode == MaskMode::Paint, "Paint"))
                            .clicked()
                        {
                            tool.mode = MaskMode::Paint;
                            tool.active = true;
                        }
                    });
                }
                MaskShape::Ai {
                    target,
                    coverage,
                    invert,
                } => {
                    ui.weak("Found by the AI add-on. It stays with the photo.");
                    let mut inv = *invert;
                    if ui.checkbox(&mut inv, "Invert (everything else)").changed() {
                        let mut next = masks.clone();
                        next[i].shape = MaskShape::Ai {
                            target: *target,
                            coverage: coverage.clone(),
                            invert: inv,
                        };
                        st.set_masks(next, true);
                    }
                }
                MaskShape::Linear { .. } => {}
            }
            ui.checkbox(&mut tool.show_all, "Show every mask's outline");
        });
}

/// The mask's Amount, its Range picker and the range's sliders.
fn refine_rows(ui: &mut egui::Ui, st: &mut EditorState, i: usize, refine: &MaskRefine) {
    let label = |k: RangeKind| match k {
        RangeKind::None => "Whole mask",
        RangeKind::Luminance => "Luminance range",
        RangeKind::Color => "Color range",
    };
    ui.horizontal(|ui| {
        ui.label("Range")
            .on_hover_text("Narrow the mask to some tones or colors");
        let current = RangeKind::of(&refine.range);
        for k in RangeKind::ALL {
            if ui
                .add(egui::Button::selectable(current == k, label(k)))
                .on_hover_text(k.label())
                .clicked()
                && current != k
            {
                let next = MaskRefine {
                    range: k.range_from(&refine.range),
                    ..*refine
                };
                st.set_mask_refine(i, next, true);
            }
        }
    });
    for p in RefineParam::for_range(&refine.range) {
        let Some(v) = p.get(refine) else { continue };
        if let Some((v, begin)) = value_row(ui, p.label(), v, p.range(), 0, p.default_value()) {
            st.set_mask_refine(i, p.set(refine, v), begin);
        }
    }
}
