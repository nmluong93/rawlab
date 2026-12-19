//! A Lightroom crop to a rawlab [`Crop`].
//!
//! Lightroom stores the crop as two opposite corners of the crop rectangle, `(CropLeft,
//! CropTop)` and `(CropRight, CropBottom)`, in 0..1 coordinates of the image as stored in the
//! file (before its orientation is applied), and `CropAngle`, the rectangle's rotation about
//! its own centre, positive clockwise. rawlab instead turns the upright picture by
//! [`Crop::angle`] (positive clockwise) about the photo's centre and crops an upright
//! rectangle. A rectangle turned clockwise over the picture shows the picture turned
//! counterclockwise, so the rawlab angle is the Lightroom angle with its sign changed (and the
//! sign changes again for a mirrored orientation).

use super::settings::LrSettings;
use crate::decode::Orientation;
use crate::recipe::Crop;

/// The stored image's width / height when it is not known (most cameras are 3:2).
pub(super) const DEFAULT_ASPECT: f32 = 1.5;

/// The keys that make up a crop, read here rather than by the slider mapping.
pub(super) const CROP_KEYS: [&str; 10] = [
    "HasCrop",
    "CropTop",
    "CropLeft",
    "CropBottom",
    "CropRight",
    "CropAngle",
    "CropConstrainToWarp",
    "CropWidth",
    "CropHeight",
    "CropUnit",
];

/// The crop in `lr`, for a photo whose file has `orientation` and whose stored image is
/// `aspect` (width / height, before orientation) wide. `None` when the settings have no crop.
pub(super) fn crop_from_lightroom(lr: &LrSettings, orientation: Orientation, aspect: f32) -> Option<Crop> {
    if lr.number("HasCrop") == Some(0.0) {
        return None;
    }
    let left = lr.number("CropLeft")?;
    let top = lr.number("CropTop")?;
    let right = lr.number("CropRight")?;
    let bottom = lr.number("CropBottom")?;
    let lr_angle = lr.number("CropAngle").unwrap_or(0.0);
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.5
    };

    // In stored pixels (height 1): the rectangle's centre and its half size along its own axes.
    let (w, h) = (aspect, 1.0);
    let centre = [(left + right) / 2.0 * w, (top + bottom) / 2.0 * h];
    let half_diag = [(right - left) / 2.0 * w, (bottom - top) / 2.0 * h];
    // y points down, so a positive angle in `rotate` turns clockwise on screen. The rectangle
    // is turned clockwise by the Lightroom angle; turn its diagonal back.
    let half = rotate(half_diag, -lr_angle.to_radians());
    let half = [half[0].abs(), half[1].abs()];

    // To the upright photo.
    let to_display = source_to_display(orientation);
    let c = [centre[0] / w, centre[1] / h];
    let c = [
        to_display[0][0] * c[0] + to_display[0][1] * c[1] + to_display[0][2],
        to_display[1][0] * c[0] + to_display[1][1] * c[1] + to_display[1][2],
    ];
    let (uw, uh, half) = if orientation.swaps_axes() {
        (h, w, [half[1], half[0]])
    } else {
        (w, h, half)
    };
    let upright_angle = if is_mirror(orientation) {
        -lr_angle
    } else {
        lr_angle
    };
    let angle = -upright_angle;

    // Turn the picture by `angle` about its centre; the rectangle's centre moves with it.
    let from_mid = [(c[0] - 0.5) * uw, (c[1] - 0.5) * uh];
    let moved = rotate(from_mid, angle.to_radians());
    let cx = moved[0] + uw / 2.0;
    let cy = moved[1] + uh / 2.0;
    let crop = Crop {
        left: (cx - half[0]) / uw,
        top: (cy - half[1]) / uh,
        right: (cx + half[0]) / uw,
        bottom: (cy + half[1]) / uh,
        angle,
    };
    Some(crop.clamped())
}

/// Rotate `p` by `radians` (clockwise on screen, where y points down).
fn rotate(p: [f32; 2], radians: f32) -> [f32; 2] {
    let (s, c) = radians.sin_cos();
    [c * p[0] - s * p[1], s * p[0] + c * p[1]]
}

