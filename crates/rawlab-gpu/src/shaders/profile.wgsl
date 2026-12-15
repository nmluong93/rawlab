// Camera color profile, appended to develop.wgsl: lookup table in linear ProPhoto before
// exposure, base tone curve on perceptual luminance after the Tone sliders. Must match
// rawlab_core::develop::profile.
//
// P.profile_info: hue divisions, saturation divisions, value divisions, flags (1 table,
// 2 base curve). The base curve sits in P.curve[i].w. Table entries (hue shift degrees,
// saturation scale, value scale, unused) are in profile_table, ordered value, hue, saturation.

@group(0) @binding(6) var<storage, read> profile_table: array<vec4<f32>>;

fn profile_table_on() -> bool {
    return (u32(P.profile_info.w) & 1u) != 0u;
}

fn base_curve_on() -> bool {
    return (u32(P.profile_info.w) & 2u) != 0u;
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

fn profile_entry(vi: u32, hi: u32, si: u32) -> vec3<f32> {
    let hd = u32(P.profile_info.x);
    let sd = u32(P.profile_info.y);
    return profile_table[(vi * hd + hi) * sd + si].xyz;
}

fn lerp3(a: vec3<f32>, b: vec3<f32>, t: f32) -> vec3<f32> {
    return a + (b - a) * t;
}

// Bilinear in hue and saturation on one value plane.
fn profile_plane(vi: u32, h0: u32, h1: u32, th: f32, s: vec3<f32>) -> vec3<f32> {
    let s0 = u32(s.x);
    let s1 = u32(s.y);
    let lo = lerp3(profile_entry(vi, h0, s0), profile_entry(vi, h0, s1), s.z);
    let hi = lerp3(profile_entry(vi, h1, s0), profile_entry(vi, h1, s1), s.z);
    return lerp3(lo, hi, th);
}

// Lookup table on one linear ProPhoto pixel: hue wraps, saturation and value clamp.
fn profile_map(rgb: vec3<f32>) -> vec3<f32> {
    let hsv = rgb_to_hsv(rgb);
    let hd = u32(P.profile_info.x);
    let hf = hsv.x * f32(hd) / 6.0;
    let h0 = min(u32(floor(hf)), hd - 1u);
    let h1 = (h0 + 1u) % hd;
    let th = clamp(hf - f32(h0), 0.0, 1.0);
    let s = profile_axis(hsv.y, u32(P.profile_info.y));
    let v = profile_axis(hsv.z, u32(P.profile_info.z));
    let e = lerp3(profile_plane(u32(v.x), h0, h1, th, s), profile_plane(u32(v.y), h0, h1, th, s), v.z);
    var h = hsv.x + e.x * (6.0 / 360.0);
    if (h < 0.0) {
        h += 6.0;
    }
    if (h >= 6.0) {
        h -= 6.0;
    }
    return hsv_to_rgb(vec3<f32>(h, clamp(hsv.y * e.y, 0.0, 1.0), hsv.z * e.z));
}

// The profile's lookup table on a linear Rec.2020 pixel, before exposure.
fn apply_profile_table(rgb: vec3<f32>) -> vec3<f32> {
    if (!profile_table_on()) {
        return rgb;
    }
    let pro = mat_mul(P.profile_in, rgb);
    return max(mat_mul(P.profile_out, profile_map(pro)), vec3<f32>(0.0));
}

// The profile's base tone curve on perceptual luminance (identity slope outside 0..1).
fn apply_base_curve(v: f32) -> f32 {
    if (!base_curve_on()) {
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
