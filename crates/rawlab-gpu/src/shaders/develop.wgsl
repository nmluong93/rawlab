// Pass 2, on every change: all per-pixel adjustments fused in one shader.
// Process versions 1 to 6, picked by tone_b.w: 2 changes the tone function, 3 the white
// balance of clipped highlights (4 changes only the demosaic), 5 moves Highlights and Shadows
// into the local stage (apply_local_tone), 6 adds a second scale to noise reduction (its
// amounts in detail_d, zero before version 6). The camera profile stage is in profile.wgsl,
// Color Grading in color_grade.wgsl and Effects in effects.wgsl, all appended to this file.
// Must match rawlab_core::develop::{develop_pixel, tone_v1, tone_v2, tone_v5,
// apply_local_tone, highlights, adjust_color, apply_grade, apply_effects, lens_map} and
// rawlab_core::curve::apply.

struct DevelopParams {
    wb: vec4<f32>,
    cam_to_rgb: array<vec4<f32>, 3>,
    rgb_to_out: array<vec4<f32>, 3>,
    // Display (u, v, 1) -> source uv, two rows.
    orient: array<vec4<f32>, 2>,
    // Output (u, v, 1) -> upright-photo uv (crop, straighten, zoomed window), two rows.
    geom: array<vec4<f32>, 2>,
    // Detail: sharpen gain, radius (px), halo limit, masking 0..1
    detail_a: vec4<f32>,
    // Detail: luminance strength, luminance mix, luminance contrast, color strength
    detail_b: vec4<f32>,
    // Detail: color sigma, color tap spacing (px), flags (1 sharpen, 2 luminance, 4 color), unused
    detail_c: vec4<f32>,
    // Detail, two-scale noise reduction: coarse luminance share, pull toward the chroma
    // guide, unused x2
    detail_d: vec4<f32>,
    // clipping overlay on (0/1), highlight clip level, shadow clip level, unused
    view: vec4<f32>,
    // exposure gain, contrast, highlights, shadows
    tone_a: vec4<f32>,
    // whites, blacks, mip level, process version (1 to 6)
    tone_b: vec4<f32>,
    // vibrance, saturation, curve on (0/1), color stage on (0/1)
    color: vec4<f32>,
    // texture, clarity, dehaze, local stage on (0/1)
    local: vec4<f32>,
    // Color mixer per range: hue shift (radians), saturation, luminance, unused
    hsl: array<vec4<f32>, 8>,
    // Lens corrections: aspect x, aspect y (offset from centre in uv -> radius), on (0/1),
    // chromatic aberration on (0/1: red and blue read from their own positions)
    lens_info: vec4<f32>,
    // By output radius 0..1: read radius ratio for r, g, b; manual vignetting gain
    lens_remap: array<vec4<f32>, 64>,
    // By source radius 0..1, four entries per row: profile vignetting gain
    lens_vignette: array<vec4<f32>, 16>,
    // Tone curve table: r, g, b, and the profile's base curve (w) for 256 input levels
    curve: array<vec4<f32>, 256>,
    // Masks: count, photo aspect (width / height); spots: first row pair in the dab buffer,
    // count
    mask_info: vec4<f32>,
    // Six rows per mask (rawlab_core::develop::MaskParams::rows): shape A; kind (0 linear,
    // 1 radial, 2 brush, 3 AI coverage grid), angle, feather, invert; exposure, contrast,
    // temperature, tint;
    // saturation, highlights, shadows, clarity; amount, range kind (0 none, 1 luminance,
    // 2 color), two range values; two more range values, dehaze, texture
    masks: array<vec4<f32>, 48>,
    // Camera profile (profile.wgsl): Rec.2020 -> ProPhoto, ProPhoto -> Rec.2020, and
    // lookup table divisions and flags, look table divisions and first row
    profile_in: array<vec4<f32>, 3>,
    profile_out: array<vec4<f32>, 3>,
    profile_info: vec4<f32>,
    look_info: vec4<f32>,
    // Color Grading (color_grade.wgsl): per wheel (shadows, midtones, highlights, global)
    // Oklab a, b and lightness offsets; then pivot, reach, on (0/1), unused; then
    // Calibration's shadows tint (Oklab a, b), unused x2
    grade: array<vec4<f32>, 6>,
    // Effects (effects.wgsl): post-crop vignetting and grain
    effects: array<vec4<f32>, 7>,
    // Output color space: linear sRGB to output rows; [0].w encoding power (0: sRGB curve),
    // [1].w wide space (1: the matrix runs)
    output: array<vec4<f32>, 3>,
};

@group(0) @binding(0) var base: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> P: DevelopParams;
// Brush dabs, two rows each: (x, y, radius, feather), (flow, erase, unused, unused); then
// the spots, two rows each (rawlab_core::develop::SpotParams::rows).
@group(0) @binding(5) var<storage, read> dabs: array<vec4<f32>>;
// Guides for Texture, Clarity and Dehaze (rawlab_core::local), in source orientation.
@group(0) @binding(3) var clarity_guide: texture_2d<f32>;
@group(0) @binding(4) var texture_guide: texture_2d<f32>;
// Edge-aware local brightness for Highlights and Shadows from process version 5.
@group(0) @binding(7) var tone_guide: texture_2d<f32>;
// Blurred chroma (red and blue over luminance) for two-scale color noise reduction from
// process version 6.
@group(0) @binding(8) var chroma_guide: texture_2d<f32>;

