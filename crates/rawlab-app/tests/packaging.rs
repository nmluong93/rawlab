//! Checks that the macOS packaging files agree with the crate: the Homebrew cask downloads the
//! DMG of this version, and the Info.plist template carries the bundle facts the cask relies on.

use std::path::PathBuf;

fn repo_file(path: &str) -> String {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("read {}: {e}", file.display()))
}

/// The value of the first `key "value"` line in a cask.
fn cask_string(cask: &str, key: &str) -> Option<String> {
    cask.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(key)?.trim();
        Some(rest.strip_prefix('"')?.strip_suffix('"')?.to_string())
    })
}

#[test]
fn cask_version_matches_the_workspace_version() {
    let cask = repo_file("Casks/rawlab.rb");
    assert_eq!(
        cask_string(&cask, "version").as_deref(),
        Some(env!("CARGO_PKG_VERSION")),
        "Casks/rawlab.rb version must equal Cargo.toml; run tools/release.sh to bump both"
    );
}

#[test]
fn cask_downloads_the_dmg_that_bundle_sh_builds() {
    let cask = repo_file("Casks/rawlab.rb");
    let url = cask_string(&cask, "url").expect("cask url");
    assert!(url.ends_with("/v#{version}/rawlab-#{version}-arm64.dmg"), "{url}");
    let script = repo_file("tools/macos/bundle.sh");
    assert!(script.contains(r#"dmg="$out/rawlab-$version-arm64.dmg""#));
}

#[test]
fn info_plist_matches_the_binary_and_cask() {
    let plist = repo_file("packaging/macos/Info.plist");
    // The executable is the `rawlab` binary target of this crate.
    assert!(plist.contains("<key>CFBundleExecutable</key>\n\t<string>rawlab</string>"));
    // bundle.sh fills in the version.
    assert!(plist.contains("<string>@VERSION@</string>"));
    // The cask's zap list names the saved state by bundle id.
    let id = "io.github.nmluong93.rawlab";
    assert!(plist.contains(&format!("<string>{id}</string>")));
    assert!(repo_file("Casks/rawlab.rb").contains(&format!("{id}.savedState")));
}
