# rawlab

An offline, non-destructive RAW photo editor in the spirit of Lightroom Classic, built for one
photographer: fast, lightweight, Sony-first. The full design lives in the plan doc
("Offline RAW photo editor: architecture and plan"); this file is the working summary Claude
follows in this repository.

## Product rules (never break these)

- **Offline only.** No network calls at runtime: no telemetry, update checks, cloud sync or
  online model downloads. Do not add HTTP client crates to any runtime crate.
- **Originals are read-only.** Never write to, move or rename a RAW file. Never write to a
  Lightroom `.lrcat` catalog; import works from a read-only copy.
- **Non-destructive.** Every edit is a value in the `EditRecipe`. Pixels are always re-rendered
  from the original RAW plus the recipe.
- **Process versions.** `EditRecipe` carries `process_version`. Changing the math of an existing
  adjustment means adding a new process version and keeping the old path, so old edits never
  change their look silently.
- **Sony first, every brand supported.** Sony ARW (Sony A7 II is the main test camera) is tested on
  every change to decoding or color. Other brands must not break.
- **No "Lightroom" in the product name or UI**, except in import features that name the source
  ("Import Lightroom catalog", "Import Lightroom presets").

## Target machine and budgets

Primary target: MacBook Air M2, 16 GB, macOS, Metal (through wgpu). Linux and Windows should
build, but macOS is what must feel fast.

| Budget | Target |
| --- | --- |
| Slider change to new frame on screen (24 MP ARW) | under 50 ms |
| Cold launch | under 2 s |
| Idle memory | under 300 MB |
| Installer size | under 40 MB (AI features ship as an optional add-on) |

A change that breaks a budget needs a benchmark result in its PR and a reason.

## Architecture