const LUMA = vec3<f32>(0.2627002, 0.6779981, 0.0593017);
const TONE_GAMMA: f32 = 2.2;
const SHOULDER: f32 = 0.85;
const BLACKS_V2_AMOUNT: f32 = 0.2;
const BLACKS_V2_REACH: f32 = 0.45;
const WHITES_V2_AMOUNT: f32 = 0.25;
const WHITES_V2_START: f32 = 0.5;
// rawlab_core::develop::highlights
const RECOVERY_START: f32 = 0.85;
const RECOVERY_FULL: f32 = 0.97;
const CURVE_GAMMA: f32 = 2.2;
const GUIDE_LUMA = vec3<f32>(0.25, 0.5, 0.25);
const LOG_FLOOR: f32 = 1e-6;
const LOCAL_LIMIT_STOPS: f32 = 2.0;
const LOCAL_TONE_LIMIT_STOPS: f32 = 3.0;
const LOCAL_TONE_BASE_FLOOR: f32 = 1e-9;
const DEHAZE_STRENGTH: f32 = 0.9;
const DEHAZE_MIN_T: f32 = 0.2;
const ADD_HAZE_GREY: f32 = 0.8;
const ADD_HAZE_STRENGTH: f32 = 0.5;
const PI: f32 = 3.14159265358979;
// Must match rawlab_core::develop::masks.
const MASK_TONE_STOPS: f32 = 1.0;
const MASK_HIGHLIGHTS = vec2<f32>(0.4, 1.0);
const MASK_SHADOWS = vec2<f32>(0.0, 0.6);
const HSL_CENTERS = array<f32, 8>(29.0, 56.0, 110.0, 142.0, 195.0, 264.0, 295.0, 328.0);
const HSL_LUM_STRENGTH: f32 = 0.5;
const HSL_LUM_CHROMA: f32 = 0.1;
const VIBRANCE_CHROMA: f32 = 0.25;
const SKIN_HUE_DEG: f32 = 60.0;
const SKIN_WIDTH_DEG: f32 = 25.0;

const SRGB_TO_LMS = array<vec3<f32>, 3>(
    vec3<f32>(0.41222146, 0.53633255, 0.051445995),
    vec3<f32>(0.2119035, 0.6806995, 0.10739696),
    vec3<f32>(0.08830246, 0.28171885, 0.6299787),
);
const LMS_TO_LAB = array<vec3<f32>, 3>(
    vec3<f32>(0.21045426, 0.7936178, -0.004072047),
    vec3<f32>(1.9779985, -2.4285922, 0.4505937),
    vec3<f32>(0.025904037, 0.78277177, -0.80867577),
);
const LAB_TO_LMS = array<vec3<f32>, 3>(
    vec3<f32>(1.0, 0.39633778, 0.21580376),
    vec3<f32>(1.0, -0.105561346, -0.06385417),
    vec3<f32>(1.0, -0.08948418, -1.2914855),
);
const LMS_TO_SRGB = array<vec3<f32>, 3>(
    vec3<f32>(4.0767417, -3.3077116, 0.23096994),
    vec3<f32>(-1.268438, 2.6097574, -0.34131938),
    vec3<f32>(-0.0041960863, -0.7034186, 1.7076147),
);

fn mat_mul(m: array<vec4<f32>, 3>, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(m[0].xyz, v), dot(m[1].xyz, v), dot(m[2].xyz, v));
}

fn bell(x: f32, center: f32, width: f32) -> f32 {
    let d = (x - center) / width;
    return exp(-d * d);
}

// Contrast on the 0..1 part; anything above 1 is carried along unchanged.
fn tone_contrast(v: f32) -> f32 {
    let contrast = P.tone_a.y;
    let b = min(v, 1.0);
    let over = v - b;
    var shaped: f32;
    if (contrast >= 0.0) {
        let s = b * b * (3.0 - 2.0 * b);
        shaped = b + (s - b) * contrast;
    } else {
        shaped = 0.5 + (b - 0.5) * (1.0 + 0.5 * contrast);
    }
    return shaped + over;
}

fn tone_v1(v_in: f32) -> f32 {
    let highlights = P.tone_a.z;
    let shadows = P.tone_a.w;
    let whites = P.tone_b.x;
    let blacks = P.tone_b.y;
    var v = v_in;
    v += shadows * 0.25 * bell(v, 0.25, 0.22);
    v += highlights * 0.25 * bell(v, 0.75, 0.22);
    v += blacks * 0.08 * (1.0 - smoothstep(0.0, 0.35, v));
    v += whites * 0.10 * smoothstep(0.55, 1.0, v);
    v = tone_contrast(max(v, 0.0));

    if (v > SHOULDER) {
        let room = 1.0 - SHOULDER;
        v = SHOULDER + room * (1.0 - exp(-(v - SHOULDER) / room));
    }
    return v;
}

// The Shadows and Highlights bells. Must match rawlab_core::develop::tone::shadows_highlights.
fn shadows_highlights(v_in: f32) -> f32 {
    var v = v_in;
    v += P.tone_a.w * 0.25 * bell(v, 0.25, 0.22);
    v += P.tone_a.z * 0.25 * bell(v, 0.75, 0.22);
    return v;
}

fn tone_v2(v_in: f32) -> f32 {
    return tone_v2_rest(shadows_highlights(v_in));
}

