//! Writing developed images to disk.

use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("image is too large for JPEG ({0}x{1}, max 65535)")]
    TooLarge(u32, u32),
    #[error("refusing to overwrite a RAW original: {0}")]
    WouldOverwriteRaw(String),
    #[error("could not write the JPEG: {0}")]
    Encode(#[from] jpeg_encoder::EncodingError),
    #[error("could not write the file: {0}")]
    Io(#[from] std::io::Error),
    #[error(
        "cannot fit the image in {limit_kb} KB, even at the lowest quality (smallest is {smallest_kb} KB)"
    )]
    CannotFitLimit { limit_kb: u32, smallest_kb: u32 },
}

/// How the exported image is resized, as in Lightroom's Image Sizing section.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resize {
    /// Full size.
    None,
    /// Fit inside a width by height box, keeping the aspect ratio.
    WidthHeight {
        width: u32,
        height: u32,
    },
    /// Fit inside a box of these two sizes, whichever way the photo is oriented.
    Dimensions {
        long: u32,
        short: u32,
    },
    LongEdge(u32),
    ShortEdge(u32),
    /// Total pixel count, in megapixels.
    Megapixels(f32),
    /// Percentage of the full size.
    Percentage(f32),
}

/// JPEG export settings, laid out like Lightroom's export dialog.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct JpegSettings {
    /// Lightroom's 0..100 quality slider. See [`lightroom_quality_to_encoder`].
    pub quality: u8,
    /// "Limit file size to" this many kilobytes (1 KB = 1024 bytes), when set.
    pub limit_kb: Option<u32>,
    pub resize: Resize,
    /// "Don't enlarge": never make the image larger than the full size.
    pub dont_enlarge: bool,
    /// Resolution stored in the file, in pixels per inch (Lightroom default 240).
    pub ppi: u16,
}

impl Default for JpegSettings {
    fn default() -> Self {
        Self {
            quality: 100,
            limit_kb: None,
            resize: Resize::None,
            dont_enlarge: true,
            ppi: 240,
        }
    }
}

/// Lightroom groups its 0..100 quality slider into 13 levels (0-7, 8-15, ..., 93-100): moving
/// the slider within a group does not change the file. This returns the level, 0..=12.
pub fn lightroom_quality_level(quality: u8) -> u8 {
    const STARTS: [u8; 13] = [0, 8, 16, 24, 31, 39, 47, 54, 62, 70, 77, 85, 93];
    STARTS.iter().rposition(|&s| quality.min(100) >= s).unwrap_or(0) as u8
}

/// Encoder quality (1..100) for each Lightroom level. Adobe does not publish its tables, so these
/// are spread to give the same feel: level 12 is near-lossless, level 0 is heavily compressed.
const LEVEL_TO_ENCODER: [u8; 13] = [10, 20, 30, 40, 50, 57, 64, 71, 78, 85, 90, 95, 100];

/// Encoder quality for a Lightroom quality slider value.
pub fn lightroom_quality_to_encoder(quality: u8) -> u8 {
    LEVEL_TO_ENCODER[lightroom_quality_level(quality) as usize]
}

/// Allowed "Megapixels" values. [`output_size`] clamps to this range, and the dialog uses it.
pub const MEGAPIXELS_RANGE: std::ops::RangeInclusive<f32> = 0.1..=200.0;
/// Allowed "Percentage" values. [`output_size`] clamps to this range, and the dialog uses it.
pub const PERCENTAGE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=400.0;

/// Clamp `v` into `range`. NaN (only possible from a hand-edited settings file) becomes the
/// range's start, so a bad value gives a small file rather than a surprise full-size one.
fn clamp_to(v: f32, range: &std::ops::RangeInclusive<f32>) -> f64 {
    if v.is_nan() {
        *range.start() as f64
    } else {
        v.clamp(*range.start(), *range.end()) as f64
    }
}

