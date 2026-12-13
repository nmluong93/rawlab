# rawlab

An offline, non-destructive RAW photo editor. Fast and lightweight, built in Rust with GPU
processing (wgpu, Metal on macOS). Sony ARW first, every Bayer camera supported.

Status: **step 1 of 4, core prototype.** Open a RAW, adjust white balance and tone, export JPEG.

## Run

Requires Rust (stable). On macOS nothing else is needed.

```
cargo run --release -p rawlab-app                  # opens the app
cargo run --release -p rawlab-app -- DSC01234.ARW  # opens a file directly
```

Shortcuts: Cmd+O open, Cmd+E export, Cmd+Z undo, Cmd+Shift+Z redo. Double-click a slider to reset it.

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
| `rawlab-core` | Decoding, edit recipe, color math, CPU reference pipeline, JPEG export |
| `rawlab-gpu` | GPU pipeline: demosaic once per photo, one fused develop pass per change |
| `rawlab-app` | egui window, sliders, undo, open and export |

See `CLAUDE.md` for the rules this project follows.
