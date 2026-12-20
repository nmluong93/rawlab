//! DNG files written from a [`RawFrame`]: a Bayer mosaic as a CFA DNG, three samples per pixel
//! as a linear DNG. Used for photos rawlab makes itself (a merged HDR), never to change an
//! original: an existing file is refused.

use std::io::Write;
use std::path::Path;

use super::exif::{EXIF_IFD, Fields, TIFF_HEADER, Value, exif_fields, ifd_bytes};
use super::write::write_replacing_with;
use super::{ExportError, MetadataOptions, OutputSpace};
use crate::decode::{PhotoMetadata, RawFrame, SensorLayout};

/// Rows per strip are chosen so a strip holds about this many bytes.
const STRIP_BYTES: usize = 64 * 1024;

/// Write `frame` as a new DNG at `path`, with the camera and exposure facts of `photo`.
/// Refuses a path that already exists, and never leaves a half-written file.
pub fn write_dng(path: &Path, frame: &RawFrame, photo: &PhotoMetadata) -> Result<(), ExportError> {
    if path.exists() {
        return Err(ExportError::WouldOverwriteRaw(path.display().to_string()));
    }
    let mut failure = None;
    let written = write_replacing_with(path, |w| match write_dng_to(w, frame, photo) {
        Ok(()) => Ok(()),
        Err(ExportError::Io(e)) => Err(e),
        Err(e) => {
            failure = Some(e);
            Err(std::io::Error::other("the DNG could not be encoded"))
        }
    });
    match (failure, written) {
        (Some(e), _) => Err(e),
        (None, written) => Ok(written?),
    }
}

/// The DNG bytes for `frame`, written to `out` strip by strip.
pub(crate) fn write_dng_to(
    out: &mut dyn Write,
    frame: &RawFrame,
    photo: &PhotoMetadata,
) -> Result<(), ExportError> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let spp = frame.layout.samples();
    if w == 0 || h == 0 || frame.data.len() != w * h * spp {
        return Err(ExportError::PixelCount);
    }
    let row_bytes = w * spp * 2;
    if row_bytes as u64 * h as u64 > u32::MAX as u64 - (1 << 20) {
        return Err(ExportError::TooLargeForTiff(frame.width, frame.height));
    }
    let rows_per_strip = (STRIP_BYTES / row_bytes).clamp(1, h);
    let strips = h.div_ceil(rows_per_strip);
    let counts: Vec<u32> = (0..strips)
        .map(|s| (rows_per_strip.min(h - s * rows_per_strip) * row_bytes) as u32)
        .collect();

    let options = MetadataOptions::default();
    let (mut meta0, mut exif) = exif_fields(photo, &options, (frame.width, frame.height), OutputSpace::Srgb);
    // The orientation is the frame's, and a DNG names no output color space.
    meta0.retain(|(tag, _)| *tag != 0x0112);
    exif.retain(|(tag, _)| *tag != 0xA001);
    let fields = |data_at: u32, exif_at: u32| -> Fields {
        let mut offsets = Vec::with_capacity(strips);
        let mut at = data_at;
        for c in &counts {
            offsets.push(at);
            at += c;
        }
        let mut f = image_fields(frame);
        f.extend([
            (273, Value::Longs(offsets)),
            (278, Value::Long(rows_per_strip as u32)),
            (279, Value::Longs(counts.clone())),
            (EXIF_IFD, Value::Long(exif_at)),
        ]);
        f.extend(meta0.iter().cloned());
        f
    };
    let ifd0_len = ifd_bytes(&fields(0, 0), 8).len() as u32;
    let exif_at = 8 + ifd0_len;
    let exif_bytes = ifd_bytes(&exif, exif_at);
    let data_at = (exif_at + exif_bytes.len() as u32).next_multiple_of(2);

    let mut head = Vec::with_capacity(data_at as usize);
    head.extend_from_slice(TIFF_HEADER);
    head.extend(ifd_bytes(&fields(data_at, exif_at), 8));
    head.extend(exif_bytes);
    head.resize(data_at as usize, 0);
    out.write_all(&head)?;
    let mut row = Vec::with_capacity(row_bytes);
    for samples in frame.data.chunks(w * spp) {
        row.clear();
        row.extend(samples.iter().flat_map(|v| v.to_le_bytes()));
        out.write_all(&row)?;
    }
    Ok(())
}

