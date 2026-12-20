//! Synthetic RAW frames, DCP profiles and Lightroom catalogs for tests and benchmarks, so
//! they run without sample files.

use std::path::Path;

use rusqlite::{Connection, params};

use crate::color;
use crate::decode::{Orientation, RawFrame, SensorLayout};

const BLACK: f32 = 512.0;
const WHITE: f32 = 16383.0;
const RGGB: [u8; 4] = [0, 1, 1, 2];

fn frame(w: u32, h: u32, data: Vec<u16>) -> RawFrame {
    RawFrame {
        make: "Synthetic".into(),
        model: format!("{w}x{h}"),
        width: w,
        height: h,
        layout: SensorLayout::Bayer,
        cfa: RGGB,
        black: [BLACK; 4],
        white: WHITE,
        as_shot_wb: [1.0, 1.0, 1.0],
        // Camera primaries equal to Rec.2020, so camera RGB is already the working space.
        xyz_to_cam: color::invert3(&color::REC2020_TO_XYZ).expect("invertible"),
        orientation: Orientation::Normal,
        lens: Default::default(),
        camera_profiles: Vec::new(),
        data,
    }
}

fn encode(v: f32) -> u16 {
    (BLACK + v.clamp(0.0, 1.0) * (WHITE - BLACK)).round() as u16
}

/// The bytes of a minimal DCP camera profile named `name` for `camera` (no tables), for tests
/// of reading, importing and picking profiles.
pub fn profile_dcp(name: &str, camera: &str) -> Vec<u8> {
    use crate::camera_profile::dcp::write::{Value, dcp};
    dcp(
        &[
            (50936, Value::Ascii(name.into())),
            (50708, Value::Ascii(camera.into())),
        ],
        false,
    )
}

/// A Bayer frame whose camera RGB at (x, y) is `f(x, y)` (0..1).
pub fn pattern_frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 3]) -> RawFrame {
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            data.push(encode(f(x, y)[RGGB[((y & 1) * 2 + (x & 1)) as usize] as usize]));
        }
    }
    frame(w, h, data)
}

/// An RGB frame (a linear DNG) whose camera RGB at (x, y) is `f(x, y)` (0..1), with a
/// different black level per channel so a mix-up shows.
pub fn rgb_frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 3]) -> RawFrame {
    let black = [BLACK, BLACK + 64.0, BLACK - 64.0];
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let rgb = f(x, y);
            for c in 0..3 {
                data.push((black[c] + rgb[c].clamp(0.0, 1.0) * (WHITE - black[c])).round() as u16);
            }
        }
    }
    RawFrame {
        layout: SensorLayout::Rgb,
        black: [black[0], black[1], black[2], 0.0],
        ..frame(w, h, data)
    }
}

/// A Bayer frame whose camera RGB is `rgb` (0..1) everywhere.
pub fn flat_frame(w: u32, h: u32, rgb: [f32; 3]) -> RawFrame {
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            data.push(encode(rgb[RGGB[((y & 1) * 2 + (x & 1)) as usize] as usize]));
        }
    }
    frame(w, h, data)
}

/// A Bayer frame with smooth color gradients: red rises left to right, blue top to bottom,
/// green in between. Deterministic, so CPU and GPU renders can be compared pixel by pixel.
pub fn gradient_frame(w: u32, h: u32) -> RawFrame {
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = x as f32 / (w - 1).max(1) as f32;
            let v = y as f32 / (h - 1).max(1) as f32;
            let rgb = [0.05 + 0.6 * u, 0.1 + 0.3 * (u + v), 0.05 + 0.6 * v];
            data.push(encode(rgb[RGGB[((y & 1) * 2 + (x & 1)) as usize] as usize]));
        }
    }
    frame(w, h, data)
}

/// One photo row: folder under the root, file base name, extension, rating, pick, label,
/// master image (virtual copy), settings text, has adjustments.
pub type LrcatRow<'a> = (
    &'a str,
    &'a str,
    &'a str,
    f64,
    f64,
    &'a str,
    Option<i64>,
    Option<&'a str>,
    i64,
);

