// Camera color profile, appended to develop.wgsl: lookup table in linear ProPhoto before
// exposure, look table after it, base tone curve on perceptual luminance after the Tone sliders. Must match
// rawlab_core::develop::profile.
//
// P.profile_info: lookup table divisions (hue, saturation, value) and flags; P.look_info:
// look table divisions and its first row. The base curve sits in P.curve[i].w. Table entries
// (hue shift degrees, saturation scale, value scale, unused) are in profile_table, ordered
// value, hue, saturation: the lookup table's rows, then the look table's.

@group(0) @binding(6) var<storage, read> profile_table: array<vec4<f32>>;

// Flags in P.profile_info.w: 1 table, 2 base curve, 4 look table, 8 table indexed by
// sRGB-encoded value, 16 look indexed by sRGB-encoded value.
fn profile_flag(bit: u32) -> bool {
    return (u32(P.profile_info.w) & bit) != 0u;
}

fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
    let mx = max(c.x, max(c.y, c.z));
    let mn = min(c.x, min(c.y, c.z));
    let range = mx - mn;
    if (mx <= 0.0 || range <= 0.0) {
        return vec3<f32>(0.0, 0.0, max(mx, 0.0));
    }
    var h: f32;
    if (c.x == mx) {
        h = (c.y - c.z) / range;
        if (h < 0.0) {
            h += 6.0;
        }
    } else if (c.y == mx) {
        h = 2.0 + (c.z - c.x) / range;
    } else {
        h = 4.0 + (c.x - c.y) / range;
    }
    return vec3<f32>(h, range / mx, mx);
}

fn hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
    let h = hsv.x;
    let s = hsv.y;
    let v = hsv.z;
    if (s <= 0.0) {
        return vec3<f32>(v);
    }
    let i = clamp(i32(floor(h)), 0, 5);
    let f = h - f32(i);
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    switch i {
        case 0: { return vec3<f32>(v, t, p); }
        case 1: { return vec3<f32>(q, v, p); }
        case 2: { return vec3<f32>(p, v, t); }
        case 3: { return vec3<f32>(p, q, v); }
        case 4: { return vec3<f32>(t, p, v); }
        default: { return vec3<f32>(v, p, q); }
    }
}

// Index, next index and weight along a clamped table axis of n points over 0..1.
fn profile_axis(x: f32, n: u32) -> vec3<f32> {
    if (n < 2u) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let f = clamp(x, 0.0, 1.0) * f32(n - 1u);
    let i = min(u32(f), n - 2u);
    return vec3<f32>(f32(i), f32(i + 1u), f - f32(i));
}

fn lerp3(a: vec3<f32>, b: vec3<f32>, t: f32) -> vec3<f32> {
    return a + (b - a) * t;
}

// A table in profile_table: divisions (hue, saturation, value), first row, sRGB value axis.
struct ProfileLut {
    dims: vec3<u32>,
    offset: u32,
    srgb: bool,
};

fn lut_entry(t: ProfileLut, vi: u32, hi: u32, si: u32) -> vec3<f32> {
    return profile_table[t.offset + (vi * t.dims.x + hi) * t.dims.y + si].xyz;
}

// Bilinear in hue and saturation on one value plane.
fn lut_plane(t: ProfileLut, vi: u32, h0: u32, h1: u32, th: f32, s: vec3<f32>) -> vec3<f32> {
    let s0 = u32(s.x);
    let s1 = u32(s.y);
    let lo = lerp3(lut_entry(t, vi, h0, s0), lut_entry(t, vi, h0, s1), s.z);
    let hi = lerp3(lut_entry(t, vi, h1, s0), lut_entry(t, vi, h1, s1), s.z);
    return lerp3(lo, hi, th);
}

// Lookup table on one linear ProPhoto pixel: hue wraps, saturation and value clamp.
fn lut_map(t: ProfileLut, rgb: vec3<f32>) -> vec3<f32> {
    let hsv = rgb_to_hsv(rgb);
    let hd = t.dims.x;
    let hf = hsv.x * f32(hd) / 6.0;
    let h0 = min(u32(floor(hf)), hd - 1u);
    let h1 = (h0 + 1u) % hd;
    let th = clamp(hf - f32(h0), 0.0, 1.0);
    let s = profile_axis(hsv.y, t.dims.y);
    var vx = hsv.z;
    if (t.srgb) {
        vx = srgb_encode(clamp(vx, 0.0, 1.0));
    }
    let v = profile_axis(vx, t.dims.z);
    let e = lerp3(lut_plane(t, u32(v.x), h0, h1, th, s), lut_plane(t, u32(v.y), h0, h1, th, s), v.z);
    var h = hsv.x + e.x * (6.0 / 360.0);
    if (h < 0.0) {
        h += 6.0;
    }
    if (h >= 6.0) {
        h -= 6.0;
    }
    return hsv_to_rgb(vec3<f32>(h, clamp(hsv.y * e.y, 0.0, 1.0), hsv.z * e.z));
}

fn lut_in_prophoto(t: ProfileLut, rgb: vec3<f32>) -> vec3<f32> {
    let pro = mat_mul(P.profile_in, rgb);
    return max(mat_mul(P.profile_out, lut_map(t, pro)), vec3<f32>(0.0));
}

// The profile's lookup table on a linear Rec.2020 pixel, before exposure.
fn apply_profile_table(rgb: vec3<f32>) -> vec3<f32> {
    if (!profile_flag(1u)) {
        return rgb;
    }
    let d = vec3<u32>(P.profile_info.xyz);
    return lut_in_prophoto(ProfileLut(d, 0u, profile_flag(8u)), rgb);
}

// The profile's look table, after exposure. Its rows follow the lookup table's.
fn apply_profile_look(rgb: vec3<f32>) -> vec3<f32> {
    if (!profile_flag(4u)) {
        return rgb;
    }
    let d = vec3<u32>(P.look_info.xyz);
    return lut_in_prophoto(ProfileLut(d, u32(P.look_info.w), profile_flag(16u)), rgb);
}

// The profile's base tone curve on perceptual luminance (identity slope outside 0..1).
fn apply_base_curve(v: f32) -> f32 {
    if (!profile_flag(2u)) {
        return v;
    }
    if (v <= 0.0) {
        return P.curve[0].w + v;
    }
    if (v >= 1.0) {
        return P.curve[255].w + (v - 1.0);
    }
    let f = v * 255.0;
    let i = min(u32(f), 254u);
    let t = f - f32(i);
    return P.curve[i].w + (P.curve[i + 1u].w - P.curve[i].w) * t;
}
