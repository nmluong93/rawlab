//! The Lens Corrections section: Profile (with the lens picker) and Manual, as in Lightroom.

use rawlab_core::PhotoLens;
use rawlab_core::lens::{lens_makers, lens_models};

use crate::state::{EditorState, Slider, lens_summary, picker_maker};

use super::slider_row::slider_row;

/// Draw the section. `maker` is the picker's chosen maker, kept between frames.
pub(super) fn lens_section(
    ui: &mut egui::Ui,
    st: &mut EditorState,
    lens: &PhotoLens,
    maker: &mut Option<String>,
) {
    egui::CollapsingHeader::new("Lens Corrections")
        .default_open(true)
        .show(ui, |ui| {
            let lc = st.recipe().lens.clone();
            let summary = lens_summary(lens, &lc);

            ui.label("Profile");
            let mut profile = lc.profile;
            if ui
                .add_enabled(
                    summary.available,
                    egui::Checkbox::new(&mut profile, "Enable Profile Corrections"),
                )
                .changed()
            {
                st.set_lens_profile(profile);
            }
            let mut remove_ca = lc.remove_ca;
            if ui
                .checkbox(&mut remove_ca, "Remove Chromatic Aberration")
                .changed()
            {
                st.set_remove_ca(remove_ca);
            }
            ui.small(&summary.text);
            if let Some(credit) = summary.attribution {
                ui.small(credit);
            }

            egui::CollapsingHeader::new("Lens profile").show(ui, |ui| {
                profile_picker(ui, st, lens, maker);
            });
            if lc.profile && summary.available {
                ui.label("Amount");
                for s in Slider::LENS_PROFILE {
                    slider_row(ui, st, s);
                }
            }

            ui.separator();
            ui.label("Manual");
            for s in Slider::LENS_MANUAL {
                slider_row(ui, st, s);
            }
            if ui.small_button("Reset lens corrections").clicked() {
                st.reset_lens();
            }
        });
}

/// Make and Model pickers over the bundled lensfun profiles, plus going back to automatic.
fn profile_picker(ui: &mut egui::Ui, st: &mut EditorState, lens: &PhotoLens, maker: &mut Option<String>) {
    let lc = st.recipe().lens.clone();
    if maker.is_none() {
        *maker = picker_maker(lens, &lc);
    }
    egui::ComboBox::from_label("Make")
        .selected_text(maker.as_deref().unwrap_or("Choose..."))
        .height(300.0)
        .show_ui(ui, |ui| {
            for m in lens_makers() {
                if ui.selectable_label(maker.as_deref() == Some(m), m).clicked() {
                    *maker = Some(m.to_string());
                }
            }
        });
    if let Some(m) = maker.clone() {
        let current = lc
            .profile_lens
            .as_ref()
            .filter(|l| l.maker == m)
            .map(|l| l.model.clone());
        egui::ComboBox::from_label("Model")
            .selected_text(current.as_deref().unwrap_or("Choose..."))
            .width(220.0)
            .height(300.0)
            .show_ui(ui, |ui| {
                for model in lens_models(&m) {
                    if ui
                        .selectable_label(current.as_deref() == Some(model), model)
                        .clicked()
                    {
                        st.set_profile_lens(Some(rawlab_core::ProfileLens {
                            maker: m.clone(),
                            model: model.to_string(),
                        }));
                    }
                }
            });
    }
    if ui
        .add_enabled(lc.profile_lens.is_some(), egui::Button::new("Automatic"))
        .on_hover_text("Use the lens data in the file, or the profile matched to its lens name")
        .clicked()
    {
        st.set_profile_lens(None);
        *maker = None;
    }
}