```
crates/
  rawlab-core   decoding, EditRecipe, color math, CPU reference pipeline, export encoding
    src/recipe/   EditRecipe (edit), process versions, profile (camera color profile choice),
                  panels, grading (Color Grading wheels), calibration, effects (post-crop
                  vignetting, grain), crop, detail, masks (local adjustments; an AI mask keeps
                  its coverage grid in the recipe, so it renders without the add-on), spots (spot
                  removal), groups (Copy/Paste setting groups)
    src/develop/  params (recipe -> numbers, per process version), demosaic, highlights
                  (white balance and clipped-highlight reconstruction), detail
                  (sharpening, noise reduction), lens (distortion, CA and vignetting tables),
                  local_tone (local Highlights and Shadows, process version 5),
                  local_adjust (texture, clarity, dehaze), masks (linear, radial, brush, AI
                  coverage grid; mask
                  Amount and Luminance/Color range; inside a mask: exposure, contrast,
                  highlights, shadows, texture, clarity, dehaze, white balance, saturation),
                  spots (heal and clone spot removal),
                  profile (camera profile: HSV lookup table in ProPhoto, base tone curve),
                  tone, color_adjust, color_grade (Color Grading wheels in Oklab, and the
                  Calibration shadows tint), calibration (primaries, folded into the color
                  matrix), effects (post-crop vignetting and grain, after the clamp),
                  output (export color space: sRGB, Display P3, Adobe RGB; matrix from
                  sRGB and transfer curve), geometry (crop, straighten, zoom window), view
                  (preview overlays),
                  white_balance (presets, eyedropper), pixel (one pixel + CPU render),
                  tests; src/local.rs builds their guide images
    src/lens/     lens facts per photo: Sony embedded profile, lensfun profiles (bundled
                  data in data/lensfun/, CC BY-SA 3.0), automatic lateral CA measurement
    src/export/   export files: settings (format, bit depth, quality, color space), size
                  (Resize to fit), sharpen (Output Sharpening for screen or paper, on the
                  read-back pixels at their final size; export only), jpeg (quality, size
                  limit, writing), tiff (8 or 16 bits), dng (a sensor frame rawlab made,
                  such as a merged HDR, as a new DNG; an existing file is refused), icc
                  (the embedded color profile), exif (camera, exposure, creator and copyright
                  written into the file; never location). The facts come from
                  `RawDecoder::read_metadata` (`decode/metadata.rs`)
    src/merge/    photos made from several originals, written as a new DNG beside them: align
                  (exposure-independent translation, median threshold bitmaps), hdr (Merge to
                  HDR on the sensor samples, scaled to the darkest frame), panorama (cylinder
                  projection, coarse-to-fine placement, exposure matching, feathered blend)
    src/auto/     Auto: analysis proxy built at decode, histogram tone solve (same tone
                  function as the pipeline), vibrance/saturation, auto white balance
    src/catalog/  the photo catalog (SQLite, rusqlite): store (photos, recipes, thumbnails),
                  schema (migrations on PRAGMA user_version), marks (ratings, flags, color
                  labels), keywords (shared by name, ignoring case), collections (sets of photos
                  gathered by hand), smart (smart collection rules, AND/OR/NOT), photo (the photo row and its query), history (edit history, snapshots), import, thumbnail, library (the
                  library folder), paths (relative photo paths), lock, sources (camera
                  cards), copy (verified copy import into dated folders), virtual_copy (a
                  second version of a photo from the same original), backup (checked catalog copies
                  in the library's `Backups` folder with `VACUUM INTO`, on a schedule; the
                  newest 10 kept)
    src/camera_profile/  the user's DCP camera profiles: dcp (reading a file), library (the
                  library's Profiles folder, import, matching a profile to a camera)
    src/presets/  preset files: store (shared), develop presets, export presets
    src/lightroom/  import from Lightroom (read only): settings (Camera Raw key and value),
                  xmp (small XML reader for .xmp presets), lua (small reader for .lrtemplate
                  and catalog settings tables), mapping (key to recipe field and group),
                  crop (Lightroom crop on the stored image to a rawlab crop), preset (a preset
                  file to a rawlab Preset that applies key by key), catalog (reading a .lrcat
                  through a copy), import (its photos, marks and edits into a rawlab catalog;
                  photos already there are left alone), error
    src/          history (EditHistory), histogram, straighten (auto angle), naming
                  (export file name templates), xml (escaping and entities), sidecar/ (XMP
                  sidecars beside originals: marks, keywords and the recipe in rawlab's
                  namespace, sealed with a digest; only rawlab's own unchanged file is replaced)
  rawlab-gpu    wgpu device setup and the GPU develop pipeline (WGSL in src/shaders/)
    src/          engine (public facade), image (per-photo upload), guides (local-control
                  guide images), pipelines (shaders, develop pass, preview pacing),
                  readback (export, 8 or 16 bits: `fs_main16` packs 16-bit RGBA into an
                  rg32uint target), sample (eyedropper readback), uniforms (WGSL
                  layouts), device
  rawlab-ai     the optional AI add-on's runner (tract-onnx, pure Rust): models the user
                  installs in the library's `Models` folder, each with a `rawlab-model.json`;
                  runs one on a small render and returns a mask's coverage grid. No models ship
                  with the app, and nothing is downloaded
  rawlab-app    egui / eframe UI only
    src/          app/ (shell: window and jobs results; toolbar: toolbar and status bar;
                  develop: open photo, preview; view: zoom, Before/After; export: batch
                  export queue; library: grid; loupe: the loupe; collections: the Collections panel; compare: two photos side by side;
                  marks: ratings, flags, color labels, auto-advance; library_folder: open,
                  create, close a library, its lock; backup: scheduled and requested catalog
                  backups on a worker; sidecars: Save metadata to files (Cmd+S); lightroom_catalog: Import Lightroom
                  catalog on a worker; profiles: the library's DCP camera
                  profiles; card_import: the import window and copy; settings: Copy/Paste,
                  Sync, presets; history; masks; spots: the Spot Removal tool; crop;
                  white_balance; histogram; thumbnails; save: autosave; merge: Merge to HDR
                  and Panorama on a worker; tether: tethered capture through a watched folder;
                  ai_masks: + Subject and + Sky masks on a worker), jobs (background
                  work), state/ (testable logic: slider, autosave, backup, sidecar, editor, auto, history, view,
                  crop_edit, mask_edit, mask_refine, spot_edit, curve_edit, export_dialog, batch_export,
                  files, library, library_filter, library_sort, grid, collections, smart_rules, loupe, compare, settings_copy, shortcuts, keymap (keys
                  the user can change), shortcut_edit, panels (hidden panels, slider width),
                  white_balance, pending_saves, prefetch, preset_import, lightroom_catalog, keywords, thumb_cache, settings, gate,
                  card_import, merge, tether),
                  ui/ (panels and widgets)
```

