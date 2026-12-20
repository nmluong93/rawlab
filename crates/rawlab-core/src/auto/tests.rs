//! Tests for Auto on synthetic photos.

use super::proxy::PROXY_LONG_EDGE;
use super::*;
use crate::RawFrame;
use crate::color;
use crate::develop::render_cpu;
use crate::recipe::{EditRecipe, WhiteBalance};
use crate::synthetic::{flat_frame, pattern_frame};

/// A deterministic pseudo-random value 0..1 for a pixel.
fn noise(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// A textured scene: luminance spread over `stops` stops below `top`, in smooth 8x8 blocks,
/// with colors `chroma` away from gray (0 = gray).
fn scene(w: u32, h: u32, top: f32, stops: f32, chroma: f32) -> RawFrame {
    pattern_frame(w, h, |x, y| {
        let (bx, by) = (x / 8, y / 8);
        let l = top * (-stops * noise(bx, by)).exp2();
        let hue = noise(by + 7, bx + 3) * std::f32::consts::TAU;
        std::array::from_fn(|c| {
            let k = 1.0 + chroma * (hue + c as f32 * 2.1).cos();
            (l * k).clamp(0.0, 1.0)
        })
    })
}

fn auto(frame: &RawFrame) -> AutoSettings {
    auto_settings(&AnalysisProxy::from_frame(frame), frame, &EditRecipe::default())
}

fn with(s: &AutoSettings) -> EditRecipe {
    let mut r = EditRecipe::default();
    s.write(&mut r);
    r
}

/// Percentiles of perceptual luminance (sRGB-encoded luma) of a CPU render.
fn rendered_percentiles(frame: &RawFrame, r: &EditRecipe, ps: &[f32]) -> Vec<f32> {
    let img = render_cpu(frame, r);
    let mut v: Vec<f32> = img
        .pixels
        .chunks(3)
        .map(|p| {
            let lin: [f32; 3] = std::array::from_fn(|c| (p[c] as f32 / 255.0).powf(2.2));
            (0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]).powf(1.0 / 2.2)
        })
        .collect();
    v.sort_by(f32::total_cmp);
    ps.iter()
        .map(|p| v[((v.len() - 1) as f32 * p) as usize])
        .collect()
}

#[test]
fn proxy_keeps_color_and_size() {
    let f = flat_frame(2400, 1600, [0.2, 0.5, 0.7]);
    let p = AnalysisProxy::from_frame(&f);
    // 1200 x 800 Bayer tiles, binned 3 x 3: 400 x 266.
    let edge = PROXY_LONG_EDGE as usize;
    assert_eq!(p.pixels.len(), 400 * 266);
    assert!(400 <= edge, "fits the long edge");
    for px in &p.pixels {
        assert!((px.cam[0] - 0.2).abs() < 1e-3 && (px.cam[1] - 0.5).abs() < 1e-3);
        assert!((px.cam[2] - 0.7).abs() < 1e-3 && px.clipped == 0.0);
        assert!((0.0..=1.0).contains(&px.uv[0]) && (0.0..=1.0).contains(&px.uv[1]));
    }
}

#[test]
fn proxy_marks_clipped_photosites() {
    let p = AnalysisProxy::from_frame(&flat_frame(64, 64, [1.0, 1.0, 1.0]));
    assert!(p.pixels.iter().all(|px| px.clipped == 1.0));
}

#[test]
fn proxy_follows_the_cfa_layout_and_black_levels() {
    // GRBG with a different black level per tile position.
    let rgb = [0.2, 0.5, 0.7];
    let mut f = flat_frame(64, 48, [0.0; 3]);
    f.cfa = [1, 0, 2, 1];
    f.black = [400.0, 512.0, 600.0, 700.0];
    let range = f.white;
    for y in 0..f.height {
        for x in 0..f.width {
            let i = ((y & 1) * 2 + (x & 1)) as usize;
            let v = rgb[f.cfa[i] as usize];
            f.data[(y * f.width + x) as usize] = (f.black[i] + v * (range - f.black[i])).round() as u16;
        }
    }
    for px in &AnalysisProxy::from_frame(&f).pixels {
        assert!(
            px.cam.iter().zip(rgb).all(|(a, b)| (a - b).abs() < 1e-3),
            "{:?}",
            px.cam
        );
    }
}

