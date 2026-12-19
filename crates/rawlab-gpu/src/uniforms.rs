//! Uniform buffers shared with the WGSL shaders. Their layout must match the shader structs
//! field for field (std140-style 16-byte rows).

use rawlab_core::develop::geometry::Affine;
use rawlab_core::develop::{LENS_TABLE, MASK_ROWS, PROFILE_MAX_ENTRIES, ProfileParams};
use rawlab_core::develop::{SHADOW_CLIP_LEVEL, highlight_clip_level};
use rawlab_core::recipe::MAX_MASKS;
use rawlab_core::{DevelopParams, Orientation};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct DemosaicUniform {
    pub(crate) cfa: [u32; 4],
    pub(crate) black: [f32; 4],
    pub(crate) info: [f32; 4],
    pub(crate) gains: [f32; 4],
}

/// `struct DemosaicParams` in `shaders/demosaic.wgsl`: cfa, black, info, gains (4 rows).
const _: () = assert!(std::mem::size_of::<DemosaicUniform>() == 16 * 4);

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct DevelopUniform {
    wb: [f32; 4],
    cam_to_rgb: [[f32; 4]; 3],
    rgb_to_out: [[f32; 4]; 3],
    orient: [[f32; 4]; 2],
    geom: [[f32; 4]; 2],
    detail_a: [f32; 4],
    detail_b: [f32; 4],
    detail_c: [f32; 4],
    detail_d: [f32; 4],
    view: [f32; 4],
    tone_a: [f32; 4],
    tone_b: [f32; 4],
    color: [f32; 4],
    local: [f32; 4],
    hsl: [[f32; 4]; 8],
    lens_info: [f32; 4],
    lens_remap: [[f32; 4]; LENS_TABLE],
    lens_vignette: [[f32; 4]; LENS_TABLE / 4],
    curve: [[f32; 4]; rawlab_core::curve::LUT_SIZE],
    mask_info: [f32; 4],
    masks: [[[f32; 4]; MASK_ROWS]; MAX_MASKS],
    profile_in: [[f32; 4]; 3],
    profile_out: [[f32; 4]; 3],
    profile_info: [f32; 4],
    look_info: [f32; 4],
    grade: [[f32; 4]; 6],
    effects: [[f32; 4]; 7],
    output: [[f32; 4]; 3],
}

/// Size of `struct DevelopParams` in `shaders/develop.wgsl`, in 16-byte rows: wb 1, cam_to_rgb 3,
/// rgb_to_out 3, orient 2, geom 2, detail 4, view 1, tone_a 1, tone_b 1, color 1, local 1, hsl 8, lens_info 1, lens_remap
/// LENS_TABLE, lens_vignette LENS_TABLE / 4, curve LUT_SIZE, mask_info 1, masks MASK_ROWS per mask, profile_in 3,
/// profile_out 3, profile_info 1, look_info 1, grade 6, effects 7, output 3. Change this together with both
/// structs; a mismatch otherwise shows up only as wrong colors.
const DEVELOP_UNIFORM_ROWS: usize = 1
    + 3
    + 3
    + 2
    + 2
    + 4
    + 1
    + 1
    + 1
    + 1
    + 1
    + 8
    + 1
    + LENS_TABLE
    + LENS_TABLE / 4
    + rawlab_core::curve::LUT_SIZE
    + 1
    + MASK_ROWS * MAX_MASKS
    + 3
    + 3
    + 1
    + 1
    + 6
    + 7
    + 3;
/// The shader's mask array holds this many masks.
const _: () = assert!(MAX_MASKS == 8);
/// The shader reads this many rows per mask.
const _: () = assert!(MASK_ROWS == 6);
/// The shader indexes the lens tables with these sizes.
const _: () = assert!(LENS_TABLE == 64);
const _: () = assert!(std::mem::size_of::<DevelopUniform>() == 16 * DEVELOP_UNIFORM_ROWS);

fn rows(m: &[[f32; 3]; 3]) -> [[f32; 4]; 3] {
    m.map(|r| [r[0], r[1], r[2], 0.0])
}