- **Layers depend downward only:** app -> gpu -> core, and app -> ai -> core. `rawlab-core` has
  no GPU, UI or AI deps.
- **UI is thin.** No image math in `rawlab-app`. It edits the recipe and asks the pipeline to
  render. This keeps the UI toolkit replaceable (iced or Slint later) without touching the engine.
- **Decoding sits behind the `RawDecoder` trait.** Step 1 uses `rawler` (pure Rust, no system
  libraries on macOS). A LibRaw backend is added later for wider camera coverage; callers must not
  care which backend ran.
- **GPU pipeline shape:**
  1. Once per photo: upload the raw sensor data, normalize (black/white levels) and demosaic on
     the GPU into a linear camera-RGB `rgba16float` base texture (half-float) with a mip chain.
     White balance and the color matrix are applied per change, so the white balance sliders
     stay cheap. The demosaic depends on the process version (`develop::Demosaic`): bilinear
     up to version 3, gradient-corrected (Malvar-He-Cutler) from version 4. The
     gradient-corrected one balances the mosaic with the as-shot gains and divides them back
     out, so the base stays camera RGB. A version change that switches the demosaic rebuilds
     the base image (`app/develop.rs` `reload_if_demosaic_changed`). A linear DNG (`SensorLayout::Rgb`,
     three samples per pixel, already interpolated) skips the demosaic: the same pass only
     normalizes it with per-channel black levels (shader mode 2, `normalize_rgb` in `develop/demosaic.rs`).
     A Fujifilm X-Trans mosaic (6x6 pattern) is interpolated to RGB on the CPU at decode
     (`decode/xtrans.rs`, the same for every process version; a better one later must be chosen
     per process version) and then follows the linear DNG path. Monochrome files are still
     refused.
  2. Per change: per-pixel adjustments (exposure, white balance, camera profile, contrast,
     tone, curves, HSL, color grading, masks) are fused into one shader; Color Grading runs
     last, in Oklab after the color mixer (`shaders/color_grade.wgsl`), then Effects
     (post-crop vignetting and grain, placed in cropped-picture coordinates, after the clamp;
     `shaders/effects.wgsl`). An export in a wide color space (Display P3, Adobe RGB) applies
     the output matrix before the clamp, so colors outside sRGB survive, and Effects then
     use that space's luminance; previews are always sRGB (`develop/output.rs`). The camera profile's
     lookup table runs before exposure and its base curve after the Tone sliders
     (`shaders/profile.wgsl`, table in a storage buffer). A DCP profile can add a look table
     after exposure and replace the camera matrix with its forward matrix; its two
     calibrations blend by white balance. DCP files live in the library's `Profiles` folder
     and reach the pipeline attached to the decoded `RawFrame` (`camera_profiles`), so
     `DevelopParams::resolve` does no file IO; a missing DCP renders as Standard. A recipe
     saved before profiles existed reads as `Profile::CameraMatrix`, so its look does not
     change. Spot removal runs first, on the camera-RGB sample: a pixel inside a spot reads
     the base at the source instead, and Heal scales it by the ratio of ring samples around
     the spot and the source (two mip levels up), so brightness and color match its
     surroundings. Spots ride in the brush-dab storage buffer after the dabs
     (`mask_info.z`/`.w`). Sharpening and noise reduction also
     run in that pass, sampling neighbours of the base texture (a cached full-size
     intermediate would cost about 190 MB at 24 MP). Spatial steps read small guide images built
     once per photo on first use (`local.rs`, `guides.rs`): Gaussian-blurred log luminance for
     Texture, Clarity and Dehaze, an edge-aware (bilateral) one, the tone guide, for
     Highlights and Shadows from process version 5, and blurred chroma, the chroma guide, for
     two-scale color noise reduction from process version 6
     (`DevelopParams::needs_guides`). Those move each pixel by the gain the old
     bells give its local brightness, so detail is kept and strong edges get no halo; versions
     1 to 4 keep the global bells in the tone function.
  3. Preview renders at window size. Full resolution only for 1:1 zoom (visible tiles) and export.
