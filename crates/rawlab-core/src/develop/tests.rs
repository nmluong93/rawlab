//! Tests for the develop math and the CPU reference pipeline.

use super::*;
use crate::color;
use crate::decode::Orientation;
use crate::local::LocalSample;
use crate::recipe::{EditRecipe, HslBand, ProcessVersion};
use crate::synthetic::{flat_frame, gradient_frame};

#[test]
fn demosaic_recovers_flat_color() {
    let f = flat_frame(8, 6, [0.2, 0.5, 0.8]);
    for px in demosaic_bilinear(&f) {
        assert!((px[0] - 0.2).abs() < 1e-3 && (px[1] - 0.5).abs() < 1e-3 && (px[2] - 0.8).abs() < 1e-3);
    }
}

#[test]
fn neutral_tone_is_near_identity_below_shoulder() {
    let p = DevelopParams::resolve(&flat_frame(2, 2, [0.0; 3]), &EditRecipe::default());
    for v in [0.0, 0.1, 0.3, 0.5, 0.7, 0.84] {
        assert!((tone_v1(v, &p) - v).abs() < 1e-3, "{v}");
    }
    assert!(tone_v1(2.0, &p) < 1.0);
}

#[test]
fn sliders_move_in_the_right_direction() {
    let f = flat_frame(2, 2, [0.0; 3]);
    let base = DevelopParams::resolve(&f, &EditRecipe::default());
    let with = |r: EditRecipe| DevelopParams::resolve(&f, &r);
    let p = with(EditRecipe {
        shadows: 100.0,
        ..Default::default()
    });
    assert!(tone_v1(0.25, &p) > tone_v1(0.25, &base));
    let p = with(EditRecipe {
        highlights: -100.0,
        ..Default::default()
    });
    assert!(tone_v1(0.75, &p) < tone_v1(0.75, &base));
    let p = with(EditRecipe {
        contrast: 100.0,
        ..Default::default()
    });
    assert!(tone_v1(0.2, &p) < 0.2 && tone_v1(0.8, &p) > tone_v1(0.8, &base) - 0.05);
    let p = with(EditRecipe {
        blacks: -100.0,
        ..Default::default()
    });
    assert!(tone_v1(0.1, &p) < 0.1);
}

fn tone_params(process_version: u32, whites: f32, blacks: f32) -> DevelopParams {
    let r = EditRecipe {
        process_version,
        whites,
        blacks,
        ..Default::default()
    };
    DevelopParams::resolve(&flat_frame(2, 2, [0.0; 3]), &r)
}

#[test]
fn params_carry_the_recipe_process_version() {
    assert_eq!(tone_params(1, 0.0, 0.0).process, ProcessVersion::V1);
    assert_eq!(tone_params(2, 0.0, 0.0).process, ProcessVersion::V2);
    assert_eq!(
        DevelopParams::resolve(&flat_frame(2, 2, [0.0; 3]), &EditRecipe::default()).process,
        ProcessVersion::CURRENT
    );
}

#[test]
fn version_1_recipes_keep_the_version_1_tone() {
    for (w, b) in [(0.0, 0.0), (100.0, -100.0), (-60.0, 40.0)] {
        let p = tone_params(1, w, b);
        for v in [0.0, 0.05, 0.1, 0.3, 0.6, 0.9, 1.2] {
            assert_eq!(tone(v, &p).to_bits(), tone_v1(v, &p).to_bits(), "{v}");
        }
    }
    // Version 1 Blacks barely moves black: the weak slider that version 2 fixes.
    assert!(tone_v1(0.15, &tone_params(1, 0.0, -100.0)) > 0.09);
}

#[test]
fn version_2_neutral_tone_is_identity_below_the_shoulder() {
    let p = tone_params(2, 0.0, 0.0);
    for v in [0.0, 0.1, 0.3, 0.5, 0.7, 0.85] {
        assert!((tone_v2(v, &p) - v).abs() < 1e-6, "{v}");
    }
}

