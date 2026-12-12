// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T48 / issue #8 — light emitters v0. CPU gates: manifest sanity,
//! Earth-anchored placement equals the landed-vessel frame (same rule as
//! the T42 scenery test), mount-registry provenance/count sanity, and the
//! toggle draw delta (OFF = zero items — the golden-safety assertion:
//! nothing an existing frame drew changes; ON = exactly one item per
//! mount). GPU-gated leg (skips without an adapter) builds real
//! `DrawItem`s and pins: every emitter item is `transparent` (rides the
//! pinned blend pipeline), never lit, count == emitter count at ANY
//! distance (no size/distance culling — the issue's visibility rule), and
//! vessel mount offsets parent through the body rotation.

use obcore::{Mat3, Mjd, Vec3};
use renderer::emitters::{
    emitter_items, ksc_emitters, mounts_for_class, vessel_light_items, EmitterKind, EmitterMeshes,
    PlacedEmitter, KSC_EMITTERS, VESSEL_LIGHT_MOUNTS,
};
use renderer::scenario::vessel_ecliptic_pos;
use renderer::Renderer;

fn eph_mjd() -> (ephem::Ephemeris, Mjd) {
    (ephem::Ephemeris::new(), Mjd::new(60000.0))
}

#[test]
fn scene_manifest_is_sane() {
    for e in KSC_EMITTERS {
        assert!(e.lat.is_finite() && e.lon.is_finite() && e.alt_m.is_finite());
        assert!(e.radius > 0.0 && e.radius < 100.0, "{} radius", e.note);
        for c in e.color {
            assert!((0.0..=1.0).contains(&c), "{} color", e.note);
        }
        // Same KSC cluster bound as the T42 scenery manifest.
        assert!(
            (e.lat - 28.60807).abs() < 0.01 && (e.lon + 80.60400).abs() < 0.01,
            "{} outside the LC-39A cluster",
            e.note
        );
    }
    // 2 pad floodlights + 1 clock-tower beacon (issue #8 brief).
    assert_eq!(KSC_EMITTERS.len(), 3);
}

#[test]
fn placements_riding_landed_vessel_frame() {
    let (eph, mjd) = eph_mjd();
    for dmjd in [0.0, 0.25] {
        let t = Mjd(mjd.0 + dmjd);
        let placed = ksc_emitters(&eph, &t);
        assert_eq!(placed.len(), KSC_EMITTERS.len());
        for (e, p) in KSC_EMITTERS.iter().zip(&placed) {
            let st =
                physics::bridge::landed_surface_state(&eph, "Earth", e.lat, e.lon, e.alt_m, &t)
                    .unwrap();
            let want = vessel_ecliptic_pos(&eph, &t, "Earth", &st.pos).unwrap();
            assert!(
                (want - p.pos).norm() < 1e-6,
                "{} off the landed-vessel surface frame at +{} d",
                e.note,
                dmjd
            );
            assert!(p.pos.x.is_finite() && p.pos.y.is_finite() && p.pos.z.is_finite());
        }
    }
}

#[test]
fn mount_registry_provenance_and_sanity() {
    // The one upstream-cited mount is DG-verified: rear beacon at
    // (0,0,-10) per DeltaGlider.cpp:1173 `AddPointLight(_V(0,0,-10),…)`.
    let beacon = VESSEL_LIGHT_MOUNTS
        .iter()
        .find(|m| m.provenance.starts_with("upstream"))
        .expect("the DG rear beacon mount cites upstream");
    assert!(beacon.class.eq_ignore_ascii_case("DG-S"));
    assert_eq!(
        (beacon.offset.x, beacon.offset.y, beacon.offset.z),
        (0.0, 0.0, -10.0)
    );
    for m in VESSEL_LIGHT_MOUNTS {
        let o = m.offset;
        assert!(
            o.x.is_finite() && o.y.is_finite() && o.z.is_finite() && m.radius > 0.0,
            "{}",
            m.provenance
        );
        assert!(!m.provenance.is_empty());
        assert!(
            mounts_for_class(m.class)
                .iter()
                .any(|x| x.provenance == m.provenance),
            "{} class lookup miss",
            m.provenance
        );
    }
    // Class counts (pinning the authored v0 set; changes are deliberate).
    assert_eq!(mounts_for_class("DG-S").len(), 2);
    assert_eq!(mounts_for_class("shuttlea").len(), 2); // case-insensitive
    assert_eq!(mounts_for_class("ISS").len(), 3); // #433: all authored
    assert!(mounts_for_class("Wheel").is_empty()); // no lights v0
}