impl DevelopUniform {
    pub(crate) fn new(
        p: &DevelopParams,
        orientation: Orientation,
        lod: f32,
        to_display: &Affine,
        show_clipping: bool,
    ) -> Self {
        let o = orientation.display_to_source();
        let d = &p.detail;
        Self {
            wb: [p.wb[0], p.wb[1], p.wb[2], 0.0],
            cam_to_rgb: rows(&p.cam_to_rgb),
            rgb_to_out: rows(&p.rgb_to_out),
            orient: [[o[0][0], o[0][1], o[0][2], 0.0], [o[1][0], o[1][1], o[1][2], 0.0]],
            geom: to_display.map(|r| [r[0], r[1], r[2], 0.0]),
            detail_a: [d.sharpen_gain, d.radius, d.halo, d.masking],
            detail_b: [d.luminance, d.luminance_mix, d.luminance_contrast, d.color],
            detail_c: [
                d.color_sigma,
                d.color_spread,
                (d.sharpen_on as u32 | (d.luminance_on as u32) << 1 | (d.color_on as u32) << 2) as f32,
                0.0,
            ],
            detail_d: [d.luminance_coarse, d.color_coarse, 0.0, 0.0],
            view: [
                if show_clipping { 1.0 } else { 0.0 },
                highlight_clip_level(),
                SHADOW_CLIP_LEVEL,
                0.0,
            ],
            tone_a: [p.exposure_gain, p.contrast, p.highlights, p.shadows],
            tone_b: [p.whites, p.blacks, lod, p.process.number() as f32],
            color: [
                p.vibrance,
                p.saturation,
                if p.curve_on { 1.0 } else { 0.0 },
                if p.color_on { 1.0 } else { 0.0 },
            ],
            local: [p.texture, p.clarity, p.dehaze, if p.local_on { 1.0 } else { 0.0 }],
            hsl: p.hsl,
            lens_info: [
                p.lens.aspect[0],
                p.lens.aspect[1],
                if p.lens.on { 1.0 } else { 0.0 },
                if p.lens.ca_on { 1.0 } else { 0.0 },
            ],
            lens_remap: p.lens.remap,
            lens_vignette: std::array::from_fn(|i| std::array::from_fn(|k| p.lens.vignette[4 * i + k])),
            // The profile's base curve rides in the unused fourth column.
            curve: std::array::from_fn(|i| {
                let e = p.curve[i];
                [
                    e[0],
                    e[1],
                    e[2],
                    p.profile.base_curve.as_ref().map_or(0.0, |c| c[i]),
                ]
            }),
            mask_info: [
                p.masks.rows.len().min(MAX_MASKS) as f32,
                p.masks.aspect,
                p.masks.dabs.len() as f32,
                p.spots.rows.len() as f32,
            ],
            masks: std::array::from_fn(|i| p.masks.rows.get(i).copied().unwrap_or_default()),
            profile_in: rows(&p.profile.to_profile),
            profile_out: rows(&p.profile.from_profile),
            profile_info: profile_info(p),
            look_info: match &p.profile.look {
                Some(l) => [
                    l.hue_divs as f32,
                    l.sat_divs as f32,
                    l.val_divs as f32,
                    p.profile.table.as_ref().map_or(0, |t| t.entries.len()) as f32,
                ],
                None => [1.0, 1.0, 1.0, 0.0],
            },
            grade: {
                let g = &p.grade;
                let w = g.wheels;
                [
                    w[0],
                    w[1],
                    w[2],
                    w[3],
                    [g.pivot, g.reach, if g.on { 1.0 } else { 0.0 }, 0.0],
                    [g.shadows_tint[0], g.shadows_tint[1], 0.0, 0.0],
                ]
            },
            effects: {
                let e = &p.effects;
                let m = e.crop_from_display;
                [
                    e.vignette,
                    e.vignette_b,
                    [m[0][0], m[0][1], m[0][2], 0.0],
                    [m[1][0], m[1][1], m[1][2], 0.0],
                    // Fit-to-window previews average many grain cells into one pixel.
                    [e.grain_amount_at(lod.exp2()), e.grain[1], e.grain[2], e.grain[3]],
                    [e.output_size[0], e.output_size[1], 0.0, 0.0],
                    [e.luma[0], e.luma[1], e.luma[2], 0.0],
                ]
            },
            // Linear sRGB to the output space; [0].w: the encoding power (0: the sRGB curve);
            // [1].w: 1 for a wide space (the matrix runs).
            output: {
                let o = &p.output;
                let mut m = rows(&o.from_srgb);
                m[0][3] = o.space.gamma().unwrap_or(0.0);
                m[1][3] = if o.wide() { 1.0 } else { 0.0 };
                m
            },
        }
    }
}

