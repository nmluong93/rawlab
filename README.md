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

Import adds photos (files, or whole folders searched recursively) by reference: originals stay
where they are and are never written. The Library grid shows every photo with a thumbnail (first
the preview embedded by the camera, then a render of your edits). Double-click a photo to edit
it in Develop; edits are saved to the catalog automatically half a second after you stop
changing them, and restored when you open the photo again. "Remove from catalog" forgets the
photo and its edits and leaves the file alone.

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