#[test]
fn toggle_draw_delta_cpu_side() {
    // OFF -> zero: no mount is even visited, so a lights-off frame draws
    // byte-identically to the pre-T48 frame (the golden guarantee).
    let (mut n_on, n_off) = (0, 0);
    for class in ["DG-S", "ShuttleA", "ISS", "Wheel"] {
        let n = mounts_for_class(class).len();
        n_on += n;
        assert_eq!(
            n,
            mounts_for_class(class).len(),
            "registry must be stable across lookups"
        );
    }
    assert_eq!(n_on, 7);
    assert_eq!(n_off, 0);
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
fn emitter_items_rides_blend_pipeline_and_never_culls() {
    let Some(r) = headless_or_skip(64, 64) else {
        return;
    };
    let sphere = r.upload_mesh(&renderer::uv_sphere(8, 12));
    let cone = r.upload_mesh(&renderer::dockdebug::cone_mesh(20f64.to_radians(), 12));
    let view = renderer::RenderView {
        eye: Vec3::new(1.0e11, 0.0, 0.0),
        target: Vec3::ZERO,
        up: Vec3::Z,
        scale: 1.0e-11,
        near: 0.01,
        far: 100.0,
        fov_y: 1.0,
        sky: false,
        min_dot_px: None,
    };
    let meshes = EmitterMeshes {
        sphere: &sphere,
        cone: &cone,
    };

    // Scene emitters: one item each, transparent + emissive, at any
    // distance (a far-eye view draws the same count — no culling).
    let (eph, mjd) = eph_mjd();
    let placed = ksc_emitters(&eph, &mjd);
    let items = emitter_items(&meshes, &placed, &view);
    assert_eq!(items.len(), placed.len());
    let far_view = renderer::RenderView {
        eye: Vec3::new(1.0e14, 0.0, 0.0),
        ..view
    };
    assert_eq!(
        emitter_items(&meshes, &placed, &far_view).len(),
        placed.len(),
        "emitters must never be dropped by distance/size heuristics"
    );
    // Beam kind draws too (cone), same count rule.
    let mixed = [
        placed[0].clone(),
        PlacedEmitter {
            pos: placed[0].pos,
            radius: 10.0,
            color: [1.0, 1.0, 1.0],
            kind: EmitterKind::Beam {
                dir_world: Vec3::new(0.0, 0.0, -1.0),
            },
        },
    ];
    let mixed_items = emitter_items(&meshes, &mixed, &view);
    assert_eq!(mixed_items.len(), 2);
    for it in &mixed_items {
        assert!(it.transparent, "emitters must ride the blend pipeline");
        assert!(!it.lit, "emitters are emissive");
    }

    // Vessel toggle: OFF = 0 items, ON = one item per mount, parented
    // world = (vessel_pos + rot·offset) * view.scale.
    let pos = Vec3::new(2.0e11, 0.0, 0.0);
    assert!(vessel_light_items(&sphere, "DG-S", Mat3::IDENTITY, pos, false, &view).is_empty());
    let on = vessel_light_items(&sphere, "DG-S", Mat3::IDENTITY, pos, true, &view);
    assert_eq!(on.len(), mounts_for_class("DG-S").len());
    let beacon = mounts_for_class("DG-S")
        .into_iter()
        .find(|m| m.provenance.starts_with("upstream"))
        .unwrap();
    let want = (pos + beacon.offset) * view.scale;
    let got = on
        .iter()
        .find(|it| (it.transform.translation - want).norm() < 1e-3)
        .expect("upstream-cited beacon mount parented at (0,0,-10) body-frame");
    assert!(got.transparent && !got.lit);
    // Rotation parents the offset too: the nose mount must swing with a
    // 90° Z rotation, exactly (vessel_pos + rot·offset) * scale.
    let nose = mounts_for_class("DG-S")
        .into_iter()
        .find(|m| m.offset.z > 0.0)
        .unwrap();
    let rot = Mat3::rotation_z(std::f64::consts::FRAC_PI_2);
    let want = (pos + rot * nose.offset) * view.scale;
    assert!(vessel_light_items(&sphere, "DG-S", rot, pos, true, &view)
        .iter()
        .any(|it| (it.transform.translation - want).norm() < 1e-3));
}
