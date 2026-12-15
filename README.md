# rawlab

An offline, non-destructive RAW photo editor. Fast and lightweight, built in Rust with GPU
processing (wgpu, Metal on macOS). Sony ARW first, every Bayer camera supported.

Status: **step 3 of 4 under way.** Import RAWs into a catalog, edit them in Develop, come back
later and carry on where you left off, export JPEG.

## Run

Requires Rust (stable). On macOS nothing else is needed.

```
cargo run --release -p rawlab-app                  # opens the app
cargo run --release -p rawlab-app -- DSC01234.ARW  # imports a file and opens it
```

Shortcuts: Cmd+Shift+I import, Cmd+O import one file and open it, G Library, D Develop,
Cmd+E export, Cmd+Z undo, Cmd+Shift+Z redo. Double-click a slider to reset it.

## Catalog

Like Lightroom Classic, rawlab keeps a catalog, inside a **library**: one folder that you choose,
for example on an external SSD. It holds `rawlab-catalog.db` (one SQLite file: the photo list,
your edits and thumbnails) and a `Photos/` folder. Photos inside the library folder are stored by
their path relative to it, so you can plug the SSD into another computer and keep working, even
when the drive mounts under another name there. Use **File › Close library** before unplugging.

On first launch rawlab asks you to create or open a library. A catalog from an earlier build at
`~/Pictures/rawlab/` is opened as a library as it is. Which library was open last is remembered
per computer, in `~/Library/Application Support/rawlab/settings.json` on macOS. If the library's
drive is not plugged in, rawlab says so and waits; a library open on another computer is refused
(it can be taken over if that computer crashed).

**Import...** opens the import window. A camera card (any drive with a `DCIM` folder) is read
at once and its photos are shown with the camera's previews; photos already in the library are
greyed out, so a card you have not formatted can be imported again safely. *Copy into the
library* copies the ticked photos to `Photos/<year>/<YYYY-MM-DD>/` (or a folder you pick): each
file is checked against the card before it is added, the card is only read, and an existing
file is never replaced. *Add where they are* keeps them in place instead.

Import photos and Import folder add photos (files, or whole folders searched recursively) by
reference: originals stay where they are and are never written. The Library grid shows every photo with a thumbnail (first
the preview embedded by the camera, then a render of your edits). Double-click a photo to edit
it in Develop; edits are saved to the catalog automatically half a second after you stop
changing them, and restored when you open the photo again. "Remove from catalog" forgets the
photo and its edits and leaves the file alone.

## Install on macOS (Apple silicon)

rawlab installs like any other Mac app, into /Applications, and updates through Homebrew.
This repository is its own Homebrew tap:

```
brew tap nmluong93/rawlab https://github.com/nmluong93/rawlab
brew trust --cask nmluong93/rawlab/rawlab
brew install --cask rawlab
```

Update with `brew update && brew upgrade --cask rawlab`. The app itself never goes online.

The app is ad-hoc signed, not notarized. The cask clears the download quarantine flag so it
opens normally. If you download the DMG from the Releases page by hand instead, the first
launch is blocked: open System Settings > Privacy & Security and click Open Anyway.

To build and install from source instead (no Gatekeeper prompt, since nothing is downloaded):

```
tools/macos/bundle.sh --install
```

### Releasing

```
tools/release.sh 0.2.0   # bumps Cargo.toml, Cargo.lock and Casks/rawlab.rb on a new branch
```

Push the branch and merge its pull request. The Release workflow then builds the DMG on a Mac
runner, creates the `v0.2.0` tag and GitHub Release, and `brew upgrade` picks it up.

## Test and benchmark

```
cargo test --workspace                                   # all tests, in parallel
cargo nextest run --workspace                            # what CI runs
cargo test --workspace -- --ignored                      # also tests using files in test-images/
cargo run --release -p rawlab-gpu --example bench -- DSC01234.ARW
```

Put your own RAW files in `test-images/` (git-ignored) to run the real-file tests.

## Lens corrections

The Lens Corrections panel works like Lightroom's: Enable Profile Corrections (distortion and
vignetting, with amounts), Remove Chromatic Aberration, a lens profile picker, and Manual
Distortion, Vignetting and Midpoint sliders. Profiles come from, in order: a lens picked by
hand, the correction data Sony writes into every ARW, or the lensfun profile matched to the
lens named in the file. Remove Chromatic Aberration uses the profile's data, or a measurement
of the red and blue fringes made when the photo opens.

## Licenses

rawlab is MIT licensed. The bundled lens profiles in `crates/rawlab-core/data/lensfun/` are
converted from the [lensfun](https://github.com/lensfun/lensfun) database and are licensed
CC BY-SA 3.0; see `crates/rawlab-core/data/lensfun/LICENSE.md`.

## Layout

| Crate | Role |
| --- | --- |
| `rawlab-core` | Decoding, edit recipe, color math, CPU reference pipeline, JPEG export, catalog |
| `rawlab-gpu` | GPU pipeline: demosaic once per photo, one fused develop pass per change |
| `rawlab-app` | egui window: Library grid and import, Develop sliders, undo, export |

See `CLAUDE.md` for the rules this project follows.
