//! How the Develop photo view is shown: zoom level and position, Before/After, and the
//! clipping overlay. None of it is part of the recipe.

use rawlab_core::{EditRecipe, ViewOptions};

use super::files::preview_size;

/// Zoom levels, as on the Navigator: fit the window, or a fixed number of screen pixels per
/// photo pixel (percent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    Fit,
    Percent(u32),
}

impl Zoom {
    /// The levels offered, smallest first. `Z` and a click toggle between Fit and 100 %.
    pub const LEVELS: [Zoom; 5] = [
        Zoom::Fit,
        Zoom::Percent(25),
        Zoom::Percent(50),
        Zoom::Percent(100),
        Zoom::Percent(200),
    ];

    pub fn label(self) -> String {
        match self {
            Zoom::Fit => "Fit".into(),
            Zoom::Percent(100) => "1:1".into(),
            Zoom::Percent(p) => format!("{p}%"),
        }
    }
}

/// What to render for the photo view and how big.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewLayout {
    /// Target texture size in physical pixels.
    pub size: (u32, u32),
    /// Part of the cropped picture shown, `[x0, y0, x1, y1]` in 0..1.
    pub window: [f32; 4],
}

/// The photo view's choices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewState {
    pub zoom: Zoom,
    /// Zoom that `Z` and a click go back to from Fit.
    pub last_zoom: u32,
    /// Centre of the view, 0..1 of the cropped picture.
    pub centre: (f32, f32),
    /// Show the photo without edits (but with its crop), as `\` does.
    pub before: bool,
    /// Paint clipped highlights red and shadows blue (`J`).
    pub clipping: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            zoom: Zoom::Fit,
            last_zoom: 100,
            centre: (0.5, 0.5),
            before: false,
            clipping: false,
        }
    }
}

impl ViewState {
    /// Back to Fit, for a newly opened photo. Before/After and clipping stay as they were.
    pub fn photo_changed(&mut self) {
        self.zoom = Zoom::Fit;
        self.centre = (0.5, 0.5);
    }

    /// Screen pixels per photo pixel at this zoom, for a view of `view_px` physical pixels.
    fn scale(&self, view_px: (f32, f32), image: (u32, u32)) -> f32 {
        match self.zoom {
            Zoom::Fit => {
                let (iw, ih) = (image.0.max(1) as f32, image.1.max(1) as f32);
                (view_px.0 / iw).min(view_px.1 / ih).min(1.0)
            }
            Zoom::Percent(p) => p as f32 / 100.0,
        }
    }

    /// The texture size and visible window for a view of `view_points` (logical points) of a
    /// cropped picture of `image` pixels.
    pub fn layout(&self, view_points: (f32, f32), pixels_per_point: f32, image: (u32, u32)) -> ViewLayout {
        if self.zoom == Zoom::Fit {
            return ViewLayout {
                size: preview_size(view_points, pixels_per_point, image),
                window: [0.0, 0.0, 1.0, 1.0],
            };
        }
        let view_px = (
            view_points.0.max(1.0) * pixels_per_point,
            view_points.1.max(1.0) * pixels_per_point,
        );
        let (iw, ih) = (image.0.max(1) as f32, image.1.max(1) as f32);
        let s = self.scale(view_px, image);
        // Fraction of the picture that fits on screen along each axis.
        let fw = (view_px.0 / s / iw).min(1.0);
        let fh = (view_px.1 / s / ih).min(1.0);
        let (cx, cy) = clamp_centre(self.centre, (fw, fh));
        ViewLayout {
            size: (
                ((fw * iw * s).round() as u32).max(1),
                ((fh * ih * s).round() as u32).max(1),
            ),
            window: [cx - fw / 2.0, cy - fh / 2.0, cx + fw / 2.0, cy + fh / 2.0],
        }
    }

    /// Switch between Fit and the last zoom level, centring on `at` (0..1 of the picture)
    /// when zooming in, as a click on the photo does.
    pub fn toggle_zoom(&mut self, at: Option<(f32, f32)>) {
        match self.zoom {
            Zoom::Fit => {
                self.zoom = Zoom::Percent(self.last_zoom);
                if let Some(p) = at {
                    self.centre = p;
                }
            }
            Zoom::Percent(p) => {
                self.last_zoom = p;
                self.zoom = Zoom::Fit;
            }
        }
    }

