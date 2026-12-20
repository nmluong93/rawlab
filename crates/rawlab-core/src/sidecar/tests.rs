//! Tests for XMP sidecars: the document, sealing, and writing beside originals.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::document::{is_own_sidecar, sidecar_original, sidecar_xml};
use super::*;
use crate::catalog::{Catalog, ColorLabel, Flag, NewPhoto};
use crate::recipe::EditRecipe;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rawlab-sidecar-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn data(original: &str, rating: u8) -> SidecarData<'_> {
    SidecarData {
        original,
        rating,
        flag: Flag::Unflagged,
        label: ColorLabel::Green,
        keywords: &[],
        recipe: None,
    }
}

#[test]
fn the_sidecar_sits_beside_the_original_with_xmp() {
    assert_eq!(
        sidecar_path(Path::new("/p/DSC01.ARW")),
        PathBuf::from("/p/DSC01.xmp")
    );
    assert_eq!(sidecar_path(Path::new("/p/a.b.NEF")), PathBuf::from("/p/a.b.xmp"));
}

#[test]
fn marks_keywords_and_edits_are_written_and_the_edits_read_back() {
    let recipe = EditRecipe {
        exposure: 0.75,
        contrast: -20.0,
        ..EditRecipe::default()
    };
    let kw = vec!["Tom & Jerry".to_string(), "<city>".to_string()];
    let xml = sidecar_xml(&SidecarData {
        original: "DSC01.ARW",
        rating: 4,
        flag: Flag::Pick,
        label: ColorLabel::Red,
        keywords: &kw,
        recipe: Some(&recipe),
    });
    assert!(xml.contains("xmp:Rating=\"4\""), "{xml}");
    assert!(xml.contains("xmp:Label=\"Red\""));
    assert!(xml.contains("rawlab:Flag=\"pick\""));
    assert!(xml.contains("<rdf:li>Tom &amp; Jerry</rdf:li>"));
    assert!(xml.contains("<rdf:li>&lt;city&gt;</rdf:li>"));
    assert!(!xml.contains("crs:"), "no Camera Raw settings");
    assert!(is_own_sidecar(&xml));
    assert_eq!(sidecar_original(&xml).as_deref(), Some("DSC01.ARW"));
    assert_eq!(sidecar_recipe(&xml).unwrap().unwrap(), recipe);
}

#[test]
fn a_rejected_photo_is_rated_minus_one_and_keeps_its_stars() {
    let xml = sidecar_xml(&SidecarData {
        flag: Flag::Reject,
        label: ColorLabel::None,
        ..data("A.ARW", 3)
    });
    assert!(xml.contains("xmp:Rating=\"-1\""));
    assert!(xml.contains("rawlab:Rating=\"3\""));
    assert!(!xml.contains("xmp:Label"));
    assert!(!xml.contains("dc:subject"));
    assert!(sidecar_recipe(&xml).is_none(), "no edits, no recipe");
}

#[test]
fn any_change_to_a_sidecar_makes_it_no_longer_rawlabs() {
    let xml = sidecar_xml(&data("A.ARW", 2));
    assert!(is_own_sidecar(&xml));
    // What an XMP toolkit does when another app saves into it: its own namespace and values
    // beside rawlab's.
    let merged = xml.replacen(
        "xmp:CreatorTool=\"rawlab\"",
        "xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\"\n    crs:Exposure2012=\"+0.50\"\n    xmp:CreatorTool=\"rawlab\"",
        1,
    );
    assert!(!is_own_sidecar(&merged));
    assert!(!is_own_sidecar(&xml.replacen(
        "xmp:Rating=\"2\"",
        "xmp:Rating=\"5\"",
        1
    )));
    assert!(!is_own_sidecar("<x:xmpmeta/>"));
    assert!(
        !is_own_sidecar("rawlab:Digest=\"12"),
        "a cut-off digest is not a panic"
    );
}

