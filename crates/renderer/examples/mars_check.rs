// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Eyeball check #2: lat/lon UV sphere wrapped with the fetched Mars equirect
//! map. (D3D9Sphere.msh ships WITHOUT uvs — upstream generates them in the
//! D3D9 client — so a UV sphere must be built in code for texture checks.)
use msh::{Mesh, MeshGroup, Vertex};
use obcore::Vec3;
use renderer::{load_rgba, save_png, DrawItem, MESH_COLOR, ModelTransform, Renderer, TextureSet};

fn uv_sphere(stacks: usize, slices: usize) -> Mesh {
    let mut vertices = Vec::new();
    for i in 0..=stacks {
        let phi = std::f64::consts::PI * (i as f64 / stacks as f64 - 0.5);
        for j in 0..=slices {
            let th = 2.0 * std::f64::consts::PI * j as f64 / slices as f64;
            let (sp, cp) = (phi.sin(), phi.cos());
            let (st, ct) = (th.sin(), th.cos());
            let p = Vec3::new(cp * ct, cp * st, sp);
            vertices.push(Vertex {
                pos: p,
                norm: p,
                uv: (j as f32 / slices as f32, i as f32 / stacks as f32),
            });
        }
    }
    let mut indices = Vec::new();
    let cols = slices + 1;
    for i in 0..stacks {
        for j in 0..slices {
            let a = (i * cols + j) as u16;
            indices.push([a, a + 1, a + cols as u16]);
            indices.push([a + 1, a + cols as u16 + 1, a + cols as u16]);
        }
    }
    Mesh {
        groups: vec![MeshGroup {
            vertices,
            indices,
            ..Default::default()
        }],
        ..Default::default()
    }
}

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
    };
    let gpu = r.upload_mesh(&uv_sphere(48, 96));
    let img = r.render_items(
        &[DrawItem {
            mesh: &gpu,
            transform: ModelTransform::IDENTITY,
            albedo: MESH_COLOR,
            textures: Some(&set),
        }],
        [0.02, 0.02, 0.06, 1.0],
    );
    save_png(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/mars_check.png"
        ),
        256,
        256,
        &img,
    )
    .expect("save");
    println!("wrote target/mars_check.png");
}
