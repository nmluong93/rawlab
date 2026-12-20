//! The Masks tool on the photo: drawing gradients, moving their handles, painting brush
//! masks, and the outlines that show where masks are. The decisions are in
//! `crate::state::mask_edit`; this file maps the pointer and draws.

use rawlab_core::develop::geometry::{Affine, apply, crop_to_display, invert};
use rawlab_core::recipe::{Mask, MaskShape};

use super::RawlabApp;
use crate::state::{
    BrushSettings, EditorState, MaskDrag, MaskHandle, MaskMode, ViewLayout, hit_mask_handle,
    linear_from_drag, mask_handles, move_handle, new_mask, picture_point, radial_from_drag, stroke_dabs,
    stroke_end, view_point,
};

/// How near (in screen points) the pointer must be to grab a handle.
const GRAB_POINTS: f32 = 10.0;

/// Screen points and upright-photo points of the photo view (shared with the Spot Removal
/// tool).
pub(super) struct Mapping {
    rect: egui::Rect,
    layout: ViewLayout,
    to_display: Affine,
    from_display: Affine,
}

impl Mapping {
    /// The mapping for a photo of `display` pixels with `crop`, shown in `rect`; `None` when
    /// the crop cannot be inverted.
    pub(super) fn new(
        crop: &rawlab_core::Crop,
        display: (u32, u32),
        rect: egui::Rect,
        layout: &ViewLayout,
    ) -> Option<Self> {
        let to_display = crop_to_display(crop, display);
        let from_display = invert(&to_display)?;
        Some(Self {
            rect,
            layout: *layout,
            to_display,
            from_display,
        })
    }

    pub(super) fn to_photo(&self, pos: egui::Pos2) -> [f32; 2] {
        let rel = (pos - self.rect.min) / self.rect.size();
        let pp = picture_point(&self.layout, (rel.x, rel.y));
        apply(&self.to_display, pp.0, pp.1)
    }

    pub(super) fn to_screen(&self, d: [f32; 2]) -> egui::Pos2 {
        let pp = apply(&self.from_display, d[0], d[1]);
        let rel = view_point(&self.layout, (pp[0], pp[1]));
        self.rect.min + egui::vec2(rel.0, rel.1) * self.rect.size()
    }

    /// Screen points per photo height.
    pub(super) fn scale(&self) -> f32 {
        let a = self.to_screen([0.5, 0.5]);
        let b = self.to_screen([0.5, 0.6]);
        (b - a).length() / 0.1
    }
}

impl RawlabApp {
    /// Handle the pointer on the photo while the Masks tool is open, and draw the outlines.
    pub(super) fn mask_overlay(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        rect: egui::Rect,
        layout: &ViewLayout,
    ) {
        let Some(photo) = &mut self.photo else { return };
        let display = photo.frame.display_size();
        let aspect = display.0.max(1) as f32 / display.1.max(1) as f32;
        let Some(map) = Mapping::new(&photo.state.recipe().crop, display, rect, layout) else {
            return;
        };
        let scale = map.scale().max(1e-3);
        let tool = &mut self.panel.masks;
        let st = &mut photo.state;
        let masks = st.recipe().masks.clone();

        if response.hovered() {
            let icon = match tool.mode {
                MaskMode::Edit => egui::CursorIcon::Default,
                _ => egui::CursorIcon::Crosshair,
            };
            response.ctx.set_cursor_icon(icon);
        }

        let selected_brush = tool
            .selected
            .filter(|&i| matches!(masks.get(i).map(|m| &m.shape), Some(MaskShape::Brush { .. })));
        if response.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let p = map.to_photo(origin);
            tool.drag = match tool.mode {
                MaskMode::NewLinear | MaskMode::NewRadial => Some(MaskDrag::Create { start: p }),
                MaskMode::Paint => selected_brush.map(|i| {
                    paint(st, &masks, i, None, p, &tool.brush, aspect, true);
                    MaskDrag::Paint { last: p }
                }),
                MaskMode::Edit => {
                    grab(&masks, tool.selected, p, aspect, GRAB_POINTS / scale).map(|(i, handle)| {
                        tool.selected = Some(i);
                        MaskDrag::Move { handle, last: p }
                    })
                }
            };
        }
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let p = map.to_photo(pos);
            match tool.drag {
                Some(MaskDrag::Move { handle, last }) => {
                    if let Some(i) = tool.selected.filter(|&i| i < masks.len()) {
                        let mut next = masks.clone();
                        next[i].shape = move_handle(&next[i].shape, handle, [p[0] - last[0], p[1] - last[1]]);
                        st.set_masks(next, false);
                    }
                    tool.drag = Some(MaskDrag::Move { handle, last: p });
                }
                Some(MaskDrag::Paint { last }) => {
                    if let Some(i) = selected_brush {
                        let end = paint(st, &masks, i, Some(last), p, &tool.brush, aspect, false);
                        tool.drag = Some(MaskDrag::Paint { last: end });
                    }
                }
                Some(MaskDrag::Create { start }) => {
                    let shape = drawn(tool.mode, start, p, aspect);
                    draw_shape(ui.painter(), &map, &shape, aspect, true);
                }
                None => {}
            }
        }
        if response.drag_stopped() {
            if let (Some(MaskDrag::Create { start }), Some(pos)) =
                (tool.drag, response.interact_pointer_pos())
            {
                let shape = drawn(tool.mode, start, map.to_photo(pos), aspect);
                let mut next = masks.clone();
                next.push(new_mask(shape, &masks));
                st.set_masks(next, true);
                tool.selected = Some(masks.len());
                tool.mode = MaskMode::Edit;
            }
            tool.drag = None;
        }
        // A click without a drag paints one dab, or makes a small radial gradient.
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let p = map.to_photo(pos);
            match (tool.mode, selected_brush) {
                (MaskMode::Paint, Some(i)) => {
                    paint(st, &masks, i, None, p, &tool.brush, aspect, true);
                }
                (MaskMode::NewRadial, _) => {
                    let mut next = masks.clone();
                    next.push(new_mask(
                        radial_from_drag(p, [p[0] + 0.1 / aspect, p[1] + 0.1], aspect),
                        &masks,
                    ));
                    st.set_masks(next, true);
                    tool.selected = Some(masks.len());
                    tool.mode = MaskMode::Edit;
                }
                _ => {}
            }
        }

        // Outlines: the selected mask, or every mask when asked.
        let painter = ui.painter_at(rect);
        let masks = &photo.state.recipe().masks;
        for (i, m) in masks.iter().enumerate() {
            let selected = tool.selected == Some(i);
            if selected || tool.show_all {
                draw_shape(&painter, &map, &m.shape, aspect, selected);
            }
        }
        if tool.mode == MaskMode::Paint
            && let Some(pos) = response.hover_pos()
        {
            let colour = if tool.brush.erase {
                egui::Color32::LIGHT_RED
            } else {
                egui::Color32::WHITE
            };
            let r = tool.brush.size * scale;
            painter.circle_stroke(pos, r, egui::Stroke::new(1.5, colour));
            painter.circle_stroke(
                pos,
                r * (1.0 - tool.brush.feather),
                egui::Stroke::new(1.0, colour),
            );
        }
    }
}

