// Builds the next, half-size mip level of the base image (2x2 box filter via bilinear tap).
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    return textureSampleLevel(src, samp, uv, 0.0);
}
