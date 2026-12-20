//! The pure-Rust decoder backed by the `rawler` crate.

use std::path::Path;

use crate::color::Mat3;
use crate::lens::{PhotoLens, lens_name, read_sony_profile};

use super::metadata::text;
use super::{
    DecodeError, Mosaic, Orientation, PhotoMetadata, PhotoSummary, PreviewImage, Ratio, RawDecoder, RawFrame,
    Samples, SensorImage, build_frame,
};

/// Pure-Rust decoder backed by the `rawler` crate.
pub struct RawlerDecoder;

impl RawDecoder for RawlerDecoder {
    fn name(&self) -> &'static str {
        "rawler"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &[
            "arw", "sr2", "srf", "cr2", "cr3", "nef", "raf", "rw2", "orf", "pef", "dng",
        ]
    }

    fn decode_file(&self, path: &Path) -> Result<RawFrame, DecodeError> {
        if !path.exists() {
            return Err(DecodeError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                path.display().to_string(),
            )));
        }
        let source = rawler::rawsource::RawSource::new(path)?;
        // A malformed file must give an error, never take the app down: rawler can panic on
        // some corrupt inputs, so contain that here.
        let decoded = std::panic::catch_unwind(|| {
            rawler::decode(&source, &rawler::decoders::RawDecodeParams::default())
        })
        .map_err(|_| DecodeError::Corrupt("the decoder failed on this file".into()))?;
        let img = decoded.map_err(|e| match e {
            rawler::RawlerError::Unsupported { .. } => DecodeError::Unsupported(e.to_string()),
            other => DecodeError::Corrupt(other.to_string()),
        })?;
        // Lens facts are optional: a file whose metadata cannot be read still opens.
        let lens =
            std::panic::catch_unwind(|| lens_from_rawler(&source, &img.clean_make)).unwrap_or_default();
        // Only a DNG may hold an RGB image. Other formats with three samples per pixel (Sony
        // and Nikon small RAWs, Sigma Foveon) arrive white balanced or converted from YCbCr,
        // which the camera matrix does not describe, so they stay refused.
        let dng = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dng"));
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| frame_from_rawler(img, lens, dng)))
            .map_err(|_| DecodeError::Corrupt("the decoder failed on this file".into()))?
    }

    fn read_summary(&self, path: &Path) -> Result<PhotoSummary, DecodeError> {
        let source = rawler::rawsource::RawSource::new(path)?;
        std::panic::catch_unwind(|| summary_from_rawler(&source))
            .map_err(|_| DecodeError::Corrupt("the decoder failed on this file".into()))?
    }

    fn read_metadata(&self, path: &Path) -> Result<PhotoMetadata, DecodeError> {
        let source = rawler::rawsource::RawSource::new(path)?;
        std::panic::catch_unwind(|| metadata_from_rawler(&source))
            .map_err(|_| DecodeError::Corrupt("the decoder failed on this file".into()))?
    }
}

/// Longest side of the preview [`PhotoSummary`] keeps; plenty for catalog thumbnails.
const PREVIEW_MAX_SIDE: u32 = 1024;

/// The shared rawler loader (camera definitions are parsed once).
fn loader() -> &'static rawler::RawLoader {
    static LOADER: std::sync::OnceLock<rawler::RawLoader> = std::sync::OnceLock::new();
    LOADER.get_or_init(rawler::RawLoader::new)
}

/// Metadata and the embedded preview. Only the file's container is parsed; the sensor data is
/// not decompressed.
fn summary_from_rawler(source: &rawler::rawsource::RawSource) -> Result<PhotoSummary, DecodeError> {
    let params = rawler::decoders::RawDecodeParams::default();
    let decoder = loader().get_decoder(source).map_err(|e| match e {
        rawler::RawlerError::Unsupported { .. } => DecodeError::Unsupported(e.to_string()),
        other => DecodeError::Corrupt(other.to_string()),
    })?;
    // Metadata and preview are both optional: a file without them still imports.
    let meta = decoder.raw_metadata(source, &params).ok();
    let preview = decoder
        .preview_image(source, &params)
        .ok()
        .flatten()
        .or_else(|| decoder.thumbnail_image(source, &params).ok().flatten())
        .map(|img| {
            // Some brands embed a full-size JPEG: shrink it at once, so parallel imports do not
            // each hold a full-resolution RGB copy.
            let (w, h) = (img.width(), img.height());
            let img = if w.max(h) > PREVIEW_MAX_SIDE {
                let scale = PREVIEW_MAX_SIDE as f64 / w.max(h) as f64;
                let side = |v: u32| ((v as f64 * scale).round() as u32).max(1);
                img.thumbnail(side(w), side(h))
            } else {
                img
            };
            let rgb = img.into_rgb8();
            PreviewImage {
                width: rgb.width(),
                height: rgb.height(),
                rgb: rgb.into_raw(),
            }
        })
        .filter(|p| p.width > 0 && p.height > 0);
    let Some(meta) = meta else {
        return Ok(PhotoSummary {
            preview,
            ..Default::default()
        });
    };
    Ok(PhotoSummary {
        make: meta.make,
        model: meta.model,
        lens: text(meta.exif.lens_model),
        captured: text(meta.exif.date_time_original.or(meta.exif.create_date)),
        orientation: meta
            .exif
            .orientation
            .map(Orientation::from_exif)
            .unwrap_or_default(),
        preview,
    })
}

