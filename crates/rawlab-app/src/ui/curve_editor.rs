//! The point curve editor widget. Point logic lives in `state` (add, move, remove, hit test);
//! this only maps the mouse and paints.

use crate::state::{
    CurveChannel, EditorState, add_curve_point, curve_display, move_curve_point, nearest_curve_point,
    remove_curve_point,
};

/// Whether a curve drag's move starts a new undo step: only the first move of a drag on an
/// existing point. A drag that began by adding a point already started its step.
fn drag_move_begins_edit(drag_started: bool, point_added: bool) -> bool {
    drag_started && !point_added
}

/// The point curve editor: a square plot of the curve, with draggable points.
/// Point logic lives in `state` (add, move, remove, hit test); this only maps the mouse.
pub fn curve_editor(ui: &mut egui::Ui, st: &mut EditorState, ch: CurveChannel, drag: &mut Option<usize>) {
    let side = ui.available_width().clamp(120.0, 280.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click_and_drag());
    let to_screen = |x: f32, y: f32| {
        egui::pos2(
            rect.left() + x / 255.0 * rect.width(),
            rect.bottom() - y / 255.0 * rect.height(),
        )
    };
    let from_screen = |p: egui::Pos2| {
        (
            (p.x - rect.left()) / rect.width() * 255.0,
            (rect.bottom() - p.y) / rect.height() * 255.0,
        )
    };
    let hit_radius = 8.0 / rect.width() * 255.0;

    let press = ui.input(|i| i.pointer.press_origin());
    let mut added = false;
    if resp.drag_started()
        && let Some(pos) = press
    {
        let (x, y) = from_screen(pos);
        let pts = st.curve_points(ch);
        *drag = match nearest_curve_point(pts, x, y, hit_radius) {
            Some(i) => Some(i),
            None => {
                let (v, i) = add_curve_point(pts, x, y);
                st.set_curve_points(ch, v, true);
                added = true;
                Some(i)
            }
        };
    }
    if resp.dragged()
        && let (Some(i), Some(pos)) = (*drag, resp.interact_pointer_pos())
    {
        let (x, y) = from_screen(pos);
        let v = move_curve_point(st.curve_points(ch), i, x, y);
        st.set_curve_points(ch, v, drag_move_begins_edit(resp.drag_started(), added));
    }
    if resp.drag_stopped() {
        *drag = None;
    }
    if let Some(pos) = resp.interact_pointer_pos() {
        let (x, y) = from_screen(pos);
        let hit = nearest_curve_point(st.curve_points(ch), x, y, hit_radius);
        if resp.double_clicked() {
            if let Some(i) = hit {
                let v = remove_curve_point(st.curve_points(ch), i);
                st.set_curve_points(ch, v, true);
            }
        } else if resp.clicked() && hit.is_none() {
            let (v, _) = add_curve_point(st.curve_points(ch), x, y);
            st.set_curve_points(ch, v, true);
        }
    }

    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    painter.rect_filled(rect, 2.0, visuals.extreme_bg_color);
    let grid = egui::Stroke::new(1.0, visuals.faint_bg_color.gamma_multiply(3.0));
    for i in 1..4 {
        let t = i as f32 * 255.0 / 4.0;
        painter.line_segment([to_screen(t, 0.0), to_screen(t, 255.0)], grid);
        painter.line_segment([to_screen(0.0, t), to_screen(255.0, t)], grid);
    }
    painter.line_segment([to_screen(0.0, 0.0), to_screen(255.0, 255.0)], grid);
    let color = match ch {
        CurveChannel::Rgb => visuals.strong_text_color(),
        CurveChannel::Red => egui::Color32::from_rgb(230, 80, 80),
        CurveChannel::Green => egui::Color32::from_rgb(90, 200, 90),
        CurveChannel::Blue => egui::Color32::from_rgb(90, 140, 240),
    };
    let line: Vec<egui::Pos2> = curve_display(&st.recipe().tone_curve, ch)
        .iter()
        .enumerate()
        .map(|(i, v)| to_screen(i as f32, *v))
        .collect();
    painter.add(egui::Shape::line(line, egui::Stroke::new(1.5, color)));
    for (i, p) in st.curve_points(ch).iter().enumerate() {
        let active = *drag == Some(i);
        painter.circle(
            to_screen(p.x, p.y),
            if active { 5.0 } else { 4.0 },
            if active { color } else { visuals.extreme_bg_color },
            egui::Stroke::new(1.5, color),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{EditorState, add_curve_point, move_curve_point};

    /// Replays the editor's calls for one drag and counts the undo steps it made.
    fn undo_steps_for_drag(start_on_point: bool) -> usize {
        let ch = CurveChannel::Rgb;
        let mut st = EditorState::new(5500.0, 0.0);
        let (v, i) = add_curve_point(st.curve_points(ch), 100.0, 100.0);
        let added = !start_on_point;
        if start_on_point {
            // The point already exists before the gesture: no history yet.
            let mut r = st.recipe().clone();
            r.tone_curve.point = v;
            st = st.with_recipe_for_test(r);
        } else {
            st.set_curve_points(ch, v, true);
        }
        for (n, y) in [110.0, 120.0, 130.0].into_iter().enumerate() {
            let v = move_curve_point(st.curve_points(ch), i, 100.0, y);
            st.set_curve_points(ch, v, drag_move_begins_edit(n == 0, added));
        }
        let mut steps = 0;
        while st.can_undo() {
            st.undo();
            steps += 1;
        }
        steps
    }

    #[test]
    fn one_curve_drag_is_one_undo_step() {
        assert_eq!(undo_steps_for_drag(false), 1, "drag that adds a point");
        assert_eq!(undo_steps_for_drag(true), 1, "drag on an existing point");
    }
}