/// Lookup table size and flags (1 table, 2 base curve, 4 look, 8 table and 16 look indexed by
/// sRGB-encoded value), as `profile.wgsl` reads them.
fn profile_info(p: &DevelopParams) -> [f32; 4] {
    let pr = &p.profile;
    let flags = pr.table.is_some() as u32
        | (pr.base_curve.is_some() as u32) << 1
        | (pr.look.is_some() as u32) << 2
        | (pr.table.as_ref().is_some_and(|t| t.srgb_values) as u32) << 3
        | (pr.look.as_ref().is_some_and(|t| t.srgb_values) as u32) << 4;
    match &pr.table {
        Some(t) => [
            t.hue_divs as f32,
            t.sat_divs as f32,
            t.val_divs as f32,
            flags as f32,
        ],
        None => [1.0, 1.0, 1.0, flags as f32],
    }
}

/// The profile's tables as storage buffer rows (hue shift, saturation scale, value scale,
/// unused): the lookup table's, then the look table's, at most [`PROFILE_MAX_ENTRIES`] (the
/// buffer's size; the DCP reader refuses larger profiles).
pub(crate) fn profile_rows(p: &ProfileParams) -> Vec<[f32; 4]> {
    p.table
        .iter()
        .chain(p.look.iter())
        .flat_map(|t| t.entries.iter())
        .take(PROFILE_MAX_ENTRIES)
        .map(|e| [e[0], e[1], e[2], 0.0])
        .collect()
}

/// Parameters of the guide extract pass (`shaders/guide_extract.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ExtractUniform {
    pub(crate) info: [u32; 4],
    pub(crate) wb: [f32; 4],
}

/// Parameters of the separable guide blur pass (`shaders/guide_blur.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct BlurUniform {
    pub(crate) info: [i32; 4],
    pub(crate) weights: [[f32; 4]; 16],
}

/// Parameters of the bilateral tone guide blur pass (`shaders/guide_bilateral.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct BilateralUniform {
    pub(crate) info: [i32; 4],
    pub(crate) range: [f32; 4],
    pub(crate) weights: [[f32; 4]; 16],
}

/// `struct ExtractParams` in `shaders/guide_extract.wgsl`: info, wb (2 rows).
const _: () = assert!(std::mem::size_of::<ExtractUniform>() == 16 * 2);
/// `struct BlurParams` in `shaders/guide_blur.wgsl`: info, 16 rows of weights (17 rows).
const _: () = assert!(std::mem::size_of::<BlurUniform>() == 16 * 17);
/// `struct BilateralParams` in `shaders/guide_bilateral.wgsl`: info, range, 16 rows of weights
/// (18 rows).
const _: () = assert!(std::mem::size_of::<BilateralUniform>() == 16 * 18);

/// The rows of the develop pass's storage buffer: the masks' brush dabs, then the spots
/// (`mask_info.z` says where they start). Borrowed when there are no spots.
pub(crate) fn storage_rows(p: &DevelopParams) -> std::borrow::Cow<'_, [[[f32; 4]; 2]]> {
    if p.spots.rows.is_empty() {
        std::borrow::Cow::Borrowed(&p.masks.dabs)
    } else {
        std::borrow::Cow::Owned([p.masks.dabs.as_slice(), p.spots.rows.as_slice()].concat())
    }
}
