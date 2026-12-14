//! One labelled slider bound to a [`Slider`] of the editor state.

use crate::state::{EditorState, Slider};

/// Draw one slider. Returns true while the pointer is over it.
pub fn slider_row(ui: &mut egui::Ui, st: &mut EditorState, s: Slider) -> bool {
    let (lo, hi) = s.range();
    let mut v = st.value(s);
    ui.horizontal(|ui| {
        let label = ui.add_sized([80.0, 18.0], egui::Label::new(s.label()));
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
        if resp.double_clicked() {
            st.reset(s);
        }
        resp.hovered()
    })
    .inner
}
