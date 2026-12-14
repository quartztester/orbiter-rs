// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #35 (Windows screenshot "random missing letters everywhere"):
//! the custom painter dropped every PARTIAL texture delta (`pos = Some`),
//! but egui 0.38 delivers font-atlas growth AND DPI/zoom re-rasterization
//! as partial patches of the SAME managed atlas texture (epaint
//! glyph_atlas.rs `take_delta` -> `ImageDelta::partial`). Uploading only
//! the whole-texture set draws glyph UVs against a stale atlas.
//!
//! Headless reproduction of the Windows boot sequence: frame 1 at
//! `native_pixels_per_point = 1.0` (winit reports 1.0 before the DPI
//! event), frame 2 at 1.35 (the arrival of the real scale factor). The
//! delta observed on frame 2 is exactly what the old painter threw away.

use app::app::{atlas_uploads, AtlasUpload};

fn run_frame(ctx: &egui::Context, native_ppm: f32, text: &str) -> egui::TexturesDelta {
    let mut raw = egui::RawInput::default();
    raw.viewports.insert(
        egui::ViewportId::ROOT,
        egui::ViewportInfo {
            native_pixels_per_point: Some(native_ppm),
            inner_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        },
    );
    let t = text.to_string();
    let mut out = ctx.run_ui(raw, move |ui| {
        if !t.is_empty() {
            ui.label(t.clone());
        }
    });
    // epaint 0.38 debug-asserts on dropping an unapplied delta; the caller
    // asserts on the ops and clears after (no GPU in these tests).
    std::mem::take(&mut out.textures_delta)
}

#[test]
fn boot_frame_uploads_whole_font_atlas() {
    let ctx = egui::Context::default();
    let mut delta = run_frame(&ctx, 1.0, "Launchpad Missions Settings filter Quit");
    let ops = atlas_uploads(&delta);
    assert!(
        ops.iter().any(|o| o.pos.is_none() && o.size[0] > 0),
        "boot must plan a whole-atlas upload, got {ops:?}"
    );
    delta.clear();
    // A repaint with no new glyphs must plan NOTHING (no per-frame churn).
    let again = run_frame(&ctx, 1.0, "Launchpad Missions Settings filter Quit");
    assert!(
        atlas_uploads(&again).is_empty(),
        "identical frame must not re-upload the atlas"
    );
}

#[test]
fn dpi_change_reuploads_atlas_not_just_whole_sets() {
    // The user's screenshot scenario: boot at ppm 1.0, Windows DPI event
    // arrives -> every glyph re-rasterizes at 1.35. egui may resize the
    // atlas (whole set) or patch it in place (partial set); the OLD painter
    // applied only whole sets, so a partial-only frame left the GPU atlas
    // stale -> random missing glyphs.
    let ctx = egui::Context::default();
    let mut boot = run_frame(&ctx, 1.0, "Launchpad Missions Settings filter Quit");
    boot.clear();
    let mut delta = run_frame(&ctx, 1.35, "Launchpad Missions Settings filter Quit");
    let ops = atlas_uploads(&delta);
    assert!(
        !ops.is_empty(),
        "DPI change must emit atlas re-raster deltas"
    );
    let old_applied = ops.iter().filter(|o| o.pos.is_none()).count();
    assert!(
        ops.len() > old_applied,
        "regression: {}/{} ops are partial patches the old whole-set-only \
         painter skipped -> stale atlas -> missing glyphs",
        ops.len() - old_applied,
        ops.len()
    );
    // Every planned op carries its true region so the painter can patch
    // in place instead of guessing.
    for o in ops.iter().filter(|o| o.pos.is_some()) {
        let AtlasUpload { pos, size, .. } = o;
        let pos = pos.unwrap();
        assert!(
            pos[0] + size[0] > 0 && size[1] > 0,
            "partial op must carry a valid region, got {o:?}"
        );
    }
    delta.clear();
}

#[test]
fn new_glyphs_after_boot_plan_uploads_too() {
    // Tab-switch style change: glyphs first painted in a LATER frame
    // arrive as atlas patches; skipping them blanks exactly those letters.
    let ctx = egui::Context::default();
    let mut boot = run_frame(&ctx, 1.0, "Launchpad");
    boot.clear();
    let mut delta = run_frame(&ctx, 1.0, "Zephyr Quixotic Voxel #42");
    let ops = atlas_uploads(&delta);
    assert!(
        !ops.is_empty(),
        "new glyphs after boot must plan atlas uploads (was: skipped)"
    );
    delta.clear();
}
