//! One labelled slider bound to a [`Slider`] of the editor state.

use crate::state::{AutoTarget, EditorState, Slider};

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
    let mut v = st.value(s);
    ui.horizontal(|ui| {
        let label = ui.add_sized(
            [80.0, 18.0],
            egui::Label::new(s.label()).sense(egui::Sense::click()),
        );
        let mut slider = egui::Slider::new(&mut v, lo..=hi).step_by(s.step() as f64);
        if s == Slider::Temperature {
            slider = slider.logarithmic(true).suffix(" K").fixed_decimals(0);
        } else if s == Slider::Exposure {
            slider = slider.fixed_decimals(2);
        } else {
            slider = slider.fixed_decimals(0);
        }
        // Tie the slider to its label, so screen readers and UI tests find it by name.
        let resp = ui.add(slider).labelled_by(label.id);
        if resp.changed() {
            st.set(s, v, resp.drag_started() || !resp.dragged());
        }
        let mut auto = None;
        if resp.double_clicked() || label.double_clicked() {
            match AutoTarget::on_double_click(s, ui.input(|i| i.modifiers.shift)) {
                Some(target) => auto = Some(target),
                None => st.reset(s),
            }
        }
        RowResponse {
            hovered: resp.hovered(),
            auto,
        }
    })
    .inner
}