- **Same math for preview and export.** Export runs the same shaders at full resolution and reads
  back; there is no second implementation that could drift. The CPU reference pipeline in
  `rawlab-core` exists for tests and as a fallback, and must match the GPU output within
  tolerance.
- **Working color space:** linear, wide gamut (Rec.2020 primaries, D65). Output transforms happen
  only at display and export.
- **Catalog:** SQLite via `rusqlite` (bundled), one file `rawlab-catalog.db` in WAL mode, inside
  a library folder the user chooses (any drive; `catalog/library.rs`). Photos are referenced by
  the canonical path of their original, stored relative to the library folder when inside it
  (`catalog/paths.rs`), so a library works wherever its drive is mounted. A `.rawlab-lock` file
  keeps a second computer out (`catalog/lock.rs`). Per-computer settings (last and recent
  libraries) live in the OS settings folder (`state/settings.rs`), never in the app bundle or
  the library. Recipes are stored as versioned JSON (`NULL` = not edited) and thumbnails as
  small JPEGs. Schema changes are new entries in `catalog/schema.rs` `MIGRATIONS`, never edits
  to shipped ones. A catalog or recipe from a newer build is refused, never overwritten. Each thread opens its own `Catalog`.

## Code conventions

- Rust stable, edition 2024. `cargo fmt` and `cargo clippy --workspace --all-targets -- -D warnings`
  must pass before a commit.
- Errors: `thiserror` in library crates, `anyhow` only in `rawlab-app` and tools.
- No `unsafe` outside FFI wrappers (the future LibRaw backend); every `unsafe` block gets a
  `// SAFETY:` comment.
- `wgpu` is pinned in the workspace to the major version `egui-wgpu` uses (30 for egui 0.38).
  Bump them together, or the app cannot share textures with the UI.
- Shaders are WGSL files in `crates/rawlab-gpu/src/shaders/`, loaded with `include_str!`.
- Slider ranges and defaults match Lightroom's where one exists (exposure -5..+5 EV, others
  -100..+100), so imported presets and catalog edits map one to one.
- Keep dependencies few. Ask before adding a large one.
- **Test with every change.** Whoever writes the code (a person, Claude or another agent)
  adds at least one unit test when implementing a feature or fixing a bug, in the same
  commit series and PR. For a bug fix, write the failing test first, then the fix. Run
  `cargo test --workspace` before committing. A change without a covering test is not done
  (see Testing below).

## Architecture rules and design patterns

Follow these in every change. A PR that breaks one says why in its description.

**Module structure**

- **One concern per module.** A file that mixes concerns, or grows past about 400 lines of
  non-test code, is split by concern into a folder module (`foo/mod.rs` + one file per concern).
  `mod.rs` holds only module docs, `mod` lines, `pub use` re-exports and tiny shared helpers.
- **Module docs.** Every module starts with a `//!` line saying what it owns.
- **Tests sit beside the code.** Small modules keep `#[cfg(test)] mod tests` inline; a folder
  module with many tests puts them in its own `tests.rs`.
- **Smallest visibility.** Default to private, then `pub(super)` / `pub(crate)`. A crate's
  public API is re-exported from `lib.rs`; `rawlab-gpu` exposes only `Engine`, `GpuImage`,
  `GpuError`, `required_limits` and `OUTPUT_FORMAT`. Widen it only when another crate needs it.
- **One source of truth.** Lists and constants used in two places (RAW extensions, slider
  limits, HSL bands) live once, in the lowest crate that needs them, and are imported.

