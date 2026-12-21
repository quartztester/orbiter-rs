// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! LIVEQA-3 regression: F9 save/reload must keep vessel ATTITUDE.
//!
//! The shipped bug: the bridge read only Pos/Vel of a `BASE_STATE` block
//! and dropped the sibling `AROT`, and the landed restore rejected the
//! upstream-precision AROT triple through the `arot.x <= 4.0` extended-info
//! gate (a pad at heading 090 carries euler x = 90°), so every reload
//! resurrected hulls at identity attitude — the "rolled horizon, 432 m/s
//! slide" restore. Pre-fix this file is red in both tests (restored quat
//! `1 0 0 0`).

use obcore::{Mjd, Quat, Vec3};
use physics::vessel::{quat_conj, quat_mul};
use physics::{persist, NavMode, VesselConfig};

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .to_path_buf()
}

/// Quaternion angle distance, sign-invariant (q and -q are one rotation).
fn quat_angle(a: Quat, b: Quat) -> f64 {
    let d = quat_mul(quat_conj(a), b);
    2.0 * d.v.norm().atan2(d.s.abs())
}

fn dg_launch() -> scn::Scenario {
    scn::parse_file(&repo_root().join("scenarios/dg_launch.scn")).expect("dg_launch parses")
}

fn temp_scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "orbiter-app-save-att-{}-{}",
        tag,
        std::process::id()
    ));
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

/// The app's own seed path (bridge) must boot a `BASE_STATE` vessel at its
/// authored `AROT` — the `earth_flyover.scn` case of LIVEQA-3 (flew with its
/// nose at the celestial pole = identity instead of the authored 20/0/110).
#[test]
fn seed_respects_authored_arot_on_base_state_vessels() {
    let sc = scn::parse_file(&repo_root().join("scenarios/earth_flyover.scn"))
        .expect("earth_flyover parses");
    let eph = ephem::Ephemeris::new();
    let mjd = sc.environment.date.unwrap();
    let sims = app::app::seed_sims(&sc, &eph, &mjd);
    let want = Quat::from_euler_arot(Vec3::new(20.0f64.to_radians(), 0.0, 110.0f64.to_radians()));
    let err = sims
        .iter()
        .map(|(_, s)| quat_angle(want, s.att()))
        .fold(f64::INFINITY, f64::min);
    assert!(
        err < 1e-9,
        "no seeded sim boots at the authored AROT 20 0 110 (closest err {err:.3e})"
    );
}

