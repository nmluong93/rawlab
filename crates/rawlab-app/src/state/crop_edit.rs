//! The Crop & Straighten tool: aspect choices, dragging the crop's edges, corners and body,
//! straightening by angle or by a drawn line. All coordinates are 0..1 of the straightened
//! canvas (the photo turned by the crop's angle, at the photo's own size).

use rawlab_core::Crop;
use rawlab_core::develop::geometry::{constrain_crop, largest_crop};
use rawlab_core::recipe::{MIN_CROP_SIDE, limits};

/// Aspect ratio choices, as in the Crop tool's menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Aspect {
    /// No constraint.
    Free,
    /// The photo's own shape.
    Original,
    /// Width : height (landscape numbers; [`CropTool::portrait`] swaps them).
    Ratio(u32, u32),
}

impl Aspect {
    pub const ALL: [Aspect; 8] = [
        Aspect::Original,
        Aspect::Free,
        Aspect::Ratio(1, 1),
        Aspect::Ratio(5, 4),
        Aspect::Ratio(7, 5),
        Aspect::Ratio(3, 2),
        Aspect::Ratio(16, 9),
        Aspect::Ratio(16, 10),
    ];

    pub fn label(self) -> String {
        match self {
            Aspect::Free => "Free".into(),
            Aspect::Original => "Original".into(),
            Aspect::Ratio(w, h) => format!("{w} x {h}"),
        }
    }

    /// Width / height in pixels for a photo of `display` pixels, or `None` when free.
    pub fn ratio(self, display: (u32, u32), portrait: bool) -> Option<f32> {
        let r = match self {
            Aspect::Free => return None,
            Aspect::Original => display.0.max(1) as f32 / display.1.max(1) as f32,
            Aspect::Ratio(w, h) => w as f32 / h as f32,
        };
        // Original keeps the photo's own orientation; ratios follow the portrait switch.
        Some(match self {
            Aspect::Ratio(..) if portrait && r > 1.0 => 1.0 / r,
            Aspect::Ratio(..) if !portrait && r < 1.0 => 1.0 / r,
            _ => r,
        })
    }
}

/// What a drag on the crop moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// Inside the crop: move it.
    Body,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Handle {
    /// Which sides this handle moves: (left, right, top, bottom).
    fn sides(self) -> (bool, bool, bool, bool) {
        match self {
            Handle::Body => (true, true, true, true),
            Handle::Left => (true, false, false, false),
            Handle::Right => (false, true, false, false),
            Handle::Top => (false, false, true, false),
            Handle::Bottom => (false, false, false, true),
            Handle::TopLeft => (true, false, true, false),
            Handle::TopRight => (false, true, true, false),
            Handle::BottomLeft => (true, false, false, true),
            Handle::BottomRight => (false, true, false, true),
        }
    }
}

/// State of the tool while it is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropTool {
    pub active: bool,
    pub aspect: Aspect,
    /// Swap the ratio to portrait (X in the tool).
    pub portrait: bool,
    /// The crop when the tool opened, restored by Cancel.
    pub original: Crop,
    /// A drag in progress.
    pub drag: Option<CropDrag>,
}

/// A drag on the crop overlay, in 0..1 of the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropDrag {
    /// What the drag moves; `None` draws a straighten line.
    pub handle: Option<Handle>,
    /// The crop when the drag started.
    pub start: Crop,
    /// Where the drag started and where the pointer is now.
    pub origin: (f32, f32),
    pub current: (f32, f32),
}

impl CropDrag {
    /// The crop this drag gives so far (a straighten line changes nothing until released).
    pub fn crop(&self, aspect: Option<f32>, display: (u32, u32)) -> Crop {
        match self.handle {
            Some(h) => drag_crop(
                &self.start,
                h,
                (self.current.0 - self.origin.0, self.current.1 - self.origin.1),
                aspect,
                display,
            ),
            None => self.start,
        }
    }

    /// The crop once the drag is released: a straighten line sets the angle.
    pub fn release(&self, aspect: Option<f32>, display: (u32, u32)) -> Crop {
        match self.handle {
            Some(_) => self.crop(aspect, display),
            None => {
                let angle = angle_from_line(&self.start, self.origin, self.current, display);
                set_angle(&self.start, angle, aspect, display)
            }
        }
    }
}

