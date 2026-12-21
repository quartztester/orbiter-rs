// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! AUDIT_RENDERER_FIX F1/F2 churn gate: the per-frame GPU-object churn the
//! audit measured (~140 uniform buffers + ~140 bind groups + a 2 MB sky
//! texture per frame) must not come back. Frame 1 pays a ring buffer + one
//! bind group per distinct (day, night) texture pair; steady frames pay 0.
//! Pattern follows tests/sky.rs (one live device, skip on adapter absence).

use msh::{Mesh, MeshGroup, Vertex};
use obcore::{Mjd, Vec3};
use renderer::sky::{sky_gpu_creations, Atmosphere};
use renderer::{DrawItem, ModelTransform, Renderer, TextureSet, MESH_COLOR};

const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// `groups` single-triangle rows across the frame, alternating texture 0/1:
/// 24 groups but only 2 distinct texture pairs for the bind-group cache.
fn grid_mesh(groups: usize) -> Mesh {
    let row = |g: usize| {
        let y = g as f64 / groups as f64 - 0.5;
        let v = |x: f64, yy: f64| Vertex {
            pos: Vec3::new(x, yy, 0.0),
            norm: Vec3::Z,
            uv: (0.5, 0.5),
        };
        MeshGroup {
            vertices: vec![v(-0.9, y), v(0.0, y + 0.04), v(0.9, y)],
            indices: vec![[0, 1, 2]],
            texture: Some(g % 2),
            ..Default::default()
        }
    };
    Mesh {
        groups: (0..groups).map(row).collect(),
        ..Default::default()
    }
}

#[test]
fn per_frame_mesh_uniform_churn_is_amortised() {
    let Some(mut r) = Renderer::headless(64, 64).ok() else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    let mesh = r.upload_mesh(&grid_mesh(24));
    let textures = vec![
        r.upload_texture(&[255; 4], 1, 1),
        r.upload_texture(&[255, 0, 0, 255], 1, 1),
    ];
    let set = TextureSet {
        textures,
        group_texture: (0..24).map(|g| Some(g % 2)).collect(),
        group_night: vec![None; 24],
    };
    let item = DrawItem {
        mesh: &mesh,
        transform: ModelTransform::IDENTITY,
        albedo: MESH_COLOR,
        textures: Some(&set),
        light_dir: [0.0; 3],
        lit: true,
        light_override: false,
        transparent: false,
        dome: false,
    };
    let c0 = renderer::mesh_uniform_creations();
    for _ in 0..3 {
        r.render_items(std::slice::from_ref(&item), CLEAR);
    }
    let c1 = renderer::mesh_uniform_creations();
    let (db, dg) = (c1.0 - c0.0, c1.1 - c0.1);
    eprintln!("3 frames x 24 groups (2 tex pairs) -> ring buffers: +{db}, bind groups: +{dg}");
    // Old code: 3*24 = 72 create_buffer + 72 create_bind_group. New: one ring
    // (64 slots, may grow to 128 once over 72 allocations) + 2 cached pairs.
    assert!(db <= 2, "ring recreated {db} times across 3 frames");
    assert!(
        dg <= 2,
        "bind-group cache missed {dg} times (expect 2 first-use)"
    );

    // Dynamic offsets must actually carry per-DRAW uniforms: a second item
    // with a distinct albedo changes pixels (a stale shared slot could not).
    let px1 = r.render_items(std::slice::from_ref(&item), CLEAR);
    let item2 = DrawItem {
        albedo: [1.0, 0.0, 0.0, 1.0],
        ..item
    };
    let px2 = r.render_items(std::slice::from_ref(&item2), CLEAR);
    let lit = |px: &[u8]| {
        px.chunks_exact(4)
            .filter(|p| p[0].max(p[1]).max(p[2]) > 8)
            .count()
    };
    assert!(
        lit(&px1) > 100 && lit(&px2) > 100,
        "ring uniforms not applied"
    );
    assert_ne!(px1, px2, "per-group uniform content identical across draws");
    let c2 = renderer::mesh_uniform_creations();
    assert_eq!(
        (c2.0 - c1.0, c2.1 - c1.1),
        (0, 0),
        "steady frames must create 0 objects"
    );
}

#[test]
fn sky_dome_texture_is_created_once() {
    let Some(r) = Renderer::headless(64, 64).ok() else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    let eph = ephem::Ephemeris::new();
    let noon = Mjd(60000.724);
    let st = physics::bridge::landed_surface_state(&eph, "Earth", 28.608, -80.604, 1.0, &noon)
        .expect("pad surface state");
    let eye = renderer::vessel_ecliptic_pos(&eph, &noon, "Earth", &st.pos).unwrap();
    let ep = eph.heliocentric("Earth", &noon).unwrap();
    let up = (eye - ep).normalized();
    let view = renderer::RenderView {
        eye,
        target: eye + up * 100.0,
        up,
        scale: 1.0 / 200.0,
        near: 0.02,
        far: 600.0,
        fov_y: 45f64.to_radians() as f32,
        sky: true,
        min_dot_px: None,
    };
    let c0 = sky_gpu_creations();
    // Same view 5x = same quantised key: at most one create, no rewrites.
    for _ in 0..5 {
        let a = Atmosphere::new(&r, &eph, &noon, &view);
        assert!(a.is_some(), "noon pad view must draw the sky");
    }
    let c1 = sky_gpu_creations();
    let (dc, dw) = (c1.0 - c0.0, c1.1 - c0.1);
    eprintln!("5 same-key sky frames -> dome creates: +{dc}, in-place rewrites: +{dw}");
    // Old code: 5 create_texture + 5x2 MB uploads. New: 1 create, 0 rewrites.
    assert_eq!(dc, 1, "sky dome texture must be created once per renderer");
    assert_eq!(dw, 0, "same-key frames must not re-upload the dome");
    // A key change rewrites the SAME texture (no new create).
    let later = Mjd(60000.729);
    if Atmosphere::new(&r, &eph, &later, &view).is_some() {
        let c2 = sky_gpu_creations();
        assert_eq!(c2.0, c1.0, "key change must rewrite, not recreate");
        assert!(c2.1 > c1.1, "key change must upload the new pixels");
    }
}