#[test]
fn version_2_blacks_crushes_and_lifts_the_black_point() {
    let crush = tone_params(2, 0.0, -100.0);
    // The darkest tones go to pure black, and deep shadows move far more than in version 1.
    assert_eq!(tone_v2(0.05, &crush), 0.0);
    assert_eq!(tone_v2(0.1, &crush), 0.0);
    let v1_drop = 0.2 - tone_v1(0.2, &tone_params(1, 0.0, -100.0));
    let v2_drop = 0.2 - tone_v2(0.2, &crush);
    assert!(v2_drop > 2.5 * v1_drop, "v1 {v1_drop} v2 {v2_drop}");
    // +100 lifts black to a matte grey.
    assert!((tone_v2(0.0, &tone_params(2, 0.0, 100.0)) - 0.2).abs() < 1e-6);
    // Midtones and highlights are left alone.
    assert!((tone_v2(0.6, &crush) - 0.6).abs() < 1e-6);
}

#[test]
fn version_2_shoulder_reaches_white_and_whites_can_clip() {
    let p = tone_params(2, 0.0, 0.0);
    assert_eq!(tone_v2(1.16, &p), 1.0);
    assert_eq!(tone_v2(3.0, &p), 1.0);
    // Version 1 only approaches white: the same input stays visibly grey.
    assert!(tone_v1(1.16, &tone_params(1, 0.0, 0.0)) < 0.99);
    // Whites +100 takes the brightest tones to white; -100 pulls them well down.
    assert!(tone_v2(0.95, &tone_params(2, 100.0, 0.0)) >= 0.999);
    assert!(tone_v1(0.95, &tone_params(1, 100.0, 0.0)) < 0.97);
    assert!(tone_v2(0.95, &tone_params(2, -100.0, 0.0)) < 0.8);
}

#[test]
fn version_2_tone_keeps_rising_for_every_whites_and_blacks() {
    for w in [-100.0, -50.0, 0.0, 50.0, 100.0] {
        for b in [-100.0, -50.0, 0.0, 50.0, 100.0] {
            let p = tone_params(2, w, b);
            let mut last = tone_v2(0.0, &p);
            for i in 1..=300 {
                let v = tone_v2(i as f32 / 200.0, &p);
                assert!(v >= last - 1e-6, "whites {w} blacks {b} at {i}: {last} -> {v}");
                last = v;
            }
        }
    }
}

#[test]
fn exposure_plus_one_doubles_mid_grey() {
    // Without a profile's base curve, which adds midtone contrast on purpose.
    let f = flat_frame(2, 2, [0.1, 0.1, 0.1]);
    let flat = EditRecipe {
        profile: crate::recipe::Profile::CameraMatrix,
        ..Default::default()
    };
    let p0 = DevelopParams::resolve(&f, &flat);
    let p1 = DevelopParams::resolve(
        &f,
        &EditRecipe {
            exposure: 1.0,
            ..flat.clone()
        },
    );
    let a = develop_pixel([0.1; 3], &p0);
    let b = develop_pixel([0.1; 3], &p1);
    assert!((b[1] / a[1] - 2.0).abs() < 0.02, "{a:?} {b:?}");
}

#[test]
fn grey_stays_grey() {
    let f = flat_frame(2, 2, [0.0; 3]);
    let p = DevelopParams::resolve(
        &f,
        &EditRecipe {
            contrast: 40.0,
            shadows: 30.0,
            ..Default::default()
        },
    );
    let out = develop_pixel([0.3, 0.3, 0.3], &p);
    assert!(
        (out[0] - out[1]).abs() < 1e-3 && (out[1] - out[2]).abs() < 1e-3,
        "{out:?}"
    );
}

#[test]
fn render_respects_rotation() {
    let mut f = flat_frame(6, 4, [0.3, 0.3, 0.3]);
    f.orientation = Orientation::Rotate90;
    let img = render_cpu(&f, &EditRecipe::default());
    assert_eq!((img.width, img.height), (4, 6));
    assert_eq!(img.pixels.len(), 4 * 6 * 3);
}

fn params(r: EditRecipe) -> DevelopParams {
    DevelopParams::resolve(&flat_frame(2, 2, [0.0; 3]), &r)
}

/// Oklab chroma and hue (degrees) of a linear sRGB color.
fn lch(rgb: [f32; 3]) -> (f32, f32, f32) {
    let [l, a, b] = color::srgb_to_oklab(rgb);
    let h = b.atan2(a).to_degrees();
    (l, (a * a + b * b).sqrt(), if h < 0.0 { h + 360.0 } else { h })
}

#[test]
fn small_angle_sin_cos_is_accurate() {
    for i in -120..=120 {
        let x = i as f32 / 100.0;
        let (s, c) = sin_cos_small(x);
        assert!((s - x.sin()).abs() < 1e-6 && (c - x.cos()).abs() < 1e-6, "{x}");
    }
}

