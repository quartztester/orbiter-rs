// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Independent eyeball check: render D3D9Sphere.msh lit, save 256² PNG.
use renderer::{save_png, ModelTransform, Renderer};

fn main() {
    let mesh = msh::parse_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/D3D9Sphere.msh"
    ))
    .expect("parse fixture");
    let mut r = Renderer::headless(256, 256).expect("headless renderer");
    println!("adapter: {}", r.adapter_name());
    let gpu = r.upload_mesh(&mesh);
    let img = r.render_scene(&[(&gpu, ModelTransform::IDENTITY)], [0.02, 0.02, 0.06, 1.0]);
    save_png(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/sphere_check.png"
        ),
        256,
        256,
        &img,
    )
    .expect("save png");
    println!("wrote target/sphere_check.png ({} bytes rgba)", img.len());
}
