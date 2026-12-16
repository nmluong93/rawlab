//! The Spot Removal tool on the photo: a click places a spot, a drag moves a spot or its
//! source, and the circles show where spots are. The decisions are in
//! `crate::state::spot_edit`; this file maps the pointer and draws.

use rawlab_core::recipe::Spot;

use super::RawlabApp;
use super::masks::Mapping;
use crate::state::{SpotDrag, ViewLayout, can_add_spot, hit_spot, move_part};

/// How near (in screen points) the pointer must be to grab a small spot.
const GRAB_POINTS: f32 = 6.0;

impl RawlabApp {
    /// Handle the pointer on the photo while the Spot Removal tool is open, and draw the
    /// circles.
    pub(super) fn spot_overlay(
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
        let tool = &mut self.panel.spots;
        let st = &mut photo.state;
        let spots = st.recipe().spots.clone();
        tool.fit(spots.len());
        let slack = GRAB_POINTS / scale;

        if response.hovered() {
            let over = response
                .hover_pos()
                .and_then(|pos| hit_spot(&spots, tool.selected, map.to_photo(pos), aspect, slack));
            let icon = if over.is_some() {
                egui::CursorIcon::Grab
            } else {
                egui::CursorIcon::Crosshair
            };
            response.ctx.set_cursor_icon(icon);
        }
        if response.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let p = map.to_photo(origin);
            tool.drag = hit_spot(&spots, tool.selected, p, aspect, slack).map(|(index, part)| {
                tool.selected = Some(index);
                SpotDrag {
                    index,
                    part,
                    last: p,
                    moved: false,
                }
            });
        }
        if response.dragged()
            && let (Some(drag), Some(pos)) = (tool.drag, response.interact_pointer_pos())
        {
            let p = map.to_photo(pos);
            if let Some(s) = spots.get(drag.index) {
                let mut next = spots.clone();
                next[drag.index] = move_part(s, drag.part, [p[0] - drag.last[0], p[1] - drag.last[1]]);
                // The first move of a drag starts one History step; the rest join it.
                st.set_spots(next, !drag.moved);
            }
            tool.drag = Some(SpotDrag {
                last: p,
                moved: true,
                ..drag
            });
        }
        if response.drag_stopped() {
            tool.drag = None;
        }
        // A click selects the spot under it, or places a new one.
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let p = map.to_photo(pos);
            match hit_spot(&spots, tool.selected, p, aspect, slack) {
                Some((i, _)) => tool.selected = Some(i),
                None if on_photo(p) && can_add_spot(&spots) => {
                    let mut next = spots.clone();
                    next.push(tool.new_spot(p, aspect));
                    st.set_spots(next, true);
                    tool.selected = Some(spots.len());
                }
                None => {}
            }
        }

        let painter = ui.painter_at(rect);
        let spots = &photo.state.recipe().spots;
        for (i, s) in spots.iter().enumerate() {
            draw_spot(&painter, &map, s, scale, tool.selected == Some(i));
        }
    }
}

impl RawlabApp {
    /// Q opens and closes the tool; with it open, Delete removes the selected spot, `[` and
    /// `]` make the spot size smaller or larger, and Esc closes it.
    pub(super) fn spot_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let (toggle, esc, delete, smaller, larger) = ctx.input_mut(|i| {
            let q = i.consume_key(Modifiers::NONE, Key::Q);
            if !self.panel.spots.active && !q {
                return (false, false, false, false, false);
            }
            (
                q,
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.consume_key(Modifiers::NONE, Key::Delete) || i.consume_key(Modifiers::NONE, Key::Backspace),
                i.consume_key(Modifiers::NONE, Key::OpenBracket),
                i.consume_key(Modifiers::NONE, Key::CloseBracket),
            )
        });
        let tool = &mut self.panel.spots;
        if toggle {
            tool.active = !tool.active;
            if tool.active {
                self.panel.masks.active = false;
            }
            return;
        }
        if esc {
            tool.active = false;
            return;
        }
        let Some(photo) = &mut self.photo else { return };
        let mut spots = photo.state.recipe().spots.clone();
        if delete && let Some(i) = tool.selected.filter(|&i| i < spots.len()) {
            spots.remove(i);
            tool.fit(spots.len());
            photo.state.set_spots(spots, true);
        } else if smaller || larger {
            let selected = tool.selected.filter(|&i| i < spots.len());
            let size = tool.step_size(selected.map(|i| spots[i].radius), larger);
            if let Some(s) = selected.and_then(|i| spots.get_mut(i)) {
                s.radius = size;
                photo.state.set_spots(spots, true);
            }
        }
    }
}

fn on_photo(p: [f32; 2]) -> bool {
    (0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1])
}

/// A spot's circle; for the selected spot also its source circle and a line between them.
fn draw_spot(painter: &egui::Painter, map: &Mapping, s: &Spot, scale: f32, selected: bool) {
    let r = s.radius * scale;
    let at = map.to_screen(s.at);
    let shadow = egui::Stroke::new(3.0, egui::Color32::from_black_alpha(140));
    let line = |w: f32| egui::Stroke::new(w, egui::Color32::WHITE);
    painter.circle_stroke(at, r, shadow);
    painter.circle_stroke(at, r, line(if selected { 2.0 } else { 1.0 }));
    if selected {
        let src = map.to_screen(s.source);
        painter.circle_stroke(src, r, shadow);
        painter.circle_stroke(src, r, line(1.0));
        let d = at - src;
        if d.length() > 2.0 * r {
            let dir = d.normalized();
            let (a, b) = (src + dir * r, at - dir * r);
            painter.line_segment([a, b], line(1.0));
            // An arrow head: pixels flow from the source to the spot.
            let side = egui::vec2(-dir.y, dir.x) * 5.0;
            painter.line_segment([b, b - dir * 8.0 + side], line(1.0));
            painter.line_segment([b, b - dir * 8.0 - side], line(1.0));
        }
    }
}