/// The fields that describe the image and its color: size, layout, levels, color matrix and
/// as-shot white.
fn image_fields(frame: &RawFrame) -> Fields {
    let spp = frame.layout.samples();
    // Levels as rationals in 1/256 steps, so fractional black levels survive.
    let level = |v: f32| ((v.max(0.0) * 256.0).round() as u32, 256);
    let mut f = vec![
        (254, Value::Long(0)), // the main image
        (256, Value::Long(frame.width)),
        (257, Value::Long(frame.height)),
        (258, Value::Shorts(vec![16; spp])),
        (259, Value::Short(1)), // no compression
        (274, Value::Short(frame.orientation.exif_value())),
        (277, Value::Short(spp as u16)),
        (284, Value::Short(1)),
        (50706, Value::Bytes(vec![1, 4, 0, 0])),
        (50707, Value::Bytes(vec![1, 1, 0, 0])),
        (50708, ascii(&format!("{} {}", frame.make, frame.model))),
        (50717, Value::Long(frame.white.round().clamp(1.0, 65535.0) as u32)),
        (50778, Value::Short(21)), // D65
    ];
    match frame.layout {
        SensorLayout::Bayer => f.extend([
            (262, Value::Short(32803)), // CFA
            (33421, Value::Shorts(vec![2, 2])),
            (33422, Value::Bytes(frame.cfa.to_vec())),
            (50710, Value::Bytes(vec![0, 1, 2])),
            (50711, Value::Short(1)),
            (50713, Value::Shorts(vec![2, 2])),
            (
                50714,
                Value::Rationals(frame.black.iter().map(|&b| level(b)).collect()),
            ),
        ]),
        SensorLayout::Rgb => f.extend([
            (262, Value::Short(34892)), // linear raw
            (50713, Value::Shorts(vec![1, 1])),
            (
                50714,
                Value::Rationals(frame.black[..3].iter().map(|&b| level(b)).collect()),
            ),
        ]),
    }
    let m = frame.xyz_to_cam;
    let matrix = m
        .iter()
        .flatten()
        .map(|&v| ((v * 10000.0).round() as i32, 10000))
        .collect();
    f.push((50721, Value::SRationals(matrix)));
    // As-shot neutral: the camera's response to white, the inverse of the multipliers.
    let wb = frame.as_shot_wb;
    let neutral = wb
        .iter()
        .map(|&g| ((1.0 / g.max(1e-6) * 1_000_000.0).round() as u32, 1_000_000))
        .collect();
    f.push((50728, Value::Rationals(neutral)));
    f
}

fn ascii(text: &str) -> Value {
    let mut bytes: Vec<u8> = text.trim().bytes().filter(|&b| b != 0).collect();
    bytes.push(0);
    Value::Ascii(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{Orientation, decode_file};
    use crate::synthetic;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rawlab-dng-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(format!("{name}.dng"))
    }

    fn round_trip(frame: &RawFrame, name: &str) -> RawFrame {
        let path = temp_path(name);
        let _ = std::fs::remove_file(&path);
        let photo = PhotoMetadata {
            make: frame.make.clone(),
            model: frame.model.clone(),
            iso: Some(100),
            ..Default::default()
        };
        write_dng(&path, frame, &photo).unwrap();
        let back = decode_file(&path).unwrap();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        back
    }

    fn assert_same_color(a: &RawFrame, b: &RawFrame) {
        assert_eq!((a.width, a.height, a.layout), (b.width, b.height, b.layout));
        assert_eq!(a.white, b.white);
        for (x, y) in a.black.iter().zip(b.black) {
            assert!((x - y).abs() < 0.01, "{:?} vs {:?}", a.black, b.black);
        }
        for (x, y) in a.as_shot_wb.iter().zip(b.as_shot_wb) {
            assert!((x - y).abs() < 1e-3, "{:?} vs {:?}", a.as_shot_wb, b.as_shot_wb);
        }
        for (x, y) in a.xyz_to_cam.iter().flatten().zip(b.xyz_to_cam.iter().flatten()) {
            assert!((x - y).abs() < 1e-3, "{:?} vs {:?}", a.xyz_to_cam, b.xyz_to_cam);
        }
        assert_eq!(a.orientation, b.orientation);
        assert_eq!(a.data, b.data);
    }

    #[test]
    fn a_bayer_frame_reads_back_the_same() {
        let mut frame = synthetic::gradient_frame(64, 48);
        frame.as_shot_wb = [2.0, 1.0, 1.5];
        frame.orientation = Orientation::Rotate90;
        let back = round_trip(&frame, "bayer");
        assert_eq!(back.cfa, frame.cfa);
        assert_same_color(&frame, &back);
    }

    #[test]
    fn a_linear_rgb_frame_reads_back_the_same() {
        let frame = synthetic::rgb_frame(40, 30, |x, y| [x as f32 / 40.0, 0.5, y as f32 / 30.0]);
        let back = round_trip(&frame, "rgb");
        assert_same_color(&frame, &back);
    }

    #[test]
    fn an_existing_file_is_never_replaced() {
        let path = temp_path("existing");
        std::fs::write(&path, b"original").unwrap();
        let frame = synthetic::flat_frame(8, 8, [0.5; 3]);
        let err = write_dng(&path, &frame, &PhotoMetadata::default());
        assert!(matches!(err, Err(ExportError::WouldOverwriteRaw(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_wrong_sample_count_is_refused() {
        let mut frame = synthetic::flat_frame(8, 8, [0.5; 3]);
        frame.data.pop();
        let mut out = Vec::new();
        assert!(matches!(
            write_dng_to(&mut out, &frame, &PhotoMetadata::default()),
            Err(ExportError::PixelCount)
        ));
    }
}
