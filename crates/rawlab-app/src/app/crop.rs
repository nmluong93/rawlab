//! The Crop & Straighten overlay on the photo view: drawing the crop, dragging it, drawing a
//! straighten line, the tool's keys, and Auto straighten in the background.

use rawlab_core::catalog::thumbnail_size;
use rawlab_core::straighten::estimate_angle;
use rawlab_core::{Crop, DevelopParams, EditRecipe};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::{CropDrag, hit_handle, set_angle, thirds};

/// Long side of the render Auto straighten looks at.
const STRAIGHTEN_SIDE: u32 = 768;
/// How close (points) the pointer must be to an edge to grab it.
const GRAB_POINTS: f32 = 10.0;

impl RawlabApp {
    /// R opens or applies the tool, Enter applies, Esc cancels, X swaps the ratio.
    pub(super) fn crop_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let Some(photo) = &mut self.photo else { return };
        let tool = &mut self.panel.crop;
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::R) {
                if tool.active {
                    tool.close();
                } else {
                    tool.open(photo.state.recipe().crop);
                }
            }
            if !tool.active {
                return;
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                tool.close();
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                photo.state.set_crop(tool.original, true);
                tool.close();
            }
            if i.consume_key(Modifiers::NONE, Key::X) {
                tool.portrait = !tool.portrait;
                let display = photo.frame.display_size();
                let a = tool.aspect.ratio(display, tool.portrait);
                let next = crate::state::apply_aspect(&photo.state.recipe().crop, a, display);
                photo.state.set_crop(next, true);
            }
        });
    }

    /// Draw the crop over the straightened canvas shown in `rect` and handle drags on it.
    pub(super) fn crop_overlay(&mut self, ui: &egui::Ui, response: &egui::Response, rect: egui::Rect) {
        let Some(photo) = &mut self.photo else { return };
        let tool = &mut self.panel.crop;
        let display = photo.frame.display_size();
        let aspect = tool.aspect.ratio(display, tool.portrait);
        let to_canvas = |p: egui::Pos2| {
            let r = (p - rect.min) / rect.size();
            (r.x, r.y)
        };
        let to_screen = |x: f32, y: f32| rect.min + egui::vec2(x, y) * rect.size();
        let tolerance = (GRAB_POINTS / rect.width(), GRAB_POINTS / rect.height());

        if response.drag_started()
            && let Some(p) = response.interact_pointer_pos()
        {
            let at = to_canvas(p);
            let crop = photo.state.recipe().crop;
            let line = ui.input(|i| i.modifiers.command);
            let handle = if line {
                None
            } else {
                hit_handle(&crop, at, tolerance)
            };
            if line || handle.is_some() {
                tool.drag = Some(CropDrag {
                    handle,
                    start: crop,
                    origin: at,
                    current: at,
                });
            }
        }
        if let Some(drag) = &mut tool.drag {
            if let Some(p) = response.interact_pointer_pos() {
                drag.current = to_canvas(p);
            }
            if response.drag_stopped() {
                let done = drag.release(aspect, display);
                // A handle drag already made its undo step when it started; a line makes one now.
                let line = drag.handle.is_none();
                tool.drag = None;
                photo.state.set_crop(done, line);
            } else if drag.handle.is_some() {
                let first = response.drag_started();
                photo.state.set_crop(drag.crop(aspect, display), first);
            }
        }
        if response.hovered()
            && let Some(p) = response.hover_pos()
        {
            let icon = match hit_handle(&photo.state.recipe().crop, to_canvas(p), tolerance) {
                Some(crate::state::Handle::Body) => egui::CursorIcon::Grab,
                Some(crate::state::Handle::Left | crate::state::Handle::Right) => {
                    egui::CursorIcon::ResizeHorizontal
                }
                Some(crate::state::Handle::Top | crate::state::Handle::Bottom) => {
                    egui::CursorIcon::ResizeVertical
                }
                Some(crate::state::Handle::TopLeft | crate::state::Handle::BottomRight) => {
                    egui::CursorIcon::ResizeNwSe
                }
                Some(_) => egui::CursorIcon::ResizeNeSw,
                None => egui::CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }

        let c = photo.state.recipe().crop;
        let painter = ui.painter_at(rect);
        let inner = egui::Rect::from_min_max(to_screen(c.left, c.top), to_screen(c.right, c.bottom));
        let shade = egui::Color32::from_black_alpha(150);
        for r in [
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, inner.min.y)),
            egui::Rect::from_min_max(egui::pos2(rect.min.x, inner.max.y), rect.max),
            egui::Rect::from_min_max(
                egui::pos2(rect.min.x, inner.min.y),
                egui::pos2(inner.min.x, inner.max.y),
            ),
            egui::Rect::from_min_max(
                egui::pos2(inner.max.x, inner.min.y),
                egui::pos2(rect.max.x, inner.max.y),
            ),
        ] {
            painter.rect_filled(r, 0.0, shade);
        }
        let thin = egui::Stroke::new(1.0, egui::Color32::from_white_alpha(120));
        let (xs, ys) = thirds(&c);
        for x in xs {
            painter.line_segment([to_screen(x, c.top), to_screen(x, c.bottom)], thin);
        }
        for y in ys {
            painter.line_segment([to_screen(c.left, y), to_screen(c.right, y)], thin);
        }
        painter.rect_stroke(
            inner,
            0.0,
            egui::Stroke::new(1.5, egui::Color32::WHITE),
            egui::StrokeKind::Middle,
        );
        for corner in [
            inner.left_top(),
            inner.right_top(),
            inner.left_bottom(),
            inner.right_bottom(),
        ] {
            painter.rect_filled(
                egui::Rect::from_center_size(corner, egui::vec2(8.0, 8.0)),
                1.0,
                egui::Color32::WHITE,
            );
        }
        if let Some(CropDrag {
            handle: None,
            origin,
            current,
            ..
        }) = tool.drag
        {
            painter.line_segment(
                [to_screen(origin.0, origin.1), to_screen(current.0, current.1)],
                egui::Stroke::new(2.0, egui::Color32::YELLOW),
            );
        }
    }

    /// Estimate the straighten angle on a level render of the photo in the background.
    pub(super) fn auto_straighten(&mut self, ctx: &egui::Context) {
        let Some(photo) = &self.photo else { return };
        let level = EditRecipe {
            crop: Crop::default(),
            ..photo.state.recipe().clone()
        };
        let params = DevelopParams::resolve(&photo.frame, &level);
        let size = thumbnail_size(params.output_size, STRAIGHTEN_SIDE);
        let (engine, image, generation) = (self.engine.clone(), photo.image.clone(), photo.generation);
        self.status = "Looking for the horizon...".into();
        self.jobs.spawn(ctx, move || {
            let angle = engine
                .render_rgba(&image, &params, size)
                .ok()
                .and_then(|(w, h, px)| estimate_angle(&px, w, h));
            Job::Straightened(generation, angle)
        });
    }

    pub(super) fn straightened(&mut self, generation: u64, angle: Option<f32>) {
        let Some(photo) = &mut self.photo else { return };
        if photo.generation != generation {
            return;
        }
        let Some(angle) = angle else {
            self.status = "Auto straighten found no clear horizon or verticals.".into();
            return;
        };
        let display = photo.frame.display_size();
        let tool = &self.panel.crop;
        let a = tool.aspect.ratio(display, tool.portrait);
        let next = set_angle(&photo.state.recipe().crop, angle, a, display);
        photo.state.set_crop(next, true);
        self.status = format!("Straightened by {angle:.2}°");
    }
}
