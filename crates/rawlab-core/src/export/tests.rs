//! Tests for export: sizing, JPEG encoding, embedded color profile and metadata.

use std::path::Path;

use super::tiff::write_tiff_to;
use super::write::write_replacing;
use super::*;
use crate::decode::{PhotoMetadata, Ratio};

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
    let big = FileSettings {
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
        export_size((6000, 4000), &FileSettings::default()).unwrap(),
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
    let s = FileSettings {
        limit_kb: Some(limit_kb),
        ..Default::default()
    };
    let (bytes, q) = encode_with_settings(128, 128, &px, PixelLayout::Rgb8, &s, Embedded::default()).unwrap();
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
    let s = FileSettings {
        quality: 80,
        limit_kb: Some(500),
        ..Default::default()
    };
    let (_, q) = encode_with_settings(32, 32, &px, PixelLayout::Rgb8, &s, Embedded::default()).unwrap();
    assert_eq!(q, lightroom_quality_to_encoder(80));
}

#[test]
fn impossible_size_limit_is_an_error() {
    let px = noisy(256, 256);
    let s = FileSettings {
        limit_kb: Some(1),
        ..Default::default()
    };
    let err = encode_with_settings(256, 256, &px, PixelLayout::Rgb8, &s, Embedded::default()).unwrap_err();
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
    let s = FileSettings::default();
    let err = write_jpeg_with_settings(
        Path::new("/tmp/y.arw"),
        1,
        1,
        &[0, 0, 0],
        PixelLayout::Rgb8,
        &s,
        Embedded::default(),
    );
    assert!(matches!(err, Err(ExportError::WouldOverwriteRaw(_))));
    let path = std::env::temp_dir().join(format!("rawlab-export-settings-{}.jpg", std::process::id()));
    write_jpeg_with_settings(
        &path,
        4,
        4,
        &[50u8; 48],
        PixelLayout::Rgb8,
        &s,
        Embedded::default(),
    )
    .unwrap();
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
    let s = FileSettings {
        format: FileFormat::Tiff,
        bit_depth: BitDepth::Eight,
        quality: 70,
        limit_kb: Some(800),
        resize: Resize::LongEdge(2048),
        dont_enlarge: false,
        ppi: 300,
        color_space: OutputSpace::AdobeRgb,
        sharpening: OutputSharpening {
            on: true,
            target: SharpenFor::GlossyPaper,
            amount: SharpenAmount::Low,
        },
    };
    let json = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<FileSettings>(&json).unwrap(), s);
}

#[test]
fn settings_saved_before_output_sharpening_read_with_it_off() {
    let old = r#"{"format":"tiff","bit_depth":"eight","quality":70,"ppi":300}"#;
    let s: FileSettings = serde_json::from_str(old).unwrap();
    assert_eq!(s.format, FileFormat::Tiff);
    assert_eq!(s.ppi, 300);
    assert_eq!(s.sharpening, OutputSharpening::default());
    assert!(!s.sharpening.on);
}

/// The fields of one IFD: tag -> (type, count, value bytes).
type Ifd = std::collections::BTreeMap<u16, (u16, u32, Vec<u8>)>;

