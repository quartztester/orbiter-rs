// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T62 end-to-end (CPU-level; GPU not required): fixture scenario →
//! bridge state → addon-spawned vessel whose clbkSetClassCaps caps build the
//! physics config → navmode PROGRADE → throttle command travels
//! host→addon (navmode) → addon→host (clbkPreStep SetThrusterLevel) →
//! VesselSim integrates with the addon's thrust. Coasting control run must
//! differ from the thrusting run.

use obcore::{BodyState, Mjd, Vec3};
use physics::{bridge, BurnDir, Primary, VesselSim};

mod shim_smoke_support {
    include!("support_prepared_addon.rs");
}

fn fixture_state() -> (scn::Scenario, Mjd, BodyState) {
    let path = format!(
        "{}/../../tests/fixtures/addon_demo.scn",
        env!("CARGO_MANIFEST_DIR")
    );
    let sc = scn::parse_file(&path).expect("fixture parses");
    let mjd = sc.environment.date.unwrap_or(Mjd(52000.0));
    let states = bridge::initial_states(&sc, &planetary::sol(), &mjd);
    let (_, st) = states
        .iter()
        .find(|(n, _)| n == "TestVessel-1")
        .expect("addon vessel placed");
    (sc, mjd, st.clone())
}

fn run(thrust_on: bool, secs: f64) -> (BodyState, Vec<String>) {
    let Some(_so) = shim_smoke_support::prepared_addon() else {
        panic!("capability gate: prepared_addon() returned None in caller");
    };
    // T63: production path — scan the /Addon directory (same call the cli
    // and app make at startup) and resolve the fixture's CLASSNAME through
    // the registry instead of test-only load_file wiring.
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(
        &shim_smoke_support::repo_root().join("Addon"),
    );
    let (sc, _mjd, st) = fixture_state();
    let class = sc.vessels[0]
        .class_name
        .as_deref()
        .expect("fixture CLASSNAME");
    assert_eq!(
        reg.class(class),
        Some("testaddon_vessel.so"),
        "fixture class must resolve through the AddonRegistry"
    );
    let v = reg.spawn(class, 52000.0).expect("spawn");
    let caps = reg.caps(&v);
    let cfg = orbitersdk_shim::physics_bridge::vessel_config(&caps).expect("usable caps");
    let log_setup = reg.take_log();

    let system = planetary::sol();
    let earth = system.lookup("Earth").expect("Earth in registry");
    let primary = Primary::from_body(earth);
    let mut sim = VesselSim::orbital(cfg, primary, st);
    // Open-ended burn window in the physics sense; the ADDON owns the
    // throttle level through clbkPreStep (navmode PROGRADE=2 or KILLROT=0).
    sim.burn = Some((0.0, f64::INFINITY, BurnDir::Prograde));

    let dt = 0.1;
    let steps = (secs / dt) as usize;
    let navmode = if thrust_on { 2 } else { 0 };
    for i in 0..steps {
        let t = sim.t;
        let level = reg.pre_step(&v, t, dt, navmode, 59000.0);
        sim.throttle = level; // addon command -> physics multiplier
        sim.step(dt);
        assert!(!sim.state.pos.x.is_nan(), "state exploded at step {i}");
    }
    (sim.state.clone(), log_setup)
}

#[test]
fn addon_vessel_integrates_under_addon_commanded_thrust() {
    let Some(_so) = shim_smoke_support::prepared_addon() else {
        eprintln!("SKIP: no C++ toolchain / addon .so");
        return;
    };
    let secs = 60.0;
    let (coast, _log) = run(false, secs);
    let (burn, log) = run(true, secs);

    // Caps-derived config sanity: 30 kN on 12.5 t ~ 2.4 m/s^2.
    assert!(log.iter().any(|l| l.contains("caps: empty_mass 12000.0")));

    let d = Vec3::new(
        burn.pos.x - coast.pos.x,
        burn.pos.y - coast.pos.y,
        burn.pos.z - coast.pos.z,
    );
    let separation = d.norm();
    eprintln!("E2E: addon vessel separation coast-vs-burn after 60 s = {separation:.1} m");
    // Closed-form check: dv ~ a*t with a = 30000/12500 = 2.4 m/s^2 less
    // gravity-geometry drift; after 60 s dv ~ 144 m/s, path gap O(4 km).
    assert!(
        separation > 1000.0,
        "thrusting run must separate from coasting: got {separation:.1} m"
    );
    let dv = Vec3::new(
        burn.vel.x - coast.vel.x,
        burn.vel.y - coast.vel.y,
        burn.vel.z - coast.vel.z,
    );
    let expected_dv = (30000.0 / 12500.0) * secs; // ~144 m/s upper bound
    assert!(
        dv.norm() > expected_dv * 0.5 && dv.norm() < expected_dv * 1.2,
        "dv {} m/s vs expected ~{expected_dv:.0} m/s",
        dv.norm()
    );
    // Position integrated (not frozen at the fixture RPOS 7e6 X): 60 s at
    // ~7.5 km/s carries the vessel hundreds of km along-track.
    assert!(
        (burn.pos.y - 0.0).abs() > 1.0e5 && burn.pos.norm() > 6.9e6,
        "orbit must move: {:?}",
        burn.pos
    );
}
