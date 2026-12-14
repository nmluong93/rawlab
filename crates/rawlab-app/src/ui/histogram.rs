//! The histogram at the top of the Develop panel, with clipping indicators that turn the
//! clipping overlay on and off.

use rawlab_core::Histogram;

const HEIGHT: f32 = 96.0;

/// Draw `histogram` (or an empty frame while it is counted). The two corner triangles light up
/// when shadows or highlights clip; clicking either toggles `clipping`.
pub fn histogram_view(ui: &mut egui::Ui, histogram: Option<&Histogram>, clipping: &mut bool) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, HEIGHT), egui::Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, egui::Color32::from_gray(28));
    let (lo, hi) = histogram.map_or((0.0, 0.0), |h| (h.shadow_clipping(), h.highlight_clipping()));
    if let Some(h) = histogram {
        let colors = [
            egui::Color32::from_rgba_unmultiplied(230, 60, 60, 110),
            egui::Color32::from_rgba_unmultiplied(60, 200, 60, 110),
            egui::Color32::from_rgba_unmultiplied(70, 110, 240, 110),
        ];
        for (bars, color) in h.bars().iter().zip(colors) {
            for (i, &b) in bars.iter().enumerate() {
                if b <= 0.0 {
                    continue;
                }
                let x0 = rect.left() + i as f32 / 256.0 * rect.width();
                let x1 = rect.left() + (i + 1) as f32 / 256.0 * rect.width();
                let top = rect.bottom() - b * (rect.height() - 4.0);
                painter.rect_filled(
                    egui::Rect::from_min_max(egui::pos2(x0, top), egui::pos2(x1, rect.bottom())),
                    0.0,
                    color,
                );
            }
        }
    }
    let lit = |on: bool, c: egui::Color32| if on { c } else { egui::Color32::from_gray(90) };
    let s = 8.0;
    let left = rect.left_top() + egui::vec2(4.0, 4.0);
    painter.add(egui::Shape::convex_polygon(
        vec![left, left + egui::vec2(s, 0.0), left + egui::vec2(0.0, s)],
        lit(lo > 0.0 || *clipping, egui::Color32::from_rgb(80, 130, 255)),
        egui::Stroke::NONE,
    ));
    let right = rect.right_top() + egui::vec2(-4.0, 4.0);
    painter.add(egui::Shape::convex_polygon(
        vec![right, right + egui::vec2(0.0, s), right + egui::vec2(-s, 0.0)],
        lit(hi > 0.0 || *clipping, egui::Color32::from_rgb(255, 80, 80)),
        egui::Stroke::NONE,
    ));
    let tip = format!(
        "Shadows clipped: {:.1}% · Highlights clipped: {:.1}%\nClick to show clipping on the photo (J)",
        lo * 100.0,
        hi * 100.0
    );
    if response.on_hover_text(tip).clicked() {
        *clipping = !*clipping;
    }
    ui.add_space(4.0);
}