#[test]
fn rounds_like_half_float() {
    // Half floats have 11 significant bits: 1 + 2^-10 is representable, 1 + 2^-12 is not.
    assert_eq!(round_to_f16(1.0 + 1.0 / 1024.0), 1.0 + 1.0 / 1024.0);
    assert_eq!(round_to_f16(1.0 + 1.0 / 4096.0), 1.0);
    assert_eq!(round_to_f16(1.0 + 3.0 / 2048.0), 1.0 + 2.0 / 1024.0); // tie rounds to even
    assert_eq!(round_to_f16(0.0), 0.0);
    assert!((round_to_f16(0.123_456) - 0.123_456).abs() < 0.123_456 / 2048.0);
}

#[test]
fn new_controls_at_default_change_nothing() {
    let p = params(EditRecipe::default());
    assert!(!p.curve_on && !p.color_on);
    // With the stages forced on, neutral settings still give the same pixel.
    let mut forced = p.clone();
    forced.curve_on = true;
    forced.color_on = true;
    for cam in [[0.1, 0.2, 0.3], [0.5, 0.5, 0.5], [0.9, 0.4, 0.05]] {
        let a = develop_pixel(cam, &p);
        let b = develop_pixel(cam, &forced);
        for c in 0..3 {
            assert!((a[c] - b[c]).abs() < 1e-4, "{cam:?}: {a:?} vs {b:?}");
        }
    }
}

#[test]
fn hsl_weights_cover_the_wheel() {
    for d in 0..360 {
        let (i, j, wi, wj) = hsl_weights(d as f32);
        assert!((wi + wj - 1.0).abs() < 1e-5 && j == (i + 1) % 8, "{d}");
    }
    assert_eq!(hsl_weights(29.0).0, 0);
    assert_eq!(hsl_weights(264.0), (5, 6, 1.0, 0.0));
    // Hues just below red's centre wrap to the magenta-red segment.
    let (i, j, _, wj) = hsl_weights(10.0);
    assert_eq!((i, j), (7, 0));
    assert!(wj > 0.5);
}

#[test]
fn saturation_and_vibrance_change_chroma() {
    let px = [0.6, 0.3, 0.2];
    let (_, c0, _) = lch(px);
    let more = adjust_color(
        px,
        &params(EditRecipe {
            saturation: 50.0,
            ..Default::default()
        }),
    );
    assert!((lch(more).1 / c0 - 1.5).abs() < 0.01);
    let grey = adjust_color(
        px,
        &params(EditRecipe {
            saturation: -100.0,
            ..Default::default()
        }),
    );
    assert!(lch(grey).1 < 1e-3);

    // Vibrance boosts muted colors more than vivid ones.
    let muted = [0.35, 0.3, 0.4];
    let vivid = [0.9, 0.05, 0.6];
    let v = params(EditRecipe {
        vibrance: 100.0,
        ..Default::default()
    });
    let gain = |px: [f32; 3]| lch(adjust_color(px, &v)).1 / lch(px).1;
    assert!(gain(muted) > gain(vivid) + 0.2, "{} {}", gain(muted), gain(vivid));
    let less = params(EditRecipe {
        vibrance: -100.0,
        ..Default::default()
    });
    assert!(lch(adjust_color(muted, &less)).1 < lch(muted).1 * 0.5);
}

#[test]
fn vibrance_protects_skin_tones() {
    let v = params(EditRecipe {
        vibrance: 100.0,
        ..Default::default()
    });
    // Two colors with similar chroma: a skin tone (hue near 60) and a muted blue.
    let skin = [0.45, 0.3, 0.22];
    let blue = [0.22, 0.28, 0.45];
    let gain = |px: [f32; 3]| lch(adjust_color(px, &v)).1 / lch(px).1;
    assert!(gain(skin) < gain(blue), "{} {}", gain(skin), gain(blue));
}