// Version 2 after Shadows and Highlights; version 5 is this alone.
fn tone_v2_rest(v_in: f32) -> f32 {
    let whites = P.tone_b.x;
    let blacks = P.tone_b.y;
    var v = v_in;
    v += blacks * BLACKS_V2_AMOUNT * (1.0 - smoothstep(0.0, BLACKS_V2_REACH, v));
    v += whites * WHITES_V2_AMOUNT * smoothstep(WHITES_V2_START, 1.0, v);
    v = tone_contrast(max(v, 0.0));

    let room = 1.0 - SHOULDER;
    let x = v - SHOULDER;
    if (x >= 2.0 * room) {
        return 1.0;
    }
    if (x > 0.0) {
        return SHOULDER + x - x * x / (4.0 * room);
    }
    return v;
}

// White balance and clipped highlights: versions 1 and 2 clip each balanced channel at 1;
// version 3 keeps each channel and blends toward neutral near the sensor's clip.
fn white_balance(cam: vec3<f32>) -> vec3<f32> {
    let b = cam * P.wb.xyz;
    if (P.tone_b.w < 2.5) {
        return min(b, vec3<f32>(1.0));
    }
    let k = smoothstep(RECOVERY_START, RECOVERY_FULL, max(cam.x, max(cam.y, cam.z)));
    let m = max(b.x, max(b.y, b.z));
    return b + k * (vec3<f32>(m) - b);
}

fn tone(v: f32) -> f32 {
    if (P.tone_b.w > 4.5) {
        return tone_v2_rest(v);
    }
    if (P.tone_b.w > 1.5) {
        return tone_v2(v);
    }
    return tone_v1(v);
}

fn m3(m: array<vec3<f32>, 3>, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(m[0], v), dot(m[1], v), dot(m[2], v));
}

fn cbrt(x: f32) -> f32 {
    return sign(x) * pow(abs(x), 1.0 / 3.0);
}

fn curve_apply(c: u32, x: f32) -> f32 {
    if (x <= 0.0) {
        return P.curve[0][c] + x;
    }
    if (x >= 1.0) {
        return P.curve[255][c] + (x - 1.0);
    }
    let f = x * 255.0;
    let i = min(u32(f), 254u);
    let t = f - f32(i);
    return P.curve[i][c] + (P.curve[i + 1u][c] - P.curve[i][c]) * t;
}

fn sin_cos_small(x: f32) -> vec2<f32> {
    let x2 = x * x;
    let s = x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0 * (1.0 - x2 / 110.0)))));
    let c = 1.0 - x2 / 2.0 * (1.0 - x2 / 12.0 * (1.0 - x2 / 30.0 * (1.0 - x2 / 56.0 * (1.0 - x2 / 90.0))));
    return vec2<f32>(s, c);
}

fn adjust_color(rgb: vec3<f32>) -> vec3<f32> {
    let lms = m3(SRGB_TO_LMS, rgb);
    let lab = m3(LMS_TO_LAB, vec3<f32>(cbrt(lms.x), cbrt(lms.y), cbrt(lms.z)));
    let chroma0 = sqrt(lab.y * lab.y + lab.z * lab.z);
    var chroma = chroma0;
    let hue = atan2(lab.z, lab.y);
    var deg = hue * 180.0 / PI;
    if (deg < 0.0) {
        deg += 360.0;
    }

    // The two color mixer ranges this hue falls between.
    var h = deg;
    if (h < HSL_CENTERS[0]) {
        h += 360.0;
    }
    var k = 7u;
    for (var n = 0u; n < 7u; n++) {
        if (h < HSL_CENTERS[n + 1u]) {
            k = n;
            break;
        }
    }
    var next = HSL_CENTERS[0] + 360.0;
    if (k < 7u) {
        next = HSL_CENTERS[k + 1u];
    }
    let t = smoothstep(HSL_CENTERS[k], next, h);
    let bi = P.hsl[k];
    let bj = P.hsl[(k + 1u) % 8u];
    let wi = 1.0 - t;
    let shift = wi * bi.x + t * bj.x;
    let sat = wi * bi.y + t * bj.y;
    let lum = wi * bi.z + t * bj.z;

    let gate = smoothstep(0.0, HSL_LUM_CHROMA, chroma);
    let l = lab.x * (1.0 + HSL_LUM_STRENGTH * lum * gate);
    chroma *= max(1.0 + sat, 0.0);

    let vibrance = P.color.x;
    var skin = 1.0;
    if (vibrance > 0.0) {
        let d = ((deg - SKIN_HUE_DEG + 540.0) % 360.0) - 180.0;
        skin = 1.0 - 0.5 * bell(d, 0.0, SKIN_WIDTH_DEG);
    }
    chroma *= 1.0 + vibrance * skin * (1.0 - smoothstep(0.0, VIBRANCE_CHROMA, chroma));
    chroma *= 1.0 + P.color.y;

    // Scale and rotate (a, b) with a series sine and cosine: built-in sin and cos are only
    // guaranteed to about 5e-4 (2^-11) on GPUs. Must match rawlab_core::develop::sin_cos_small.
    var scale = 0.0;
    if (chroma0 > 1e-8) {
        scale = chroma / chroma0;
    }
    let sc = sin_cos_small(shift);
    let a = lab.y * scale;
    let b = lab.z * scale;
    let lms2 = m3(LAB_TO_LMS, vec3<f32>(l, a * sc.y - b * sc.x, a * sc.x + b * sc.y));
    return m3(LMS_TO_SRGB, lms2 * lms2 * lms2);
}

