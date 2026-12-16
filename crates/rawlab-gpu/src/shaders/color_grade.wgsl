// Color Grading, appended to develop.wgsl: shadow, midtone, highlight and global wheels in
// Oklab, after the color mixer, with Calibration's shadows tint. Must match
// rawlab_core::develop::{apply_grade, grade_weights}.
//
// P.grade[0..3]: per wheel (shadows, midtones, highlights, global) Oklab a, b and lightness
// offsets; P.grade[4]: pivot, reach, on (0/1), unused; P.grade[5]: shadows tint (Oklab a, b).

const GRADE_BLACK_FADE: f32 = 0.1;
const SHADOWS_TINT_REACH: f32 = 0.5;

fn grade_weights(l_in: f32) -> vec3<f32> {
    let pivot = P.grade[4].x;
    let reach = P.grade[4].y;
    let l = clamp(l_in, 0.0, 1.0);
    var t: f32;
    if (l < pivot) {
        t = 0.5 * l / pivot;
    } else {
        t = 0.5 + 0.5 * (l - pivot) / (1.0 - pivot);
    }
    let shadows = 1.0 - smoothstep(0.0, reach, t);
    let highlights = smoothstep(1.0 - reach, 1.0, t);
    return vec3<f32>(shadows, max(1.0 - shadows - highlights, 0.0), highlights);
}

fn apply_grade(rgb: vec3<f32>) -> vec3<f32> {
    let lms = m3(SRGB_TO_LMS, rgb);
    let lab = m3(LMS_TO_LAB, vec3<f32>(cbrt(lms.x), cbrt(lms.y), cbrt(lms.z)));
    let w = grade_weights(lab.x);
    let shadows = 1.0 - smoothstep(0.0, SHADOWS_TINT_REACH, lab.x);
    let tint = vec3<f32>(P.grade[5].xy * shadows, 0.0);
    let d = P.grade[3].xyz + w.x * P.grade[0].xyz + w.y * P.grade[1].xyz + w.z * P.grade[2].xyz + tint;
    let l2 = max(lab.x + d.z, 0.0);
    let fade = smoothstep(0.0, GRADE_BLACK_FADE, l2);
    let lms2 = m3(LAB_TO_LMS, vec3<f32>(l2, lab.y + d.x * fade, lab.z + d.y * fade));
    return m3(LMS_TO_SRGB, lms2 * lms2 * lms2);
}
