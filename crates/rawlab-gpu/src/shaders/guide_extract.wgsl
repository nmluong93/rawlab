// Once per photo: average block x block tiles of the base image (camera RGB) into log2
// luminance and the dark channel, for Texture, Clarity and Dehaze, or (mode 1) into chroma
// for two-scale color noise reduction.
// Must match rawlab_core::local::{extract, extract_chroma}.

struct ExtractParams {
    // block size, source width, source height, mode (0 luminance and dark channel, 1 chroma)
    info: vec4<u32>,
    // as-shot white balance multipliers in rgb, used for the dark channel; w is padding
    wb: vec4<f32>,
};

@group(0) @binding(0) var base: texture_2d<f32>;
@group(0) @binding(1) var<uniform> P: ExtractParams;

const GUIDE_LUMA = vec3<f32>(0.25, 0.5, 0.25);
const LOG_FLOOR: f32 = 1e-6;

// Must match rawlab_core::develop::round_to_f16.
fn round_to_f16(x: f32) -> f32 {
    let bits = bitcast<u32>(x);
    let lsb = (bits >> 13u) & 1u;
    return bitcast<f32>((bits + 0x0FFFu + lsb) & ~0x1FFFu);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let block = P.info.x;
    let gx = u32(pos.x);
    let gy = u32(pos.y);
    var sum = vec3<f32>(0.0);
    var n = 0.0;
    // Same loop order as the CPU (rows, then columns), so the sums round the same way.
    for (var y = gy * block; y < min((gy + 1u) * block, P.info.z); y++) {
        for (var x = gx * block; x < min((gx + 1u) * block, P.info.y); x++) {
            let p = textureLoad(base, vec2<u32>(x, y), 0).rgb;
            sum.x += p.x;
            sum.y += p.y;
            sum.z += p.z;
            n += 1.0;
        }
    }
    let avg = sum / n;
    let lum = avg.x * GUIDE_LUMA.x + avg.y * GUIDE_LUMA.y + avg.z * GUIDE_LUMA.z;
    if (P.info.w == 1u) {
        let l = max(lum, LOG_FLOOR);
        return vec4<f32>(round_to_f16(avg.x / l), round_to_f16(avg.z / l), 0.0, 1.0);
    }
    let lp = log2(max(lum, LOG_FLOOR));
    // Clipped at 1 on purpose: Dehaze's dark channel measures haze in the displayable range,
    // so reconstructed highlights above 1 must not count as haze.
    let dark = min(min(min(avg.x * P.wb.x, avg.y * P.wb.y), avg.z * P.wb.z), 1.0);
    return vec4<f32>(round_to_f16(lp), round_to_f16(dark), 0.0, 1.0);
}