// Bilinear sample by hand, texel centres at (i + 0.5) / size, clamped at the edges.
// Must match rawlab_core::local::sample.
fn sample_guide(t: texture_2d<f32>, uv: vec2<f32>) -> vec2<f32> {
    let dims = vec2<f32>(textureDimensions(t, 0));
    let p = uv * dims - 0.5;
    let p0 = floor(p);
    let f = p - p0;
    let hi = dims - 1.0;
    let a = vec2<i32>(clamp(p0, vec2<f32>(0.0), hi));
    let b = vec2<i32>(clamp(p0 + 1.0, vec2<f32>(0.0), hi));
    let v00 = textureLoad(t, vec2<i32>(a.x, a.y), 0).rg;
    let v10 = textureLoad(t, vec2<i32>(b.x, a.y), 0).rg;
    let v01 = textureLoad(t, vec2<i32>(a.x, b.y), 0).rg;
    let v11 = textureLoad(t, vec2<i32>(b.x, b.y), 0).rg;
    let top = v00 + (v10 - v00) * f.x;
    let bottom = v01 + (v11 - v01) * f.x;
    return top + (bottom - top) * f.y;
}

// Local Highlights and Shadows (process version 5): the bells applied to the pixel's local
// brightness, as a gain. Must match rawlab_core::develop::apply_local_tone.
fn apply_local_tone(rgb: vec3<f32>, cam: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let y = dot(rgb, LUMA);
    if (y <= 0.0) {
        return rgb;
    }
    let lp = log2(max(cam.x * GUIDE_LUMA.x + cam.y * GUIDE_LUMA.y + cam.z * GUIDE_LUMA.z, LOG_FLOOR));
    let base = max(y * exp2(sample_guide(tone_guide, uv).x - lp), LOCAL_TONE_BASE_FLOOR);
    let vb = pow(base, 1.0 / TONE_GAMMA);
    let moved = shadows_highlights(vb);
    var stops = -LOCAL_TONE_LIMIT_STOPS;
    if (moved > 0.0) {
        stops = clamp(TONE_GAMMA * log2(moved / vb), -LOCAL_TONE_LIMIT_STOPS, LOCAL_TONE_LIMIT_STOPS);
    }
    return rgb * exp2(stops);
}

// Texture, Clarity and Dehaze. Must match rawlab_core::develop::apply_local.
fn apply_local(rgb: vec3<f32>, cam: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    return local_detail(rgb, cam, uv, P.local.xyz);
}

// `amounts`: texture and clarity detail gains, dehaze -1..1. Must match
// rawlab_core::develop::local_adjust::local_detail.
fn local_detail(rgb_in: vec3<f32>, cam: vec3<f32>, uv: vec2<f32>, amounts: vec3<f32>) -> vec3<f32> {
    let cg = sample_guide(clarity_guide, uv);
    let tg = sample_guide(texture_guide, uv).x;
    // `cam` comes from the preview's mip level while the guides come from full resolution, so
    // detail finer than a preview pixel drops out here. It also drops out when the full-size
    // export is viewed at that size; a test pins that the two agree.
    let lp = log2(max(cam.x * GUIDE_LUMA.x + cam.y * GUIDE_LUMA.y + cam.z * GUIDE_LUMA.z, LOG_FLOOR));
    let y = dot(rgb_in, LUMA);
    let v = min(pow(max(y, 0.0), 1.0 / TONE_GAMMA), 1.0);
    let mid = 4.0 * v * (1.0 - v);
    let stops = clamp(
        amounts.y * (lp - cg.x) * mid + amounts.x * (lp - tg) * (0.5 + 0.5 * mid),
        -LOCAL_LIMIT_STOPS,
        LOCAL_LIMIT_STOPS,
    );
    var rgb = rgb_in * exp2(stops);

    let haze = clamp(cg.y * P.tone_a.x, 0.0, 1.0);
    let dehaze = amounts.z;
    if (dehaze > 0.0) {
        let t = max(1.0 - DEHAZE_STRENGTH * dehaze * haze, DEHAZE_MIN_T);
        rgb = max((rgb - (1.0 - t)) / t, vec3<f32>(0.0));
    } else if (dehaze < 0.0) {
        let k = -dehaze * ADD_HAZE_STRENGTH;
        rgb = rgb + (vec3<f32>(ADD_HAZE_GREY) - rgb) * k;
    }
    return rgb;
}

// Lens table lookups, linear between entries, radius clamped to 0..1.
// Must match rawlab_core::develop::lens::lookup.
fn lens_index(r: f32) -> vec2<f32> {
    let x = clamp(r, 0.0, 1.0) * 63.0;
    let i = min(floor(x), 62.0);
    return vec2<f32>(i, x - i);
}

fn lens_remap(r: f32) -> vec4<f32> {
    let k = lens_index(r);
    let i = u32(k.x);
    return P.lens_remap[i] + (P.lens_remap[i + 1u] - P.lens_remap[i]) * k.y;
}

fn lens_vignette_at(i: u32) -> f32 {
    return P.lens_vignette[i / 4u][i % 4u];
}

fn lens_vignette(r: f32) -> f32 {
    let k = lens_index(r);
    let i = u32(k.x);
    let a = lens_vignette_at(i);
    return a + (lens_vignette_at(i + 1u) - a) * k.y;
}