/// Read one IFD of a little-endian TIFF block: tag -> (type, count, value bytes).
fn read_ifd(tiff: &[u8], at: usize) -> Ifd {
    let u16_at = |i: usize| u16::from_le_bytes([tiff[i], tiff[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes(tiff[i..i + 4].try_into().unwrap());
    let mut out = std::collections::BTreeMap::new();
    let mut last = 0;
    for e in 0..u16_at(at) as usize {
        let p = at + 2 + e * 12;
        let (tag, kind, count) = (u16_at(p), u16_at(p + 2), u32_at(p + 4));
        assert!(tag > last, "tags in order");
        last = tag;
        let unit = match kind {
            2 | 7 => 1,
            3 => 2,
            4 => 4,
            5 | 10 => 8,
            k => panic!("type {k}"),
        };
        let len = unit * count as usize;
        let start = if len <= 4 { p + 8 } else { u32_at(p + 8) as usize };
        assert!(start % 2 == 0, "values on a word boundary");
        out.insert(tag, (kind, count, tiff[start..start + len].to_vec()));
    }
    out
}

fn ascii(v: &(u16, u32, Vec<u8>)) -> &str {
    assert_eq!(v.0, 2);
    assert_eq!(v.2.last(), Some(&0), "ends with NUL");
    std::str::from_utf8(&v.2[..v.2.len() - 1]).unwrap()
}

fn sony() -> PhotoMetadata {
    PhotoMetadata {
        make: "SONY".into(),
        model: "ILCE-7M2".into(),
        lens: Some("FE 28-70mm F3.5-5.6 OSS".into()),
        captured: Some("2024:05:01 10:20:30".into()),
        exposure_time: Ratio::positive(1, 250),
        f_number: Ratio::positive(56, 10),
        focal_length: Ratio::positive(350, 10),
        exposure_bias: Ratio::signed(-7, 10),
        iso: Some(200),
        artist: Some("Camera Owner".into()),
        copyright: Some("(c) Camera Owner".into()),
    }
}

/// IFD0 and the Exif IFD of a block.
fn read_exif(block: &[u8]) -> [Ifd; 2] {
    assert_eq!(&block[..8], b"II*\0\x08\0\0\0");
    let ifd0 = read_ifd(block, 8);
    let ptr = u32::from_le_bytes(ifd0[&0x8769].2[..4].try_into().unwrap()) as usize;
    let exif = read_ifd(block, ptr);
    [ifd0, exif]
}

#[test]
fn exif_carries_camera_exposure_and_capture_time() {
    let [ifd0, exif] = read_exif(&exif_block(
        &sony(),
        &MetadataOptions::default(),
        (6000, 4000),
        OutputSpace::Srgb,
    ));
    assert_eq!(ascii(&ifd0[&0x010F]), "SONY");
    assert_eq!(ascii(&ifd0[&0x0110]), "ILCE-7M2");
    assert_eq!(ifd0[&0x0112].2, 1u16.to_le_bytes(), "pixels are upright");
    assert_eq!(ascii(&ifd0[&0x0131]), "rawlab");
    assert_eq!(ascii(&ifd0[&0x013B]), "Camera Owner");
    assert_eq!(ascii(&ifd0[&0x8298]), "(c) Camera Owner");
    let rational = |v: &(u16, u32, Vec<u8>)| {
        (
            u32::from_le_bytes(v.2[..4].try_into().unwrap()),
            u32::from_le_bytes(v.2[4..].try_into().unwrap()),
        )
    };
    assert_eq!(rational(&exif[&0x829A]), (1, 250));
    assert_eq!(rational(&exif[&0x829D]), (56, 10));
    assert_eq!(rational(&exif[&0x920A]), (350, 10));
    assert_eq!(exif[&0x9204].0, 10, "signed rational");
    assert_eq!(i32::from_le_bytes(exif[&0x9204].2[..4].try_into().unwrap()), -7);
    assert_eq!(exif[&0x8827].2, 200u16.to_le_bytes());
    assert_eq!(ascii(&exif[&0x9003]), "2024:05:01 10:20:30");
    assert_eq!(ascii(&exif[&0xA434]), "FE 28-70mm F3.5-5.6 OSS");
    assert_eq!(exif[&0xA001].2, 1u16.to_le_bytes(), "sRGB");
    assert_eq!(exif[&0xA002].2, 6000u32.to_le_bytes());
    assert_eq!(exif[&0xA003].2, 4000u32.to_le_bytes());
    assert_eq!(exif[&0x9000].2, b"0232");
}

#[test]
fn typed_creator_and_copyright_replace_the_cameras() {
    let options = MetadataOptions {
        creator: "  Luong  ".into(),
        copyright: "© 2026 Luong".into(),
        ..Default::default()
    };
    let [ifd0, _] = read_exif(&exif_block(&sony(), &options, (10, 10), OutputSpace::Srgb));
    assert_eq!(ascii(&ifd0[&0x013B]), "Luong");
    assert_eq!(ascii(&ifd0[&0x8298]), "© 2026 Luong");
    // Nothing typed and nothing from the camera: no field at all.
    let bare = PhotoMetadata::default();
    let [ifd0, _] = read_exif(&exif_block(
        &bare,
        &MetadataOptions::default(),
        (10, 10),
        OutputSpace::Srgb,
    ));
    assert!(!ifd0.contains_key(&0x013B) && !ifd0.contains_key(&0x8298));
    assert!(!ifd0.contains_key(&0x010F), "blank make is left out");
}

#[test]
fn include_choice_leaves_out_camera_info_or_everything_but_copyright() {
    let camera_tags = [0x010F, 0x0110, 0x829A, 0x829D, 0x8827, 0x9204, 0x920A, 0xA434];
    let has = |include, tag: u16| {
        let options = MetadataOptions {
            include,
            ..Default::default()
        };
        let [ifd0, exif] = read_exif(&exif_block(&sony(), &options, (10, 10), OutputSpace::Srgb));
        ifd0.contains_key(&tag) || exif.contains_key(&tag)
    };
    for tag in camera_tags {
        assert!(has(MetadataInclude::All, tag), "{tag:#x}");
        assert!(!has(MetadataInclude::AllExceptCameraInfo, tag), "{tag:#x}");
        assert!(!has(MetadataInclude::CopyrightOnly, tag), "{tag:#x}");
    }
    assert!(
        has(MetadataInclude::AllExceptCameraInfo, 0x9003),
        "capture time kept"
    );
    assert!(!has(MetadataInclude::CopyrightOnly, 0x9003));
    for include in MetadataInclude::ALL {
        assert!(has(include, 0x8298) && has(include, 0x013B), "{include:?}");
    }
}

#[test]
fn very_long_text_is_cut_to_fit_a_jpeg_segment() {
    let options = MetadataOptions {
        copyright: "é".repeat(100_000),
        creator: "x".repeat(100_000),
        ..Default::default()
    };
    let block = exif_block(&sony(), &options, (10, 10), OutputSpace::Srgb);
    assert!(block.len() < 65_000);
    let [ifd0, _] = read_exif(&block);
    assert!(
        ascii(&ifd0[&0x8298]).chars().all(|c| c == 'é'),
        "cut on a character boundary"
    );
}

#[test]
fn srgb_profile_is_a_valid_icc_v2_matrix_profile() {
    let p = icc_profile(OutputSpace::Srgb);
    let u32_at = |i: usize| u32::from_be_bytes(p[i..i + 4].try_into().unwrap());
    assert_eq!(u32_at(0) as usize, p.len());
    assert_eq!(&p[12..24], b"mntrRGB XYZ ");
    assert_eq!(&p[36..40], b"acsp");
    assert_eq!(p[8], 2, "version 2");
    let count = u32_at(128) as usize;
    let tags: std::collections::BTreeMap<[u8; 4], (usize, usize)> = (0..count)
        .map(|i| {
            let at = 132 + i * 12;
            (
                p[at..at + 4].try_into().unwrap(),
                (u32_at(at + 4) as usize, u32_at(at + 8) as usize),
            )
        })
        .collect();
    for sig in [
        b"desc", b"cprt", b"wtpt", b"rXYZ", b"gXYZ", b"bXYZ", b"rTRC", b"gTRC", b"bTRC",
    ] {
        let (at, len) = tags[sig];
        assert!(at % 4 == 0 && at + len <= p.len(), "{sig:?}");
    }
    assert_eq!(tags[b"rTRC"], tags[b"gTRC"], "the curves share one copy");
    let xyz = |sig: &[u8; 4]| -> [f64; 3] {
        let at = tags[sig].0;
        assert_eq!(&p[at..at + 4], b"XYZ ");
        [0, 1, 2].map(|i| {
            i32::from_be_bytes(p[at + 8 + i * 4..at + 12 + i * 4].try_into().unwrap()) as f64 / 65536.0
        })
    };
    // The primaries add up to the D50 white of the connection space.
    let sum: Vec<f64> = (0..3)
        .map(|i| xyz(b"rXYZ")[i] + xyz(b"gXYZ")[i] + xyz(b"bXYZ")[i])
        .collect();
    for (s, w) in sum.iter().zip([0.9642, 1.0, 0.8249]) {
        assert!((s - w).abs() < 2e-3, "{sum:?}");
    }
    // sRGB red in D50 is about (0.4361, 0.2225, 0.0139).
    let r = xyz(b"rXYZ");
    assert!(
        (r[0] - 0.4361).abs() < 2e-3 && (r[1] - 0.2225).abs() < 2e-3,
        "{r:?}"
    );
    // The curve: 1024 points of the sRGB decoding curve.
    let at = tags[b"rTRC"].0;
    assert_eq!(&p[at..at + 4], b"curv");
    assert_eq!(u32_at(at + 8), 1024);
    let point = |i: usize| u16::from_be_bytes([p[at + 12 + i * 2], p[at + 13 + i * 2]]) as f32 / 65535.0;
    assert_eq!(point(0), 0.0);
    assert_eq!(point(1023), 1.0);
    let mid = crate::color::srgb_decode(512.0 / 1023.0);
    assert!((point(512) - mid).abs() < 1e-4);
}

#[test]
fn exported_jpeg_carries_the_profile_and_metadata() {
    use image::ImageDecoder;
    let exif = exif_block(&sony(), &MetadataOptions::default(), (16, 8), OutputSpace::Srgb);
    let embedded = Embedded {
        icc: Some(icc_profile(OutputSpace::Srgb)),
        exif: Some(&exif),
    };
    let s = FileSettings::default();
    let (bytes, _) =
        encode_with_settings(16, 8, &[90u8; 16 * 8 * 3], PixelLayout::Rgb8, &s, embedded).unwrap();
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        decoder.icc_profile().unwrap().as_deref(),
        Some(icc_profile(OutputSpace::Srgb))
    );
    assert_eq!(decoder.exif_metadata().unwrap().as_deref(), Some(exif.as_slice()));
    // Embedding does not change the size limit search: a limit counts the whole file.
    let limited = FileSettings {
        limit_kb: Some(1 + bytes.len() as u32 / 1024),
        ..s
    };
    let (fits, _) =
        encode_with_settings(16, 8, &[90u8; 16 * 8 * 3], PixelLayout::Rgb8, &limited, embedded).unwrap();
    assert!(fits.len() <= limited.limit_kb.unwrap() as usize * 1024);
}

#[test]
fn metadata_options_roundtrip_and_default_when_missing() {
    let o = MetadataOptions {
        include: MetadataInclude::CopyrightOnly,
        creator: "A".into(),
        copyright: "B".into(),
    };
    let json = serde_json::to_string(&o).unwrap();
    assert!(json.contains("copyright_only"));
    assert_eq!(serde_json::from_str::<MetadataOptions>(&json).unwrap(), o);
    assert_eq!(
        serde_json::from_str::<MetadataOptions>("{}").unwrap(),
        MetadataOptions::default()
    );
}

#[test]
fn wide_space_profiles_carry_their_primaries_and_curve() {
    let tag = |p: &[u8], sig: &[u8; 4]| -> (usize, usize) {
        let count = u32::from_be_bytes(p[128..132].try_into().unwrap()) as usize;
        (0..count)
            .map(|i| 132 + i * 12)
            .find(|&at| &p[at..at + 4] == sig)
            .map(|at| {
                let n = |i: usize| u32::from_be_bytes(p[i..i + 4].try_into().unwrap()) as usize;
                (n(at + 4), n(at + 8))
            })
            .unwrap()
    };
    let xyz = |p: &[u8], sig: &[u8; 4]| -> [f64; 3] {
        let at = tag(p, sig).0;
        [0, 1, 2].map(|i| {
            i32::from_be_bytes(p[at + 8 + i * 4..at + 12 + i * 4].try_into().unwrap()) as f64 / 65536.0
        })
    };
    let adobe = icc_profile(OutputSpace::AdobeRgb);
    let p3 = icc_profile(OutputSpace::DisplayP3);
    for p in [adobe, p3] {
        assert_eq!(u32::from_be_bytes(p[0..4].try_into().unwrap()) as usize, p.len());
        for (i, w) in [0.9642, 1.0, 0.8249].into_iter().enumerate() {
            let s = xyz(p, b"rXYZ")[i] + xyz(p, b"gXYZ")[i] + xyz(p, b"bXYZ")[i];
            assert!((s - w).abs() < 2e-3);
        }
    }
    // Adobe RGB (D50-adapted) green is about (0.2052, 0.6257, 0.0609); P3 red (0.5151, 0.2412, -0.0011).
    let g = xyz(adobe, b"gXYZ");
    assert!(
        (g[0] - 0.2052).abs() < 2e-3 && (g[1] - 0.6257).abs() < 2e-3,
        "{g:?}"
    );
    let r = xyz(p3, b"rXYZ");
    assert!(
        (r[0] - 0.5151).abs() < 2e-3 && (r[1] - 0.2412).abs() < 2e-3,
        "{r:?}"
    );
    // Adobe RGB's curve is one power, 563/256.
    let (at, len) = tag(adobe, b"rTRC");
    assert_eq!(len, 14);
    assert_eq!(&adobe[at + 8..at + 14], &[0, 0, 0, 1, 0x02, 0x33]);
    // Display P3 uses the sRGB curve.
    assert_eq!(tag(p3, b"rTRC").1, 12 + 2 * 1024);
    assert_ne!(icc_profile(OutputSpace::Srgb), p3);
}

#[test]
fn exif_marks_a_wide_space_as_uncalibrated() {
    let block = exif_block(
        &sony(),
        &MetadataOptions::default(),
        (4, 4),
        OutputSpace::DisplayP3,
    );
    let [_, exif] = read_exif(&block);
    assert_eq!(exif[&0xA001].2, 0xFFFFu16.to_le_bytes());
}

#[test]
fn settings_saved_before_color_spaces_load_as_srgb() {
    let s: FileSettings = serde_json::from_str(r#"{"quality":80,"ppi":300}"#).unwrap();
    assert_eq!(s.color_space, OutputSpace::Srgb);
    assert_eq!(s.quality, 80);
}

/// A TIFF in memory.
fn encode(width: u32, height: u32, pixels: Pixels, info: &TiffInfo) -> Result<Vec<u8>, ExportError> {
    let mut out = Vec::new();
    write_tiff_to(&mut out, width, height, pixels, info)?;
    Ok(out)
}

fn tiff_info<'a>(photo: &'a PhotoMetadata, metadata: &'a MetadataOptions) -> TiffInfo<'a> {
    TiffInfo {
        ppi: 300,
        space: OutputSpace::AdobeRgb,
        icc: icc_profile(OutputSpace::AdobeRgb),
        photo,
        metadata,
    }
}

/// The pixel bytes of a TIFF, strip by strip, checking the strips follow each other.
fn tiff_pixels(file: &[u8], ifd0: &Ifd) -> Vec<u8> {
    let longs = |tag: u16| -> Vec<u32> {
        let (kind, _, bytes) = &ifd0[&tag];
        match kind {
            4 => bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes(*b))
                .collect(),
            k => panic!("type {k}"),
        }
    };
    let (offsets, counts) = (longs(273), longs(279));
    assert_eq!(offsets.len(), counts.len());
    let mut out = Vec::new();
    for (o, c) in offsets.iter().zip(&counts) {
        out.extend_from_slice(&file[*o as usize..(*o + *c) as usize]);
    }
    assert_eq!(
        *offsets.last().unwrap() as usize + *counts.last().unwrap() as usize,
        file.len()
    );
    out
}

#[test]
fn a_16_bit_tiff_holds_every_pixel_in_strips_with_profile_and_metadata() {
    let (w, h) = (2000u32, 12u32);
    let px: Vec<u16> = (0..w * h)
        .flat_map(|i| [(i * 7) as u16, (i * 13) as u16, (i * 31) as u16, u16::MAX])
        .collect();
    let photo = sony();
    let metadata = MetadataOptions {
        copyright: "© Test".into(),
        ..Default::default()
    };
    let file = encode(w, h, Pixels::Rgba16(&px), &tiff_info(&photo, &metadata)).unwrap();
    let [ifd0, exif] = read_exif(&file);
    let short = |ifd: &Ifd, tag: u16| u16::from_le_bytes(ifd[&tag].2[..2].try_into().unwrap());
    assert_eq!(ifd0[&256].2, w.to_le_bytes());
    assert_eq!(ifd0[&257].2, h.to_le_bytes());
    assert_eq!(ifd0[&258].2, [16, 0, 16, 0, 16, 0], "16 bits per channel");
    assert_eq!(short(&ifd0, 259), 1, "uncompressed");
    assert_eq!(short(&ifd0, 262), 2, "RGB");
    assert_eq!(short(&ifd0, 277), 3);
    assert_eq!(short(&ifd0, 284), 1, "chunky");
    assert_eq!(ifd0[&282].2, [300u32.to_le_bytes(), 1u32.to_le_bytes()].concat());
    assert_eq!(
        ifd0[&34675].2,
        icc_profile(OutputSpace::AdobeRgb),
        "profile embedded"
    );
    assert_eq!(ascii(&ifd0[&0x8298]), "© Test");
    assert_eq!(ascii(&ifd0[&0x010F]), "SONY");
    assert_eq!(
        exif[&0xA001].2,
        0xFFFFu16.to_le_bytes(),
        "Adobe RGB is uncalibrated"
    );
    assert!(ifd0[&273].1 > 1, "several strips");
    let data = tiff_pixels(&file, &ifd0);
    let expected: Vec<u8> = px
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| p[..3].iter().flat_map(|c| c.to_le_bytes()))
        .collect();
    assert_eq!(data, expected, "alpha dropped, channels little-endian");
}

#[test]
fn an_8_bit_tiff_holds_rgb_bytes() {
    let px: Vec<u8> = (0..6 * 4).flat_map(|i| [i as u8, 100, 200, 255]).collect();
    let photo = PhotoMetadata::default();
    let metadata = MetadataOptions::default();
    let file = encode(6, 4, Pixels::Rgba8(&px), &tiff_info(&photo, &metadata)).unwrap();
    let [ifd0, _] = read_exif(&file);
    assert_eq!(ifd0[&258].2, [8, 0, 8, 0, 8, 0]);
    assert_eq!(ifd0[&273].1, 1, "one strip");
    let data = tiff_pixels(&file, &ifd0);
    assert_eq!(data.len(), 6 * 4 * 3);
    assert_eq!(&data[..6], &[0, 100, 200, 1, 100, 200]);
}

#[test]
fn tiff_rejects_a_wrong_pixel_count_raw_targets_and_files_over_4_gb() {
    let photo = PhotoMetadata::default();
    let metadata = MetadataOptions::default();
    let info = tiff_info(&photo, &metadata);
    assert!(matches!(
        encode(4, 4, Pixels::Rgba8(&[0; 12]), &info),
        Err(ExportError::PixelCount)
    ));
    assert!(matches!(
        encode(0, 0, Pixels::Rgba8(&[]), &info),
        Err(ExportError::PixelCount)
    ));
    let err = write_tiff(
        Path::new("/tmp/z.ARW"),
        1,
        1,
        Pixels::Rgba8(&[0, 0, 0, 255]),
        &info,
    );
    assert!(matches!(err, Err(ExportError::WouldOverwriteRaw(_))));
    let tiff16 = FileSettings {
        format: FileFormat::Tiff,
        ..Default::default()
    };
    assert!(matches!(
        export_size((30_000, 30_000), &tiff16),
        Err(ExportError::TooLargeForTiff(30_000, 30_000))
    ));
    let tiff8 = FileSettings {
        bit_depth: BitDepth::Eight,
        ..tiff16
    };
    assert_eq!(
        export_size((30_000, 30_000), &tiff8).unwrap(),
        (30_000, 30_000),
        "2.7 GB fits"
    );
    assert!(
        export_size((30_000, 30_000), &FileSettings::default()).is_ok(),
        "a JPEG has no such limit"
    );
}

#[test]
fn tiff_settings_name_the_file_and_ignore_the_size_limit() {
    let mut s = FileSettings {
        limit_kb: Some(500),
        ..Default::default()
    };
    assert_eq!(
        (s.format.extension(), s.size_limit_kb(), s.sixteen_bit()),
        ("jpg", Some(500), false)
    );
    s.format = FileFormat::Tiff;
    assert_eq!(
        (s.format.extension(), s.size_limit_kb(), s.sixteen_bit()),
        ("tif", None, true)
    );
    s.bit_depth = BitDepth::Eight;
    assert!(!s.sixteen_bit());
    let old: FileSettings = serde_json::from_str(r#"{"quality":80}"#).unwrap();
    assert_eq!(
        old.format,
        FileFormat::Jpeg,
        "presets saved before TIFF stay JPEG"
    );
}

#[test]
fn a_written_tiff_replaces_the_old_file_and_a_failed_one_leaves_it() {
    let dir = std::env::temp_dir().join(format!(
        "rawlab-tiff-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("photo.tif");
    std::fs::write(&path, b"old").unwrap();
    let photo = PhotoMetadata::default();
    let metadata = MetadataOptions::default();
    let info = tiff_info(&photo, &metadata);
    write_tiff(&path, 2, 2, Pixels::Rgba8(&[9; 16]), &info).unwrap();
    let written = std::fs::read(&path).unwrap();
    assert_eq!(written, encode(2, 2, Pixels::Rgba8(&[9; 16]), &info).unwrap());
    // A wrong pixel count fails with its own error and keeps the file.
    assert!(matches!(
        write_tiff(&path, 3, 3, Pixels::Rgba8(&[9; 16]), &info),
        Err(ExportError::PixelCount)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), written);
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(
        names,
        vec![std::ffi::OsString::from("photo.tif")],
        "no temp file left"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