#[test]
fn an_rgb_frame_gives_the_same_proxy_colors() {
    let f = crate::synthetic::rgb_frame(64, 48, |_, _| [0.2, 0.5, 0.7]);
    let p = AnalysisProxy::from_frame(&f);
    assert!(!p.is_empty());
    for px in &p.pixels {
        assert!(
            px.cam
                .iter()
                .zip([0.2, 0.5, 0.7])
                .all(|(a, b)| (a - b).abs() < 1e-3),
            "{:?}",
            px.cam
        );
    }
    let mut short = f.clone();
    short.data.truncate(64 * 48);
    assert!(
        AnalysisProxy::from_frame(&short).is_empty(),
        "too few samples for RGB"
    );
}

#[test]
fn a_fourth_cfa_color_gives_an_empty_proxy_not_a_panic() {
    let mut f = flat_frame(64, 48, [0.3; 3]);
    f.cfa = [0, 1, 3, 2];
    assert!(AnalysisProxy::from_frame(&f).is_empty());
}

#[test]
fn no_sensor_data_changes_nothing() {
    let f = scene(64, 64, 0.5, 6.0, 0.2).into_metadata();
    let p = AnalysisProxy::from_frame(&f);
    assert!(p.is_empty());
    assert_eq!(
        auto_settings(&p, &f, &EditRecipe::default()),
        AutoSettings::default()
    );
    assert_eq!(auto_white_balance(&p, &f), None);
}

#[test]
fn exposure_follows_brightness() {
    let dark = auto(&scene(256, 192, 0.25, 4.0, 0.2));
    let darker = auto(&scene(256, 192, 0.0625, 4.0, 0.2));
    let bright = auto(&scene(256, 192, 1.0, 2.0, 0.2));
    assert!(dark.exposure > 0.5, "{dark:?}");
    assert!(
        (darker.exposure - dark.exposure - 2.0).abs() < 0.15,
        "{dark:?} {darker:?}"
    );
    assert!(bright.exposure < 0.0, "{bright:?}");
}

#[test]
fn exposure_does_not_push_the_brights_past_white() {
    // A dim dusk scene with a small bright glow (2 % of the frame) at 0.1 linear.
    let f = pattern_frame(250, 200, |x, y| {
        if x < 25 && y < 40 {
            [0.1; 3]
        } else {
            [0.004 * (-3.0 * noise(x / 8, y / 8)).exp2(); 3]
        }
    });
    let s = auto(&f);
    // Middle gray alone would ask for far more; the glow caps it at about white.
    assert!(
        s.exposure > 2.0 && s.exposure <= (1.0f32 / 0.1).log2() + 0.05,
        "{s:?}"
    );
}

#[test]
fn result_lands_in_range() {
    for f in [scene(256, 192, 0.15, 6.0, 0.2), scene(256, 192, 0.8, 6.0, 0.2)] {
        let s = auto(&f);
        let [p1, p50, p995] = rendered_percentiles(&f, &with(&s), &[0.01, 0.5, 0.995])[..] else {
            unreachable!()
        };
        assert!((0.3..0.65).contains(&p50), "median {p50} {s:?}");
        assert!(
            (0.88..=1.0).contains(&p995) && p995 < 0.995,
            "bright end {p995} {s:?}"
        );
        assert!(p1 < 0.25, "dark end {p1} {s:?}");
    }
}

#[test]
fn clipped_highlights_get_recovered() {
    // Left third a blown sky, the rest a normal scene.
    let f = pattern_frame(240, 160, |x, y| {
        if x < 80 {
            [1.0; 3]
        } else {
            let l = 0.2 * (-5.0 * noise(x / 8, y / 8)).exp2();
            [l; 3]
        }
    });
    let s = auto(&f);
    assert!(s.highlights <= -30.0, "{s:?}");
    // The clipped sky does not drag the bright end target: Whites stays modest.
    assert!(s.whites.abs() <= 60.0, "{s:?}");
}