/// How the photo was taken, from the file's EXIF data. Only the container is parsed.
fn metadata_from_rawler(source: &rawler::rawsource::RawSource) -> Result<PhotoMetadata, DecodeError> {
    let params = rawler::decoders::RawDecodeParams::default();
    let meta = loader()
        .get_decoder(source)
        .and_then(|d| d.raw_metadata(source, &params))
        .map_err(|e| match e {
            rawler::RawlerError::Unsupported { .. } => DecodeError::Unsupported(e.to_string()),
            other => DecodeError::Corrupt(other.to_string()),
        })?;
    let exif = meta.exif;
    let ratio = |r: Option<rawler::formats::tiff::Rational>| r.and_then(|r| Ratio::positive(r.n, r.d));
    let iso = exif
        .iso_speed_ratings
        .map(u32::from)
        .or(exif.recommended_exposure_index)
        .or(exif.iso_speed)
        .filter(|&v| v > 0);
    Ok(PhotoMetadata {
        make: meta.make.trim().to_string(),
        model: meta.model.trim().to_string(),
        lens: text(exif.lens_model),
        captured: text(exif.date_time_original.or(exif.create_date)),
        exposure_time: ratio(exif.exposure_time),
        f_number: ratio(exif.fnumber),
        focal_length: ratio(exif.focal_length),
        exposure_bias: exif.exposure_bias.and_then(|r| Ratio::signed(r.n, r.d)),
        iso,
        artist: text(exif.artist),
        copyright: text(exif.copyright),
    })
}

/// Lens facts from rawler's EXIF reading, plus Sony's embedded correction data.
fn lens_from_rawler(source: &rawler::rawsource::RawSource, make: &str) -> PhotoLens {
    let params = rawler::decoders::RawDecodeParams::default();
    let exif = loader()
        .get_decoder(source)
        .and_then(|d| d.raw_metadata(source, &params))
        .map(|m| m.exif)
        .unwrap_or_default();
    let positive = |v: Option<f32>| v.filter(|x| x.is_finite() && *x > 0.0);
    PhotoLens {
        // Only Sony writes these tags.
        embedded: make
            .eq_ignore_ascii_case("sony")
            .then(|| read_sony_profile(source.buf()))
            .flatten(),
        lens_model: exif.lens_model.as_deref().and_then(lens_name),
        focal_mm: positive(exif.focal_length.map(|r| r.as_f32())),
        f_number: positive(exif.fnumber.map(|r| r.as_f32())),
        ..Default::default()
    }
}

fn frame_from_rawler(img: rawler::RawImage, lens: PhotoLens, dng: bool) -> Result<RawFrame, DecodeError> {
    use rawler::rawimage::RawImageData;

    let mosaic = sensor_layout(&img.photometric, img.cpp, dng)?;
    let black = black_levels(
        &img.blacklevel
            .levels
            .iter()
            .map(|r| r.as_f32())
            .collect::<Vec<_>>(),
        &mosaic,
    );
    // A linear DNG may give a white level per channel; the highest is the scale.
    let whites: Vec<f32> = match mosaic {
        Mosaic::Bayer(_) => img.whitelevel.as_bayer_array().to_vec(),
        Mosaic::XTrans(_) | Mosaic::Rgb => img.whitelevel.0.iter().map(|&v| v as f32).collect(),
    };
    let white = whites.into_iter().fold(0.0f32, f32::max);
    let crop = img
        .crop_area
        .or(img.active_area)
        .map(|r| (r.p.x, r.p.y, r.d.w, r.d.h));
    let samples = match &img.data {
        RawImageData::Integer(v) => Samples::Integer(v),
        RawImageData::Float(v) => Samples::Float(v),
    };
    build_frame(SensorImage {
        make: img.clean_make.clone(),
        model: img.clean_model.clone(),
        width: img.width,
        height: img.height,
        mosaic,
        black,
        white,
        wb_coeffs: img.wb_coeffs,
        xyz_to_cam: pick_color_matrix(&img),
        orientation: map_orientation(img.orientation),
        crop,
        lens,
        samples,
    })
}

