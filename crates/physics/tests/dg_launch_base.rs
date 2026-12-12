// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T56 (issue #14) acceptance: the stock `scenarios/dg_launch.scn` loads
//! its DG onto the named LC-39A anchor with a local-vertical + heading
//! surface attitude, zero penetration, and no sink/jitter under sim.
//!
//! Gear substitution (stated openly): the issue's literal assertion —
//! "gear under wheels-down contact height" — is unmeasurable here: the
//! vendored DG is a flat mesh with no landing-gear groups (the msh crate
//! only reserves a per-group visibility *seam* for future gear,
//! `msh::MeshGroup::visible`), so there is no gear geometry to measure a
//! contact height against. The equivalent, measurable claims are pinned
//! instead: the vessel rests exactly at the pad anchor (distance to
//! `bridge::LC39A_ANCHOR` state ≈ 0), its attitude equals the analytic
//! local-vertical + declared-`HEADING` frame, penetration depth is 0
//! (`|pos| == radius + ALT` to rounding), and it holds that state under
//! 60 s of stepping.

use obcore::{Mjd, Vec3};
use physics::{bridge, persist, vessel::VesselConfig};
use planetary::sol;

fn scn_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/dg_launch.scn")
}

fn dg_launch() -> scn::Scenario {
    scn::parse_file(&scn_path()).expect("dg_launch.scn parses")
}

fn eph() -> ephem::Ephemeris {
    ephem::Ephemeris {
        system: sol(),
        vsop87e: None,
        spk: None,
    }
}

fn earth_radius() -> f64 {
    sol().lookup("Earth").unwrap().radius
}

/// Parse + bridge placement: DG1 lands EXACTLY on the LC-39A anchor.
#[test]
fn dg_launch_spawns_exactly_on_lc39a_anchor() {
    let sc = dg_launch();
    let mjd = sc.environment.date.expect("scenario date");
    let states = bridge::initial_states(&sc, &sol(), &mjd);
    let (_, st) = states.iter().find(|(n, _)| n == "DG1").expect("DG1");
    // Its declared POS == the T42 anchor: dg_launch.scn:19 is
    // `POS -80.60400 28.60807`, equal to bridge::LC39A_ANCHOR by value.
    assert_eq!(
        bridge::LC39A_ANCHOR,
        (28.60807, -80.60400),
        "T42 anchor table value"
    );
    let anchor = bridge::landed_surface_state(
        &eph(),
        "Earth",
        bridge::LC39A_ANCHOR.0,
        bridge::LC39A_ANCHOR.1,
        0.0,
        &mjd,
    )
    .unwrap();
    let dist = (st.pos - anchor.pos).norm();
    assert!(dist < 1e-6, "distance to LC39A anchor = {dist:.3e} m");
    assert!(
        (st.vel - anchor.vel).norm() < 1e-6,
        "ground velocity matches"
    );
    // Zero penetration: ALT (dg_launch.scn:20 `ALT 0.0`) is height above
    // the terrain=0 sphere, not a radius offset — radial position must
    // equal radius + ALT exactly.
    let pen = earth_radius() + 0.0 - st.pos.norm();
    assert!(pen.abs() < 1e-6, "penetration depth = {pen:.3e} m");
}

/// Surface attitude: body +y = local vertical, nose at the file's declared
/// `HEADING 90.00` (dg_launch.scn:21), matching the analytic ENU frame.
#[test]
fn dg_launch_landed_quat_is_local_vertical_plus_heading() {
    let sc = dg_launch();
    let mjd = sc.environment.date.unwrap();
    let sims = persist::from_scn_text(
        &std::fs::read_to_string(scn_path()).unwrap(),
        &sol(),
        VesselConfig::default(),
    )
    .unwrap();
    let (_, s) = sims.iter().find(|(n, _)| n == "DG1").unwrap();
    // HEADING token parsed, value as written in the file.
    let v = sc.vessels.iter().find(|v| v.name == "DG1").unwrap();
    assert_eq!(bridge::landed_heading_deg(v), Some(90.0));
    let q = s.state.quat.expect("landed quat set at load");
    let m = q.to_mat3();
    let up = s.state.pos.normalized();
    let body_up = m * Vec3::Y;
    assert!(
        (body_up.dot(up) - 1.0).abs() < 1e-12,
        "body +y must be local vertical (wheels down)"
    );
    let east = Vec3::Z.cross(up).normalized();
    let north = up.cross(east);
    let nose = m * Vec3::Z;
    assert!(nose.dot(up).abs() < 1e-9, "nose level on the pad");
    // Heading 90 deg clockwise from north = due east.
    assert!(
        (nose.dot(east) - 1.0).abs() < 1e-9 && nose.dot(north).abs() < 1e-9,
        "nose must sit at compass heading 90 deg"
    );
    // Analytic-frame comparison: identical to bridge::landed_surface_rot
    // (local vertical + declared heading, ENU composition as T42 scenery).
    let expected =
        bridge::landed_surface_rot(&eph(), "Earth", 28.60807, -80.60400, 90.0, &mjd).unwrap();
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        assert!(
            ((m * axis) - (expected * axis)).norm() < 1e-12,
            "quat vs analytic ENU frame"
        );
    }
}