#[test]
fn flat_photos_get_more_contrast() {
    let flat = auto(&scene(256, 192, 0.2, 1.0, 0.1));
    let punchy = auto(&scene(256, 192, 0.5, 9.0, 0.1));
    assert!(flat.contrast > 0.0, "{flat:?}");
    assert!(punchy.contrast < flat.contrast, "{flat:?} {punchy:?}");
    // A foggy photo is not forced to pure white, but its range does open up.
    let f = scene(256, 192, 0.2, 2.0, 0.1);
    let ps = [0.005, 0.5, 0.995];
    let before = rendered_percentiles(&f, &EditRecipe::default(), &ps);
    let after = rendered_percentiles(&f, &with(&auto(&f)), &ps);
    assert!(
        after[2] - after[0] > before[2] - before[0] + 0.15,
        "{before:?} {after:?}"
    );
    assert!((0.3..0.65).contains(&after[1]) && after[2] > 0.8, "{after:?}");
}

#[test]
fn muted_photos_get_more_vibrance() {
    let muted = auto(&scene(256, 192, 0.2, 4.0, 0.02));
    let vivid = auto(&scene(256, 192, 0.2, 4.0, 0.6));
    assert!(muted.vibrance > 0.0 && muted.vibrance <= 30.0, "{muted:?}");
    assert!(vivid.vibrance < muted.vibrance, "{muted:?} {vivid:?}");
    assert!(vivid.saturation <= muted.saturation);
}

#[test]
fn auto_ignores_earlier_tone_edits() {
    let f = scene(200, 150, 0.1, 6.0, 0.2);
    let p = AnalysisProxy::from_frame(&f);
    let first = auto_settings(&p, &f, &EditRecipe::default());
    let mut edited = with(&first);
    edited.exposure = -2.0;
    edited.shadows = 90.0;
    assert_eq!(auto_settings(&p, &f, &with(&first)), first);
    assert_eq!(auto_settings(&p, &f, &edited), first);
}

#[test]
fn auto_keeps_white_balance_and_respects_it() {
    let f = scene(200, 150, 0.1, 6.0, 0.2);
    let p = AnalysisProxy::from_frame(&f);
    let warm = EditRecipe {
        white_balance: WhiteBalance::Custom {
            temperature: 3000.0,
            tint: 0.0,
        },
        ..Default::default()
    };
    let s = auto_settings(&p, &f, &warm);
    let mut r = warm.clone();
    s.write(&mut r);
    assert_eq!(r.white_balance, warm.white_balance);
}

#[test]
fn auto_white_balance_finds_the_light() {
    // A gray-world scene lit by tungsten-ish light: camera sees scene / multipliers.
    let base = scene(240, 160, 0.4, 4.0, 0.25);
    let xyz_to_cam = base.xyz_to_cam;
    let m = color::multipliers_for_temp_tint(&xyz_to_cam, 3200.0, 10.0);
    let f = pattern_frame(240, 160, |x, y| {
        let l = 0.4 * (-4.0 * noise(x / 8, y / 8)).exp2();
        let hue = noise(y / 8 + 7, x / 8 + 3) * std::f32::consts::TAU;
        std::array::from_fn(|c| (l * (1.0 + 0.25 * (hue + c as f32 * 2.1).cos()) / m[c]).clamp(0.0, 1.0))
    });
    match auto_white_balance(&AnalysisProxy::from_frame(&f), &f) {
        Some(WhiteBalance::Custom { temperature, tint }) => {
            assert!((temperature - 3200.0).abs() < 200.0, "{temperature}");
            assert!((tint - 10.0).abs() < 8.0, "{tint}");
        }
        other => panic!("expected a custom white balance, got {other:?}"),
    }
}

