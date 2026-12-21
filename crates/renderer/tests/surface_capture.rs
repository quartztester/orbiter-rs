// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T20 capture-path unit test: `Renderer::surface_capture` (the method the
//! `orbiter-app --capture` binary calls) pixel-checked on the HEADLESS
//! renderer — the real swapchain path is exercised by the binary under
//! xvfb-run, never from a test (CI headless: no window calls in tests).
//! Graceful-skip like tests/render.rs (Err adapter -> eprintln, pass).

use renderer::{DrawItem, ModelTransform, Renderer};

const SPHERE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/D3D9Sphere.msh"
);
const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

#[test]
fn surface_capture_writes_png_with_the_scene() {
    let Some(mut r) = headless_or_skip(64, 64) else {
        return;
    };
    let mesh = msh::parse_file(SPHERE).expect("fixture parses");
    let gpu = r.upload_mesh(&mesh);
    let items = [DrawItem {
        mesh: &gpu,
        transform: ModelTransform::IDENTITY,
        albedo: [0.8, 0.8, 0.8, 1.0],
        textures: None,
        light_dir: renderer::LIGHT_DIR,
        lit: true,
        light_override: false,
        transparent: false,
        dome: false,
    }];
    let out = std::env::temp_dir().join(format!("t20_surface_capture_{}.png", std::process::id()));
    r.surface_capture(&items, CLEAR, &out).expect("capture ok");

    let bytes = std::fs::read(&out).expect("png written");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG magic");
    let img = image::load_from_memory(&bytes).expect("decodes").to_rgba8();
    assert_eq!(img.dimensions(), (64, 64));
    let bright = img
        .pixels()
        .filter(|p| {
            0.299 * u16::from(p[0]) as f32
                + 0.587 * u16::from(p[1]) as f32
                + 0.114 * u16::from(p[2]) as f32
                > 20.0
        })
        .count();
    eprintln!(
        "surface_capture 64x64: {} bytes, bright px {bright}",
        bytes.len()
    );
    assert!(bright > 100, "sphere must be visible in capture ({bright})");
    let _ = std::fs::remove_file(&out);
}