/// Write a minimal Lightroom catalog (`.lrcat`, the tables import reads) at `path`, whose one
/// root folder is `root` (absolute, ending in `/`) and `relative` from the catalog.
pub fn lightroom_catalog(
    path: &Path,
    root: &str,
    relative: Option<&str>,
    photos: &[LrcatRow],
) -> rusqlite::Result<()> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "CREATE TABLE AgLibraryRootFolder (id_local INTEGER PRIMARY KEY, absolutePath TEXT,
             name TEXT, relativePathFromCatalog TEXT);
         CREATE TABLE AgLibraryFolder (id_local INTEGER PRIMARY KEY, rootFolder INTEGER,
             pathFromRoot TEXT);
         CREATE TABLE AgLibraryFile (id_local INTEGER PRIMARY KEY, folder INTEGER,
             baseName TEXT, extension TEXT);
         CREATE TABLE Adobe_images (id_local INTEGER PRIMARY KEY, rootFile INTEGER,
             rating REAL, pick REAL, colorLabels TEXT, masterImage INTEGER);
         CREATE TABLE Adobe_imageDevelopSettings (id_local INTEGER PRIMARY KEY,
             image INTEGER, text TEXT, hasDevelopAdjustmentsEx INTEGER);",
    )?;
    conn.execute(
        "INSERT INTO AgLibraryRootFolder VALUES (1, ?1, 'root', ?2)",
        params![root, relative],
    )?;
    for (i, (folder, base, ext, rating, pick, label, master, text, adjusted)) in photos.iter().enumerate() {
        let id = i as i64 + 1;
        conn.execute(
            "INSERT INTO AgLibraryFolder VALUES (?1, 1, ?2)",
            params![id, folder],
        )?;
        conn.execute(
            "INSERT INTO AgLibraryFile VALUES (?1, ?1, ?2, ?3)",
            params![id, base, ext],
        )?;
        conn.execute(
            "INSERT INTO Adobe_images VALUES (?1, ?1, ?2, ?3, ?4, ?5)",
            params![id, rating, pick, label, master],
        )?;
        conn.execute(
            "INSERT INTO Adobe_imageDevelopSettings VALUES (?1, ?1, ?2, ?3)",
            params![id, text, adjusted],
        )?;
    }
    Ok(())
}

/// Add Lightroom's keyword tables to a catalog written by [`lightroom_catalog`], tagging
/// photo number `n` (from 1, in the order given there) with each `(n, keyword)`. Also adds
/// the unnamed root keyword Lightroom keeps.
pub fn lightroom_keywords(path: &Path, tags: &[(i64, &str)]) -> rusqlite::Result<()> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "CREATE TABLE AgLibraryKeyword (id_local INTEGER PRIMARY KEY, name TEXT, parent INTEGER);
         CREATE TABLE AgLibraryKeywordImage (id_local INTEGER PRIMARY KEY, image INTEGER,
             tag INTEGER);
         INSERT INTO AgLibraryKeyword VALUES (1, NULL, NULL);",
    )?;
    for (image, name) in tags {
        let id: Option<i64> = conn
            .query_row(
                "SELECT id_local FROM AgLibraryKeyword WHERE name = ?1",
                [name],
                |r| r.get(0),
            )
            .ok();
        let id = match id {
            Some(id) => id,
            None => {
                conn.execute(
                    "INSERT INTO AgLibraryKeyword (name, parent) VALUES (?1, 1)",
                    [name],
                )?;
                conn.last_insert_rowid()
            }
        };
        conn.execute(
            "INSERT INTO AgLibraryKeywordImage (image, tag) VALUES (?1, ?2)",
            params![image, id],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_frame_has_expected_layout() {
        let f = flat_frame(4, 2, [0.0, 0.5, 1.0]);
        assert_eq!(f.data.len(), 8);
        assert_eq!(f.data[0], BLACK as u16); // (0,0) red = 0
        assert_eq!(f.data[1], encode(0.5)); // (1,0) green = 0.5
        assert_eq!(f.data[5], WHITE as u16); // (1,1) blue = 1
    }

    #[test]
    fn gradient_varies_across_the_frame() {
        let f = gradient_frame(16, 16);
        assert!(f.data[0] < f.data[14]); // red photosites brighten to the right
    }
}
