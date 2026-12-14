// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #35 slice 2, headless (no window, no GPU): the click-offset
//! regression for Windows display scaling (painter uniform must be in
//! egui POINTS, matching egui-winit's physical->point pointer mapping),
//! and the theme/zoom gates (apply_theme bumps font scale; egui zoom
//! scales pixels_per_point WITHOUT changing layout math in points).

use app::app::{apply_theme, apply_zoom_delta, egui_screen_size_points};

/// The painter shader's axis mapping: `2.0 * a_pos / screen_size - 1.0`.
fn ndc(v: f32, span_points: f32) -> f32 {
    2.0 * v / span_points - 1.0
}

#[test]
fn screen_size_points_divides_by_pixels_per_point() {
    assert_eq!(egui_screen_size_points([1920, 1080], 1.5), [1280.0, 720.0]);
    assert_eq!(egui_screen_size_points([1280, 720], 1.0), [1280.0, 720.0]);
    // 125/150% Windows scalings stay exact through f32 division.
    assert!((egui_screen_size_points([1920, 1080], 1.25)[0] - 1536.0).abs() < 1e-4);
}

#[test]
fn cursor_and_widget_agree_at_every_scale() {
    let size_px = [1920u32, 1080];
    let widget = [412.5f32, 60.0]; // logical points (menu row click target)
    for &scale in &[1.0f32, 1.25, 1.5, 2.0] {
        let span = egui_screen_size_points(size_px, scale);
        // Where the shader DRAWS the widget, in physical px: invert the
        // NDC mapping around the points-size uniform (production path).
        let seen_px = (ndc(widget[0], span[0]) + 1.0) * 0.5 * size_px[0] as f32;
        assert!(
            (seen_px - widget[0] * scale).abs() < 1e-2,
            "scale {scale}: widget point {} must land at physical {}",
            widget[0],
            widget[0] * scale
        );
        // egui-winit 0.38 maps a cursor at that physical px back to
        // points by dividing by pixels_per_point (lib.rs:
        // `pos_in_pixels / pixels_per_point`).
        let cursor_pts = seen_px / scale;
        // Hit iff the cursor and the widget map to the same NDC:
        assert!(
            (ndc(cursor_pts, span[0]) - ndc(widget[0], span[0])).abs() < 1e-4,
            "scale {scale}: click target offset"
        );
        // The pre-fix uniform (physical px) offset the widget: assert the
        // fix actually changes the mapping at scaled DPI.
        if scale != 1.0 {
            assert_ne!(ndc(widget[0], size_px[0] as f32), ndc(widget[0], span[0]));
        }
    }
}

/// Render one label offscreen at `zoom` (on a 1.5 native scale) and
/// return (label height in POINTS, ctx pixels_per_point).
fn label_frame(zoom: f32, themed: bool) -> (f32, f32) {
    let ctx = egui::Context::default();
    if themed {
        apply_theme(&ctx);
    }
    ctx.set_zoom_factor(zoom);
    let mut raw = egui::RawInput::default();
    raw.viewports.insert(
        egui::ViewportId::ROOT,
        egui::ViewportInfo {
            native_pixels_per_point: Some(1.5),
            inner_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        },
    );
    let mut height = 0.0f32;
    let mut out = ctx.run_ui(raw, |ui| {
        height = ui.label("Orbiter").rect.height();
    });
    out.textures_delta.clear(); // headless: no painter, deltas intentionally unapplied
    (height, ctx.pixels_per_point())
}

#[test]
fn zoom_delta_applies_and_clamps_like_production() {
    // Event::Zoom is what egui-winit feeds for pinch, and ctrl+wheel
    // synthesises the same zoom_factor_delta via options.zoom_modifier;
    // production applies it in draw_frame through apply_zoom_delta.
    // egui realizes set_zoom_factor at the NEXT begin_pass (context.rs
    // new_zoom_factor), so each step runs one more empty pass.
    let ctx = egui::Context::default();
    let run = |ctx: &egui::Context, z: Option<f32>| {
        let mut raw = egui::RawInput::default();
        if let Some(z) = z {
            raw.events.push(egui::Event::Zoom(z));
        }
        let mut out = ctx.run_ui(raw, |_| {});
        out.textures_delta.clear();
    };
    run(&ctx, Some(1.2));
    apply_zoom_delta(&ctx);
    run(&ctx, None);
    assert!(
        (ctx.zoom_factor() - 1.2).abs() < 1e-5,
        "zoom_factor={}",
        ctx.zoom_factor()
    );
    run(&ctx, Some(100.0));
    apply_zoom_delta(&ctx);
    run(&ctx, None);
    assert_eq!(ctx.zoom_factor(), 4.0, "clamped to Config::ui_zoom max");
}

#[test]
fn theme_bumps_font_scale_zoom_does_not_move_layout() {
    let (plain, _) = label_frame(1.0, false);
    let (themed, ppm1) = label_frame(1.0, true);
    assert!(
        themed > plain,
        "theme must enlarge body text ({plain} -> {themed})"
    );
    // Same theme, double zoom: layout in POINTS is untouched...
    let (themed2, ppm2) = label_frame(2.0, true);
    assert_eq!(themed2, themed, "zoom must not change point-space layout");
    // ...while the physical font scale doubles (pixels_per_point does it).
    assert_eq!(ppm1, 1.5);
    assert_eq!(ppm2, 3.0);
    // Painter uniform consistency at the zoomed frame: 1.5 native * zoom 2
    // == ppm 3; the 1920px-wide scaled window is 640 points wide.
    assert_eq!(egui_screen_size_points([1920, 1080], ppm2)[0], 640.0);
    // Theme knobs live where apply_theme put them.
    let ctx = egui::Context::default();
    apply_theme(&ctx);
    let s = ctx.style_of(egui::Theme::Dark);
    assert_eq!(s.visuals.window_corner_radius, egui::CornerRadius::same(6));
    assert!(s.spacing.item_spacing.y > 3.0);
    assert_eq!(
        s.text_styles[&egui::TextStyle::Body].size,
        14.0,
        "body text bumped"
    );
    assert!(s.visuals.dark_mode, "theme stays dark");
}
