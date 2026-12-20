//! Tests for decoding: frame building on synthetic sensor data, and real files when present.

use super::*;
use crate::lens::PhotoLens;

#[test]
fn openable_formats_are_all_guarded_raw_formats() {
    let exts = default_decoder().extensions();
    assert!(exts.contains(&"arw"), "Sony first");
    for e in exts {
        assert!(
            RAW_EXTENSIONS.contains(e),
            "{e} can be opened but is not export-guarded"
        );
    }
}

#[test]
fn orientation_maps_corners() {
    // Displayed top-left (0,0) of a Rotate90 image comes from the source's bottom-left (0,1).
    let m = Orientation::Rotate90.display_to_source();
    let apply = |u: f32, v: f32| {
        (
            m[0][0] * u + m[0][1] * v + m[0][2],
            m[1][0] * u + m[1][1] * v + m[1][2],
        )
    };
    assert_eq!(apply(0.0, 0.0), (0.0, 1.0));
    assert_eq!(apply(1.0, 0.0), (0.0, 0.0));
    let n = Orientation::Normal.display_to_source();
    assert_eq!(n, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
}

#[test]
fn missing_file_is_io_error() {
    let err = decode_file("/definitely/not/here.ARW").unwrap_err();
    assert!(matches!(err, DecodeError::Io(_)));
}

#[test]
fn garbage_file_is_an_error_not_a_panic() {
    let dir = std::env::temp_dir().join(format!("rawlab-garbage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, bytes) in [
        ("empty.ARW", Vec::new()),
        ("text.ARW", b"not a raw file at all".to_vec()),
        // A TIFF header followed by nonsense, which gets past format detection.
        (
            "tiff.ARW",
            [b"II*\0\x08\0\0\0".to_vec(), vec![0xAB; 4096]].concat(),
        ),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        assert!(decode_file(&path).is_err(), "{name} should fail to decode");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

fn sensor(data: &[u16]) -> SensorImage<'_> {
    SensorImage {
        make: "Sony".into(),
        model: "ILCE-7M2".into(),
        width: 6,
        height: 4,
        layout: SensorLayout::Bayer,
        cfa: [0, 1, 1, 2], // RGGB at the sensor origin
        black: [100.0, 200.0, 300.0, 400.0],
        white: 4095.0,
        wb_coeffs: [2.0, 1.0, 1.5, f32::NAN],
        xyz_to_cam: crate::color::invert3(&crate::color::REC2020_TO_XYZ).unwrap(),
        orientation: Orientation::Rotate90,
        crop: None,
        lens: PhotoLens::default(),
        samples: Samples::Integer(data),
    }
}

fn ramp() -> Vec<u16> {
    (0..24).map(|i| 1000 + i as u16).collect()
}

#[test]
fn builds_frame_without_crop() {
    let data = ramp();
    let f = build_frame(sensor(&data)).unwrap();
    assert_eq!((f.width, f.height), (6, 4));
    assert_eq!(f.cfa, [0, 1, 1, 2]);
    assert_eq!(f.black, [100.0, 200.0, 300.0, 400.0]);
    assert_eq!(f.as_shot_wb, [2.0, 1.0, 1.5]);
    assert_eq!(f.orientation, Orientation::Rotate90);
    assert_eq!(f.data, data);
}

#[test]
fn odd_crop_shifts_cfa_and_black_levels() {
    let data = ramp();
    let mut s = sensor(&data);
    s.crop = Some((1, 1, 4, 2)); // starts on a blue photosite
    let f = build_frame(s).unwrap();
    assert_eq!((f.width, f.height), (4, 2));
    assert_eq!(f.cfa, [2, 1, 1, 0]); // BGGR
    assert_eq!(f.black, [400.0, 300.0, 200.0, 100.0]);
    assert_eq!(&f.data[..4], &[1007, 1008, 1009, 1010]); // row 1, columns 1..5
    assert_eq!(f.data[4], 1013); // row 2, column 1
}

#[test]
fn float_samples_are_rescaled_to_u16() {
    let data: Vec<f32> = (0..24).map(|i| i as f32 / 23.0).collect();
    let mut s = sensor(&[]);
    s.samples = Samples::Float(&data);
    s.white = 1.0;
    s.black = [0.1; 4];
    let f = build_frame(s).unwrap();
    assert_eq!(f.white, 65535.0);
    assert!((f.black[0] - 6553.5).abs() < 0.1);
    assert_eq!(f.data[0], 0);
    assert_eq!(f.data[23], 65535);
}

#[test]
fn missing_white_balance_falls_back_to_daylight() {
    let data = ramp();
    let mut s = sensor(&data);
    s.wb_coeffs = [f32::NAN; 4];
    let f = build_frame(s).unwrap();
    assert_eq!(f.as_shot_wb[1], 1.0);
    assert!(f.as_shot_wb.iter().all(|m| m.is_finite() && *m > 0.0));
    let mut s = sensor(&data);
    s.wb_coeffs = [0.0, 1.0, 1.0, 0.0];
    assert_ne!(build_frame(s).unwrap().as_shot_wb[0], 0.0);
}

#[test]
fn truncated_data_is_an_error_not_a_panic() {
    let data = vec![1000u16; 10];
    assert!(matches!(build_frame(sensor(&data)), Err(DecodeError::Corrupt(_))));
}

#[test]
fn bad_crop_is_an_error() {
    let data = ramp();
    let mut s = sensor(&data);
    s.crop = Some((4, 0, 4, 4));
    assert!(matches!(build_frame(s), Err(DecodeError::Corrupt(_))));
}

#[test]
fn non_rgb_cfa_is_unsupported() {
    let data = ramp();
    let mut s = sensor(&data);
    s.cfa = [0, 1, 3, 2];
    assert!(matches!(build_frame(s), Err(DecodeError::Unsupported(_))));
}

#[test]
fn white_must_exceed_black() {
    let data = ramp();
    let mut s = sensor(&data);
    s.white = 300.0;
    assert!(matches!(build_frame(s), Err(DecodeError::Corrupt(_))));
}

/// Runs on a real Sony file when one is present in `test-images/`.
#[test]
#[ignore = "needs a RAW file in test-images/"]
fn decodes_sony_sample() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images");
    let file = std::fs::read_dir(&dir)
        .expect("test-images/ exists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("arw")))
        .expect("an .ARW file in test-images/");
    let t = std::time::Instant::now();
    let frame = decode_file(&file).expect("decodes");
    println!("decoded in {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let ca = crate::lens::estimate_lateral_ca(&frame);
    println!("CA estimate {ca:?} in {:?}", t.elapsed());
    assert!(frame.width > 1000 && frame.height > 1000);
    assert!(frame.white > frame.black[0]);
    println!("{frame:?}");
    let name = frame.lens.lens_model.as_deref();
    assert!(
        name.is_none_or(|n| n.chars().any(char::is_alphanumeric)),
        "placeholder name {name:?}"
    );
    if let Some(p) = &frame.lens.profile(None) {
        println!("lens profile: {p:?}");
        assert!(
            p.distortion.iter().all(|d| (0.8..1.2).contains(d)),
            "plausible distortion"
        );
        assert!(
            p.vignetting.iter().all(|v| (0.2..=1.01).contains(v)),
            "plausible vignetting"
        );
    }
}

#[test]
fn metadata_frame_drops_samples_but_resolves_the_same() {
    let frame = crate::synthetic::gradient_frame(16, 8);
    let recipe = crate::EditRecipe {
        exposure: 0.5,
        ..Default::default()
    };
    let before = crate::DevelopParams::resolve(&frame, &recipe);
    let meta = frame.clone().into_metadata();
    assert!(meta.data.is_empty());
    assert_eq!(meta.data.capacity(), 0);
    assert_eq!((meta.width, meta.height), (frame.width, frame.height));
    assert_eq!(before, crate::DevelopParams::resolve(&meta, &recipe));
}

#[test]
fn orientation_from_exif_values() {
    assert_eq!(Orientation::from_exif(1), Orientation::Normal);
    assert_eq!(Orientation::from_exif(6), Orientation::Rotate90);
    assert_eq!(Orientation::from_exif(8), Orientation::Rotate270);
    assert_eq!(Orientation::from_exif(3), Orientation::Rotate180);
    assert_eq!(Orientation::from_exif(0), Orientation::Normal);
    assert_eq!(Orientation::from_exif(42), Orientation::Normal);
}

#[test]
#[ignore = "needs a RAW file in test-images/"]
fn reads_sony_summary_without_decoding() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images");
    let file = std::fs::read_dir(&dir)
        .expect("test-images/ exists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("arw")))
        .expect("an .ARW file in test-images/");
    let t = std::time::Instant::now();
    let s = default_decoder().read_summary(&file).expect("reads");
    println!("summary in {:?}: {s:?}", t.elapsed());
    assert!(s.make.eq_ignore_ascii_case("sony"));
    assert!(s.captured.is_some());
    let p = s.preview.expect("Sony files embed a preview");
    assert!(p.width >= 640 && p.rgb.len() == (p.width * p.height * 3) as usize);
    assert!(p.width.max(p.height) <= 1024);
}

#[test]
fn metadata_of_a_missing_or_garbage_file_is_an_error_not_a_panic() {
    let d = default_decoder();
    assert!(matches!(
        d.read_metadata(std::path::Path::new("/definitely/not/here.ARW")),
        Err(DecodeError::Io(_))
    ));
    let path = std::env::temp_dir().join(format!(
        "rawlab-garbage-meta-{}-{:?}.ARW",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&path, [b"II*\0\x08\0\0\0".to_vec(), vec![0xAB; 512]].concat()).unwrap();
    assert!(d.read_metadata(&path).is_err());
    let _ = std::fs::remove_file(path);
}

/// A backend with only a summary: its metadata is what the summary knows.
struct SummaryOnly;

impl RawDecoder for SummaryOnly {
    fn name(&self) -> &'static str {
        "summary only"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &[]
    }
    fn decode_file(&self, _: &std::path::Path) -> Result<RawFrame, DecodeError> {
        Err(DecodeError::Unsupported("test".into()))
    }
    fn read_summary(&self, _: &std::path::Path) -> Result<PhotoSummary, DecodeError> {
        Ok(PhotoSummary {
            make: "SONY".into(),
            model: "ILCE-7M2".into(),
            lens: Some("FE 50mm".into()),
            captured: Some("2024:01:02 03:04:05".into()),
            ..Default::default()
        })
    }
}

#[test]
fn default_metadata_comes_from_the_summary() {
    let m = SummaryOnly.read_metadata(std::path::Path::new("x.ARW")).unwrap();
    assert_eq!(
        m,
        PhotoMetadata {
            make: "SONY".into(),
            model: "ILCE-7M2".into(),
            lens: Some("FE 50mm".into()),
            captured: Some("2024:01:02 03:04:05".into()),
            ..Default::default()
        }
    );
}

#[test]
#[ignore = "needs a RAW file in test-images/"]
fn reads_sony_exposure_metadata() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images");
    let file = std::fs::read_dir(&dir)
        .expect("test-images/ exists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("arw")))
        .expect("an .ARW file in test-images/");
    let m = default_decoder().read_metadata(&file).expect("reads");
    println!("{m:?}");
    assert!(m.make.eq_ignore_ascii_case("sony"));
    assert!(m.exposure_time.is_some() && m.iso.is_some() && m.captured.is_some());
}

#[test]
fn an_rgb_sensor_keeps_three_samples_per_pixel_and_channel_black_levels() {
    // 6x4 pixels, three samples each: pixel i holds (i, i + 100, i + 200) above 1000.
    let data: Vec<u16> = (0..24u16).flat_map(|i| [1000 + i, 1100 + i, 1200 + i]).collect();
    let mut s = sensor(&data);
    s.layout = SensorLayout::Rgb;
    s.black = [10.0, 20.0, 30.0, 0.0];
    s.cfa = [9, 9, 9, 9]; // never read for RGB
    s.crop = Some((1, 1, 4, 2));
    let f = build_frame(s).unwrap();
    assert_eq!(f.layout, SensorLayout::Rgb);
    assert_eq!((f.width, f.height), (4, 2));
    assert_eq!(
        f.black,
        [10.0, 20.0, 30.0, 0.0],
        "an odd crop does not shift RGB levels"
    );
    assert_eq!(f.data.len(), 4 * 2 * 3);
    // Row 1, column 1 is pixel 7.
    assert_eq!(&f.data[..3], &[1007, 1107, 1207]);
    // Row 2, column 1 is pixel 13.
    assert_eq!(&f.data[12..15], &[1013, 1113, 1213]);
    assert_eq!(f.lens.auto_ca, None, "no CA measurement without a mosaic");
}

#[test]
fn truncated_rgb_data_is_an_error_not_a_panic() {
    let data = ramp(); // one sample per pixel, a third of what RGB needs
    let mut s = sensor(&data);
    s.layout = SensorLayout::Rgb;
    assert!(matches!(build_frame(s), Err(DecodeError::Corrupt(_))));
}

#[test]
fn linear_dngs_open_and_other_rgb_xtrans_and_monochrome_are_refused() {
    use rawler::imgop::sensor::SensorType;
    use rawler::rawimage::{CFAConfig, RawPhotometricInterpretation as P};
    use rawler_backend::sensor_layout;
    let cfa = |pattern: &str, sensor| {
        P::Cfa(CFAConfig {
            cfa: rawler::CFA::new(pattern),
            colors: rawler::cfa::PlaneColor::new("RGB"),
            sensor,
        })
    };
    let bayer = cfa("RGGB", SensorType::Bayer);
    for dng in [false, true] {
        assert_eq!(sensor_layout(&bayer, 1, dng).unwrap(), SensorLayout::Bayer);
    }
    assert_eq!(sensor_layout(&P::LinearRaw, 3, true).unwrap(), SensorLayout::Rgb);
    assert_eq!(
        sensor_layout(&P::BlackIsZero, 3, true).unwrap(),
        SensorLayout::Rgb
    );
    // Sony M/S RAW, Nikon small RAW and Sigma come as three samples per pixel from their own
    // decoders, white balanced or converted: refused.
    let refused = |r: Result<SensorLayout, DecodeError>| matches!(r, Err(DecodeError::Unsupported(_)));
    assert!(refused(sensor_layout(&P::LinearRaw, 3, false)));
    assert!(refused(sensor_layout(&P::BlackIsZero, 3, false)));
    let xtrans = cfa("GGRGGBGGBGGRBRGRBGGGBGGRGGRGGBRBGBRG", SensorType::Xtrans);
    assert!(refused(sensor_layout(&xtrans, 1, true)));
    assert!(refused(sensor_layout(&P::BlackIsZero, 1, true)));
}

#[test]
fn black_levels_come_per_tile_per_channel_or_as_one() {
    use rawler_backend::black_levels;
    assert_eq!(black_levels(&[], SensorLayout::Bayer), [0.0; 4]);
    assert_eq!(black_levels(&[5.0], SensorLayout::Rgb), [5.0; 4]);
    assert_eq!(
        black_levels(&[1.0, 2.0, 3.0], SensorLayout::Rgb),
        [1.0, 2.0, 3.0, 0.0]
    );
    assert_eq!(
        black_levels(&[1.0, 2.0, 3.0, 4.0], SensorLayout::Bayer),
        [1.0, 2.0, 3.0, 4.0]
    );
    assert_eq!(black_levels(&[7.0, 8.0], SensorLayout::Bayer), [7.0; 4]);
    // A 4x4 repeat pattern is not in 2x2 tile order: its first level stands for all, as before.
    let sixteen: Vec<f32> = (0..16).map(|i| 100.0 + i as f32).collect();
    assert_eq!(black_levels(&sixteen, SensorLayout::Bayer), [100.0; 4]);
}

/// Runs on a linear DNG (a file name containing "linear") when one is present in
/// `test-images/`.
#[test]
#[ignore = "needs a linear DNG in test-images/"]
fn decodes_a_linear_dng() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images");
    let file = std::fs::read_dir(&dir)
        .expect("test-images/ exists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| {
            p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dng"))
                && p.to_string_lossy().to_lowercase().contains("linear")
        })
        .expect("a linear .dng file in test-images/");
    let frame = decode_file(&file).expect("decodes");
    println!("{frame:?}");
    assert_eq!(frame.layout, SensorLayout::Rgb);
    assert_eq!(frame.data.len(), (frame.width * frame.height * 3) as usize);
    let px = crate::develop::demosaic(&frame, crate::develop::Demosaic::GradientCorrected);
    let mid = px[(frame.height / 2 * frame.width + frame.width / 2) as usize];
    println!("middle pixel {mid:?}");
    assert!(mid.iter().all(|v| (0.0..=1.0).contains(v)));
}
