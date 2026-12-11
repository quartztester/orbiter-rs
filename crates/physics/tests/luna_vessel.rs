// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T17: Moon/Luna-based vessels through the bridge. Before T17 the renderer
//! scenario pass bailed on `base Moon has no ephemeris position`; the fix
//! lives in `ephem` (ELP2000-82), and this test pins the bridge side:
//! Luna-OB1-style vessels resolve, compose against the REAL lunar position,
//! and the API-level composition (`ephem`-Some, i.e. the exact condition
//! behind the old skip warning) never trips for Moon/Luna bases again. The
//! stderr absence is asserted end-to-end in `crates/cli/tests/cli.rs`.

use obcore::{Mat3, Mjd};
use physics::bridge;

const SCN_LUNA: &str = concat!(
    "BEGIN_VESSEL Luna-ALT\n",
    "  CLASSNAME ShuttleA\n",
    "  STATUS\n",
    "  {\n",
    "    BASE Luna\n",
    "    BASE_STATE\n",
    "    {\n",
    "      Pos 0 0 1838000\n",
    "      Vel 1683 0 0\n",
    "    }\n",
    "  }\n",
    "END_VESSEL\n",
);

fn fixture() -> scn::Scenario {
    let path = format!(
        "{}/../../tests/fixtures/upstream_solar_system.scn",
        env!("CARGO_MANIFEST_DIR")
    );
    scn::parse_file(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn base_state_vessel_on_luna_resolves_and_composes() {
    let sc = scn::parse_str(SCN_LUNA).expect("parses");
    let mjd = Mjd(57_492.666_666_666_664);
    let states = bridge::initial_states(&sc, &planetary::sol(), &mjd);
    let (name, st) = states
        .iter()
        .find(|(n, _)| n == "Luna-ALT")
        .expect("Luna-ALT must get a state");
    assert_eq!(name, "Luna-ALT");

    let eph = ephem::Ephemeris::new();
    let base = bridge::primary_body(&sc.vessels[0], None);
    assert_eq!(base, "Moon", "BASE Luna alias must resolve to Moon");
    let body = eph.body("Moon").unwrap();

    // Near-side radius 1738 km + 100 km altitude (fixture Pos z = 1838 km).
    let r = st.pos.norm();
    assert!(
        r > body.radius && r <= body.radius + 5.0e5,
        "|pos| = {r:.1} m outside [radius, radius+500 km]"
    );

    // API-level "no skip": the renderer composes vessel_ecliptic_pos =
    // heliocentric(base) + Rx(obliquity)·pos — the exact condition behind
    // the old warning is heliocentric("Moon") == Some. Compose and verify
    // the vessel sits within Luna radius + 500 km of the REAL Luna point.
    let helio_moon = eph
        .heliocentric("Moon", &mjd)
        .expect("T17: Moon ephemeris must exist (no skip)");
    assert_eq!(
        helio_moon,
        eph.heliocentric("Luna", &mjd).unwrap(),
        "Luna alias must give the identical vector"
    );
    let vessel = helio_moon + Mat3::rotation_x(body.obliquity) * st.pos;
    let sep = (vessel - helio_moon).norm();
    assert!(
        sep <= body.radius + 5.0e5,
        "vessel {sep:.1} m from Luna (> radius+500 km)"
    );
    // circular-ish speed sanity for the fixture state (v_circ(Luna, 1838 km)
    // = sqrt(4.904e12/1.838e6) = 1633 m/s; fixture ships 1683 m/s)
    let vcirc = (body.mu / r).sqrt();
    assert!(
        (st.vel.norm() - vcirc).abs() / vcirc < 0.05,
        "|vel| = {:.1} vs v_circ {vcirc:.1}",
        st.vel.norm()
    );
}

#[test]
fn fixture_luna_ob1_orbiting_moon_gets_moon_frame_state() {
    let sc = fixture();
    let mjd = sc.environment.date.unwrap_or(Mjd(51_545.0));
    let states = bridge::initial_states(&sc, &planetary::sol(), &mjd);
    let (_, st) = states
        .iter()
        .find(|(n, _)| n == "Luna-OB1")
        .expect("Luna-OB1 (STATUS Orbiting Moon) must get a state");
    let eph = ephem::Ephemeris::new();
    let body = eph.body("Moon").unwrap();
    // T37: the fixture's ELEMENTS line (a = 2237991.6 m, e = 1e-5) now
    // resolves instead of the old 300 km fallback circle — |r| must sit on
    // the ELEMENTS ellipse, clearly away from radius+300 km.
    let a = 2237991.6f64;
    let r = st.pos.norm();
    assert!(
        (r - a).abs() / a < 1e-4,
        "|pos| = {r:.1} not on ELEMENTS ellipse (a = {a})"
    );
    let fallback = body.radius + physics::bridge::ORBITING_FALLBACK_ALT_M;
    assert!(
        (r - fallback).abs() > 1.0e3,
        "|pos| = {r:.1} still the fallback circle {fallback:.1}"
    );
    // The composition the scenario renderer performs must succeed now.
    let helio_moon = eph
        .heliocentric("Moon", &mjd)
        .expect("no more skip warning path for Moon");
    let vessel = helio_moon + Mat3::rotation_x(body.obliquity) * st.pos;
    assert!(
        (vessel - helio_moon).norm() <= a + 5.0e5,
        "Luna-OB1 farther than a+500 km from Luna"
    );
}
