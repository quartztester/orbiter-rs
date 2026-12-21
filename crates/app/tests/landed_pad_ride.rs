// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! World-drift regression (dg_launch): a brake-pinned landed hull must
//! ride the pad as the Earth rotates, evaluated at the SAME live mjd the
//! scenery placement uses.
//!
//! The shipped bug: the app seeded landed vessels as free `Orbital` sims
//! (no brake), so the hull slid inertially along a great circle at its
//! seed ground speed while `ksc_scenery` co-rotated with
//! `ephem::rotation_angle(mjd)` — at KSC latitude the pad visibly slid out
//! from under the chase camera (~1 km within the 18 s of a 700-frame
//! capture). Pre-fix this test is red twice: `parking_brake` is false at
//! boot, and the braked-assertion anchor state and sim state diverge by
//! tens of km over the run.

use obcore::Mjd;

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .to_path_buf()
}

/// GPU legs skip like `dg_launch_flight` (no adapter -> early return).
fn headless_renderer() -> Option<renderer::Renderer> {
    match renderer::Renderer::headless(64, 64) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

#[test]
fn braked_landed_vessel_rides_the_pad_as_the_earth_rotates() {
    let Some(renderer) = headless_renderer() else {
        return;
    };
    let addons = orbitersdk_shim::registry::AddonRegistry::default();
    let mut scene = app::app::build_scene(
        &renderer,
        &repo_root().join("scenarios/dg_launch.scn"),
        None,
        &addons,
    )
    .expect("dg_launch boots");
    let (_, sim) = scene
        .sims
        .iter()
        .find(|(n, _)| n == "DG1")
        .expect("DG1 sim");
    assert!(
        sim.parking_brake,
        "a scn-landed hull must boot with the parking brake engaged \
         (the pad-ride fix); without it the hull free-slides inertially"
    );

    let v = scene
        .scenario
        .vessels
        .iter()
        .find(|x| x.name == "DG1")
        .unwrap();
    let (lat, lon, alt) = physics::bridge::landed_surface_params(v);
    let eph = ephem::Ephemeris::new();
    let mjd0 = scene.mjd;

    // Step 180 s of sim time (frame loop's pair: step_addon_sims then the
    // live-mjd advance) with the throttle closed.
    let mut nominal: Vec<(String, f64)> = scene
        .sims
        .iter()
        .map(|(n, s)| (n.clone(), s.config.thrust_n))
        .collect();
    let dt = 0.2;
    for _ in 0..900 {
        app::app::step_addon_sims(
            &mut scene.sims,
            &mut Vec::new(),
            &mut nominal,
            &addons,
            Some("DG1"),
            0.0,
            dt,
            scene.mjd.0,
        );
        scene.mjd = Mjd(scene.mjd.0 + dt / 86400.0);
    }
    let (_, sim) = scene
        .sims
        .iter()
        .find(|(n, _)| n == "DG1")
        .unwrap();

    // Invariant (the pad stays at a fixed lat/lon as the Earth rotates):
    // the sim state at mjd0+dt equals landed_surface_state of the SAME
    // lat/lon at mjd0+dt, and the KSC tower anchor placed at that live mjd
    // sits on that same state in the render frame.
    let want = physics::bridge::landed_surface_state(&eph, "Earth", lat, lon, alt, &scene.mjd)
        .expect("Earth state");
    let dev = (sim.state.pos - want.pos).norm();
    let drad = sim.state.pos.norm() - want.pos.norm();
    println!(
        "pad ride: {:.0} s of rotation, sim-vs-landed_surface_state dev = {dev:.3} m (radial {drad:.3} m)",
        (scene.mjd.0 - mjd0.0) * 86400.0
    );
    assert!(
        dev < 0.5,
        "braked hull drifted {dev:.1} m off the pad over 180 s"
    );
    // The pad really moved with the Earth (not both frozen): ~53 km of
    // rotation arc at KSC latitude in 180 s.
    let pos0 = physics::bridge::landed_surface_state(&eph, "Earth", lat, lon, alt, &mjd0)
        .unwrap()
        .pos;
    assert!(
        (sim.state.pos - pos0).norm() > 1.0e4,
        "the pad (and the hull on it) must ride the rotation, not freeze"
    );

    // Single-time-source check vs the scenery: the LC-39A tower anchor at
    // the live mjd and the hull ride the SAME point in the render frame.
    let placed = renderer::ksc_scenery(&scene.eph, &scene.mjd);
    let tower = placed
        .iter()
        .find(|p| p.key == "KSC_3")
        .expect("39A tower placed");
    let hull = renderer::vessel_ecliptic_pos(&scene.eph, &scene.mjd, "Earth", &sim.state.pos)
        .expect("hull in render frame");
    let gap = (tower.pos - hull).norm();
    assert!(
        gap < 0.5,
        "tower anchor {gap:.1} m off the hull — scenery and vessel are on \
         different time sources"
    );
}
