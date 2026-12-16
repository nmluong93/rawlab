// Once per photo: one direction of the separable bilateral blur that builds the tone guide
// (local Highlights and Shadows). Must match rawlab_core::local::bilateral_blur.

struct BilateralParams {
    // direction x, direction y, radius, unused
    info: vec4<i32>,
    // 1 / (2 range^2), unused x3
    range: vec4<f32>,
    // Gaussian weights for offsets 0..=radius, four per entry.
    weights: array<vec4<f32>, 16>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> P: BilateralParams;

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
    let centre = textureLoad(src, p, 0).r;
    var acc = 0.0;
    var total = 0.0;
    for (var k = -r; k <= r; k++) {
        let q = textureLoad(src, clamp(p + dir * k, vec2<i32>(0), dims - 1), 0).r;
        let d = q - centre;
        let w = weight(abs(k)) * exp(-d * d * P.range.x);
        acc += w * q;
        total += w;
    }
    return vec4<f32>(round_to_f16(acc / total), 0.0, 0.0, 1.0);
}
