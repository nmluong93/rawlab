// Pass 1, once per photo: black/white normalization and demosaic, bilinear (mode 0) or
// gradient-corrected (mode 1, Malvar-He-Cutler). Mode 2 is an RGB frame (a linear DNG, in an
// rgba16uint texture): normalization only, with per-channel black levels.
// Output: linear camera RGB (before white balance) in an rgba16float texture.
// Must match rawlab_core::develop::{demosaic_bilinear, demosaic_gradient_corrected,
// normalize_rgb}.

struct DemosaicParams {
    // CFA colors of the 2x2 tile in order (0,0) (1,0) (0,1) (1,1); 0 R, 1 G, 2 B.
    cfa: vec4<u32>,
    black: vec4<f32>,
    // x = white level, y = width, z = height, w = mode (0 bilinear, 1 gradient-corrected, 2 RGB)
    info: vec4<f32>,
    // Gradient-corrected only: per-channel gains the mosaic is balanced with (r, g, b, unused).
    gains: vec4<f32>,
};

@group(0) @binding(0) var raw_tex: texture_2d<u32>;
@group(0) @binding(1) var<uniform> P: DemosaicParams;

fn tile_index(x: i32, y: i32) -> u32 {
    return u32((y & 1) * 2 + (x & 1));
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    if (P.info.w > 1.5) {
        let raw = vec3<f32>(textureLoad(raw_tex, vec2<i32>(i32(pos.x), i32(pos.y)), 0).rgb);
        let v = max((raw - P.black.xyz) / (vec3<f32>(P.info.x) - P.black.xyz), vec3<f32>(0.0));
        return vec4<f32>(round_to_f16(v.x), round_to_f16(v.y), round_to_f16(v.z), 1.0);
    }
    if (P.info.w > 0.5) {
        return gradient_corrected(i32(pos.x), i32(pos.y));
    }
    let w = i32(P.info.y);
    let h = i32(P.info.z);
    let white = P.info.x;
    let x = i32(pos.x);
    let y = i32(pos.y);
    var sum = vec3<f32>(0.0);
    var cnt = vec3<f32>(0.0);
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let sx = clamp(x + dx, 0, w - 1);
            let sy = clamp(y + dy, 0, h - 1);
            let t = tile_index(sx, sy);
            let c = P.cfa[t];
            let black = P.black[t];
            let raw = f32(textureLoad(raw_tex, vec2<i32>(sx, sy), 0).r);
            let v = max((raw - black) / (white - black), 0.0);
            if (c == 0u) { sum.x += v; cnt.x += 1.0; }
            else if (c == 1u) { sum.y += v; cnt.y += 1.0; }
            else { sum.z += v; cnt.z += 1.0; }
        }
    }
    let avg = sum / max(cnt, vec3<f32>(1.0));
    return vec4<f32>(round_to_f16(avg.x), round_to_f16(avg.y), round_to_f16(avg.z), 1.0);
}

// Reflect a coordinate into 0..n keeping its parity, so the mosaic color stays the same.
fn reflect_i(i: i32, n: i32) -> i32 {
    if (n < 3) {
        return clamp(i, 0, n - 1);
    }
    var r = abs(i);
    if (r > n - 1) {
        r = 2 * (n - 1) - r;
    }
    return r;
}

fn cfa_at(x: i32, y: i32) -> u32 {
    let w = i32(P.info.y);
    let h = i32(P.info.z);
    return P.cfa[tile_index(reflect_i(x, w), reflect_i(y, h))];
}

// Normalized sample balanced with its channel's gain.
fn balanced_at(x: i32, y: i32) -> f32 {
    let w = i32(P.info.y);
    let h = i32(P.info.z);
    let sx = reflect_i(x, w);
    let sy = reflect_i(y, h);
    let t = tile_index(sx, sy);
    let black = P.black[t];
    let raw = f32(textureLoad(raw_tex, vec2<i32>(sx, sy), 0).r);
    return max((raw - black) / (P.info.x - black), 0.0) * P.gains[P.cfa[t]];
}

fn gradient_corrected(x: i32, y: i32) -> vec4<f32> {
    let c = cfa_at(x, y);
    let centre = balanced_at(x, y);
    let cross = balanced_at(x - 1, y) + balanced_at(x + 1, y) + balanced_at(x, y - 1) + balanced_at(x, y + 1);
    let diag = balanced_at(x - 1, y - 1) + balanced_at(x + 1, y - 1) + balanced_at(x - 1, y + 1) + balanced_at(x + 1, y + 1);
    let horiz2 = balanced_at(x - 2, y) + balanced_at(x + 2, y);
    let vert2 = balanced_at(x, y - 2) + balanced_at(x, y + 2);
    let axis2 = horiz2 + vert2;
    var v = array<f32, 3>(0.0, 0.0, 0.0);
    v[c] = centre;
    if (c == 1u) {
        let along_row = (4.0 * (balanced_at(x - 1, y) + balanced_at(x + 1, y)) + 5.0 * centre - horiz2 - diag + 0.5 * vert2) / 8.0;
        let along_col = (4.0 * (balanced_at(x, y - 1) + balanced_at(x, y + 1)) + 5.0 * centre - vert2 - diag + 0.5 * horiz2) / 8.0;
        let row_color = cfa_at(x + 1, y);
        v[row_color] = along_row;
        v[2u - row_color] = along_col;
    } else {
        v[1] = (4.0 * centre + 2.0 * cross - axis2) / 8.0;
        v[2u - c] = (6.0 * centre + 2.0 * diag - 1.5 * axis2) / 8.0;
    }
    return vec4<f32>(
        round_to_f16(max(v[0] / P.gains.x, 0.0)),
        round_to_f16(max(v[1] / P.gains.y, 0.0)),
        round_to_f16(max(v[2] / P.gains.z, 0.0)),
        1.0,
    );
}

// Round to the nearest half-float value ourselves before the rgba16float write. Drivers differ
// (lavapipe truncates, others round), and strong color edits make that difference visible.
// Must match rawlab_core::develop::round_to_f16.
fn round_to_f16(x: f32) -> f32 {
    let bits = bitcast<u32>(x);
    let lsb = (bits >> 13u) & 1u;
    return bitcast<f32>((bits + 0x0FFFu + lsb) & ~0x1FFFu);
}