fn srgb_encode(x: f32) -> f32 {
    let c = clamp(x, 0.0, 1.0);
    if (c <= 0.0031308) {
        return 12.92 * c;
    }
    return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

// Noise reduction and sharpening. Must match rawlab_core::develop::apply_detail.
const D_LUMA = vec3<f32>(0.25, 0.5, 0.25);
const D_MASK_EDGE: f32 = 0.3;
const D_LUM_SIGMA: f32 = 0.08;
const D_SPATIAL_SIGMA: f32 = 1.5;
const D_EPS: f32 = 1e-4;

fn d_at(uv: vec2<f32>, texel: vec2<f32>, dx: f32, dy: f32) -> vec3<f32> {
    return textureSampleLevel(base, samp, uv + vec2<f32>(dx, dy) * texel, P.tone_b.z).rgb;
}

fn apply_detail(uv: vec2<f32>, cam: vec3<f32>) -> vec3<f32> {
    let flags = u32(P.detail_c.z + 0.5);
    let texel = exp2(P.tone_b.z) / vec2<f32>(textureDimensions(base, 0));
    let centre = d_at(uv, texel, 0.0, 0.0);
    let yc = dot(D_LUMA, centre);
    var y = yc;
    var chroma = vec3<f32>(0.0);
    var has_chroma = false;

    if ((flags & 2u) != 0u) {
        let s = P.detail_b.x;
        let sigma = max(s * s * D_LUM_SIGMA * sqrt(max(yc, 0.0) + 0.001), D_EPS);
        var sum = 0.0;
        var wsum = 0.0;
        for (var j = -2; j <= 2; j++) {
            for (var i = -2; i <= 2; i++) {
                let t = dot(D_LUMA, d_at(uv, texel, f32(i), f32(j)));
                let ds = f32(i * i + j * j) / (2.0 * D_SPATIAL_SIGMA * D_SPATIAL_SIGMA);
                let dr = (t - yc) * (t - yc) / (2.0 * sigma * sigma);
                let w = exp(-ds - dr);
                sum += w * t;
                wsum += w;
            }
        }
        var smoothed = sum / wsum;
        if (P.detail_d.x > 0.0) {
            // The same filter over 3x3 taps two pixels apart.
            var csum = 0.0;
            var cwsum = 0.0;
            for (var j = -1; j <= 1; j++) {
                for (var i = -1; i <= 1; i++) {
                    let t = dot(D_LUMA, d_at(uv, texel, 2.0 * f32(i), 2.0 * f32(j)));
                    let ds = f32(i * i + j * j) / (2.0 * D_SPATIAL_SIGMA * D_SPATIAL_SIGMA);
                    let dr = (t - yc) * (t - yc) / (2.0 * sigma * sigma);
                    let w = exp(-ds - dr);
                    csum += w * t;
                    cwsum += w;
                }
            }
            smoothed += (csum / cwsum - smoothed) * P.detail_d.x;
        }
        y = yc + (smoothed - yc) * P.detail_b.y;
        y += (yc - smoothed) * P.detail_b.z * 0.5 * s;
    }

    if ((flags & 4u) != 0u && yc > D_EPS) {
        let cc = centre / yc;
        var sum = vec3<f32>(0.0);
        var wsum = 0.0;
        let spread = P.detail_c.y;
        let cs = P.detail_c.x;
        for (var j = -2; j <= 2; j++) {
            for (var i = -2; i <= 2; i++) {
                let t = d_at(uv, texel, f32(i) * spread, f32(j) * spread);
                let ty = max(dot(D_LUMA, t), D_EPS);
                let tc = t / ty;
                let diff = dot(tc - cc, tc - cc);
                let ds = f32(i * i + j * j) / (2.0 * D_SPATIAL_SIGMA * D_SPATIAL_SIGMA);
                let w = exp(-ds - diff / (2.0 * cs * cs));
                sum += w * tc;
                wsum += w;
            }
        }
        chroma = cc + (sum / wsum - cc) * P.detail_b.w;
        if (P.detail_d.y > 0.0) {
            // Green follows from red and blue: 1 = D_LUMA . chroma.
            let rb = sample_guide(chroma_guide, uv);
            let g = vec3<f32>(rb.x, (1.0 - D_LUMA.x * rb.x - D_LUMA.z * rb.y) / D_LUMA.y, rb.y);
            let diff = dot(g - chroma, g - chroma);
            let w = P.detail_d.y * exp(-diff / (2.0 * cs * cs));
            chroma += (g - chroma) * w;
        }
        has_chroma = true;
    }

    if ((flags & 1u) != 0u) {
        let r = P.detail_a.y;
        let l = dot(D_LUMA, d_at(uv, texel, -r, 0.0));
        let rt = dot(D_LUMA, d_at(uv, texel, r, 0.0));
        let u = dot(D_LUMA, d_at(uv, texel, 0.0, -r));
        let dn = dot(D_LUMA, d_at(uv, texel, 0.0, r));
        let diag = dot(D_LUMA, d_at(uv, texel, -r, -r)) + dot(D_LUMA, d_at(uv, texel, r, -r))
            + dot(D_LUMA, d_at(uv, texel, -r, r)) + dot(D_LUMA, d_at(uv, texel, r, r));
        let blur = (4.0 * yc + 2.0 * (l + rt + u + dn) + diag) / 16.0;
        let limit = P.detail_a.z * (max(yc, 0.0) + 0.05);
        let high = clamp(yc - blur, -limit, limit);
        var mask = 1.0;
        if (P.detail_a.w > 0.0) {
            let edge = (abs(rt - l) + abs(dn - u)) / (max(yc, 0.0) + 0.05);
            let m = P.detail_a.w * D_MASK_EDGE;
            let t = clamp((edge - m * 0.5) / max(m - m * 0.5, 1e-6), 0.0, 1.0);
            mask = t * t * (3.0 - 2.0 * t);
        }
        y += P.detail_a.x * high * mask;
    }

    y = max(y, 0.0);
    if (has_chroma) {
        return max(chroma * y, vec3<f32>(0.0));
    }
    if (yc > D_EPS) {
        return max(cam * (y / yc), vec3<f32>(0.0));
    }
    return cam;
}

// Must match rawlab_core::develop::clip_overlay; the levels come from the uniform.
fn clip_overlay(out: vec3<f32>) -> vec3<f32> {
    if (max(out.x, max(out.y, out.z)) >= P.view.y) {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    if (min(out.x, min(out.y, out.z)) < P.view.z) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return out;
}

// Must match rawlab_core::develop::masks::soft_disc.
fn soft_disc(dist: f32, radius: f32, feather: f32) -> f32 {
    return 1.0 - smoothstep(1.0 - max(feather, 1e-3), 1.0, dist / radius);
}

// One value of an AI mask's coverage grid: eight a dab slot, in two rows of four.
fn coverage_value(start: u32, k: u32) -> f32 {
    return dabs[2u * start + k / 4u][k % 4u];
}

// Must match rawlab_core::develop::masks::coverage_at.
fn coverage_at(start: u32, w: u32, h: u32, disp: vec2<f32>) -> f32 {
    if (w == 0u || h == 0u) {
        return 0.0;
    }
    let gx = clamp(disp.x * f32(w) - 0.5, 0.0, f32(w - 1u));
    let gy = clamp(disp.y * f32(h) - 0.5, 0.0, f32(h - 1u));
    let x0 = u32(floor(gx));
    let y0 = u32(floor(gy));
    let x1 = min(x0 + 1u, w - 1u);
    let y1 = min(y0 + 1u, h - 1u);
    let fx = gx - f32(x0);
    let fy = gy - f32(y0);
    let top = mix(coverage_value(start, y0 * w + x0), coverage_value(start, y0 * w + x1), fx);
    let bottom = mix(coverage_value(start, y1 * w + x0), coverage_value(start, y1 * w + x1), fx);
    return mix(top, bottom, fy);
}

// Must match rawlab_core::develop::mask_weight.
fn mask_weight(i: u32, disp: vec2<f32>) -> f32 {
    let a = P.masks[6u * i];
    let b = P.masks[6u * i + 1u];
    let aspect = vec2<f32>(P.mask_info.y, 1.0);
    let q = disp * aspect;
    if (b.x < 0.5) {
        let s = a.xy * aspect;
        let v = a.zw * aspect - s;
        let len2 = dot(v, v);
        if (len2 < 1e-10) {
            return 0.0;
        }
        let t = dot(q - s, v) / len2;
        return 1.0 - smoothstep(0.0, 1.0, t);
    }
    if (b.x < 1.5) {
        let d = q - a.xy * aspect;
        let sn = sin(b.y);
        let cs = cos(b.y);
        let local = vec2<f32>(d.x * cs + d.y * sn, -d.x * sn + d.y * cs);
        let n = length(local / a.zw);
        let w = soft_disc(n, 1.0, b.z);
        if (b.w > 0.5) {
            return 1.0 - w;
        }
        return w;
    }
    if (b.x > 2.5) {
        let c = coverage_at(u32(a.x), u32(a.y), u32(a.z), disp);
        if (b.y > 0.5) {
            return 1.0 - c;
        }
        return c;
    }
    var w = 0.0;
    let start = u32(a.x);
    let count = u32(a.y);
    for (var k = start; k < start + count; k++) {
        let d0 = dabs[2u * k];
        let d1 = dabs[2u * k + 1u];
        let dist = length(q - d0.xy * aspect);
        let paint = soft_disc(dist, d0.z, d0.w) * d1.x;
        if (d1.y > 0.5) {
            w = w * (1.0 - paint);
        } else {
            w = max(w, paint);
        }
    }
    return w;
}

// Must match rawlab_core::develop::range_weight.
fn range_weight(i: u32, rgb: vec3<f32>) -> f32 {
    let a = P.masks[6u * i + 4u];
    let b = P.masks[6u * i + 5u];
    if (a.y > 0.5 && a.y < 1.5) {
        let v = pow(clamp(dot(rgb, LUMA), 0.0, 1.0), 1.0 / 2.2);
        return smoothstep(a.z - b.x, a.z, v) * (1.0 - smoothstep(a.w, a.w + b.x, v));
    }
    if (a.y > 1.5) {
        let srgb = mat_mul(P.rgb_to_out, rgb);
        let lms = m3(SRGB_TO_LMS, srgb);
        let lab = m3(LMS_TO_LAB, vec3<f32>(cbrt(lms.x), cbrt(lms.y), cbrt(lms.z)));
        let chroma = length(lab.yz);
        if (chroma < 1e-6) {
            return 0.0;
        }
        let along = dot(lab.yz, a.zw) / chroma;
        return smoothstep(b.x, b.y, along) * smoothstep(0.01, 0.04, chroma);
    }
    return 1.0;
}

// Must match rawlab_core::develop::{MaskParams::sum_at, apply_masks}.
fn apply_masks(rgb_in: vec3<f32>, cam: vec3<f32>, uv: vec2<f32>, disp: vec2<f32>) -> vec3<f32> {
    var exposure = 0.0;
    var contrast = 0.0;
    var temperature = 0.0;
    var tint = 0.0;
    var saturation = 0.0;
    // highlights, shadows
    var tones = vec2<f32>(0.0);
    // texture, clarity, dehaze
    var detail = vec3<f32>(0.0);
    let count = u32(P.mask_info.x);
    for (var i = 0u; i < count; i++) {
        let w = mask_weight(i, disp) * P.masks[6u * i + 4u].x * range_weight(i, rgb_in);
        let c = P.masks[6u * i + 2u];
        let d = P.masks[6u * i + 3u];
        let r = P.masks[6u * i + 5u];
        exposure += w * c.x;
        contrast += w * c.y;
        temperature += w * c.z;
        tint += w * c.w;
        saturation += w * d.x;
        tones += w * d.yz;
        detail += w * vec3<f32>(r.w, d.w, r.z);
    }
    var c = rgb_in * vec3<f32>(exp2(0.5 * temperature), exp2(-0.25 * tint), exp2(-0.5 * temperature));
    c = c * exp2(exposure);
    if (any(tones != vec2<f32>(0.0))) {
        let v = pow(clamp(dot(c, LUMA), 0.0, 1.0), 1.0 / TONE_GAMMA);
        let high = smoothstep(MASK_HIGHLIGHTS.x, MASK_HIGHLIGHTS.y, v);
        let low = 1.0 - smoothstep(MASK_SHADOWS.x, MASK_SHADOWS.y, v);
        c = c * exp2(MASK_TONE_STOPS * (tones.x * high + tones.y * low));
    }
    if (any(detail != vec3<f32>(0.0))) {
        c = local_detail(c, cam, uv, detail);
    }
    let l = dot(c, LUMA);
    if (l > 1e-6) {
        let k = max(1.0 + 0.6 * contrast, 0.1);
        let l2 = 0.18 * pow(l / 0.18, k);
        c = c * (l2 / l);
    }
    let l3 = dot(c, LUMA);
    return max(vec3<f32>(l3) + (c - vec3<f32>(l3)) * (1.0 + saturation), vec3<f32>(0.0));
}

// The camera-RGB value at a point of the upright photo, as the rest of the chain reads it.
struct CamSample {
    cam: vec3<f32>,
    // Lens vignetting correction at the point.
    gain: f32,
    // Where the guide images are read.
    guide_uv: vec2<f32>,
};

fn to_source(disp: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        dot(P.orient[0].xyz, vec3<f32>(disp, 1.0)),
        dot(P.orient[1].xyz, vec3<f32>(disp, 1.0)),
    );
}

// Must match the `read` closure of rawlab_core::develop::render_cpu_view.
fn read_cam(disp: vec2<f32>) -> CamSample {
    let src_uv = to_source(disp);
    var s: CamSample;
    s.gain = 1.0;
    s.guide_uv = src_uv;
    if (P.lens_info.z > 0.5) {
        // Lens corrections: read each channel from its corrected position.
        // Must match rawlab_core::develop::lens_map.
        let d = src_uv - 0.5;
        let r = length(d * P.lens_info.xy);
        let t = lens_remap(r);
        let uv_g = 0.5 + d * t.y;
        s.cam = textureSampleLevel(base, samp, uv_g, P.tone_b.z).rgb;
        if (P.lens_info.w > 0.5) {
            s.cam.x = textureSampleLevel(base, samp, 0.5 + d * t.x, P.tone_b.z).r;
            s.cam.z = textureSampleLevel(base, samp, 0.5 + d * t.z, P.tone_b.z).b;
        }
        s.gain = t.w * lens_vignette(r * t.y);
        s.guide_uv = uv_g;
    } else {
        s.cam = textureSampleLevel(base, samp, src_uv, P.tone_b.z).rgb;
    }
    if (P.detail_c.z > 0.5) {
        s.cam = apply_detail(s.guide_uv, s.cam);
    }
    return s;
}

// rawlab_core::develop::spots
const RING_POINTS: u32 = 16u;
const RING_SCALE: f32 = 1.1;
const RING_SOFTEN: f32 = 0.1;
const HEAL_RATIO_LIMIT: f32 = 4.0;
const HEAL_EPS: f32 = 1e-5;
// Ring samples read two mip levels up (4x4 pixels), so noise does not reach the match.
const RING_MIP: f32 = 2.0;

// A spot's ring sample. Must match the `ring` closure of render_cpu_view.
fn ring_at(disp: vec2<f32>) -> vec3<f32> {
    let src_uv = to_source(disp);
    if (P.lens_info.z > 0.5) {
        let d = src_uv - 0.5;
        let r = length(d * P.lens_info.xy);
        let t = lens_remap(r);
        let gain = t.w * lens_vignette(r * t.y);
        return textureSampleLevel(base, samp, 0.5 + d * t.y, P.tone_b.z + RING_MIP).rgb * gain;
    }
    return textureSampleLevel(base, samp, src_uv, P.tone_b.z + RING_MIP).rgb;
}

fn ring_point(centre: vec2<f32>, radius: f32, aspect: f32, j: u32) -> vec2<f32> {
    let a = f32(j) * 2.0 * PI / f32(RING_POINTS);
    return centre + vec2<f32>(cos(a) * radius / aspect, sin(a) * radius);
}

// Must match rawlab_core::develop::spot_weight.
fn spot_weight(a: vec4<f32>, b: vec4<f32>, disp: vec2<f32>, aspect: f32) -> f32 {
    let d = (disp - a.xy) * vec2<f32>(aspect, 1.0);
    let dist = length(d);
    if (dist >= b.x) {
        return 0.0;
    }
    return soft_disc(dist, b.x, b.y) * b.z;
}

// Must match rawlab_core::develop::SpotParams::apply. The spots sit in the dab buffer after
// the brush dabs: start in mask_info.z, count in mask_info.w.
fn apply_spots(disp: vec2<f32>, cam_in: vec3<f32>, gain: f32) -> vec3<f32> {
    var out = cam_in;
    let aspect = P.mask_info.y;
    let start = u32(P.mask_info.z);
    let count = u32(P.mask_info.w);
    for (var k = start; k < start + count; k++) {
        let a = dabs[2u * k];
        let b = dabs[2u * k + 1u];
        let w = spot_weight(a, b, disp, aspect);
        if (w <= 0.0) {
            continue;
        }
        let off = a.zw - a.xy;
        let src = read_cam(disp + off);
        var ratio = vec3<f32>(1.0);
        if (b.w < 0.5) {
            let radius = b.x * RING_SCALE;
            let soften = (RING_SOFTEN * radius) * (RING_SOFTEN * radius);
            var dst_sum = vec3<f32>(0.0);
            var src_sum = vec3<f32>(0.0);
            for (var j = 0u; j < RING_POINTS; j++) {
                let p = ring_point(a.xy, radius, aspect, j);
                let q = ring_point(a.zw, radius, aspect, j);
                let d = (disp - p) * vec2<f32>(aspect, 1.0);
                let rw = 1.0 / (dot(d, d) + soften);
                dst_sum += rw * ring_at(p);
                src_sum += rw * ring_at(q);
            }
            ratio = clamp(
                (dst_sum + HEAL_EPS) / (src_sum + HEAL_EPS),
                vec3<f32>(1.0 / HEAL_RATIO_LIMIT),
                vec3<f32>(HEAL_RATIO_LIMIT),
            );
        }
        let moved = src.cam * src.gain * ratio / max(gain, 1e-6);
        out += (moved - out) * w;
    }
    return out;
}

@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    return develop_at(uv);
}