/// How the decoded samples are laid out: a 2x2 Bayer mosaic, Fujifilm's 6x6 X-Trans mosaic,
/// or three samples per pixel in a DNG (a linear DNG). Anything else (monochrome, four-color
/// sensors, the small RGB RAWs of other formats) is refused.
pub(super) fn sensor_layout(
    photometric: &rawler::rawimage::RawPhotometricInterpretation,
    cpp: usize,
    dng: bool,
) -> Result<Mosaic, DecodeError> {
    use rawler::rawimage::RawPhotometricInterpretation as P;
    let color = |cfa: &rawler::CFA, x: usize, y: usize| cfa.color_at(y, x).min(255) as u8;
    match (photometric, cpp) {
        (P::Cfa(cfg), 1) if cfg.cfa.width == 2 && cfg.cfa.height == 2 => {
            let c = |x, y| color(&cfg.cfa, x, y);
            Ok(Mosaic::Bayer([c(0, 0), c(1, 0), c(0, 1), c(1, 1)]))
        }
        (P::Cfa(cfg), 1) if cfg.cfa.width == 6 && cfg.cfa.height == 6 => {
            Ok(Mosaic::XTrans(std::array::from_fn(|y| {
                std::array::from_fn(|x| color(&cfg.cfa, x, y))
            })))
        }
        (P::Cfa(cfg), _) => Err(DecodeError::Unsupported(format!(
            "sensor pattern {} ({}x{}) is neither Bayer nor X-Trans",
            cfg.cfa.name, cfg.cfa.width, cfg.cfa.height
        ))),
        (P::LinearRaw | P::BlackIsZero, 3) if dng => Ok(Mosaic::Rgb),
        (P::LinearRaw | P::BlackIsZero, 3) => Err(DecodeError::Unsupported(
            "reduced-size RGB RAW files (such as small or medium RAW) are not supported; \
             shoot full-size RAW"
                .into(),
        )),
        (_, n) => Err(DecodeError::Unsupported(format!(
            "images with {n} sample(s) per pixel and no color filter (monochrome) are not \
             supported"
        ))),
    }
}

/// Black levels in [`SensorImage::black`] order from the decoder's list: one value for all,
/// one per Bayer tile position, one per RGB channel, or for X-Trans their mean.
pub(super) fn black_levels(levels: &[f32], mosaic: &Mosaic) -> [f32; 4] {
    match (mosaic, levels) {
        (_, []) => [0.0; 4],
        (Mosaic::Rgb, [r, g, b, ..]) => [*r, *g, *b, 0.0],
        // Exactly one per 2x2 tile position. A larger repeat pattern (a 4x4 DNG
        // BlackLevelRepeatDim gives 16) is not in tile order, so its first level stands for all.
        (Mosaic::Bayer(_), [a, b, c, d]) => [*a, *b, *c, *d],
        // Fujifilm gives one level, or one per site of the 6x6 pattern that differ by noise.
        (Mosaic::XTrans(_), all) => [all.iter().sum::<f32>() / all.len() as f32; 4],
        (_, [v, ..]) => [*v; 4],
    }
}

fn pick_color_matrix(img: &rawler::RawImage) -> Mat3 {
    use rawler::imgop::xyz::Illuminant;
    let flat = img
        .color_matrix
        .get(&Illuminant::D65)
        .or_else(|| img.color_matrix.values().next())
        .filter(|m| m.len() >= 9);
    if let Some(m) = flat {
        return [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]];
    }
    let m = img.xyz_to_cam;
    let mat = [m[0], m[1], m[2]];
    if mat.iter().flatten().any(|v| *v != 0.0) {
        mat
    } else {
        // Unknown camera matrix: treat the camera as sRGB so the image is at least viewable.
        crate::color::invert3(&crate::color::SRGB_TO_XYZ).unwrap_or(crate::color::IDENTITY)
    }
}

fn map_orientation(o: rawler::decoders::Orientation) -> Orientation {
    use rawler::decoders::Orientation as R;
    match o {
        R::HorizontalFlip => Orientation::FlipHorizontal,
        R::Rotate180 => Orientation::Rotate180,
        R::VerticalFlip => Orientation::FlipVertical,
        R::Transpose => Orientation::Transpose,
        R::Rotate90 => Orientation::Rotate90,
        R::Transverse => Orientation::Transverse,
        R::Rotate270 => Orientation::Rotate270,
        R::Normal | R::Unknown => Orientation::Normal,
    }
}