/// The recipe drawn while the Crop tool is open: the whole straightened canvas, so the crop
/// rectangle can be drawn over it and moved anywhere.
pub fn canvas_recipe(r: &rawlab_core::EditRecipe) -> rawlab_core::EditRecipe {
    rawlab_core::EditRecipe {
        crop: Crop {
            angle: r.crop.angle,
            ..Default::default()
        },
        ..r.clone()
    }
}

impl Default for CropTool {
    fn default() -> Self {
        Self {
            active: false,
            aspect: Aspect::Original,
            portrait: false,
            original: Crop::default(),
            drag: None,
        }
    }
}

impl CropTool {
    /// Open the tool on `crop`.
    pub fn open(&mut self, crop: Crop) {
        self.active = true;
        self.original = crop;
        self.drag = None;
    }

    pub fn close(&mut self) {
        self.active = false;
        self.drag = None;
    }
}

/// The handle under `p` for `crop`, within `tolerance` (0..1 of the canvas) of an edge.
pub fn hit_handle(crop: &Crop, p: (f32, f32), tolerance: (f32, f32)) -> Option<Handle> {
    let near = |a: f32, b: f32, t: f32| (a - b).abs() <= t;
    let inside_x = p.0 >= crop.left - tolerance.0 && p.0 <= crop.right + tolerance.0;
    let inside_y = p.1 >= crop.top - tolerance.1 && p.1 <= crop.bottom + tolerance.1;
    if !(inside_x && inside_y) {
        return None;
    }
    let l = near(p.0, crop.left, tolerance.0);
    let r = near(p.0, crop.right, tolerance.0);
    let t = near(p.1, crop.top, tolerance.1);
    let b = near(p.1, crop.bottom, tolerance.1);
    Some(match (l, r, t, b) {
        (true, _, true, _) => Handle::TopLeft,
        (_, true, true, _) => Handle::TopRight,
        (true, _, _, true) => Handle::BottomLeft,
        (_, true, _, true) => Handle::BottomRight,
        (true, ..) => Handle::Left,
        (_, true, ..) => Handle::Right,
        (_, _, true, _) => Handle::Top,
        (.., true) => Handle::Bottom,
        _ => Handle::Body,
    })
}

/// `start` with `handle` dragged by `delta` (0..1 of the canvas), keeping `aspect` (width /
/// height in pixels) when given, inside the canvas and on the straightened photo.
pub fn drag_crop(
    start: &Crop,
    handle: Handle,
    delta: (f32, f32),
    aspect: Option<f32>,
    display: (u32, u32),
) -> Crop {
    let mut c = *start;
    if handle == Handle::Body {
        let (w, h) = (c.right - c.left, c.bottom - c.top);
        c.left = (start.left + delta.0).clamp(0.0, 1.0 - w);
        c.top = (start.top + delta.1).clamp(0.0, 1.0 - h);
        c.right = c.left + w;
        c.bottom = c.top + h;
        let fitted = constrain_crop(&c, display);
        // Moving must not shrink the crop: refuse a move that would leave the photo.
        return if fitted == c { c } else { *start };
    }
    let (ml, mr, mt, mb) = handle.sides();
    if ml {
        c.left = (start.left + delta.0).clamp(0.0, start.right - MIN_CROP_SIDE);
    }
    if mr {
        c.right = (start.right + delta.0).clamp(start.left + MIN_CROP_SIDE, 1.0);
    }
    if mt {
        c.top = (start.top + delta.1).clamp(0.0, start.bottom - MIN_CROP_SIDE);
    }
    if mb {
        c.bottom = (start.bottom + delta.1).clamp(start.top + MIN_CROP_SIDE, 1.0);
    }
    if let Some(a) = aspect {
        c = keep_aspect(&c, handle, a, display);
    }
    constrain_crop(&c, display)
}

