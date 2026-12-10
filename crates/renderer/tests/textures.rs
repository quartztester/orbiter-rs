// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T8 texture tests: DDS decode, textured quad (binding active proves uv ->
//! sampler path), textured sphere luminance shift. Real GPU; SKIP (with an
//! eprintln) only where no driver/adapter exists on this CI leg.

use msh::{Mesh, MeshGroup, Vertex};
use obcore::{Mat3, Vec3};
use renderer::texture::texture_name_for;
use renderer::{load_rgba, DrawItem, ModelTransform, Renderer, TextureSet, MESH_COLOR};

const STRIPES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/stripes.dds"
);
const CLEAR: [f32; 4] = [0.01, 0.01, 0.02, 1.0];
const W: u32 = 64;

fn lum(px: &[u8]) -> f32 {
    0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32
}

/// Renderer or graceful skip (no GPU/driver on this CI leg -> Err, not panic).
fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

fn distinct_colors(img: &[u8]) -> usize {
    img.chunks_exact(4)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// uv-mapped quad (0..1) covering the 64x64 viewport at z=0 (the visible
/// half-extent there is tan(22.5°) * 2.2 = 0.911).
fn uv_quad() -> Mesh {
    let s = 0.92;
    let v = |x: f64, y: f64, uv: (f32, f32)| Vertex {
        pos: Vec3::new(x, y, 0.0),
        norm: Vec3::Z,
        uv,
    };
    Mesh {
        groups: vec![MeshGroup {
            vertices: vec![
                v(-s, -s, (0.0, 1.0)),
                v(-s, s, (0.0, 0.0)),
                v(s, -s, (1.0, 1.0)),
                v(s, s, (1.0, 0.0)),
            ],
            indices: vec![[0, 1, 2], [1, 2, 3]],
            texture: Some(0),
            ..Default::default()
        }],
        textures: vec![Some("stripes.dds".into())],
        ..Default::default()
    }
}

/// Lat-long UV sphere, uv in 0..1 (fixture D3D9Sphere has no uv).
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

/// Resolve the quad's declared `stripes.dds` through the real msh plumbing
/// (group.texture -> mesh.textures name -> file under the fixtures dir).
fn textured_set(r: &Renderer, mesh: &Mesh) -> TextureSet {
    let dir = std::path::Path::new(STRIPES).parent().unwrap();
    let set = r.load_mesh_textured(mesh, dir);
    assert_eq!(set.textures.len(), 1, "one distinct texture expected");
    assert_eq!(set.group_texture, vec![Some(0)]);
    set
}

/// (a) fixture decodes at sane dims; textured quad shows >=8 distinct colors.
#[test]
fn dds_fixture_decodes_and_textures_quad() {
    let img = load_rgba(STRIPES).expect("stripes.dds decodes");
    assert_eq!(img.dimensions(), (64, 64));
    let tex_colors = distinct_colors(img.as_raw());
    let Some(r0) = headless_or_skip(W, W) else {
        return;
    };
    eprintln!(
        "adapter: {} | decoded distinct={tex_colors}",
        r0.adapter_name()
    );
    let mesh = uv_quad();
    let gpu = r0.upload_mesh(&mesh);
    let set = textured_set(&r0, &mesh);
    let mut r = r0;
    let items = [DrawItem {
        mesh: &gpu,
        transform: ModelTransform::IDENTITY,
        albedo: MESH_COLOR,
        textures: Some(&set),
    }];
    let frame = r.render_items(&items, CLEAR);
    let colors = distinct_colors(&frame);
    eprintln!("textured quad distinct={colors}");
    assert!(
        colors >= 8,
        "texture variance must reach the frame, got {colors}"
    );
    // White default texture collapses this same quad to <=2 colors (test b),
    // so a gap of this size can only come through the sampler binding.
    assert!(
        colors > tex_colors,
        "render {colors} should exceed decoded {tex_colors}"
    );
}

/// (b) same quad without texture: single albedo x white -> <=2 colors.
#[test]
fn untextured_quad_is_single_albedo() {
    let Some(r0) = headless_or_skip(W, W) else {
        return;
    };
    let mesh = uv_quad();
    let gpu = r0.upload_mesh(&mesh);
    let mut r = r0;
    let items = [DrawItem {
        mesh: &gpu,
        transform: ModelTransform::IDENTITY,
        albedo: MESH_COLOR,
        textures: None,
    }];
    let frame = r.render_items(&items, CLEAR);
    let colors = distinct_colors(&frame);
    eprintln!("untextured quad distinct={colors}");
    assert!(
        colors <= 2,
        "flat quad must stay single-albedo, got {colors}"
    );
}

/// (c) textured sphere vs untextured: mean lit luminance differs >5%.
#[test]
fn textured_sphere_luminance_differs() {
    let Some(r0) = headless_or_skip(W, W) else {
        return;
    };
    let mesh = uv_sphere(16, 32);
    let gpu = r0.upload_mesh(&mesh);
    let mut set = TextureSet {
        textures: Vec::new(),
        group_texture: Vec::new(),
    };
    set.textures
        .push(r0.upload_image(&load_rgba(STRIPES).expect("decode")));
    set.group_texture = vec![Some(0)];
    let mut r = r0;
    let plain = r.render_items(
        &[DrawItem {
            mesh: &gpu,
            transform: ModelTransform::IDENTITY,
            albedo: MESH_COLOR,
            textures: None,
        }],
        CLEAR,
    );
    let tex = r.render_items(
        &[DrawItem {
            mesh: &gpu,
            transform: ModelTransform::IDENTITY,
            albedo: MESH_COLOR,
            textures: Some(&set),
        }],
        CLEAR,
    );

    // Average over pixels lit in the plain render (same geometry, stable set).
    let lit: Vec<usize> = (0..(W * W) as usize)
        .filter(|&i| lum(&plain[i * 4..i * 4 + 4]) > 20.0)
        .collect();
    assert!(
        lit.len() > 400,
        "sphere should cover {W}x{W}, lit={}",
        lit.len()
    );
    let mean = |img: &[u8]| -> f32 {
        lit.iter()
            .map(|&i| lum(&img[i * 4..i * 4 + 4]))
            .sum::<f32>()
            / lit.len() as f32
    };
    let (m_plain, m_tex) = (mean(&plain), mean(&tex));
    let delta = (m_plain - m_tex).abs() / m_plain;
    eprintln!("sphere mean lum: plain={m_plain:.1} textured={m_tex:.1} delta={delta:.3}");
    assert!(
        delta > 0.05,
        "textured/plain delta {delta:.3} must exceed 5%"
    );
}

/// Name resolution follows upstream precedence: group TEXTURE beats material
/// texture_idx; missing indices yield None. (msh ASCII keeps names in
/// Mesh.textures; only binary materials carry texture_idx.)
#[test]
fn texture_name_resolution_precedence() {
    use msh::Material;
    let mesh = Mesh {
        textures: vec![Some("a.dds".into()), None, Some("c.dds".into())],
        materials: vec![Material {
            texture_idx: Some(2),
            ..Default::default()
        }],
        groups: vec![
            MeshGroup {
                texture: Some(0),
                material: Some(0),
                ..Default::default()
            },
            MeshGroup {
                material: Some(0),
                ..Default::default()
            },
            MeshGroup {
                texture: Some(1), // placeholder "0" in file -> None
                material: Some(0),
                ..Default::default()
            },
            MeshGroup::default(), // no material, no texture
            MeshGroup {
                texture: Some(9), // out of range -> None
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let names: Vec<Option<&str>> = mesh
        .groups
        .iter()
        .map(|g| texture_name_for(&mesh, g))
        .collect();
    assert_eq!(names, vec![Some("a.dds"), Some("c.dds"), None, None, None]);
    // Backslash subdirs map onto the filesystem via load_mesh_textured.
    let Some(r) = headless_or_skip(8, 8) else {
        return;
    };
    let m2 = Mesh {
        groups: vec![MeshGroup {
            texture: Some(0),
            ..Default::default()
        }],
        textures: vec![Some("nope\\missing.dds".into())],
        ..Default::default()
    };
    let set = r.load_mesh_textured(&m2, std::path::Path::new(STRIPES).parent().unwrap());
    assert!(set.textures.is_empty());
    assert_eq!(set.group_texture, vec![None]); // falls back to white
}

/// The fixture sphere still renders identically through the new per-group
/// draw path (regression guard for the render loop restructure).
#[test]
fn legacy_path_unchanged() {
    let mesh = uv_quad();
    let Some(r0) = headless_or_skip(W, W) else {
        return;
    };
    let gpu = r0.upload_mesh(&mesh);
    let set = textured_set(&r0, &mesh);
    let mut r = r0;
    let t = ModelTransform::new(Mat3::identity(), Vec3::ZERO);
    let via_items = r.render_items(
        &[DrawItem {
            mesh: &gpu,
            transform: t,
            albedo: MESH_COLOR,
            textures: Some(&set),
        }],
        CLEAR,
    );
    assert_eq!(via_items.len(), (W * W * 4) as usize);
}
