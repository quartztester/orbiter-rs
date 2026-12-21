// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Engine exhaust plumes (issue: rockets fire with no visual effect).
//! CPU gates: mount registry + class fallback, throttle cutoff (0 => zero
//! items, the golden-safety rule), length/scale ∝ throttle, parenting
//! through the body rotation, blend-pipeline flags. GPU-gated leg (skips
//! without an adapter, t48/golden_pixels idiom): render the same vessel
//! pose at throttle 1.0 vs 0.0 through `Renderer::render_items` and pin
//! that bright plume pixels appear around the engine axis at full
//! throttle and vanish completely at zero. Stubbing `plume_items` to an
//! empty vec fails BOTH legs (item-count assert and the pixel delta).

use obcore::{Mat3, Vec3};
use renderer::emitters::{
    engine_mounts_for_class, plume_items, plume_mesh, DEFAULT_ENGINE_MOUNT, PLUME_COLOR,
    PLUME_HALF_ANGLE, VESSEL_ENGINE_MOUNTS,
};
use renderer::{RenderView, Renderer};

fn view() -> RenderView {
    RenderView {
        eye: Vec3::new(1.0e11, 0.0, 0.0),
        target: Vec3::ZERO,
        up: Vec3::Z,
        scale: 1.0e-11,
        near: 0.01,
        far: 100.0,
        fov_y: 1.0,
        sky: false,
        min_dot_px: None,
    }
}

#[test]
fn mount_registry_and_class_fallback() {
    assert_eq!(engine_mounts_for_class("DG-S").len(), 1);
    assert_eq!(engine_mounts_for_class("shuttlea").len(), 3); // case-insensitive
                                                              // Unknown classes fall back to the single standard aft engine.
    let fb = engine_mounts_for_class("Wheel");
    assert_eq!(fb.len(), 1);
    assert_eq!(fb[0].provenance, DEFAULT_ENGINE_MOUNT.provenance);
    for m in VESSEL_ENGINE_MOUNTS {
        let o = m.offset;
        assert!(o.x.is_finite() && o.y.is_finite() && o.z.is_finite());
        assert!(m.length_m > 0.0, "{}", m.provenance);
        assert!(
            m.dir_body.dot(Vec3::Z) < 0.0,
            "{}: exhaust must point aft",
            m.provenance
        );
        assert!(!m.provenance.is_empty());
    }
}

#[test]
fn throttle_scales_plumes_and_zero_draws_nothing() {
    let r = match Renderer::headless(8, 8) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };
    let cone = r.upload_mesh(&plume_mesh());
    let view = view();
    let pos = Vec3::new(1.0e11, 0.0, 0.0);

    // Burn-off: zero / sub-eps / NaN throttle draw nothing (golden-safe).
    for t in [0.0, 0.005, f64::NAN] {
        assert!(
            plume_items(&cone, "DG-S", t, None, Mat3::IDENTITY, pos, &view).is_empty(),
            "throttle {t} must draw no plume"
        );
    }
    // One item per engine; every item rides the blend pipeline, emissive.
    let on = plume_items(&cone, "ShuttleA", 1.0, None, Mat3::IDENTITY, pos, &view);
    assert_eq!(on.len(), engine_mounts_for_class("ShuttleA").len());
    for it in &on {
        assert!(it.transparent, "plumes must ride the pinned blend pipeline");
        assert!(!it.lit, "plumes are emissive");
        assert_eq!(it.albedo[..3], PLUME_COLOR);
    }
    // Scale ∝ throttle: half throttle = half length, same apex.
    let half = plume_items(&cone, "DG-S", 0.5, None, Mat3::IDENTITY, pos, &view);
    let full = plume_items(&cone, "DG-S", 1.0, None, Mat3::IDENTITY, pos, &view);
    assert!((half[0].transform.scale - 0.5 * full[0].transform.scale).abs() < 1e-9);
    // Apex parents through the body rotation: world = (pos + rot·offset)·scale.
    let m = engine_mounts_for_class("DG-S")[0];
    let rot = Mat3::rotation_z(std::f64::consts::FRAC_PI_2);
    let want = (pos + rot * m.offset) * view.scale;
    let got = plume_items(&cone, "DG-S", 1.0, None, rot, pos, &view);
    assert!((got[0].transform.translation - want).norm() < 1e-3);
    // Live sim engine_dir overrides the authored direction: a +Z override
    // must flip the plume axis (cone +z maps to world +Z, not -Z).
    let up = plume_items(
        &cone,
        "DG-S",
        1.0,
        Some(Vec3::new(0.0, 0.0, 1.0)),
        Mat3::IDENTITY,
        pos,
        &view,
    );
    // Plume axis = transform column 2 = the rotated local +z (row-major m).
    assert!(
        up[0].transform.rotation.m[2][2] > 0.9,
        "engine_dir override must steer the plume"
    );
}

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
fn plume_pixels_appear_at_full_throttle_and_vanish_at_zero() {
    let Some(mut r) = headless_or_skip(64, 64) else {
        return;
    };
    let cone = r.upload_mesh(&plume_mesh());
    // DG-S at the origin, identity attitude, viewed broadside: the aft
    // plume (-Z from the registry nozzle, length_m at full throttle)
    // lands mid-frame. Distances derive from the registry length so the
    // gate is invariant to plume-rig tuning.
    let m0 = engine_mounts_for_class("DG-S")[0];
    let nozzle = m0.offset;
    let axis_mid = nozzle + Vec3::new(0.0, 0.0, -0.5 * m0.length_m);
    let eye_dist = 0.75 * m0.length_m;
    let view = RenderView {
        eye: axis_mid + Vec3::new(0.0, -eye_dist, 0.0),
        target: axis_mid,
        up: Vec3::Z,
        scale: 1.0,
        near: 0.1,
        far: (4.0 * m0.length_m) as f32,
        fov_y: 1.0,
        sky: false,
        min_dot_px: None,
    };
    let (w, h) = r.extent();
    let bright = |px: &[u8], cx: u32, cy: u32, rad: u32| -> usize {
        (0..w)
            .flat_map(|x| (0..h).map(move |y| (x, y)))
            .filter(|(x, y)| {
                (*x as i64 - cx as i64).pow(2) + (*y as i64 - cy as i64).pow(2)
                    <= (rad * rad) as i64
                    && (px[((y * w + x) as usize) * 4..]
                        .iter()
                        .max()
                        .copied()
                        .unwrap_or(0) as u32)
                        > 40
            })
            .count()
    };
    // The plume projects to the centre (target = axis_mid).
    let (cx, cy) = (w / 2, h / 2);

    let hot = r.render_items(
        &plume_items(&cone, "DG-S", 1.0, None, Mat3::IDENTITY, Vec3::ZERO, &view),
        [0.0; 4],
    );
    let off = r.render_items(
        &plume_items(&cone, "DG-S", 0.0, None, Mat3::IDENTITY, Vec3::ZERO, &view),
        [0.0; 4],
    );
    let n_on = bright(&hot, cx, cy, 24);
    let n_off = bright(&off, cx, cy, 24);
    println!(
        "plume px: throttle=1 -> {n_on}, throttle=0 -> {n_off} (half-angle {:.1} deg)",
        PLUME_HALF_ANGLE.to_degrees()
    );
    assert!(
        n_on > 30,
        "full-throttle plume must paint bright pixels near the engine (got {n_on})"
    );
    assert_eq!(n_off, 0, "burn-off frame must have zero plume pixels");
}
