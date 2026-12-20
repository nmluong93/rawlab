//! One labelled slider bound to a [`Slider`] of the editor state: double-click the label or
//! the slider to reset it, hover and use the arrow keys to nudge it.

use crate::state::{AutoTarget, EditorState, SLIDER_LABEL_WIDTH, Slider, slider_width};

/// What happened on a slider row this frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RowResponse {
    /// The pointer is over the slider.
    pub hovered: bool,
    /// Shift+double-click: set this slider to its Auto value.
    pub auto: Option<AutoTarget>,
}

/// Draw one slider. Double-click resets it; Shift+double-click asks for its Auto value.
pub fn slider_row(ui: &mut egui::Ui, st: &mut EditorState, s: Slider) -> RowResponse {
    let (lo, hi) = s.range();
    let current = st.value(s);
    let mut v = current;
    ui.horizontal(|ui| {
        fit_slider(ui);
        let label = ui
            .add_sized(
                [SLIDER_LABEL_WIDTH, 18.0],
                egui::Label::new(s.label()).sense(egui::Sense::click()),
            )
            .on_hover_text(
                "Double-click to reset, Shift+double-click for Auto. Hover and use the arrow keys \
                 to nudge (Shift: 10x).",
            );
        let mut slider = egui::Slider::new(&mut v, lo..=hi).step_by(s.step() as f64);
        slider = slider.fixed_decimals(s.decimals());
        if s == Slider::Temperature {
            slider = slider.logarithmic(true).suffix(" K");
        }
        // Tie the slider to its label, so screen readers and UI tests find it by name.
        let resp = ui.add(slider).labelled_by(label.id);
        // The widget snaps an off-grid value when it first draws it; that is not an edit.
        if resp.changed() && !s.is_snap_of(current, v) {
            st.set(s, v, resp.drag_started() || !resp.dragged());
        }
        let mut auto = None;
        if resp.double_clicked() || label.double_clicked() {
            match AutoTarget::on_double_click(s, ui.input(|i| i.modifiers.shift)) {
                Some(target) => auto = Some(target),
                None => st.reset(s),
            }
        }
        let hovered = resp.hovered() || label.hovered();
        // Over a slider, the arrow keys nudge it (unless its value box is being typed in).
        if hovered && !resp.has_focus() {
            let steps = ui.input_mut(nudge_keys);
            if steps != 0.0 {
                st.nudge(s, steps);
            }
        }
        RowResponse { hovered, auto }
    })
    .inner
}

/// Make the sliders of this row fill what its label and value box leave, so a wider panel
/// gives longer sliders and finer control. Call at the start of the row.
pub(super) fn fit_slider(ui: &mut egui::Ui) {
    ui.spacing_mut().slider_width = slider_width(ui.available_width());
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