**Patterns to use (and keep)**

- **Layered architecture:** app -> gpu -> core and app -> ai -> core, never upward. Core has no
  GPU, UI or AI types.
- **Strategy behind a trait** for swappable backends: `RawDecoder` (rawler now, LibRaw later).
  New backends implement the trait; callers never name a backend. What can be opened comes from
  `RawDecoder::extensions()`; the wider `RAW_EXTENSIONS` list is only the export guard.
- **Facade:** the app talks to the GPU only through `rawlab_gpu::Engine`. New GPU features
  are new `Engine` methods, not new public types. The app touches `engine.device` only where
  egui-wgpu requires it (registering textures).
- **Functional core, imperative shell:** decisions live in pure functions (`rawlab-app/src/state`,
  `rawlab-core`); `app.rs` and `ui/` only read input, call them and draw. If a UI change has
  logic worth testing, it goes into `state/` first.
- **Memento for undo:** every recipe change goes through `EditorState::apply`, which snapshots
  the whole recipe. Never mutate the recipe elsewhere.
- **Parameter object:** `DevelopParams::resolve` turns a recipe into ready-to-use numbers once
  per change; shaders and the CPU pipeline read only `DevelopParams`, never the recipe.
- **Versioned dispatch:** develop math branches on `EditRecipe::process()` (`ProcessVersion`
  enum, matched exhaustively), never on the raw number. A new version adds an enum variant and a
  new code path; the old path stays. `DevelopParams::resolve` branches on it, and
  `DevelopParams::process` carries it to the stage modules and (as `tone_b.w`) to the develop
  shader, which branch on it where the math differs (today: `develop/tone.rs`,
  `develop/highlights.rs`, `develop/local_tone.rs` and `develop/detail.rs`). The demosaic is chosen per photo upload instead
  (`Demosaic::for_process`, passed to `Engine::load`). An old recipe moves to the current
  version only when the user asks (`EditorState::update_process_version`).
- **Single mapping table:** a slider maps to its recipe field in one place
  (`slider_field!` in `state/slider/fields.rs`). Do not add parallel `match` blocks for get and set.
- **Test oracle:** the CPU pipeline is the specification. Every GPU stage has a CPU twin in
  `rawlab-core/src/develop/` and a GPU-vs-CPU test.
- **Message passing for background work:** spawn with `Jobs::spawn` and handle results in
  `poll_jobs`; no shared mutable state between the UI and workers beyond `Arc` of immutable data.
- **Uniform layouts are asserted:** a Rust struct that mirrors a WGSL struct gets a
  compile-time size assertion next to it.

**Adding an adjustment (checklist)**

1. Field in `EditRecipe` (+ `clamped`, + JSON default test).
2. Resolved value in `develop/params.rs`; math in the matching `develop/` stage module.
3. Same math in the WGSL shader; uniform struct, its size assertion and a GPU-vs-CPU test.
4. `Slider` variant, label, range, and one line in `slider_field!`.
5. Row in the right `ui/` panel.

## Testing

- **Every feature and bug fix ships with at least one unit test in the same PR.** A new
  adjustment, decoder path, export option or UI action is not done until a test covers it.
  Bug fixes add a test that fails without the fix. Code review (`.claude/agents/code-reviewer.md`)
  flags a missing test as a blocking finding. Only PRs with no behaviour change (docs,
  formatting, CI config, pure renames) are exempt.
- **Tests must run in parallel.** `cargo test` runs tests on many threads, and CI runs them with
  `cargo nextest` (one process per test). So tests never share mutable state: no fixed temp-file
  names (use a unique name per test), no global settings, no reliance on test order. Shared
  read-only setup goes behind a `OnceLock`, except a GPU device (see below).
- `cargo test --workspace` runs without a GPU and without RAW files: recipe, color math and the
  CPU reference pipeline are tested on synthetic images.
- GPU output is checked against the CPU reference pipeline on synthetic images (within 2/255).
- UI logic that is not drawing (state changes, slider-to-recipe mapping) lives in plain
  functions so it can be unit tested without a window.