#[test]
fn a_big_colored_area_does_not_pull_white_balance_far() {
    // Top 40 % a strongly blue sky, the rest gray surfaces, lit by 5000 K light. (At exactly
    // half and half, gray world sits midway and both halves look equally off.)
    let xyz_to_cam = flat_frame(2, 2, [0.0; 3]).xyz_to_cam;
    let m = color::multipliers_for_temp_tint(&xyz_to_cam, 5000.0, 0.0);
    let f = pattern_frame(240, 160, |x, y| {
        let scene = if y < 64 {
            [0.15, 0.3, 0.6]
        } else {
            [0.3 * (-3.0 * noise(x / 8, y / 8)).exp2(); 3]
        };
        std::array::from_fn(|c| (scene[c] / m[c]).clamp(0.0, 1.0))
    });
    match auto_white_balance(&AnalysisProxy::from_frame(&f), &f) {
        Some(WhiteBalance::Custom { temperature, .. }) => {
            assert!((temperature - 5000.0).abs() < 500.0, "{temperature}")
        }
        other => panic!("expected a custom white balance, got {other:?}"),
    }
}

#[test]
fn noisy_dark_pixels_do_not_skew_white_balance() {
    // A neutral scene (as shot is right) with a dark corner whose red and blue are almost zero.
    let f = pattern_frame(240, 160, |x, y| {
        if x < 80 && y < 80 {
            [0.0001, 0.02, 0.0001]
        } else {
            [0.3 * (-3.0 * noise(x / 8, y / 8)).exp2(); 3]
        }
    });
    let neutral = color::temp_tint_from_multipliers(&f.xyz_to_cam, [1.0; 3]);
    match auto_white_balance(&AnalysisProxy::from_frame(&f), &f) {
        Some(WhiteBalance::Custom { temperature, tint }) => {
            assert!(
                (temperature - neutral.0).abs() < 150.0,
                "{temperature} vs {neutral:?}"
            );
            assert!((tint - neutral.1).abs() < 5.0, "{tint} vs {neutral:?}");
        }
        other => panic!("expected a custom white balance, got {other:?}"),
    }
}

#[test]
fn auto_white_balance_gives_no_estimate_when_nothing_qualifies() {
    let f = flat_frame(64, 64, [1.0, 1.0, 1.0]);
    assert_eq!(auto_white_balance(&AnalysisProxy::from_frame(&f), &f), None);
}

/// Timing on a 24 MP frame: `cargo test --release -p rawlab-core auto_timing -- --ignored --nocapture`.
#[test]
#[ignore]
fn auto_timing_24mp() {
    let f = scene(6000, 4000, 0.1, 6.0, 0.2);
    let t = std::time::Instant::now();
    let p = AnalysisProxy::from_frame(&f);
    let proxy_time = t.elapsed();
    let t = std::time::Instant::now();
    let s = auto_settings(&p, &f, &EditRecipe::default());
    let solve_time = t.elapsed();
    let t = std::time::Instant::now();
    let _ = auto_white_balance(&p, &f);
    println!(
        "proxy {proxy_time:?}, auto {solve_time:?}, white balance {:?}: {s:?}",
        t.elapsed()
    );
}

/// Auto on a real Sony file when one is present in `test-images/`:
/// `cargo test --release -p rawlab-core auto_on_sony_sample -- --ignored --nocapture`.
#[test]
#[ignore = "needs a RAW file in test-images/"]
fn auto_on_sony_sample() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images");
    let file = std::fs::read_dir(&dir)
        .expect("test-images/ exists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("arw")))
        .expect("an .ARW file in test-images/");
    let frame = crate::decode_file(&file).expect("decodes");
    let p = AnalysisProxy::from_frame(&frame);
    let s = auto_settings(&p, &frame, &EditRecipe::default());
    let wb = auto_white_balance(&p, &frame);
    println!("{}: {s:?}, {wb:?}", file.display());
    let values = [
        s.exposure,
        s.contrast,
        s.highlights,
        s.shadows,
        s.whites,
        s.blacks,
        s.vibrance,
        s.saturation,
    ];
    assert!(values.iter().all(|v| v.is_finite()));
    assert!((-4.0..=4.0).contains(&s.exposure));
    assert_eq!(
        EditRecipe { ..with(&s) }.clamped(),
        with(&s),
        "values inside slider ranges"
    );
}