/// Output size for `resize`, from the full display size `src`. Keeps the aspect ratio and never
/// returns 0. With `dont_enlarge`, never larger than `src`. Megapixels and percentage are
/// clamped to [`MEGAPIXELS_RANGE`] and [`PERCENTAGE_RANGE`].
pub fn output_size(src: (u32, u32), resize: Resize, dont_enlarge: bool) -> (u32, u32) {
    let (w, h) = (src.0.max(1) as f64, src.1.max(1) as f64);
    let (long, short) = (w.max(h), w.min(h));
    let scale = match resize {
        Resize::None => 1.0,
        // Pixel sizes of 0 act as 1, so a bad value gives a tiny file, never a full-size one.
        Resize::WidthHeight { width, height } => (width.max(1) as f64 / w).min(height.max(1) as f64 / h),
        Resize::Dimensions { long: a, short: b } => {
            let (a, b) = (a.max(b).max(1) as f64, a.min(b).max(1) as f64);
            (a / long).min(b / short)
        }
        Resize::LongEdge(n) => n.max(1) as f64 / long,
        Resize::ShortEdge(n) => n.max(1) as f64 / short,
        Resize::Megapixels(mp) => (clamp_to(mp, &MEGAPIXELS_RANGE) * 1e6 / (w * h)).sqrt(),
        Resize::Percentage(p) => clamp_to(p, &PERCENTAGE_RANGE) / 100.0,
    };
    let scale = if dont_enlarge { scale.min(1.0) } else { scale };
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        ((w * scale).round() as u32).max(1),
        ((h * scale).round() as u32).max(1),
    )
}

/// The size `settings` will export at, from the full display size `src`, or `TooLarge` when it
/// does not fit in a JPEG. Call it before rendering, so an impossible size fails at once
/// instead of after a full render.
pub fn export_size(src: (u32, u32), settings: &JpegSettings) -> Result<(u32, u32), ExportError> {
    let (w, h) = output_size(src, settings.resize, settings.dont_enlarge);
    if w > u16::MAX as u32 || h > u16::MAX as u32 {
        return Err(ExportError::TooLarge(w, h));
    }
    Ok((w, h))
}

/// Encode 8-bit sRGB pixels to JPEG bytes in memory, at encoder quality `quality` (1..100).
pub fn encode_jpeg(
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    quality: u8,
    ppi: u16,
) -> Result<Vec<u8>, ExportError> {
    if width > u16::MAX as u32 || height > u16::MAX as u32 {
        return Err(ExportError::TooLarge(width, height));
    }
    let mut out = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 100));
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    enc.set_density(jpeg_encoder::PixelDensity::dpi(ppi.max(1)));
    let ct = match layout {
        PixelLayout::Rgb8 => jpeg_encoder::ColorType::Rgb,
        PixelLayout::Rgba8 => jpeg_encoder::ColorType::Rgba,
    };
    enc.encode(pixels, width as u16, height as u16, ct)?;
    Ok(out)
}

/// Encode with the export settings' quality and size limit (the pixels are already resized).
/// With a limit, picks the highest encoder quality, up to the slider's, whose file fits, as
/// Lightroom does. Returns the bytes and the encoder quality used.
pub fn encode_with_settings(
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    settings: &JpegSettings,
) -> Result<(Vec<u8>, u8), ExportError> {
    let top = lightroom_quality_to_encoder(settings.quality);
    let enc = |q: u8| encode_jpeg(width, height, pixels, layout, q, settings.ppi);
    let Some(limit_kb) = settings.limit_kb else {
        return Ok((enc(top)?, top));
    };
    let limit = limit_kb as usize * 1024;
    let first = enc(top)?;
    if first.len() <= limit {
        return Ok((first, top));
    }
    // File size grows with quality, so binary search for the highest quality that fits.
    let (mut lo, mut hi) = (1u8, top - 1);
    let mut best: Option<(Vec<u8>, u8)> = None;
    let mut smallest = first.len();
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let bytes = enc(mid)?;
        smallest = smallest.min(bytes.len());
        if bytes.len() <= limit {
            best = Some((bytes, mid));
            lo = mid + 1;
        } else if mid == 1 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    best.ok_or(ExportError::CannotFitLimit {
        limit_kb,
        smallest_kb: smallest.div_ceil(1024) as u32,
    })
}