- **UI tests** (`rawlab-app/src/ui/tests.rs`) drive the real panels headless with
  `egui_kittest`: find a widget by its label, click or drag it, check the recipe. A new panel
  row or dialog control gets one. Every input widget needs an accessible name (tie it to its
  label with `labelled_by`); the harness fails the test otherwise.
- **Whole-app tests** (`rawlab-app/src/app/tests.rs`) run the real `RawlabApp` headless on a
  GPU with a throwaway library (`RawlabApp::with_library`, never the user's): open a synthetic
  photo, move a slider, check the rendered preview, press shortcuts. Skipped without a GPU.
- CI launches the real app on macOS with `rawlab --smoke-test` (draws a few frames, quits).
- **Soak test** (`rawlab-app/src/app/soak_tests.rs`): the whole app edits photo after photo
  and fails if egui textures or GPU memory (`Engine::gpu_memory_bytes`, Vulkan and DX12 only)
  keep growing, or if undo history passes its limit. Short by default; CI runs 60 rounds on Linux, and
  `RAWLAB_SOAK_ROUNDS=300` runs a longer session locally.
- RAW sample files are **not committed** (too large). Put them in `test-images/` (git-ignored).
  Tests that need them are `#[ignore]` and run with `cargo test -- --ignored`.
- GPU tests run where an adapter exists and are skipped otherwise.
- **No GPU device in a static that lives until exit.** A test gets the shared device from
  `gpu()` in `rawlab-gpu/src/tests/mod.rs` (shared while tests overlap, dropped when the last
  one ends) or owns an `Engine` of its own. Never put a device, `Engine` or pipeline in a
  `OnceLock`/`static`: Mesa's software driver (lavapipe, used in Linux CI) compiles shaders on
  its own threads, and a process that exits while one is compiling crashes (SIGSEGV) after
  the tests passed. For the same reason a whole-app test waits for the app's background jobs
  before it ends (`AppHarness` in `app/tests.rs`, `Jobs::wait_idle`), since a job may still
  hold the GPU.
- **Test GPU instances skip Vulkan debug names** (`InstanceFlags::DEBUG` removed in
  `gpu_renderer()`, `app/tests.rs`, and in `instance_descriptor()`, `rawlab-gpu/src/device.rs`,
  for test builds). The Vulkan loader on Linux CI crashes in `vkSetDebugUtilsObjectNameEXT`
  while another test creates or destroys its instance, which plain `cargo test` does (one
  process, many tests). CI runs the rawlab-app and rawlab-gpu tests that way five times to
  catch it.

## Workflow

- Work happens in the four steps of the plan: (1) core prototype, (2) full Develop module,
  (3) Library and catalog, including Lightroom catalog import, (4) polish, speed and packaging.
- One branch and one pull request per coherent piece of a step. Branch names: `step1/<topic>`.
- Commit messages: short imperative subject, body explains why.
- Never push to `main` directly; open a PR.

## Running

```
cargo run --release -p rawlab-app            # open the app (binary: rawlab)
cargo run --release -p rawlab-app -- <file>  # open a RAW directly
```

## Packaging and releases (macOS)

- `tools/macos/bundle.sh` builds `target/macos/rawlab.app` and `rawlab-<version>-arm64.dmg`
  (ad-hoc signed; `--install` copies the app to /Applications). Bundle facts live in
  `packaging/macos/` (Info.plist template, 1024 px icon).
- `Casks/rawlab.rb` makes this repository a Homebrew tap. Its `version` must equal the
  workspace version; `crates/rawlab-app/tests/packaging.rs` checks it.
- `tools/release.sh X.Y.Z` bumps the version on a branch. Merging it to main runs
  `.github/workflows/release.yml`, which publishes the GitHub Release. Updates come only from
  `brew upgrade`; the app never checks for updates itself (offline rule).
- User data (catalogs, settings) never lives inside the .app, because every update replaces
  the whole bundle. Launched from Finder the working directory is `/`, so never resolve a
  relative path.
