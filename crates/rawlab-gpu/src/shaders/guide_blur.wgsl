// Once per photo: one direction of a separable Gaussian blur of a guide image.
// Must match rawlab_core::local::blur.

struct BlurParams {
    // direction x, direction y, radius, unused
    info: vec4<i32>,
    // Weights for offsets 0..=radius, four per entry.
    weights: array<vec4<f32>, 16>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> P: BlurParams;

fn round_to_f16(x: f32) -> f32 {
    let bits = bitcast<u32>(x);
    let lsb = (bits >> 13u) & 1u;
    return bitcast<f32>((bits + 0x0FFFu + lsb) & ~0x1FFFu);
}

fn weight(i: i32) -> f32 {
    return P.weights[i / 4][i % 4];
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src, 0));
    let p = vec2<i32>(i32(pos.x), i32(pos.y));
    let dir = P.info.xy;
    let r = P.info.z;
    var acc = vec2<f32>(0.0);
    for (var k = -r; k <= r; k++) {
        let q = clamp(p + dir * k, vec2<i32>(0), dims - 1);
        acc += weight(abs(k)) * textureLoad(src, q, 0).rg;
    }
    return vec4<f32>(round_to_f16(acc.x), round_to_f16(acc.y), 0.0, 1.0);
}
