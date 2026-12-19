// Effects, appended to develop.wgsl: post-crop vignetting and grain, after the clamp, placed
// by the pixel's position in the cropped picture. Must match rawlab_core::develop::effects.
//
// P.effects[0]: vignette amount, start, width, roundness; [1]: highlights, crop aspect,
// vignette on, grain on; [2], [3]: upright photo -> cropped picture; [4]: grain stops, cell
// (output pixels), roughness, unused; [5]: cropped picture size in pixels; [6]: the output
// space's luminance weights.

const VIGNETTE_HIGHLIGHT_START: f32 = 0.5;

fn vignette_distance(x: f32, y: f32, roundness: f32, aspect: f32) -> f32 {
    if (roundness >= 0.0) {
        let ellipse = sqrt(x * x + y * y);
        let circle = sqrt((x * aspect) * (x * aspect) + y * y) / max(aspect, 1.0);
        return ellipse + (circle - ellipse) * roundness;
    }
    let p = 2.0 - 6.0 * roundness;
    return pow(pow(abs(x), p) + pow(abs(y), p), 1.0 / p);
}

fn apply_vignette(rgb: vec3<f32>, c: vec2<f32>) -> vec3<f32> {
    let v = P.effects[0];
    let d = vignette_distance(2.0 * c.x - 1.0, 2.0 * c.y - 1.0, v.w, P.effects[1].y);
    let t = smoothstep(v.y, v.y + v.z, d);
    if (v.x < 0.0) {
        let spare = 1.0 - P.effects[1].x * smoothstep(VIGNETTE_HIGHLIGHT_START, 1.0, dot(rgb, P.effects[6].xyz));
        return rgb * (1.0 + v.x * t * spare);
    }
    return rgb + (vec3<f32>(1.0) - rgb) * v.x * t;
}

fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn lattice(x: i32, y: i32, seed: u32) -> f32 {
    let h = pcg((u32(x) * 0x8da6b343u) ^ (u32(y) * 0xd8163841u) ^ seed);
    return f32(h >> 8u) / 16777216.0 * 2.0 - 1.0;
}

fn value_noise(p: vec2<f32>, seed: u32) -> f32 {
    let f = floor(p);
    let i = vec2<i32>(f);
    let t = p - f;
    let w = t * t * (3.0 - 2.0 * t);
    let a = lattice(i.x, i.y, seed);
    let b = lattice(i.x + 1, i.y, seed);
    let c = lattice(i.x, i.y + 1, seed);
    let d = lattice(i.x + 1, i.y + 1, seed);
    let top = a + (b - a) * w.x;
    let bottom = c + (d - c) * w.x;
    return top + (bottom - top) * w.y;
}

fn grain_noise(c: vec2<f32>) -> f32 {
    let g = P.effects[4];
    let p = c * P.effects[5].xy / g.y;
    let coarse = value_noise(p, 0x2f6b1d3au);
    let fine = value_noise(p * 2.0 + vec2<f32>(0.5), 0x9e3779b9u);
    return coarse + (fine - coarse) * (g.z * 0.5);
}

fn apply_effects(rgb: vec3<f32>, disp: vec2<f32>) -> vec3<f32> {
    let c = vec2<f32>(
        dot(P.effects[2].xyz, vec3<f32>(disp, 1.0)),
        dot(P.effects[3].xyz, vec3<f32>(disp, 1.0)),
    );
    var out = rgb;
    if (P.effects[1].z > 0.5) {
        out = apply_vignette(out, c);
    }
    if (P.effects[1].w > 0.5) {
        out = out * exp2(grain_noise(c) * P.effects[4].x);
    }
    return out;
}