#[test]
fn writing_replaces_rawlabs_own_sidecar_but_never_another_apps() {
    let dir = folder("write");
    let original = dir.join("DSC01.ARW");
    std::fs::write(&original, b"raw bytes").unwrap();
    let path = dir.join("DSC01.xmp");
    let d = |r| data("DSC01.ARW", r);
    assert_eq!(
        write_sidecar(&original, &d(2)).unwrap(),
        SidecarWrite::Written(path.clone())
    );
    assert_eq!(
        write_sidecar(&original, &d(5)).unwrap(),
        SidecarWrite::Written(path.clone())
    );
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("xmp:Rating=\"5\"")
    );
    assert_eq!(
        std::fs::read(&original).unwrap(),
        b"raw bytes",
        "the original is untouched"
    );

    // Another app saved into rawlab's sidecar: it is theirs now.
    let merged = std::fs::read_to_string(&path).unwrap().replacen(
        "xmp:CreatorTool",
        "crs:Exposure2012=\"+0.50\"\n    xmp:CreatorTool",
        1,
    );
    std::fs::write(&path, &merged).unwrap();
    assert_eq!(
        write_sidecar(&original, &d(1)).unwrap(),
        SidecarWrite::KeptForeign(path.clone())
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), merged);

    let other = dir.join("DSC02.ARW");
    std::fs::write(&other, b"raw").unwrap();
    let foreign = dir.join("DSC02.xmp");
    let lightroom = "<x:xmpmeta xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\"/>";
    std::fs::write(&foreign, lightroom).unwrap();
    assert_eq!(
        write_sidecar(&other, &data("DSC02.ARW", 1)).unwrap(),
        SidecarWrite::KeptForeign(foreign.clone())
    );
    assert_eq!(std::fs::read_to_string(&foreign).unwrap(), lightroom);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_originals_of_one_name_do_not_share_a_sidecar() {
    let dir = folder("same-stem");
    let (arw, dng) = (dir.join("DSC01.ARW"), dir.join("DSC01.DNG"));
    std::fs::write(&arw, b"raw").unwrap();
    std::fs::write(&dng, b"dng").unwrap();
    let path = dir.join("DSC01.xmp");
    assert_eq!(
        write_sidecar(&arw, &data("DSC01.ARW", 3)).unwrap(),
        SidecarWrite::Written(path.clone())
    );
    assert_eq!(
        write_sidecar(&dng, &data("DSC01.DNG", 1)).unwrap(),
        SidecarWrite::OtherOriginal(path.clone())
    );
    assert!(std::fs::read_to_string(&path).unwrap().contains("DSC01.ARW"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_original_gets_no_sidecar_and_bad_paths_are_refused() {
    let dir = folder("missing");
    let gone = dir.join("GONE.ARW");
    assert_eq!(
        write_sidecar(&gone, &data("GONE.ARW", 1)).unwrap(),
        SidecarWrite::MissingOriginal
    );
    assert!(!dir.join("GONE.xmp").exists());
    assert!(write_sidecar(Path::new("/"), &data("x", 0)).is_err());
    let xmp = dir.join("photo.xmp");
    std::fs::write(&xmp, b"mine").unwrap();
    assert!(write_sidecar(&xmp, &data("photo.xmp", 0)).is_err());
    assert_eq!(std::fs::read(&xmp).unwrap(), b"mine");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_damaged_recipe_is_an_error_not_a_panic() {
    let ns = "xmlns:rawlab=\"http://rawlab.invalid/ns/1.0/\"";
    let damaged = format!("<a {ns}><rawlab:Recipe>{{not json</rawlab:Recipe></a>");
    assert!(sidecar_recipe(&damaged).unwrap().is_err());
    assert!(
        sidecar_recipe(&format!("<a {ns}></a>")).is_none(),
        "no recipe in it"
    );
    assert!(
        sidecar_recipe("<rawlab:Recipe>{}</rawlab:Recipe>").is_none(),
        "not rawlab's"
    );
}

#[test]
fn photos_get_their_marks_and_newest_edits_and_copies_are_left_out() {
    let dir = folder("photos");
    let mut catalog = Catalog::open(&dir.join("rawlab-catalog.db")).unwrap();
    let mut add = |name: &str| {
        let path = dir.join(name);
        std::fs::write(&path, b"raw").unwrap();
        let photo = NewPhoto {
            path,
            file_size: 3,
            ..Default::default()
        };
        catalog.add(&photo, None).unwrap().0
    };
    let (a, b, c) = (add("A.ARW"), add("B.ARW"), add("C.ARW"));
    let saved = EditRecipe {
        exposure: 1.0,
        ..EditRecipe::default()
    };
    catalog.save_recipe(a, &saved).unwrap();
    catalog.save_recipe(b, &saved).unwrap();
    catalog.set_rating(&[a], 4).unwrap();
    catalog.set_label(&[a], ColorLabel::Blue).unwrap();
    let copy = catalog.create_virtual_copy(a, None).unwrap();
    std::fs::write(dir.join("C.xmp"), "<x:xmpmeta/>").unwrap();
    // B's edits changed and are not saved yet: the sidecar carries the newer ones.
    let unsaved = EditRecipe {
        exposure: -0.5,
        ..EditRecipe::default()
    };
    let newer = HashMap::from([(b, unsaved.clone())]);

    let report = write_for_photos(&catalog, &[a, b, c, copy], &newer, || true);
    assert_eq!(report.written, 2, "{report:?}");
    assert_eq!(report.copies, 1);
    assert_eq!(report.kept_foreign, vec!["C.ARW".to_string()]);
    let text = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert!(text("A.xmp").contains("xmp:Rating=\"4\"") && text("A.xmp").contains("xmp:Label=\"Blue\""));
    assert_eq!(sidecar_recipe(&text("A.xmp")).unwrap().unwrap(), saved);
    assert_eq!(sidecar_recipe(&text("B.xmp")).unwrap().unwrap(), unsaved);
    assert_eq!(text("C.xmp"), "<x:xmpmeta/>");

    let stopped = write_for_photos(&catalog, &[a], &HashMap::new(), || false);
    assert!(stopped.stopped && stopped.failed.is_empty() && stopped.written == 0);
    std::fs::remove_dir_all(&dir).unwrap();
}
