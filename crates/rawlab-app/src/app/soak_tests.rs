//! The long-session soak test: the real app edits photo after photo, and nothing it holds
//! (egui textures, GPU memory) may keep growing; then one photo is edited past the undo
//! limit, and its history must stop there.
//!
//! The default run is short enough for every `cargo test`. For a long session set
//! `RAWLAB_SOAK_ROUNDS`, e.g. `RAWLAB_SOAK_ROUNDS=300 cargo test -p rawlab-app soak`.

use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use rawlab_core::synthetic::{flat_frame, gradient_frame};

use super::tests::{AppHarness, TempCatalog, app, open_frame};

/// Photo sizes the rounds cycle through, so the preview and base textures are replaced
/// by ones of other sizes.
const SIZES: [(u32, u32); 3] = [(240, 160), (320, 200), (200, 300)];
/// Rounds in a default run: two cycles of the sizes.
const DEFAULT_ROUNDS: usize = 2 * SIZES.len();
/// GPU memory a round may leave behind: allocator bookkeeping, never a photo's textures
/// (the smallest base image here is 240 * 160 * 8 bytes, about 300 KB, plus its mips).
/// Every checkpoint is compared with the first, so a smaller leak per cycle adds up and is
/// caught by a long run (CI's 60 rounds); the short default run catches whole images.
const GPU_SLACK: u64 = 256 * 1024;
/// Slider moves per photo.
const MOVES: usize = 20;

/// Rounds to run: `RAWLAB_SOAK_ROUNDS`, rounded up to whole cycles of the sizes.
fn rounds() -> usize {
    let asked = std::env::var("RAWLAB_SOAK_ROUNDS").map_or(DEFAULT_ROUNDS, |v| {
        v.trim()
            .parse::<usize>()
            .unwrap_or_else(|_| panic!("RAWLAB_SOAK_ROUNDS must be a whole number, got {v:?}"))
    });
    asked.max(DEFAULT_ROUNDS).div_ceil(SIZES.len()) * SIZES.len()
}

/// What the app holds after a round.
#[derive(Debug, Clone, Copy)]
struct Held {
    textures: usize,
    gpu_bytes: Option<u64>,
    history: usize,
}

fn held(h: &mut AppHarness) -> Held {
    // Background jobs (histogram, guides) hold GPU memory while they run: let them finish,
    // handle their results, then let the GPU finish too.
    let idle = h.state().jobs.wait_idle(std::time::Duration::from_secs(60));
    assert!(idle, "background jobs still running after a minute");
    h.run();
    let app = h.state();
    app.engine.wait_idle();
    Held {
        textures: h.ctx.tex_manager().read().num_allocated(),
        gpu_bytes: app.engine.gpu_memory_bytes(),
        history: app.photo.as_ref().map_or(0, |p| p.state.history().steps().len()),
    }
}

/// One round: open a photo of the round's size, move Exposure back and forth, hide and show
/// the panels (the preview changes size), zoom in and out, and visit the Library.
fn round(h: &mut AppHarness, r: usize) {
    let (w, ht) = SIZES[r % SIZES.len()];
    let frame = if r.is_multiple_of(2) {
        gradient_frame(w, ht)
    } else {
        flat_frame(w, ht, [0.2, 0.18, 0.15])
    };
    open_frame(h, frame);
    for i in 0..MOVES {
        let ev = if i.is_multiple_of(2) {
            0.5 + i as f64 * 0.05
        } else {
            -0.3
        };
        h.get_by_role_and_label(Role::Slider, "Exposure")
            .set_value_accesskit(ev);
        h.run();
    }
    for _ in 0..2 {
        h.key_press(egui::Key::Tab);
        h.run();
    }
    for _ in 0..2 {
        h.state_mut().view.toggle_zoom(None);
        h.run();
    }
    h.key_press(egui::Key::G);
    h.run();
    h.key_press(egui::Key::D);
    h.run();
}

#[test]
fn a_long_session_holds_no_more_than_its_first_cycle() {
    let catalog = TempCatalog::new("soak");
    let Some(mut h) = app(&catalog) else { return };
    let rounds = rounds();
    let mut baseline = None;
    for r in 0..rounds {
        round(&mut h, r);
        // Compare at the same point of each cycle: after the last size, all sizes have been
        // seen once, so caches that fill once (guides, glyphs, pipelines) are full.
        if r % SIZES.len() != SIZES.len() - 1 {
            continue;
        }
        let now = held(&mut h);
        let Some(first) = baseline else {
            baseline = Some(now);
            continue;
        };
        assert!(
            now.textures <= first.textures,
            "round {r}: egui textures grew from {} to {}",
            first.textures,
            now.textures
        );
        if let (Some(a), Some(b)) = (first.gpu_bytes, now.gpu_bytes) {
            assert!(
                b <= a + GPU_SLACK,
                "round {r}: GPU memory grew from {a} to {b} bytes"
            );
        }
    }
    assert!(baseline.is_some(), "the soak ran at least one full cycle");
    // One photo edited past the undo limit keeps only the newest steps.
    let max = rawlab_core::history::MAX_HISTORY;
    for i in 0..max + 10 {
        h.get_by_role_and_label(Role::Slider, "Exposure")
            .set_value_accesskit(if i.is_multiple_of(2) { 0.7 } else { -0.7 });
        h.run();
    }
    assert_eq!(held(&mut h).history, max, "undo history stops at its limit");
}