#[test]
fn color_mixer_moves_only_its_range() {
    let mut r = EditRecipe::default();
    r.hsl[5] = HslBand {
        hue: 0.0,
        saturation: -100.0,
        luminance: -100.0,
    };
    let p = params(r);
    let blue = [0.05, 0.1, 0.8];
    let red = [0.8, 0.05, 0.05];
    let (bl, bc, _) = lch(blue);
    let (l2, c2, _) = lch(adjust_color(blue, &p));
    assert!(c2 < bc * 0.2 && l2 < bl * 0.7, "{bc} -> {c2}, {bl} -> {l2}");
    let red_out = adjust_color(red, &p);
    for c in 0..3 {
        assert!((red_out[c] - red[c]).abs() < 1e-4, "{red_out:?}");
    }
    // Greys have no hue, so the luminance slider leaves them alone.
    let g = adjust_color([0.3; 3], &p);
    assert!((g[0] - 0.3).abs() < 1e-4 && (g[2] - 0.3).abs() < 1e-4, "{g:?}");
}

#[test]
fn hue_slider_moves_toward_the_neighbour() {
    let red = [0.8, 0.05, 0.05];
    let (_, _, h0) = lch(red);
    let mut r = EditRecipe::default();
    r.hsl[0].hue = 100.0;
    let (_, _, up) = lch(adjust_color(red, &params(r.clone())));
    r.hsl[0].hue = -100.0;
    let (_, _, down) = lch(adjust_color(red, &params(r)));
    assert!(up > h0 + 10.0, "toward orange: {h0} -> {up}");
    let down = if down > 180.0 { down - 360.0 } else { down };
    assert!(down < h0 - 10.0, "toward magenta: {h0} -> {down}");
}

#[test]
fn tone_curve_applies_in_develop() {
    let mut r = EditRecipe::default();
    r.tone_curve.point = vec![
        crate::CurvePoint { x: 0.0, y: 0.0 },
        crate::CurvePoint { x: 128.0, y: 170.0 },
        crate::CurvePoint { x: 255.0, y: 255.0 },
    ];
    let base = develop_pixel([0.1; 3], &params(EditRecipe::default()));
    let lifted = develop_pixel([0.1; 3], &params(r));
    assert!(lifted[1] > base[1] * 1.2, "{base:?} {lifted:?}");
    assert!(
        (lifted[0] - lifted[2]).abs() < 1e-4,
        "master curve keeps greys grey"
    );
}

#[test]
fn clarity_and_texture_scale_local_detail() {
    let cam = [0.3, 0.3, 0.3];
    // This pixel is half a stop brighter than its blurred surroundings.
    let lp = 0.3f32.log2();
    let ls = LocalSample {
        clarity_base: lp - 0.5,
        texture_base: lp - 0.5,
        haze: 0.0,
        ..Default::default()
    };
    let base = develop_pixel_local(cam, ls, &params(EditRecipe::default()));
    let more = |r: EditRecipe| develop_pixel_local(cam, ls, &params(r))[1];
    assert!(
        more(EditRecipe {
            clarity: 100.0,
            ..Default::default()
        }) > base[1] + 0.02
    );
    assert!(
        more(EditRecipe {
            clarity: -100.0,
            ..Default::default()
        }) < base[1] - 0.02
    );
    assert!(
        more(EditRecipe {
            texture: 100.0,
            ..Default::default()
        }) > base[1] + 0.02
    );
    // A pixel that matches its surroundings is left alone.
    let flat = LocalSample {
        clarity_base: lp,
        texture_base: lp,
        haze: 0.0,
        ..Default::default()
    };
    let c = develop_pixel_local(
        cam,
        flat,
        &params(EditRecipe {
            clarity: 100.0,
            texture: 100.0,
            ..Default::default()
        }),
    );
    assert!((c[1] - develop_pixel(cam, &params(EditRecipe::default()))[1]).abs() < 1e-5);
}

#[test]
fn dehaze_removes_and_adds_haze() {
    let cam = [0.5, 0.55, 0.6];
    let hazy = LocalSample {
        clarity_base: 0.0,
        texture_base: 0.0,
        haze: 0.45,
        ..Default::default()
    };
    let p0 = params(EditRecipe::default());
    let rgb = [0.5, 0.55, 0.6];
    let base = apply_local(rgb, cam, hazy, &DevelopParams { local_on: true, ..p0 });
    let clear = apply_local(
        rgb,
        cam,
        hazy,
        &params(EditRecipe {
            dehaze: 100.0,
            ..Default::default()
        }),
    );
    let more = apply_local(
        rgb,
        cam,
        hazy,
        &params(EditRecipe {
            dehaze: -100.0,
            ..Default::default()
        }),
    );
    let spread = |c: [f32; 3]| c[2] - c[0];
    assert!(clear[1] < base[1], "dehaze darkens the haze veil");
    assert!(
        spread(clear) > spread(base) * 1.2,
        "and brings back color contrast"
    );
    assert!(spread(more) < spread(base), "negative dehaze washes colors out");
    // No haze, nothing to remove.
    let clean = LocalSample { haze: 0.0, ..hazy };
    let c = apply_local(
        rgb,
        cam,
        clean,
        &params(EditRecipe {
            dehaze: 100.0,
            ..Default::default()
        }),
    );
    assert!((c[1] - rgb[1]).abs() < 1e-6);
}

