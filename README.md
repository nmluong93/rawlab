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

## Layout

| Crate | Role |
| --- | --- |
| `rawlab-core` | Decoding, edit recipe, color math, CPU reference pipeline, JPEG export |
| `rawlab-gpu` | GPU pipeline: demosaic once per photo, one fused develop pass per change |
| `rawlab-app` | egui window, sliders, undo, open and export |

See `CLAUDE.md` for the rules this project follows.