/// Whether the orientation mirrors the picture (which reverses the turning direction).
fn is_mirror(o: Orientation) -> bool {
    let m = o.display_to_source();
    m[0][0] * m[1][1] - m[0][1] * m[1][0] < 0.0
}

/// The inverse of [`Orientation::display_to_source`]: stored 0..1 coordinates to upright ones.
/// The linear part is a signed permutation, so its inverse is its transpose.
fn source_to_display(o: Orientation) -> [[f32; 3]; 2] {
    let m = o.display_to_source();
    let (a, b, c, d) = (m[0][0], m[0][1], m[1][0], m[1][1]);
    let (tx, ty) = (m[0][2], m[1][2]);
    // Transpose of [[a, b], [c, d]] is [[a, c], [b, d]]; offset = -transpose * t.
    [[a, c, -(a * tx + c * ty)], [b, d, -(b * tx + d * ty)]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lightroom::LrValue;

    fn crop_settings(l: f32, t: f32, r: f32, b: f32, angle: f32) -> LrSettings {
        let mut s = LrSettings::default();
        for (k, v) in [
            ("HasCrop", 1.0),
            ("CropLeft", l),
            ("CropTop", t),
            ("CropRight", r),
            ("CropBottom", b),
            ("CropAngle", angle),
        ] {
            s.insert(k, LrValue::Number(f64::from(v)));
        }
        s
    }

    fn close(a: Crop, b: Crop) -> bool {
        [
            (a.left, b.left),
            (a.top, b.top),
            (a.right, b.right),
            (a.bottom, b.bottom),
            (a.angle, b.angle),
        ]
        .iter()
        .all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn a_straight_crop_carries_over_on_an_upright_photo() {
        let c =
            crop_from_lightroom(&crop_settings(0.1, 0.2, 0.9, 0.7, 0.0), Orientation::Normal, 1.5).unwrap();
        assert!(close(
            c,
            Crop {
                left: 0.1,
                top: 0.2,
                right: 0.9,
                bottom: 0.7,
                angle: 0.0
            }
        ));
    }

    #[test]
    fn a_straight_crop_follows_the_photo_orientation() {
        // Stored left strip 0.0..0.25 of the sensor; turned 90 degrees clockwise to display,
        // the sensor's left edge becomes the top.
        let s = crop_settings(0.0, 0.0, 0.25, 1.0, 0.0);
        let c = crop_from_lightroom(&s, Orientation::Rotate90, 1.5).unwrap();
        assert!(
            close(
                c,
                Crop {
                    left: 0.0,
                    top: 0.0,
                    right: 1.0,
                    bottom: 0.25,
                    angle: 0.0
                }
            ),
            "{c:?}"
        );
        let c = crop_from_lightroom(&s, Orientation::Rotate270, 1.5).unwrap();
        assert!(
            (c.top - 0.75).abs() < 1e-4 && (c.bottom - 1.0).abs() < 1e-4,
            "{c:?}"
        );
        let c = crop_from_lightroom(&s, Orientation::FlipHorizontal, 1.5).unwrap();
        assert!(
            (c.left - 0.75).abs() < 1e-4 && (c.right - 1.0).abs() < 1e-4,
            "{c:?}"
        );
    }

    #[test]
    fn an_angled_centred_crop_keeps_its_size_and_turns_the_other_way() {
        // A centred 0.5 x 0.5 (in stored units) rectangle turned 10 degrees: its corners, as
        // Lightroom stores them, are the turned rectangle's top-left and bottom-right.
        let (w, h) = (1.5f32, 1.0f32);
        let half = [0.25 * w, 0.25 * h];
        let a = 10f32.to_radians();
        let tl = rotate([-half[0], -half[1]], a);
        let br = rotate([half[0], half[1]], a);
        let s = crop_settings(
            0.5 + tl[0] / w,
            0.5 + tl[1] / h,
            0.5 + br[0] / w,
            0.5 + br[1] / h,
            10.0,
        );
        let c = crop_from_lightroom(&s, Orientation::Normal, w / h).unwrap();
        assert!(
            close(
                c,
                Crop {
                    left: 0.25,
                    top: 0.25,
                    right: 0.75,
                    bottom: 0.75,
                    angle: -10.0
                }
            ),
            "{c:?}"
        );
        let mirrored = crop_from_lightroom(&s, Orientation::FlipHorizontal, w / h).unwrap();
        assert!((mirrored.angle - 10.0).abs() < 1e-4, "{mirrored:?}");
    }

    #[test]
    fn an_off_centre_crop_moves_with_the_turned_picture() {
        // Turning the picture clockwise moves a point right of centre downwards.
        let (w, h) = (1.5f32, 1.0f32);
        let a = 5f32.to_radians();
        let centre = [0.7 * w, 0.5 * h];
        let half = [0.1 * w, 0.1 * h];
        let tl = rotate([-half[0], -half[1]], a);
        let br = rotate([half[0], half[1]], a);
        let s = crop_settings(
            (centre[0] + tl[0]) / w,
            (centre[1] + tl[1]) / h,
            (centre[0] + br[0]) / w,
            (centre[1] + br[1]) / h,
            5.0,
        );
        // rawlab turns the picture by -5 (counterclockwise): the centre moves up.
        let c = crop_from_lightroom(&s, Orientation::Normal, w / h).unwrap();
        assert!((c.top + c.bottom) / 2.0 < 0.5, "{c:?}");
        assert!(((c.right - c.left) - 0.2).abs() < 1e-4, "{c:?}");
    }

    #[test]
    fn an_angled_crop_on_a_turned_photo_swaps_its_sides_and_keeps_its_turn() {
        // A centred rectangle, 0.6 of the stored width by 0.3 of its height, turned 8 degrees,
        // on a photo stored sideways (shown turned 90 degrees clockwise).
        let (w, h) = (1.5f32, 1.0f32);
        let half = [0.3 * w, 0.15 * h];
        let a = 8f32.to_radians();
        let tl = rotate([-half[0], -half[1]], a);
        let br = rotate([half[0], half[1]], a);
        let s = crop_settings(
            0.5 + tl[0] / w,
            0.5 + tl[1] / h,
            0.5 + br[0] / w,
            0.5 + br[1] / h,
            8.0,
        );
        let c = crop_from_lightroom(&s, Orientation::Rotate90, w / h).unwrap();
        // Upright, the photo is 1.0 wide by 1.5 tall: the rectangle's long side (0.9) runs
        // down, so it spans 0.15 / 1.0 across and 0.9 / 1.5 down. Turning keeps its direction.
        let want = Crop {
            left: 0.5 - 0.15,
            top: 0.5 - 0.3,
            right: 0.5 + 0.15,
            bottom: 0.5 + 0.3,
            angle: -8.0,
        };
        assert!(close(c, want), "{c:?}");
        let t = crop_from_lightroom(&s, Orientation::Transpose, w / h).unwrap();
        assert!(
            close(t, Crop { angle: 8.0, ..want }),
            "a mirror turns the other way: {t:?}"
        );
    }

    #[test]
    fn no_crop_or_has_crop_false_reads_as_none() {
        assert_eq!(
            crop_from_lightroom(&LrSettings::default(), Orientation::Normal, 1.5),
            None
        );
        let mut s = crop_settings(0.1, 0.1, 0.9, 0.9, 0.0);
        s.insert("HasCrop", LrValue::Text("False".into()));
        assert_eq!(crop_from_lightroom(&s, Orientation::Normal, 1.5), None);
    }

    #[test]
    fn orientation_maps_invert_the_display_maps() {
        for o in [
            Orientation::Normal,
            Orientation::FlipHorizontal,
            Orientation::Rotate180,
            Orientation::FlipVertical,
            Orientation::Transpose,
            Orientation::Rotate90,
            Orientation::Transverse,
            Orientation::Rotate270,
        ] {
            let (d2s, s2d) = (o.display_to_source(), source_to_display(o));
            let p = [0.2f32, 0.7];
            let s = [
                d2s[0][0] * p[0] + d2s[0][1] * p[1] + d2s[0][2],
                d2s[1][0] * p[0] + d2s[1][1] * p[1] + d2s[1][2],
            ];
            let back = [
                s2d[0][0] * s[0] + s2d[0][1] * s[1] + s2d[0][2],
                s2d[1][0] * s[0] + s2d[1][1] * s[1] + s2d[1][2],
            ];
            assert!(
                (back[0] - p[0]).abs() < 1e-6 && (back[1] - p[1]).abs() < 1e-6,
                "{o:?}"
            );
        }
    }
}