// The same render for a 16-bit export: each channel rounded to 0..65535, two to a u32
// (red | green << 16, blue | alpha << 16) in an rg32uint target.
@fragment
fn fs_main16(@location(0) uv: vec2<f32>) -> @location(0) vec2<u32> {
    let q = vec4<u32>(round(clamp(develop_at(uv), vec4<f32>(0.0), vec4<f32>(1.0)) * 65535.0));
    return vec2<u32>(q.x | (q.y << 16u), q.z | (q.w << 16u));
}

// The developed, encoded color of the output pixel at `uv`.
fn develop_at(uv: vec2<f32>) -> vec4<f32> {
    // Must match rawlab_core::develop::geometry::{apply, on_photo}.
    let disp = vec2<f32>(
        dot(P.geom[0].xyz, vec3<f32>(uv, 1.0)),
        dot(P.geom[1].xyz, vec3<f32>(uv, 1.0)),
    );
    if (any(disp < vec2<f32>(-1e-4)) || any(disp > vec2<f32>(1.0 + 1e-4))) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let here = read_cam(disp);
    var cam = here.cam;
    let gain = here.gain;
    let guide_uv = here.guide_uv;
    if (P.mask_info.w > 0.5) {
        cam = apply_spots(disp, cam, gain);
    }

    let balanced = white_balance(cam);
    let exposed = apply_profile_table(max(mat_mul(P.cam_to_rgb, balanced), vec3<f32>(0.0))) * P.tone_a.x * gain;
    var rgb = apply_profile_look(exposed);
    if (P.local.w > 0.5) {
        if (P.tone_b.w > 4.5) {
            rgb = apply_local_tone(rgb, cam, guide_uv);
        }
        rgb = apply_local(rgb, cam, guide_uv);
    }
    if (P.mask_info.x > 0.5) {
        rgb = apply_masks(rgb, cam, guide_uv, disp);
    }

    let l = dot(rgb, LUMA);
    let v = pow(max(l, 0.0), 1.0 / TONE_GAMMA);
    let l2 = pow(max(apply_base_curve(tone(v)), 0.0), TONE_GAMMA);
    var toned: vec3<f32>;
    if (l > 1e-6) {
        toned = rgb * (l2 / l);
    } else {
        toned = vec3<f32>(l2);
    }

    if (P.color.z > 0.5) {
        for (var c = 0u; c < 3u; c++) {
            let g = curve_apply(c, pow(max(toned[c], 0.0), 1.0 / CURVE_GAMMA));
            toned[c] = pow(max(g, 0.0), CURVE_GAMMA);
        }
    }

    var lin = mat_mul(P.rgb_to_out, toned);
    if (P.color.w > 0.5) {
        lin = adjust_color(lin);
    }
    if (P.grade[4].z > 0.5) {
        lin = apply_grade(lin);
    }
    // The output stage, as rawlab_core::develop::OutputParams::finish.
    var out: vec3<f32>;
    if (P.output[1].w > 0.5) {
        out = clamp(mat_mul(P.output, lin), vec3<f32>(0.0), vec3<f32>(1.0));
    } else {
        out = clamp(lin, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (P.effects[1].z > 0.5 || P.effects[1].w > 0.5) {
        out = clamp(apply_effects(out, disp), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (P.view.x > 0.5) {
        out = clip_overlay(out);
    }
    return vec4<f32>(output_encode(out.x), output_encode(out.y), output_encode(out.z), 1.0);
}

// The output space's transfer curve. Must match rawlab_core::develop::OutputParams::encode.
fn output_encode(x: f32) -> f32 {
    let g = P.output[0].w;
    if (g > 0.0) {
        return pow(clamp(x, 0.0, 1.0), 1.0 / g);
    }
    return srgb_encode(x);
}