/// Reshape a dragged crop to `aspect`, anchored at the side or corner opposite the handle.
fn keep_aspect(c: &Crop, handle: Handle, aspect: f32, display: (u32, u32)) -> Crop {
    let (dw, dh) = (display.0.max(1) as f32, display.1.max(1) as f32);
    // Height (0..1) that goes with a width (0..1) at this aspect, and back.
    let h_for = |w: f32| w * dw / aspect / dh;
    let w_for = |h: f32| h * dh * aspect / dw;
    let mut c = *c;
    let (w, h) = (c.right - c.left, c.bottom - c.top);
    let (ml, mr, mt, mb) = handle.sides();
    // Edges drive the other dimension about the centre; corners take the larger change.
    let (nw, nh) = if (ml || mr) && !(mt || mb) {
        (w, h_for(w))
    } else if (mt || mb) && !(ml || mr) {
        (w_for(h), h)
    } else if h_for(w) >= h {
        (w, h_for(w))
    } else {
        (w_for(h), h)
    };
    // Fit inside the canvas, keeping the shape.
    let k = (1.0f32).min(1.0 / nw.max(1e-6)).min(1.0 / nh.max(1e-6));
    let (nw, nh) = (nw * k, nh * k);
    let (cx, cy) = ((c.left + c.right) / 2.0, (c.top + c.bottom) / 2.0);
    match (ml, mr) {
        (true, false) => c.left = c.right - nw,
        (false, true) => c.right = c.left + nw,
        _ => {
            c.left = cx - nw / 2.0;
            c.right = cx + nw / 2.0;
        }
    }
    match (mt, mb) {
        (true, false) => c.top = c.bottom - nh,
        (false, true) => c.bottom = c.top + nh,
        _ => {
            c.top = cy - nh / 2.0;
            c.bottom = cy + nh / 2.0;
        }
    }
    shift_inside(c)
}

/// Move a crop that sticks out of the canvas back in, without changing its size.
fn shift_inside(mut c: Crop) -> Crop {
    let dx = if c.left < 0.0 {
        -c.left
    } else if c.right > 1.0 {
        1.0 - c.right
    } else {
        0.0
    };
    let dy = if c.top < 0.0 {
        -c.top
    } else if c.bottom > 1.0 {
        1.0 - c.bottom
    } else {
        0.0
    };
    c.left += dx;
    c.right += dx;
    c.top += dy;
    c.bottom += dy;
    c
}

/// The crop reshaped to `aspect` about its centre, as large as fits inside it, then kept on
/// the photo. `None` (Free) leaves it as it is.
pub fn apply_aspect(crop: &Crop, aspect: Option<f32>, display: (u32, u32)) -> Crop {
    let Some(a) = aspect else { return *crop };
    let (dw, dh) = (display.0.max(1) as f32, display.1.max(1) as f32);
    let (w, h) = (crop.right - crop.left, crop.bottom - crop.top);
    let (nw, nh) = if w * dw / (h * dh) > a {
        (h * dh * a / dw, h)
    } else {
        (w, w * dw / a / dh)
    };
    let (cx, cy) = ((crop.left + crop.right) / 2.0, (crop.top + crop.bottom) / 2.0);
    constrain_crop(
        &Crop {
            left: cx - nw / 2.0,
            right: cx + nw / 2.0,
            top: cy - nh / 2.0,
            bottom: cy + nh / 2.0,
            angle: crop.angle,
        },
        display,
    )
}

/// Straighten to `angle` degrees: the largest crop with the chosen aspect that fits, like
/// turning the Angle slider with Constrain to image on.
pub fn set_angle(crop: &Crop, angle: f32, aspect: Option<f32>, display: (u32, u32)) -> Crop {
    let angle = angle.clamp(limits::ANGLE.0, limits::ANGLE.1);
    let aspect = aspect.or_else(|| {
        let (w, h) = (crop.right - crop.left, crop.bottom - crop.top);
        Some(w * display.0 as f32 / (h * display.1 as f32).max(1e-6))
    });
    largest_crop(angle, aspect, display)
}

/// The straighten angle that makes a line drawn from `a` to `b` (0..1 of the canvas as shown
/// with `crop.angle` applied) level or plumb, whichever it is closer to.
pub fn angle_from_line(crop: &Crop, a: (f32, f32), b: (f32, f32), display: (u32, u32)) -> f32 {
    let dx = (b.0 - a.0) * display.0 as f32;
    let dy = (b.1 - a.1) * display.1 as f32;
    if dx.abs() < 1e-6 && dy.abs() < 1e-6 {
        return crop.angle;
    }
    // Screen angle of the line (y down), folded to the nearest axis.
    let mut tilt = dy.atan2(dx).to_degrees();
    while tilt > 45.0 {
        tilt -= 90.0;
    }
    while tilt <= -45.0 {
        tilt += 90.0;
    }
    // Turning the picture by -tilt levels the line.
    (crop.angle - tilt).clamp(limits::ANGLE.0, limits::ANGLE.1)
}

