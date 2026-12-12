// Pass 2, on every change: all per-pixel adjustments fused in one shader.
// Process version 1. Must match rawlab_core::develop::{develop_pixel, tone_v1}.

struct DevelopParams {
    wb: vec4<f32>,
    cam_to_rgb: array<vec4<f32>, 3>,
    rgb_to_out: array<vec4<f32>, 3>,
    // Display (u, v, 1) -> source uv, two rows.
    orient: array<vec4<f32>, 2>,
    // exposure gain, contrast, highlights, shadows
    tone_a: vec4<f32>,
    // whites, blacks, mip level, unused
    tone_b: vec4<f32>,
};

@group(0) @binding(0) var base: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> P: DevelopParams;

const LUMA = vec3<f32>(0.2627002, 0.6779981, 0.0593017);
const TONE_GAMMA: f32 = 2.2;
const SHOULDER: f32 = 0.85;

fn mat_mul(m: array<vec4<f32>, 3>, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(m[0].xyz, v), dot(m[1].xyz, v), dot(m[2].xyz, v));
}

fn bell(x: f32, center: f32, width: f32) -> f32 {
    let d = (x - center) / width;
    return exp(-d * d);
}

fn tone_v1(v_in: f32) -> f32 {
    let contrast = P.tone_a.y;
    let highlights = P.tone_a.z;
    let shadows = P.tone_a.w;
    let whites = P.tone_b.x;
    let blacks = P.tone_b.y;
    var v = v_in;
    v += shadows * 0.25 * bell(v, 0.25, 0.22);
    v += highlights * 0.25 * bell(v, 0.75, 0.22);
    v += blacks * 0.08 * (1.0 - smoothstep(0.0, 0.35, v));
    v += whites * 0.10 * smoothstep(0.55, 1.0, v);
    v = max(v, 0.0);

    let b = min(v, 1.0);
    let over = v - b;
    var shaped: f32;
    if (contrast >= 0.0) {
        let s = b * b * (3.0 - 2.0 * b);
        shaped = b + (s - b) * contrast;
    } else {
        shaped = 0.5 + (b - 0.5) * (1.0 + 0.5 * contrast);
    }
    v = shaped + over;

    if (v > SHOULDER) {
        let room = 1.0 - SHOULDER;
        v = SHOULDER + room * (1.0 - exp(-(v - SHOULDER) / room));
    }
    return v;
}

fn srgb_encode(x: f32) -> f32 {
    let c = clamp(x, 0.0, 1.0);
    if (c <= 0.0031308) {
        return 12.92 * c;
    }
    return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let src_uv = vec2<f32>(
        dot(P.orient[0].xyz, vec3<f32>(uv, 1.0)),
        dot(P.orient[1].xyz, vec3<f32>(uv, 1.0)),
    );
    let cam = textureSampleLevel(base, samp, src_uv, P.tone_b.z).rgb;

    let balanced = min(cam * P.wb.xyz, vec3<f32>(1.0));
    let rgb = max(mat_mul(P.cam_to_rgb, balanced), vec3<f32>(0.0)) * P.tone_a.x;

    let l = dot(rgb, LUMA);
    let v = pow(max(l, 0.0), 1.0 / TONE_GAMMA);
    let l2 = pow(tone_v1(v), TONE_GAMMA);
    var toned: vec3<f32>;
    if (l > 1e-6) {
        toned = rgb * (l2 / l);
    } else {
        toned = vec3<f32>(l2);
    }

    let out = clamp(mat_mul(P.rgb_to_out, toned), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(srgb_encode(out.x), srgb_encode(out.y), srgb_encode(out.z), 1.0);
}