/// Encode with `settings` and write the file. Refuses RAW extensions.
pub fn write_jpeg_with_settings(
    path: &Path,
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    settings: &JpegSettings,
) -> Result<u8, ExportError> {
    if is_raw_path(path) {
        return Err(ExportError::WouldOverwriteRaw(path.display().to_string()));
    }
    let (bytes, q) = encode_with_settings(width, height, pixels, layout, settings)?;
    write_replacing(path, &bytes)?;
    Ok(q)
}

/// Write `bytes` to `path` through a temporary file next to it, then rename it into place. If
/// the write fails part way (a full disk), a file already at `path` is left as it was.
fn write_replacing(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

const RAW_EXTENSIONS: &[&str] = &[
    "arw", "srf", "sr2", "cr2", "cr3", "crw", "nef", "nrw", "raf", "rw2", "orf", "pef", "dng", "rwl", "iiq",
    "3fr", "fff", "mos", "srw", "x3f", "erf", "kdc", "dcr", "mrw",
];

/// True if the path looks like a RAW original. Exports must never write over one.
pub fn is_raw_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RAW_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Pixel layout of the buffer passed to [`write_jpeg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelLayout {
    Rgb8,
    Rgba8,
}

/// Encode 8-bit sRGB pixels as a JPEG file. `quality` is 1..100.
pub fn write_jpeg(
    path: &Path,
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    quality: u8,
) -> Result<(), ExportError> {
    if is_raw_path(path) {
        return Err(ExportError::WouldOverwriteRaw(path.display().to_string()));
    }
    if width > u16::MAX as u32 || height > u16::MAX as u32 {
        return Err(ExportError::TooLarge(width, height));
    }
    let mut enc = jpeg_encoder::Encoder::new_file(path, quality.clamp(1, 100))?;
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    let ct = match layout {
        PixelLayout::Rgb8 => jpeg_encoder::ColorType::Rgb,
        PixelLayout::Rgba8 => jpeg_encoder::ColorType::Rgba,
    };
    enc.encode(pixels, width as u16, height as u16, ct)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_raw_targets() {
        let err = write_jpeg(Path::new("/tmp/x.ARW"), 1, 1, &[0, 0, 0], PixelLayout::Rgb8, 90).unwrap_err();
        assert!(matches!(err, ExportError::WouldOverwriteRaw(_)));
    }

    #[test]
    fn writes_a_jpeg() {
        let path = std::env::temp_dir().join(format!("rawlab-export-{}.jpg", std::process::id()));
        let px = vec![128u8; 16 * 8 * 4];
        write_jpeg(&path, 16, 8, &px, PixelLayout::Rgba8, 90).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn quality_levels_match_lightroom_groups() {
        assert_eq!(lightroom_quality_level(0), 0);
        assert_eq!(lightroom_quality_level(7), 0);
        assert_eq!(lightroom_quality_level(8), 1);
        assert_eq!(lightroom_quality_level(76), 9);
        assert_eq!(lightroom_quality_level(77), 10);
        assert_eq!(lightroom_quality_level(92), 11);
        assert_eq!(lightroom_quality_level(93), 12);
        assert_eq!(lightroom_quality_level(100), 12);
        assert_eq!(lightroom_quality_level(255), 12);
        // Same group, same encoder quality; higher group, higher quality.
        assert_eq!(lightroom_quality_to_encoder(85), lightroom_quality_to_encoder(92));
        let qs: Vec<u8> = (0..=100).map(lightroom_quality_to_encoder).collect();
        assert!(qs.windows(2).all(|w| w[1] >= w[0]));
        assert_eq!(lightroom_quality_to_encoder(100), 100);
    }

    #[test]
    fn resize_modes_fit_like_lightroom() {
        let src = (6000, 4000);
        assert_eq!(output_size(src, Resize::None, true), (6000, 4000));
        assert_eq!(output_size(src, Resize::LongEdge(2048), true), (2048, 1365));
        assert_eq!(output_size(src, Resize::ShortEdge(1080), true), (1620, 1080));
        assert_eq!(
            output_size(
                src,
                Resize::WidthHeight {
                    width: 1000,
                    height: 1000
                },
                true
            ),
            (1000, 667)
        );
        // Dimensions fit either orientation: a portrait photo uses the long side vertically.
        assert_eq!(
            output_size(
                (4000, 6000),
                Resize::Dimensions {
                    long: 1500,
                    short: 1000
                },
                true
            ),
            (1000, 1500)
        );
        assert_eq!(output_size(src, Resize::Percentage(50.0), true), (3000, 2000));
        let (w, h) = output_size(src, Resize::Megapixels(6.0), true);
        assert!(((w * h) as f64 - 6e6).abs() < 1e4, "{w}x{h}");
    }

    #[test]
    fn dont_enlarge_caps_at_full_size() {
        let src = (1200, 800);
        assert_eq!(output_size(src, Resize::LongEdge(3000), true), (1200, 800));
        assert_eq!(output_size(src, Resize::LongEdge(2400), false), (2400, 1600));
        assert_eq!(output_size(src, Resize::LongEdge(1), true), (1, 1));
    }

    #[test]
    fn zero_pixel_sizes_give_the_smallest_image_not_full_size() {
        let src = (1200, 800);
        for r in [
            Resize::LongEdge(0),
            Resize::ShortEdge(0),
            Resize::WidthHeight {
                width: 0,
                height: 500,
            },
            Resize::WidthHeight {
                width: 500,
                height: 0,
            },
            Resize::Dimensions { long: 0, short: 0 },
            Resize::Dimensions { long: 900, short: 0 },
        ] {
            let (w, h) = output_size(src, r, true);
            assert!(w <= 2 && h <= 2, "{r:?} gave {w}x{h}");
        }
    }

    #[test]
    fn megapixels_and_percentage_are_clamped_to_the_dialog_ranges() {
        let src = (1200, 800);
        let pct = |p| output_size(src, Resize::Percentage(p), false);
        assert_eq!(pct(0.0), (12, 8), "below the range acts as 1%");
        assert_eq!(pct(-50.0), (12, 8));
        assert_eq!(
            pct(f32::NAN),
            (12, 8),
            "NaN gives the smallest size, not full size"
        );
        assert_eq!(pct(10_000.0), (4800, 3200), "above the range acts as 400%");
        let mp = |m| output_size((6000, 4000), Resize::Megapixels(m), false);
        let (w, h) = mp(0.0);
        assert!(
            (w * h).abs_diff(100_000) < 1_000,
            "below the range acts as 0.1 MP: {w}x{h}"
        );
        assert_eq!(mp(f32::NAN), (w, h));
        let (w, h) = mp(1e9);
        assert!(
            (w * h).abs_diff(200_000_000) < 100_000,
            "above the range acts as 200 MP"
        );
    }

    #[test]
    fn export_size_rejects_sizes_a_jpeg_cannot_hold_before_any_render() {
        let big = JpegSettings {
            resize: Resize::Percentage(400.0),
            dont_enlarge: false,
            ..Default::default()
        };
        assert!(matches!(
            export_size((20_000, 10_000), &big),
            Err(ExportError::TooLarge(80_000, 40_000))
        ));
        assert_eq!(export_size((6000, 4000), &big).unwrap(), (24_000, 16_000));
        assert_eq!(
            export_size((6000, 4000), &JpegSettings::default()).unwrap(),
            (6000, 4000)
        );
    }

    /// A noisy test image: JPEG size depends strongly on quality.
    fn noisy(w: u32, h: u32) -> Vec<u8> {
        let mut x = 12345u32;
        (0..w * h * 3)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x & 0xFF) as u8
            })
            .collect()
    }

    #[test]
    fn higher_quality_makes_bigger_files() {
        let px = noisy(64, 64);
        let size = |q| encode_jpeg(64, 64, &px, PixelLayout::Rgb8, q, 240).unwrap().len();
        assert!(size(95) > size(50) && size(50) > size(10));
    }

    #[test]
    fn size_limit_picks_highest_quality_that_fits() {
        let px = noisy(128, 128);
        let full = encode_jpeg(128, 128, &px, PixelLayout::Rgb8, 100, 240)
            .unwrap()
            .len();
        let limit_kb = (full / 2 / 1024) as u32;
        let s = JpegSettings {
            limit_kb: Some(limit_kb),
            ..Default::default()
        };
        let (bytes, q) = encode_with_settings(128, 128, &px, PixelLayout::Rgb8, &s).unwrap();
        assert!(bytes.len() <= limit_kb as usize * 1024);
        assert!(q < 100);
        let next = encode_jpeg(128, 128, &px, PixelLayout::Rgb8, q + 1, 240).unwrap();
        assert!(
            next.len() > limit_kb as usize * 1024,
            "q+1 would not fit, so q is the highest"
        );
    }

    #[test]
    fn size_limit_that_already_fits_keeps_slider_quality() {
        let px = vec![100u8; 32 * 32 * 3];
        let s = JpegSettings {
            quality: 80,
            limit_kb: Some(500),
            ..Default::default()
        };
        let (_, q) = encode_with_settings(32, 32, &px, PixelLayout::Rgb8, &s).unwrap();
        assert_eq!(q, lightroom_quality_to_encoder(80));
    }

    #[test]
    fn impossible_size_limit_is_an_error() {
        let px = noisy(256, 256);
        let s = JpegSettings {
            limit_kb: Some(1),
            ..Default::default()
        };
        let err = encode_with_settings(256, 256, &px, PixelLayout::Rgb8, &s).unwrap_err();
        assert!(matches!(err, ExportError::CannotFitLimit { limit_kb: 1, smallest_kb } if smallest_kb > 1));
    }

    #[test]
    fn resolution_is_stored_in_the_file() {
        let px = vec![0u8; 8 * 8 * 3];
        let bytes = encode_jpeg(8, 8, &px, PixelLayout::Rgb8, 90, 300).unwrap();
        // JFIF APP0: "JFIF\0", version (2 bytes), units (1 = inch), x density, y density.
        let at = bytes.windows(5).position(|w| w == b"JFIF\0").unwrap();
        assert_eq!(bytes[at + 7], 1);
        assert_eq!(u16::from_be_bytes([bytes[at + 8], bytes[at + 9]]), 300);
    }

    #[test]
    fn settings_writer_refuses_raw_and_writes_jpeg() {
        let s = JpegSettings::default();
        let err = write_jpeg_with_settings(Path::new("/tmp/y.arw"), 1, 1, &[0, 0, 0], PixelLayout::Rgb8, &s);
        assert!(matches!(err, Err(ExportError::WouldOverwriteRaw(_))));
        let path = std::env::temp_dir().join(format!("rawlab-export-settings-{}.jpg", std::process::id()));
        write_jpeg_with_settings(&path, 4, 4, &[50u8; 48], PixelLayout::Rgb8, &s).unwrap();
        assert_eq!(&std::fs::read(&path).unwrap()[..2], &[0xFF, 0xD8]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn writes_replace_the_old_file_and_leave_no_temp_files() {
        let dir = std::env::temp_dir().join(format!(
            "rawlab-replace-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("photo.jpg");
        std::fs::write(&path, b"old").unwrap();
        write_replacing(&path, b"new contents").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new contents");
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            names,
            vec![std::ffi::OsString::from("photo.jpg")],
            "no temp file left"
        );

        // A failed write (here: the target is a directory, so the rename fails) keeps what was
        // there and cleans up its temp file.
        let blocked = dir.join("blocked.jpg");
        std::fs::create_dir_all(blocked.join("inside")).unwrap();
        assert!(write_replacing(&blocked, b"x").is_err());
        assert!(blocked.join("inside").is_dir(), "existing target untouched");
        let leftovers = std::fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            })
            .count();
        assert_eq!(leftovers, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn settings_roundtrip_as_json() {
        let s = JpegSettings {
            quality: 70,
            limit_kb: Some(800),
            resize: Resize::LongEdge(2048),
            dont_enlarge: false,
            ppi: 300,
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<JpegSettings>(&json).unwrap(), s);
    }
}