/// Named base point: `BASE <name>:<pad>` overrides POS (upstream
/// `Pad_EquPos`, Vesselstatus.cpp:180-184); an unknown name warns and
/// falls back to POS — never a silent zero-lat placement.
#[test]
fn named_base_overrides_pos_unknown_base_falls_back() {
    let text = "BEGIN_SHIPS\n\
        A:DG-S\n  STATUS Landed Earth\n  BASE KSC:1\n  POS 12.5 -40.0\n  ALT 0.0\nEND\n\
        B:DG-S\n  STATUS Landed Earth\n  BASE LC-39a:7\n  ALT 0.0\nEND\n\
        C:DG-S\n  STATUS Landed Earth\n  BASE Nowhere:2\n  POS -80.6 28.6\n  ALT 0.0\nEND\n\
        END_SHIPS\n";
    let sc = scn::parse_str(text).unwrap();
    let mjd = Mjd::new(60000.0);
    let states = bridge::initial_states(&sc, &sol(), &mjd);
    let get = |n: &str| states.iter().find(|(k, _)| k == n).unwrap().1.clone();
    let anchor = bridge::landed_surface_state(
        &eph(),
        "Earth",
        bridge::LC39A_ANCHOR.0,
        bridge::LC39A_ANCHOR.1,
        0.0,
        &mjd,
    )
    .unwrap();
    // KSC resolves to the LC-39A anchor despite the bogus POS.
    let a = get("A");
    assert!((a.pos - anchor.pos).norm() < 1e-6, "KSC:1 -> anchor");
    // Case/dash-insensitive spelling, port ignored (single anchor).
    let b = get("B");
    assert!((b.pos - anchor.pos).norm() < 1e-6, "LC-39a:7 -> anchor");
    // Unknown name: POS wins (warn goes to stderr), not (0, 0).
    let c = get("C");
    let pos_state = bridge::landed_surface_state(&eph(), "Earth", 28.6, -80.6, 0.0, &mjd).unwrap();
    assert!((c.pos - pos_state.pos).norm() < 1e-6, "unknown base -> POS");
    assert!((c.pos - anchor.pos).norm() > 100.0);
}

/// Ground clamp holds: 60 s of stepping keeps the vessel on the anchor
/// — no sink, no jitter (surface-frame position delta, penetration 0).
#[test]
fn dg_launch_rests_on_pad_under_sim() {
    let text = std::fs::read_to_string(scn_path()).unwrap();
    let sims = persist::from_scn_text(&text, &sol(), VesselConfig::default()).unwrap();
    let mut s = sims.into_iter().find(|(n, _)| n == "DG1").unwrap().1;
    let r = earth_radius();
    // Body-fixed expectation: the sim advects its own anchor
    // (`rot0 + ω·t`), so compare in that frame — MJD arithmetic in
    // `rotation_angle` quantises at ~1 µs at MJD 60000 (≈ 0.5 mm lateral)
    // and would otherwise masquerade as drift.
    let eph = eph();
    let mjd0 = scn::parse_str(&text).unwrap().environment.date.unwrap();
    let rot0 = eph.rotation_angle("Earth", &mjd0).unwrap();
    let omega = std::f64::consts::TAU / sol().lookup("Earth").unwrap().rot_period;
    let ecef0 = obcore::Mat3::rotation_z(-rot0) * s.state.pos;
    assert!((ecef0.norm() - r).abs() < 1e-6);
    let mut max_dev = 0.0_f64;
    let mut max_pen = 0.0_f64;
    for _ in 0..1200 {
        // 60 s at dt = 0.05
        s.step(0.05);
        let want = obcore::Mat3::rotation_z(rot0 + omega * s.t) * ecef0;
        max_dev = max_dev.max((s.state.pos - want).norm());
        max_pen = max_pen.max((r - s.state.pos.norm()).abs());
    }
    assert!(
        max_dev < 1e-6,
        "60 s rest drift off anchor = {max_dev:.3e} m"
    );
    assert!(max_pen < 1e-6, "max penetration = {max_pen:.3e} m");
}
