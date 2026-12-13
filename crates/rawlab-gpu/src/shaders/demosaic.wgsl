// Pass 1, once per photo: black/white normalization and bilinear demosaic.
// Output: linear camera RGB (before white balance) in an rgba16float texture.
// Must match rawlab_core::develop::demosaic_bilinear.

struct DemosaicParams {
    // CFA colors of the 2x2 tile in order (0,0) (1,0) (0,1) (1,1); 0 R, 1 G, 2 B.
    cfa: vec4<u32>,
    black: vec4<f32>,
    // x = white level, y = width, z = height
    info: vec4<f32>,
};

@group(0) @binding(0) var raw_tex: texture_2d<u32>;
@group(0) @binding(1) var<uniform> P: DemosaicParams;

fn tile_index(x: i32, y: i32) -> u32 {
    return u32((y & 1) * 2 + (x & 1));
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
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

// Round to the nearest half-float value ourselves before the rgba16float write. Drivers differ
// (lavapipe truncates, others round), and strong color edits make that difference visible.
// Must match rawlab_core::develop::round_to_f16.
fn round_to_f16(x: f32) -> f32 {
    let bits = bitcast<u32>(x);
    let lsb = (bits >> 13u) & 1u;
    return bitcast<f32>((bits + 0x0FFFu + lsb) & ~0x1FFFu);
}