    /// Pick a zoom level from the menu.
    pub fn set_zoom(&mut self, z: Zoom) {
        if let Zoom::Percent(p) = z {
            self.last_zoom = p;
        }
        self.zoom = z;
    }

    /// One level in (`steps > 0`) or out, as Cmd+= and Cmd+- do.
    pub fn step_zoom(&mut self, steps: i32) {
        let i = Zoom::LEVELS.iter().position(|&z| z == self.zoom).unwrap_or(0) as i32;
        let j = (i + steps).clamp(0, Zoom::LEVELS.len() as i32 - 1) as usize;
        self.set_zoom(Zoom::LEVELS[j]);
    }

    /// Move the picture with the pointer: a drag of `delta_points` moves the centre the other
    /// way, kept so the window stays on the picture.
    pub fn pan(&mut self, delta_points: (f32, f32), layout: &ViewLayout, pixels_per_point: f32) {
        let (fw, fh) = (
            layout.window[2] - layout.window[0],
            layout.window[3] - layout.window[1],
        );
        let (sw, sh) = (layout.size.0.max(1) as f32, layout.size.1.max(1) as f32);
        let dx = delta_points.0 * pixels_per_point / sw * fw;
        let dy = delta_points.1 * pixels_per_point / sh * fh;
        let (cx, cy) = clamp_centre(
            (
                (layout.window[0] + layout.window[2]) / 2.0,
                (layout.window[1] + layout.window[3]) / 2.0,
            ),
            (fw, fh),
        );
        self.centre = clamp_centre((cx - dx, cy - dy), (fw, fh));
    }

    /// Preview options for the renderer.
    pub fn options(&self, layout: &ViewLayout) -> ViewOptions {
        ViewOptions {
            window: layout.window,
            show_clipping: self.clipping,
        }
    }
}

/// Where a point `at` (0..1 of the shown texture) lies on the cropped picture.
pub fn picture_point(layout: &ViewLayout, at: (f32, f32)) -> (f32, f32) {
    let w = layout.window;
    (w[0] + at.0 * (w[2] - w[0]), w[1] + at.1 * (w[3] - w[1]))
}

/// Where a point of the cropped picture lies in the shown texture (0..1): the inverse of
/// [`picture_point`], for drawing on the photo.
pub fn view_point(layout: &ViewLayout, p: (f32, f32)) -> (f32, f32) {
    let w = layout.window;
    ((p.0 - w[0]) / (w[2] - w[0]), (p.1 - w[1]) / (w[3] - w[1]))
}

fn clamp_centre(c: (f32, f32), frac: (f32, f32)) -> (f32, f32) {
    let axis = |c: f32, f: f32| {
        if f >= 1.0 {
            0.5
        } else {
            c.clamp(f / 2.0, 1.0 - f / 2.0)
        }
    };
    (axis(c.0, frac.0), axis(c.1, frac.1))
}

/// Size of `content` scaled to fit inside `area`, keeping its aspect ratio (enlarging too):
/// how the Library thumbnail stands in for a photo while it decodes.
pub fn fit_inside(content: (f32, f32), area: (f32, f32)) -> (f32, f32) {
    if content.0 <= 0.0 || content.1 <= 0.0 {
        return (0.0, 0.0);
    }
    let s = (area.0 / content.0).min(area.1 / content.1).max(0.0);
    (content.0 * s, content.1 * s)
}