/// The rule-of-thirds lines of `crop`, as x positions then y positions.
pub fn thirds(crop: &Crop) -> ([f32; 2], [f32; 2]) {
    let (w, h) = (crop.right - crop.left, crop.bottom - crop.top);
    (
        [crop.left + w / 3.0, crop.left + 2.0 * w / 3.0],
        [crop.top + h / 3.0, crop.top + 2.0 * h / 3.0],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rawlab_core::develop::geometry::crop_fits;

    const D: (u32, u32) = (600, 400);

    fn crop(l: f32, t: f32, r: f32, b: f32) -> Crop {
        Crop {
            left: l,
            top: t,
            right: r,
            bottom: b,
            angle: 0.0,
        }
    }

    fn pixel_aspect(c: &Crop) -> f32 {
        (c.right - c.left) * D.0 as f32 / ((c.bottom - c.top) * D.1 as f32)
    }

    #[test]
    fn handles_are_found_at_edges_corners_and_inside() {
        let c = crop(0.2, 0.2, 0.8, 0.8);
        let t = (0.02, 0.02);
        assert_eq!(hit_handle(&c, (0.2, 0.2), t), Some(Handle::TopLeft));
        assert_eq!(hit_handle(&c, (0.81, 0.79), t), Some(Handle::BottomRight));
        assert_eq!(hit_handle(&c, (0.5, 0.21), t), Some(Handle::Top));
        assert_eq!(hit_handle(&c, (0.19, 0.5), t), Some(Handle::Left));
        assert_eq!(hit_handle(&c, (0.5, 0.5), t), Some(Handle::Body));
        assert_eq!(hit_handle(&c, (0.05, 0.5), t), None);
    }

    #[test]
    fn free_edge_drag_moves_one_side_and_stays_in_the_canvas() {
        let c = drag_crop(&Crop::default(), Handle::Left, (0.25, 0.3), None, D);
        assert_eq!(c, crop(0.25, 0.0, 1.0, 1.0));
        let c = drag_crop(&crop(0.2, 0.2, 0.8, 0.8), Handle::Right, (0.5, 0.0), None, D);
        assert_eq!(c.right, 1.0);
        // Never narrower than the minimum.
        let c = drag_crop(&crop(0.2, 0.2, 0.8, 0.8), Handle::Right, (-1.0, 0.0), None, D);
        assert!((c.right - c.left - MIN_CROP_SIDE).abs() < 1e-6);
    }

    #[test]
    fn corner_drag_keeps_the_aspect_and_anchors_the_opposite_corner() {
        let start = crop(0.0, 0.0, 1.0, 1.0);
        let c = drag_crop(&start, Handle::BottomRight, (-0.5, -0.1), Some(1.5), D);
        assert!((pixel_aspect(&c) - 1.5).abs() < 1e-3, "{c:?}");
        assert_eq!((c.left, c.top), (0.0, 0.0));
        let c = drag_crop(&start, Handle::TopLeft, (0.3, 0.0), Some(1.0), D);
        assert!((pixel_aspect(&c) - 1.0).abs() < 1e-3, "{c:?}");
        assert_eq!((c.right, c.bottom), (1.0, 1.0));
    }

    #[test]
    fn body_drag_moves_without_resizing_and_stops_at_the_edge() {
        let start = crop(0.2, 0.2, 0.6, 0.6);
        let c = drag_crop(&start, Handle::Body, (0.1, -0.1), None, D);
        assert!((c.left - 0.3).abs() < 1e-6 && (c.top - 0.1).abs() < 1e-6);
        assert!((c.right - c.left - 0.4).abs() < 1e-6);
        let c = drag_crop(&start, Handle::Body, (5.0, 5.0), None, D);
        assert!((c.right - 1.0).abs() < 1e-6 && (c.bottom - 1.0).abs() < 1e-6);
    }

    #[test]
    fn straightened_drag_stays_on_the_photo() {
        let start = set_angle(&Crop::default(), 6.0, None, D);
        assert!(crop_fits(&start, D));
        let c = drag_crop(&start, Handle::TopLeft, (-0.3, -0.3), None, D);
        assert!(crop_fits(&c, D), "{c:?}");
        // A move that would leave the photo is refused.
        let moved = drag_crop(&start, Handle::Body, (0.2, 0.0), None, D);
        assert!(crop_fits(&moved, D));
    }

    #[test]
    fn aspect_choices() {
        assert_eq!(Aspect::Free.ratio(D, false), None);
        assert_eq!(Aspect::Original.ratio(D, false), Some(1.5));
        assert_eq!(Aspect::Ratio(16, 9).ratio(D, true), Some(9.0 / 16.0));
        assert_eq!(Aspect::Ratio(5, 4).ratio(D, false), Some(1.25));
        let c = apply_aspect(&Crop::default(), Some(1.0), D);
        assert!((pixel_aspect(&c) - 1.0).abs() < 1e-3);
        assert!((c.bottom - c.top - 1.0).abs() < 1e-6, "as tall as fits");
        assert_eq!(
            apply_aspect(&crop(0.1, 0.1, 0.5, 0.9), None, D),
            crop(0.1, 0.1, 0.5, 0.9)
        );
    }

    #[test]
    fn angle_change_keeps_aspect_and_fits() {
        let c = set_angle(&Crop::default(), 10.0, Some(1.5), D);
        assert_eq!(c.angle, 10.0);
        assert!(crop_fits(&c, D));
        assert!((pixel_aspect(&c) - 1.5).abs() < 0.01);
        assert_eq!(set_angle(&Crop::default(), 99.0, None, D).angle, 45.0);
        // Back to 0 gives the full frame again.
        let back = set_angle(&c, 0.0, Some(1.5), D);
        assert!((back.right - back.left - 1.0).abs() < 1e-4);
    }

    #[test]
    fn drawn_line_levels_the_horizon() {
        let level = Crop::default();
        // A horizon rising 10 px over 100 px to the right (screen y down) tilts by about -5.7°.
        let a = angle_from_line(&level, (0.0, 0.5), (100.0 / 600.0, 0.5 - 10.0 / 400.0), D);
        assert!((a - 5.71).abs() < 0.05, "{a}");
        // A nearly vertical line is made plumb.
        let a = angle_from_line(&level, (0.5, 0.0), (0.5 + 5.0 / 600.0, 100.0 / 400.0), D);
        assert!((a - 2.86).abs() < 0.05, "{a}");
        // Adds to the angle already set.
        let tilted = Crop {
            angle: 2.0,
            ..Default::default()
        };
        assert!((angle_from_line(&tilted, (0.0, 0.5), (1.0, 0.5), D) - 2.0).abs() < 1e-5);
    }

    #[test]
    fn thirds_divide_the_crop() {
        let (x, y) = thirds(&crop(0.0, 0.3, 0.9, 0.6));
        assert!((x[0] - 0.3).abs() < 1e-6 && (x[1] - 0.6).abs() < 1e-6);
        assert!((y[0] - 0.4).abs() < 1e-6 && (y[1] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn drags_resize_and_lines_straighten_on_release() {
        let d = CropDrag {
            handle: Some(Handle::Right),
            start: Crop::default(),
            origin: (1.0, 0.5),
            current: (0.75, 0.5),
        };
        assert!((d.crop(None, D).right - 0.75).abs() < 1e-6);
        assert_eq!(d.release(None, D), d.crop(None, D));
        let line = CropDrag {
            handle: None,
            start: Crop::default(),
            origin: (0.0, 0.5),
            current: (100.0 / 600.0, 0.5 - 10.0 / 400.0),
        };
        assert_eq!(line.crop(None, D), Crop::default(), "nothing moves while drawing");
        let done = line.release(None, D);
        assert!((done.angle - 5.71).abs() < 0.05);
        assert!(crop_fits(&done, D));
    }

    #[test]
    fn canvas_recipe_keeps_the_angle_and_edits_but_not_the_rectangle() {
        let r = rawlab_core::EditRecipe {
            exposure: 1.0,
            crop: Crop {
                left: 0.3,
                angle: 4.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let c = canvas_recipe(&r);
        assert_eq!(c.exposure, 1.0);
        assert_eq!(c.crop.angle, 4.0);
        assert_eq!(c.crop.left, 0.0);
    }

    #[test]
    fn tool_remembers_the_crop_to_restore() {
        let mut t = CropTool::default();
        let c = crop(0.1, 0.1, 0.9, 0.9);
        t.open(c);
        assert!(t.active);
        assert_eq!(t.original, c);
        t.close();
        assert!(!t.active && t.drag.is_none());
    }
}