/// The shape a drag from `start` to `end` draws in a "new mask" mode.
fn drawn(mode: MaskMode, start: [f32; 2], end: [f32; 2], aspect: f32) -> MaskShape {
    match mode {
        MaskMode::NewRadial => radial_from_drag(start, end, aspect),
        _ => linear_from_drag(start, end),
    }
}

/// The mask and handle under `p`: the selected mask's handles first, then any mask's.
fn grab(
    masks: &[Mask],
    selected: Option<usize>,
    p: [f32; 2],
    aspect: f32,
    tolerance: f32,
) -> Option<(usize, MaskHandle)> {
    let order = selected.into_iter().chain(0..masks.len());
    order
        .filter_map(|i| Some((i, hit_mask_handle(&masks.get(i)?.shape, p, aspect, tolerance)?)))
        .next()
}

/// Add the dabs from `from` to `to` to brush mask `i`; returns where the stroke now ends.
#[allow(clippy::too_many_arguments)]
fn paint(
    st: &mut EditorState,
    masks: &[Mask],
    i: usize,
    from: Option<[f32; 2]>,
    to: [f32; 2],
    brush: &BrushSettings,
    aspect: f32,
    begin: bool,
) -> [f32; 2] {
    let dabs = stroke_dabs(from, to, brush, aspect);
    if !dabs.is_empty() {
        let mut next = masks.to_vec();
        if let MaskShape::Brush { dabs: existing } = &mut next[i].shape {
            existing.extend_from_slice(&dabs);
        }
        st.set_masks(next, begin);
    }
    stroke_end(from.unwrap_or(to), &dabs)
}

/// Draw a mask's outline: the gradient lines, the ellipse, or the painted dabs' centres.
fn draw_shape(painter: &egui::Painter, map: &Mapping, shape: &MaskShape, aspect: f32, selected: bool) {
    let colour = if selected {
        egui::Color32::WHITE
    } else {
        egui::Color32::from_white_alpha(120)
    };
    let stroke = egui::Stroke::new(if selected { 1.5 } else { 1.0 }, colour);
    match shape {
        MaskShape::Linear { start, end } => {
            // Lines across the gradient at its start, middle and end.
            let d = [(end[0] - start[0]) * aspect, end[1] - start[1]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
            let n = [-d[1] / len * 0.4 / aspect, d[0] / len * 0.4];
            for t in [0.0, 0.5, 1.0] {
                let c = [
                    start[0] + (end[0] - start[0]) * t,
                    start[1] + (end[1] - start[1]) * t,
                ];
                let a = map.to_screen([c[0] - n[0], c[1] - n[1]]);
                let b = map.to_screen([c[0] + n[0], c[1] + n[1]]);
                painter.line_segment([a, b], stroke);
            }
        }
        MaskShape::Radial {
            centre,
            radius,
            angle,
            feather,
            ..
        } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let ring = |k: f32| -> Vec<egui::Pos2> {
                (0..=64)
                    .map(|j| {
                        let t = j as f32 / 64.0 * std::f32::consts::TAU;
                        let (x, y) = (radius[0] * k * t.cos(), radius[1] * k * t.sin());
                        let (rx, ry) = (x * cos - y * sin, x * sin + y * cos);
                        map.to_screen([centre[0] + rx / aspect, centre[1] + ry])
                    })
                    .collect()
            };
            painter.add(egui::Shape::line(ring(1.0), stroke));
            if *feather > 0.01 {
                painter.add(egui::Shape::dashed_line(&ring(1.0 - feather), stroke, 4.0, 4.0));
            }
        }
        MaskShape::Brush { dabs } => {
            for d in dabs.iter().step_by(4) {
                painter.circle_filled(map.to_screen(d.at), 1.5, colour);
            }
        }
        // An AI mask has no outline to draw; its effect shows on the photo.
        MaskShape::Ai { .. } => {}
    }
    if selected {
        for (_, at) in mask_handles(shape) {
            painter.circle(
                map.to_screen(at),
                5.0,
                egui::Color32::from_black_alpha(140),
                stroke,
            );
        }
    }
}
