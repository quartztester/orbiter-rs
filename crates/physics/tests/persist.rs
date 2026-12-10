// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T14 persistence acceptance test: build a 2-vessel sim, save to `.scn`,
//! parse with the `scn` crate, compare states through the bridge path.

use obcore::{BodyState, Mjd, Vec3};
use physics::{
    bridge, kepler, persist,
    vessel::{VesselConfig, VesselSim},
};
use planetary::sol;

const MU: f64 = 3.986004418e14;
const R: f64 = 6.37101e6;

#[test]
fn scn_roundtrip_orbit_and_landed() {
    let system = sol();
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd(57492.669);
    let earth = physics::Primary::from_body(system.lookup("Earth").unwrap());

    // vessel 1: Landed Earth 40 N, 5 W
    let landed = VesselSim::landed(
        VesselConfig::default(),
        earth,
        40.0f64.to_radians(),
        (-5.0f64).to_radians(),
        0.0,
        eph.rotation_angle("Earth", &mjd).unwrap(),
    );
    // vessel 2: Orbit Earth at 700 km, mildly inclined/elliptic so the
    // Kepler-element compare actually exercises every element
    let r = R + 700e3;
    let orb = VesselSim::orbital(
        VesselConfig::default(),
        earth,
        BodyState::new(Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, 7600.0, 120.0)),
    );

    let text = persist::to_scn_text(
        &[("Lander", "Earth", &landed), ("Orbita", "Earth", &orb)],
        mjd,
        Some("Orbita"),
    );

    // (c) the scn crate must parse what we emit
    let sc = scn::parse_str(&text).expect("generated scn must parse");
    assert_eq!(sc.vessels.len(), 2, "vessels:\n{text}");
    let states = bridge::initial_states(&sc, &system, &mjd);
    assert_eq!(states.len(), 2);

    // Orbit vessel: Kepler elements agree to 1e-9 relative
    let po = &states.iter().find(|(n, _)| n == "Orbita").unwrap().1;
    let rel = |x: f64, y: f64| (x - y).abs() <= 1e-9 * x.abs().max(1.0);
    let k1 = kepler::state_to_kepler(orb.state.pos, orb.state.vel, MU);
    let k2 = kepler::state_to_kepler(po.pos, po.vel, MU);
    for (a, b, name) in [
        (k1.a, k2.a, "a"),
        (k1.e, k2.e, "e"),
        (k1.i, k2.i, "i"),
        (k1.omega_asc, k2.omega_asc, "Omega"),
        (k1.arg_peri, k2.arg_peri, "omega"),
        (k1.mean_anom, k2.mean_anom, "M"),
    ] {
        assert!(rel(a, b), "{name}: {a} vs {b}");
    }
    // state vectors themselves are bit-exact through {:.17e}
    assert_eq!(po.pos, orb.state.pos);
    assert_eq!(po.vel, orb.state.vel);

    // Landed vessel: exact lat/lon from the legacy POS line
    let lv = sc.vessels.iter().find(|v| v.name == "Lander").unwrap();
    let pos_raw = lv
        .unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("pos"))
        .map(|(_, v)| v.clone())
        .expect("POS line");
    let mut it = pos_raw.split_whitespace();
    let lon: f64 = it.next().unwrap().parse().unwrap();
    let lat: f64 = it.next().unwrap().parse().unwrap();
    assert_eq!(lat, 40.0, "lat exact");
    assert_eq!(lon, -5.0, "lon exact");
    // bridge-placed landed state matches the sim's surface state (~ulp
    // geodesy differences only)
    let pl = &states.iter().find(|(n, _)| n == "Lander").unwrap().1;
    assert!(
        (pl.pos - landed.state.pos).norm() < 1e-3,
        "landed pos drift {} m",
        (pl.pos - landed.state.pos).norm()
    );

    // from_scn_text rebuilds VesselSims through the same bridge path
    let sims = persist::from_scn_text(&text, &system, VesselConfig::default()).unwrap();
    assert_eq!(sims.len(), 2);
    let osim = &sims.iter().find(|(n, _)| n == "Orbita").unwrap().1;
    assert_eq!(osim.state.pos, orb.state.pos);
    assert_eq!(osim.state.vel, orb.state.vel);
    let lsim = &sims.iter().find(|(n, _)| n == "Lander").unwrap().1;
    let (alat, alon, _, _) = lsim.anchor.expect("anchor restored");
    assert_eq!(alat, 40.0f64.to_radians(), "anchor lat exact");
    assert_eq!(alon, (-5.0f64).to_radians(), "anchor lon exact");
    assert_eq!(lsim.nav, physics::NavMode::Surface);

    // save→load→save fixed point: re-saving the rebuilt vessels gives the
    // identical file
    let text2 = persist::to_scn_text(
        &[("Lander", "Earth", lsim), ("Orbita", "Earth", osim)],
        mjd,
        Some("Orbita"),
    );
    assert_eq!(text, text2, "round-trip text not a fixed point");
}
