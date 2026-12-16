//! The Develop photo view: renders the preview for the current zoom, Before/After and
//! clipping choices, and turns clicks and drags into zoom and pan.

use std::time::Instant;

use rawlab_core::{DevelopParams, ViewOptions};

use super::RawlabApp;
use crate::state::{
    Module, ViewLayout, ViewState, Zoom, before_recipe, canvas_recipe, fit_inside, picture_point,
};

/// Everything a preview render depends on; the preview is redrawn only when it changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PreviewKey {
    revision: u64,
    layout: ViewLayout,
    before: bool,
    clipping: bool,
    cropping: bool,
}

impl RawlabApp {
    pub(super) fn photo_view(&mut self, ui: &mut egui::Ui) {
        if self.loading_view(ui) {
            return;
        }
        let Some(photo) = &self.photo else {
            ui.centered_and_justified(|ui| ui.label("Open a photo from the Library"));
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let area = ui.available_rect_before_wrap();
        // The Develop tools work only in Develop; the Library loupe shows the photo as edited.
        let tools = self.module == Module::Develop;
        let cropping = tools && self.panel.crop.active;
        let before = tools && self.view.before;
        let params = if cropping {
            DevelopParams::resolve(&photo.frame, &canvas_recipe(photo.state.recipe()))
        } else if before {
            DevelopParams::resolve(&photo.frame, &before_recipe(photo.state.recipe()))
        } else {
            photo.params()
        };
        // The Crop tool always shows the whole straightened photo.
        let view = if cropping {
            ViewState {
                zoom: Zoom::Fit,
                before: false,
                ..self.view
            }
        } else {
            ViewState {
                before,
                clipping: tools && self.view.clipping,
                ..self.view
            }
        };
        let layout = view.layout((area.width(), area.height()), ppp, params.output_size);
        let key = PreviewKey {
            revision: photo.state.revision(),
            layout,
            before: view.before,
            clipping: view.clipping,
            cropping,
        };
        if self.rendered != Some(key) {
            self.render_preview(&params, &layout, view.options(&layout));
            self.rendered = Some(key);
        }
        let Some(id) = self.preview_id else { return };
        let points = egui::vec2(layout.size.0 as f32 / ppp, layout.size.1 as f32 / ppp);
        let rect = egui::Rect::from_center_size(area.center(), points);
        let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
        // Named, so screen readers and UI tests can find the photo.
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Photo preview"));
        ui.painter().image(
            id,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        if cropping {
            self.crop_overlay(ui, &response, rect);
            return;
        }
        if before {
            ui.painter().text(
                rect.left_top() + egui::vec2(8.0, 8.0),
                egui::Align2::LEFT_TOP,
                "Before",
                egui::FontId::proportional(14.0),
                egui::Color32::WHITE,
            );
        }
        if tools && self.panel.spots.active {
            self.spot_overlay(ui, &response, rect, &layout);
            // With no spot under the pointer, a drag still pans a zoomed view.
            if self.panel.spots.drag.is_none() && self.view.zoom != Zoom::Fit && response.dragged() {
                let d = response.drag_delta();
                self.view.pan((d.x, d.y), &layout, ppp);
            }
            return;
        }
        if tools && self.panel.masks.active {
            self.mask_overlay(ui, &response, rect, &layout);
            // With no handle or stroke under the pointer, a drag still pans a zoomed view.
            if self.panel.masks.drag.is_none() && self.view.zoom != Zoom::Fit && response.dragged() {
                let d = response.drag_delta();
                self.view.pan((d.x, d.y), &layout, ppp);
            }
            return;
        }
        if tools && self.panel.picking_wb {
            if response.hovered() {
                response.ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if response.clicked()
                && let Some(p) = response.interact_pointer_pos()
            {
                let rel = (p - rect.min) / rect.size();
                if (0.0..=1.0).contains(&rel.x) && (0.0..=1.0).contains(&rel.y) {
                    self.pick_white_balance(picture_point(&layout, (rel.x, rel.y)));
                }
            }
            // Panning still works while picking; clicks pick instead of zooming.
            if self.view.zoom != Zoom::Fit && response.dragged() {
                let d = response.drag_delta();
                self.view.pan((d.x, d.y), &layout, ppp);
            }
            return;
        }
        self.zoom_and_pan(&response, rect, &layout, ppp);
    }

    /// While a photo decodes, show its Library thumbnail enlarged, so moving to a photo shows
    /// it at once. Returns false when there is nothing to show (not opening, or no thumbnail).
    fn loading_view(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(id) = self.opening_id.filter(|_| self.opening.is_some()) else {
            return false;
        };
        let Some(texture) = self.thumbs.get(id) else {
            return false;
        };
        let area = ui.available_rect_before_wrap();
        let size = texture.resolution_vec2();
        let (w, h) = fit_inside((size.x, size.y), (area.width(), area.height()));
        let rect = egui::Rect::from_center_size(area.center(), egui::vec2(w, h));
        let response = ui.allocate_rect(area, egui::Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Photo loading"));
        ui.painter().image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        ui.painter().text(
            rect.left_bottom() + egui::vec2(8.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            "Loading...",
            egui::FontId::proportional(13.0),
            egui::Color32::WHITE,
        );
        true
    }

    fn render_preview(&mut self, params: &DevelopParams, layout: &ViewLayout, options: ViewOptions) {
        let Some(photo) = &self.photo else { return };
        let started = Instant::now();
        let recreated =
            self.engine
                .render_view(&photo.image, params, &options, &mut self.preview, layout.size);
        let timing = self.last_render.clone();
        self.engine.on_work_done(move || {
            *timing.lock().expect("timing lock") = Some(started.elapsed());
        });
        // `render_view` always leaves `self.preview` filled: it creates the target when the slot
        // is empty or the wrong size.
        let view = self
            .preview
            .as_ref()
            .expect("render_view fills the preview")
            .create_view(&Default::default());
        let mut r = self.renderer.write();
        match (recreated, self.preview_id) {
            (_, Some(id)) => r.update_egui_texture_from_wgpu_texture(
                &self.engine.device,
                &view,
                wgpu::FilterMode::Linear,
                id,
            ),
            (_, None) => {
                self.preview_id =
                    Some(r.register_native_texture(&self.engine.device, &view, wgpu::FilterMode::Linear))
            }
        }
    }

    /// A click toggles Fit and the zoom level at the clicked point; a drag pans when zoomed.
    fn zoom_and_pan(&mut self, response: &egui::Response, rect: egui::Rect, layout: &ViewLayout, ppp: f32) {
        let zoomed = self.view.zoom != Zoom::Fit;
        if response.hovered() {
            let icon = match (zoomed, response.dragged()) {
                (true, true) => egui::CursorIcon::Grabbing,
                (true, false) => egui::CursorIcon::Grab,
                (false, _) => egui::CursorIcon::ZoomIn,
            };
            response.ctx.set_cursor_icon(icon);
        }
        if zoomed && response.dragged() {
            let d = response.drag_delta();
            self.view.pan((d.x, d.y), layout, ppp);
        }
        if response.clicked() {
            let at = response.interact_pointer_pos().map(|p| {
                let rel = (p - rect.min) / rect.size();
                picture_point(layout, (rel.x.clamp(0.0, 1.0), rel.y.clamp(0.0, 1.0)))
            });
            self.view.toggle_zoom(at);
        }
    }
}
