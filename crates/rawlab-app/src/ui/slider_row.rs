//! One labelled slider bound to a [`Slider`] of the editor state: double-click the label or
//! the slider to reset it, hover and use the arrow keys to nudge it.

use crate::state::{EditorState, Slider};

/// Draw one slider. Returns true while the pointer is over it.
pub fn slider_row(ui: &mut egui::Ui, st: &mut EditorState, s: Slider) -> bool {
    let (lo, hi) = s.range();
    let mut v = st.value(s);
    ui.horizontal(|ui| {
        let label = ui
            .add_sized(
                [80.0, 18.0],
                egui::Label::new(s.label()).sense(egui::Sense::click()),
            )
            .on_hover_text("Double-click to reset. Hover and use the arrow keys to nudge (Shift: 10x).");
        if label.double_clicked() {
            st.reset(s);
        }
        let mut slider = egui::Slider::new(&mut v, lo..=hi).step_by(s.step() as f64);
        slider = slider.fixed_decimals(s.decimals());
        if s == Slider::Temperature {
            slider = slider.logarithmic(true).suffix(" K");
        }
        let resp = ui.add(slider);
        if resp.changed() {
            st.set(s, v, resp.drag_started() || !resp.dragged());
        }
        if resp.double_clicked() {
            st.reset(s);
        }
        let hovered = resp.hovered() || label.hovered();
        // Over a slider, the arrow keys nudge it (unless its value box is being typed in).
        if hovered && !resp.has_focus() {
            let steps = ui.input_mut(nudge_keys);
            if steps != 0.0 {
                st.nudge(s, steps);
            }
        }
        hovered
    })
    .inner
}

/// Steps asked for by arrow keys this frame: Up/Right +1, Down/Left -1, times 10 with Shift.
fn nudge_keys(i: &mut egui::InputState) -> f32 {
    use egui::{Key, Modifiers};
    let mut steps = 0.0;
    for (key, dir) in [
        (Key::ArrowUp, 1.0),
        (Key::ArrowRight, 1.0),
        (Key::ArrowDown, -1.0),
        (Key::ArrowLeft, -1.0),
    ] {
        // Shift first: a pattern without Shift also matches a press with Shift held.
        if i.consume_key(Modifiers::SHIFT, key) {
            steps += 10.0 * dir;
        } else if i.consume_key(Modifiers::NONE, key) {
            steps += dir;
        }
    }
    steps
}