/// Free-flight arm of the exact F9 cycle: set a non-identity attitude on
/// dg_launch's hull, save with the very function the F9 keybinding calls,
/// reload through `seed_sims` (what booting the saved file runs), and the
/// restored attitude must match the saved one to 1e-9 rad.
#[test]
fn freeflight_arot_survives_f9_save_and_seed() {
    let sc = dg_launch();
    let path = repo_root().join("scenarios/dg_launch.scn");
    let eph = ephem::Ephemeris::new();
    let mjd = sc.environment.date.unwrap();
    let mut sims = app::app::seed_sims(&sc, &eph, &mjd);
    let dg = &mut sims
        .iter_mut()
        .find(|(n, _)| n == "DG1")
        .expect("DG1 sim")
        .1;
    dg.state.quat = Some(Quat::from_euler_arot(Vec3::new(
        20.0f64.to_radians(),
        5.0f64.to_radians(),
        110.0f64.to_radians(),
    )));
    let saved = dg.att();

    let dir = temp_scratch("free");
    let file = app::app::save_scenario(&sc, &path, &sims, mjd, Some("DG1"), Some(&dir), &[])
        .expect("F9 save writes");
    let text = std::fs::read_to_string(&file).expect("save readable");
    assert!(
        text.contains("AROT"),
        "save must carry an AROT record:\n{text}"
    );

    let sc2 = scn::parse_str(&text).expect("save parses back");
    let mjd2 = sc2.environment.date.unwrap();
    let (_, restored) = app::app::seed_sims(&sc2, &eph, &mjd2)
        .into_iter()
        .find(|(n, _)| n == "DG1")
        .expect("DG1 reseeded");
    let err = quat_angle(saved, restored.att());
    assert!(
        err < 1e-9,
        "reload attitude err {err:.3e} rad (restored {:?}, saved {saved:?})",
        restored.att()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Landed arm: the seeded pad attitude (authored `HEADING 90`) must survive
/// `to_scn_text → from_scn_text` verbatim, the restored hull re-engages its
/// parking brake, and it rides the co-rotating pad like the
/// `landed_pad_ride` invariant (dev < 0.5 m over 180 s, pad arc > 10 km).
#[test]
fn landed_attitude_roundtrips_and_rides_the_pad() {
    let sc = dg_launch();
    let eph = ephem::Ephemeris::new();
    let mjd = sc.environment.date.unwrap();
    let sims = app::app::seed_sims(&sc, &eph, &mjd);
    let pad_att = sims
        .iter()
        .find(|(n, _)| n == "DG1")
        .expect("DG1 sim")
        .1
        .att();

    // The pose a landed hull holds at F9 time: Surface nav + anchor
    // (what `from_scn_text` gives it; `seed_sims` leaves sims Orbital).
    let v = sc.vessels.iter().find(|x| x.name == "DG1").unwrap();
    let (lat, lon, alt) = physics::bridge::landed_surface_params(v);
    let mut dg = sims.iter().find(|(n, _)| n == "DG1").unwrap().1.clone();
    dg.parking_brake = true; // `build_scene` boots scn-landed hulls braked (dg_launch world-drift fix)
    dg.nav = NavMode::Surface;
    dg.anchor = Some((
        lat.to_radians(),
        lon.to_radians(),
        alt,
        eph.rotation_angle("Earth", &mjd).unwrap_or(0.0),
    ));
    let text = persist::to_scn_text(&[("DG1", "Earth", &dg)], mjd, Some("DG1"));

    let mut sims2 = persist::from_scn_text(&text, &eph.system, VesselConfig::default())
        .expect("restore parses");
    let dg2 = &mut sims2
        .iter_mut()
        .find(|(n, _)| n == "DG1")
        .expect("DG1 restored")
        .1;
    let err = quat_angle(pad_att, dg2.att());
    assert!(
        err < 1e-9,
        "landed reload attitude err {err:.3e} rad (restored {:?}, pad {pad_att:?})",
        dg2.att()
    );
    assert!(dg2.parking_brake, "a restored landed hull must boot braked");

    // App seed path agrees (same `landed_quat`, no HEADING in our save).
    let sc2 = scn::parse_str(&text).expect("save parses back");
    let seeded = app::app::seed_sims(&sc2, &eph, &sc2.environment.date.unwrap());
    let seeded_att = seeded
        .iter()
        .find(|(n, _)| n == "DG1")
        .expect("DG1 seeded")
        .1
        .att();
    assert!(
        quat_angle(pad_att, seeded_att) < 1e-9,
        "seeded reload attitude diverges from the pad pose"
    );

    // Pad-ride idiom (landed_pad_ride): 180 s later the hull still sits on
    // the SAME lat/lon as the co-rotating pad.
    let dt = 0.2;
    for _ in 0..900 {
        dg2.step(dt);
    }
    let mjd1 = Mjd(mjd.0 + 900.0 * dt / 86400.0);
    let want = physics::bridge::landed_surface_state(&eph, "Earth", lat, lon, alt, &mjd1)
        .expect("Earth state");
    let dev = (dg2.state.pos - want.pos).norm();
    let pos0 = physics::bridge::landed_surface_state(&eph, "Earth", lat, lon, alt, &mjd)
        .unwrap()
        .pos;
    let arc = (dg2.state.pos - pos0).norm();
    assert!(
        dev < 0.5,
        "restored hull drifted {dev:.1} m off the pad over 180 s"
    );
    assert!(
        arc > 1.0e4,
        "pad must ride the rotation, not freeze (arc {arc:.0} m)"
    );
}