/// The recipe shown for Before: no edits, but the same crop so the view does not jump.
pub fn before_recipe(r: &EditRecipe) -> EditRecipe {
    EditRecipe {
        process_version: r.process_version,
        crop: r.crop,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMG: (u32, u32) = (6000, 4000);

    #[test]
    fn fit_inside_keeps_the_aspect_ratio() {
        assert_eq!(fit_inside((320.0, 213.0), (1000.0, 800.0)), (1000.0, 665.625));
        assert_eq!(fit_inside((213.0, 320.0), (1000.0, 800.0)), (532.5, 800.0));
        assert_eq!(fit_inside((0.0, 10.0), (100.0, 100.0)), (0.0, 0.0));
    }

    #[test]
    fn fit_shows_the_whole_picture() {
        let v = ViewState::default();
        let l = v.layout((800.0, 600.0), 2.0, IMG);
        assert_eq!(l.window, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(l.size, preview_size((800.0, 600.0), 2.0, IMG));
    }

    #[test]
    fn one_to_one_renders_only_the_visible_part_at_full_resolution() {
        let mut v = ViewState::default();
        v.toggle_zoom(Some((0.5, 0.5)));
        assert_eq!(v.zoom, Zoom::Percent(100));
        let l = v.layout((800.0, 600.0), 2.0, IMG);
        // 1600x1200 physical pixels show 1600x1200 photo pixels.
        assert_eq!(l.size, (1600, 1200));
        let (fw, fh) = (l.window[2] - l.window[0], l.window[3] - l.window[1]);
        assert!((fw * 6000.0 - 1600.0).abs() < 0.5 && (fh * 4000.0 - 1200.0).abs() < 0.5);
    }

    #[test]
    fn zooming_in_centres_on_the_click_but_stays_on_the_picture() {
        let mut v = ViewState::default();
        v.toggle_zoom(Some((0.99, 0.01)));
        let l = v.layout((800.0, 600.0), 1.0, IMG);
        assert!((l.window[2] - 1.0).abs() < 1e-6, "{:?}", l.window);
        assert!(l.window[1].abs() < 1e-6, "{:?}", l.window);
        // Toggling again goes back to Fit and remembers the level.
        v.set_zoom(Zoom::Percent(200));
        v.toggle_zoom(None);
        assert_eq!(v.zoom, Zoom::Fit);
        v.toggle_zoom(None);
        assert_eq!(v.zoom, Zoom::Percent(200));
    }

    #[test]
    fn small_picture_at_200_percent_is_centred() {
        let mut v = ViewState::default();
        v.set_zoom(Zoom::Percent(200));
        let l = v.layout((1000.0, 1000.0), 1.0, (300, 200));
        assert_eq!(l.window, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(l.size, (600, 400));
    }

    #[test]
    fn panning_moves_against_the_drag_and_clamps() {
        let mut v = ViewState::default();
        v.toggle_zoom(Some((0.5, 0.5)));
        let l = v.layout((600.0, 400.0), 1.0, IMG);
        v.pan((-60.0, 0.0), &l, 1.0);
        // Dragging left by 60 screen px moves 60 photo px right at 1:1.
        assert!(
            (v.centre.0 - (0.5 + 60.0 / 6000.0)).abs() < 1e-5,
            "{:?}",
            v.centre
        );
        v.pan((1e6, 1e6), &v.layout((600.0, 400.0), 1.0, IMG), 1.0);
        let l = v.layout((600.0, 400.0), 1.0, IMG);
        assert!(l.window[0].abs() < 1e-6 && l.window[1].abs() < 1e-6);
    }

    #[test]
    fn zoom_steps_stop_at_the_ends() {
        let mut v = ViewState::default();
        v.step_zoom(-1);
        assert_eq!(v.zoom, Zoom::Fit);
        v.step_zoom(10);
        assert_eq!(v.zoom, Zoom::Percent(200));
        v.step_zoom(-2);
        assert_eq!(v.zoom, Zoom::Percent(50));
        assert_eq!(v.last_zoom, 50);
    }

    #[test]
    fn click_point_maps_through_the_window() {
        let l = ViewLayout {
            size: (100, 100),
            window: [0.5, 0.0, 1.0, 0.5],
        };
        assert_eq!(picture_point(&l, (0.0, 0.0)), (0.5, 0.0));
        assert_eq!(picture_point(&l, (0.5, 1.0)), (0.75, 0.5));
        assert_eq!(
            view_point(&l, (0.75, 0.5)),
            (0.5, 1.0),
            "view_point undoes picture_point"
        );
    }

    #[test]
    fn before_keeps_only_the_crop() {
        let r = EditRecipe {
            exposure: 2.0,
            crop: rawlab_core::Crop {
                left: 0.1,
                ..Default::default()
            },
            ..Default::default()
        };
        let b = before_recipe(&r);
        assert_eq!(b.exposure, 0.0);
        assert_eq!(b.crop, r.crop);
    }

    #[test]
    fn options_carry_window_and_clipping() {
        let v = ViewState {
            clipping: true,
            ..Default::default()
        };
        let l = v.layout((100.0, 100.0), 1.0, (50, 50));
        let o = v.options(&l);
        assert!(o.show_clipping);
        assert_eq!(o.window, l.window);
    }

    #[test]
    fn new_photo_returns_to_fit() {
        let mut v = ViewState::default();
        v.toggle_zoom(Some((0.2, 0.2)));
        v.before = true;
        v.photo_changed();
        assert_eq!(v.zoom, Zoom::Fit);
        assert!(v.before);
    }
}