#[test]
fn local_controls_off_render_like_before() {
    let p = params(EditRecipe::default());
    assert!(!p.local_on);
    let ls = LocalSample {
        clarity_base: -3.0,
        texture_base: 1.0,
        haze: 0.9,
        ..Default::default()
    };
    assert_eq!(
        develop_pixel_local([0.2, 0.3, 0.4], ls, &p),
        develop_pixel([0.2, 0.3, 0.4], &p)
    );
}

#[test]
fn version_6_color_noise_reduction_reads_the_guides() {
    let with = |process_version: u32, color: f32| {
        params(EditRecipe {
            process_version,
            noise_reduction: crate::recipe::NoiseReduction {
                color,
                luminance: 40.0,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    assert!(with(6, 25.0).needs_guides());
    assert!(!with(6, 25.0).local_on, "the local stage stays off");
    assert!(!with(6, 0.0).needs_guides(), "luminance alone reads no guide");
    assert!(!with(5, 25.0).needs_guides());
}

#[test]
fn a_mask_with_clarity_or_dehaze_turns_the_guides_on() {
    use crate::recipe::{LocalAmounts, Mask, MaskShape};
    let mask = |amounts| Mask {
        name: "M".into(),
        shape: MaskShape::Linear {
            start: [0.5, 0.0],
            end: [0.5, 1.0],
        },
        amounts,
        refine: Default::default(),
    };
    let with = |amounts| {
        params(EditRecipe {
            masks: vec![mask(amounts)],
            ..Default::default()
        })
        .local_on
    };
    assert!(
        !with(LocalAmounts {
            highlights: 50.0,
            ..Default::default()
        }),
        "highlights need no guides"
    );
    assert!(with(LocalAmounts {
        clarity: 30.0,
        ..Default::default()
    }));
    assert!(with(LocalAmounts {
        dehaze: -20.0,
        ..Default::default()
    }));
}

#[test]
fn clarity_adds_contrast_to_a_cpu_render() {
    // A gradient frame: Clarity raises local contrast, so neighbouring pixels differ more.
    let f = crate::synthetic::gradient_frame(64, 48);
    let base = render_cpu(&f, &EditRecipe::default());
    let clar = render_cpu(
        &f,
        &EditRecipe {
            clarity: 100.0,
            ..Default::default()
        },
    );
    assert_eq!(base.pixels.len(), clar.pixels.len());
    assert_ne!(base.pixels, clar.pixels);
}

#[test]
fn crop_renders_its_part_of_the_full_picture() {
    let frame = gradient_frame(40, 20);
    let full = render_cpu(&frame, &EditRecipe::default());
    let crop = crate::recipe::Crop {
        left: 0.25,
        top: 0.5,
        right: 0.75,
        bottom: 1.0,
        angle: 0.0,
    };
    let cropped = render_cpu(
        &frame,
        &EditRecipe {
            crop,
            ..Default::default()
        },
    );
    assert_eq!((cropped.width, cropped.height), (20, 10));
    for y in 0..10usize {
        for x in 0..20usize {
            for c in 0..3 {
                let a = cropped.pixels[(y * 20 + x) * 3 + c];
                let b = full.pixels[((y + 10) * 40 + x + 10) * 3 + c];
                assert!(a.abs_diff(b) <= 1, "({x}, {y}) {a} vs {b}");
            }
        }
    }
}

#[test]
fn straightened_full_frame_shows_black_off_the_photo_and_constrained_does_not() {
    let frame = flat_frame(60, 40, [0.5; 3]);
    let tilted = crate::recipe::Crop {
        angle: 10.0,
        ..Default::default()
    };
    let px = |c: crate::recipe::Crop| {
        render_cpu(
            &frame,
            &EditRecipe {
                crop: c,
                ..Default::default()
            },
        )
    };
    let raw = px(tilted);
    assert_eq!(&raw.pixels[..3], &[0, 0, 0], "corner is off the photo");
    let fitted = px(super::geometry::constrain_crop(&tilted, (60, 40)));
    assert!(
        fitted.pixels.chunks(3).all(|p| p[0] > 50),
        "no black corners once constrained"
    );
}

#[test]
fn zoom_window_is_a_full_resolution_part() {
    let frame = gradient_frame(40, 20);
    let view = ViewOptions {
        window: [0.5, 0.0, 1.0, 0.5],
        show_clipping: false,
    };
    let part = render_cpu_view(&frame, &EditRecipe::default(), &view);
    assert_eq!((part.width, part.height), (20, 10));
    let full = render_cpu(&frame, &EditRecipe::default());
    assert_eq!(&part.pixels[..3], &full.pixels[20 * 3..20 * 3 + 3]);
}

#[test]
fn version_5_tone_leaves_highlights_and_shadows_to_the_local_stage() {
    let p = |h: f32, s: f32| DevelopParams {
        highlights: h,
        shadows: s,
        ..params(EditRecipe::default())
    };
    for v in [0.1, 0.3, 0.6, 0.8] {
        assert_eq!(tone_v5(v, &p(-1.0, 1.0)), tone_v5(v, &p(0.0, 0.0)));
        assert_eq!(tone_v5(v, &p(0.0, 0.0)), tone_v2(v, &p(0.0, 0.0)));
    }
    assert_ne!(tone_v2(0.8, &p(-1.0, 0.0)), tone_v2(0.8, &p(0.0, 0.0)));
}

/// A gray photo, brighter on the right half, with a dark dot left of centre.
fn dotted_frame() -> crate::decode::RawFrame {
    crate::synthetic::pattern_frame(120, 80, |x, y| {
        let dot = (x as f32 - 36.0).hypot(y as f32 - 40.0) < 4.0;
        let v = if x < 60 { 0.2 } else { 0.35 };
        [if dot { 0.02 } else { v }; 3]
    })
}

fn pixel_at(img: &Rgb8Image, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * img.width + x) * 3) as usize;
    [img.pixels[i], img.pixels[i + 1], img.pixels[i + 2]]
}

#[test]
fn spot_heal_removes_a_dot_and_matches_the_surroundings() {
    use crate::recipe::{Spot, SpotMode};
    let f = dotted_frame();
    let before = render_cpu(&f, &EditRecipe::default());
    let around = pixel_at(&before, 36, 52);
    assert!(pixel_at(&before, 36, 40)[0] + 20 < around[0], "the dot is dark");
    // Source in the brighter half: heal matches it to the darker surroundings.
    let spot = |mode| Spot {
        mode,
        at: [0.3, 0.5],
        source: [0.75, 0.5],
        radius: 0.1,
        feather: 0.3,
        opacity: 1.0,
    };
    let heal = EditRecipe {
        spots: vec![spot(SpotMode::Heal)],
        ..EditRecipe::default()
    };
    let healed = render_cpu(&f, &heal);
    let c = pixel_at(&healed, 36, 40);
    for ch in 0..3 {
        assert!(c[ch].abs_diff(around[ch]) <= 2, "{c:?} vs {around:?}");
    }
    // Clone copies the brighter source as it is.
    let clone = EditRecipe {
        spots: vec![spot(SpotMode::Clone)],
        ..EditRecipe::default()
    };
    let cloned = render_cpu(&f, &clone);
    assert_eq!(pixel_at(&cloned, 36, 40), pixel_at(&before, 90, 40));
    // Far from the spot nothing changes.
    assert_eq!(pixel_at(&healed, 5, 5), pixel_at(&before, 5, 5));
}

#[test]
fn srgb_export_renders_bit_for_bit_like_before_color_spaces() {
    let f = gradient_frame(48, 32);
    let r = EditRecipe {
        exposure: 1.5,
        effects: crate::recipe::Effects {
            vignette_amount: -60.0,
            vignette_highlights: 40.0,
            grain_amount: 30.0,
            ..Default::default()
        },
        ..EditRecipe::default()
    };
    assert_eq!(
        render_cpu_in(&f, &r, OutputSpace::Srgb).pixels,
        render_cpu(&f, &r).pixels
    );
    assert_ne!(
        render_cpu_in(&f, &r, OutputSpace::AdobeRgb).pixels,
        render_cpu(&f, &r).pixels
    );
}
