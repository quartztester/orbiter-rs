// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Eyeball check #2: lat/lon UV sphere wrapped with the fetched Mars equirect
//! map. (D3D9Sphere.msh ships WITHOUT uvs — upstream generates them in the
//! D3D9 client — so a UV sphere must be built in code for texture checks.)
use renderer::{
    load_rgba, save_png, uv_sphere, DrawItem, ModelTransform, Renderer, TextureSet, MESH_COLOR,
};

fn main() {
    let tex = load_rgba(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/textures/planetary/mars.jpg"
    ))
    .expect("load mars.jpg");
    let mut r = Renderer::headless(256, 256).expect("headless");
    println!("adapter: {}", r.adapter_name());
    let gpu_tex = r.upload_image(&tex);
    let set = TextureSet {
        textures: vec![gpu_tex],
        group_texture: vec![Some(0)],
        group_night: vec![None],
    };
    let gpu = r.upload_mesh(&uv_sphere(48, 96));
    let img = r.render_items(
        &[DrawItem {
            mesh: &gpu,
            transform: ModelTransform::IDENTITY,
            albedo: MESH_COLOR,
            textures: Some(&set),
            light_dir: [0.0; 3],
            lit: true,
            light_override: false,
            transparent: false,
            dome: false,
        }],
        [0.02, 0.02, 0.06, 1.0],
    );
    save_png(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/mars_check.png"),
        256,
        256,
        &img,
    )
    .expect("save");
    println!("wrote target/mars_check.png");
}
