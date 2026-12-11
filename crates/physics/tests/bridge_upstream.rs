// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T16: upstream legacy `STATUS Orbiting <body>` compat through the bridge.
//! Fixture: tests/fixtures/upstream_iss.scn (verbatim upstream ISS.scn, two
//! vessels). `Orbiting` must reach the Orbit path and pick up the real state
//! from the RPOS/RVEL keys, not the 300 km fallback.

use obcore::Mjd;
use physics::bridge;

fn scenario() -> scn::Scenario {
    let path = format!(
        "{}/../../tests/fixtures/upstream_iss.scn",
        env!("CARGO_MANIFEST_DIR")
    );
    scn::parse_file(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn orbiting_vessels_get_rpos_rvel_state() {
    let sc = scenario();
    let mjd = sc.environment.date.unwrap_or(Mjd(0.0));
    let states = bridge::initial_states(&sc, &planetary::sol(), &mjd);
    assert_eq!(states.len(), 2, "both Orbiting vessels need states");
    for name in ["ISS", "STS-101"] {
        let (_, st) = states.iter().find(|(n, _)| n == name).expect(name);
        let r = st.pos.norm();
        let v = st.vel.norm();
        // ISS fixture: |RPOS| = 6.7349e6 m, |RVEL| = 7.706 km/s (LEO).
        assert!(
            (6.5e6..=7.0e6).contains(&r),
            "{name}: |r| = {r:.3e} outside [6.5e6, 7.0e6]"
        );
        assert!(
            (7.0e3..=7.8e3).contains(&v),
            "{name}: |v| = {v:.1} outside [7.0, 7.8] km/s"
        );
    }
    // State came from RPOS, not the fallback circle (fallback sits exactly at
    // radius+300 km on +X with zero y/z).
    let (_, iss) = states.iter().find(|(n, _)| n == "ISS").unwrap();
    assert!(
        iss.pos.y.abs() > 1e3 && iss.pos.z.abs() > 1e5,
        "not RPOS: {iss:?}"
    );
}

#[test]
fn orbiting_without_state_falls_back_to_300km_circle() {
    let sc = scn::parse_str(concat!(
        "BEGIN_SHIPS\n",
        "V1:Mir\n",
        "  STATUS Orbiting Earth\n",
        "END\n",
        "END_SHIPS\n",
    ))
    .unwrap();
    let states = bridge::initial_states(&sc, &planetary::sol(), &Mjd(51982.0));
    assert_eq!(states.len(), 1);
    let (_, st) = &states[0];
    let r = st.pos.norm();
    let expect = planetary::sol().lookup("Earth").unwrap().radius + bridge::ORBITING_FALLBACK_ALT_M;
    assert!((r - expect).abs() < 1.0, "r = {r}, expected {expect}");
    let v_circ = (planetary::sol().lookup("Earth").unwrap().mu / r).sqrt();
    assert!((st.vel.norm() - v_circ).abs() / v_circ < 1e-12);
}

#[test]
fn primary_body_and_focus_follow_base_words() {
    let sc = scenario();
    let focus = bridge::focus_body(&sc);
    assert_eq!(focus.as_deref(), Some("Earth"));
    for v in &sc.vessels {
        assert_eq!(bridge::primary_body(v, focus.as_deref()), "Earth");
    }
    // Landed legacy form names its base the same way.
    let sc2 = scn::parse_str(concat!(
        "BEGIN_SHIPS\nL:DG-S\n  STATUS Landed Mars\nEND\nEND_SHIPS\n"
    ))
    .unwrap();
    assert_eq!(bridge::primary_body(&sc2.vessels[0], None), "Mars");
}
