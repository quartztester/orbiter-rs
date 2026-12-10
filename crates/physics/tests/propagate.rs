// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Propagator + clock + bridge tests (T5 acceptance list a-f).

use obcore::{Mjd, Vec3};
use physics::{bridge, clock, kepler, newton};
use planetary::sol;

const MU_EARTH: f64 = 3.986004418e14; // registry Earth GM
const R_EARTH: f64 = 6.37101e6; // registry Earth radius

fn earth_field() -> Vec<newton::GravitySource> {
    let sys = sol();
    let earth = sys.lookup("Earth").unwrap();
    vec![newton::GravitySource::from_body(earth, Vec3::ZERO)]
}

fn rel(a: f64, b: f64) -> f64 {
    ((a - b) / b).abs()
}

// --- (a) circular LEO under fixed-step RK4 -----------------------------------

#[test]
fn rk4_circular_400km_holds_orbit_and_returns() {
    let a = R_EARTH + 400e3;
    let v_circ = (MU_EARTH / a).sqrt();
    let start = obcore::BodyState::new(Vec3::new(a, 0.0, 0.0), Vec3::new(0.0, v_circ, 0.0));
    let sources = earth_field();

    let period = obcore::KeplerElements::new(a, 0.0, 0.0, 0.0, 0.0, 0.0).period(MU_EARTH);
    let dt = 100.0;
    let n = (period / dt).floor() as u64;

    let mut s = start;
    let mut max_r_dev = 0.0f64;
    for _ in 0..n {
        s = newton::step(s, dt, &sources);
        max_r_dev = max_r_dev.max(rel(s.distance(), a));
    }
    // |r| stays within 1e-4 rel of a (measured ~7e-6; a wrong mu by >0.01%
    // turns this into an ellipse deviating >=1e-2, so this catches bad mu).
    assert!(max_r_dev < 1e-4, "max |r| rel deviation {max_r_dev:e}");

    // Angle sanity: the shortfall T - n*dt leaves a known angular offset;
    // RK4 phase drift must stay well under it (measured ~1e-4 rad).
    let residual_s = period - n as f64 * dt;
    let expected_angle = residual_s * (2.0 * std::f64::consts::PI) / period;
    let cos = start.pos.dot(s.pos) / (start.distance() * s.distance());
    let angle = cos.clamp(-1.0, 1.0).acos();
    assert!(
        (angle - expected_angle).abs() < 0.02,
        "returned {angle:.6} rad, expected {expected_angle:.6} rad"
    );
}

// --- (b) Kepler propagation vs circular geometry ------------------------------

#[test]
fn kepler_quarter_period_matches_geometry() {
    let a = R_EARTH + 400e3;
    let kep = obcore::KeplerElements::new(a, 0.0, 0.0, 0.0, 0.0, 0.0);
    let period = kep.period(MU_EARTH);
    let s = kepler::propagate(kep, MU_EARTH, period / 4.0);
    // quarter turn from (a,0,0): exactly (0,a,0), speed = sqrt(mu/a)
    assert!(s.pos.x.abs() < 1e-9 * a);
    assert!((s.pos.y - a).abs() < 1e-9 * a);
    assert!(s.pos.z.abs() < 1e-9 * a);
    assert!(rel(s.speed(), (MU_EARTH / a).sqrt()) < 1e-12);
    assert!(rel(s.distance(), a) < 1e-12);
}

// --- (c) state <-> kepler element round-trip ----------------------------------

#[test]
fn state_kepler_roundtrip_elements() {
    let kep = obcore::KeplerElements::new(
        1.2e7,
        0.3,
        0.9,
        2.1,
        1.3,
        0.7,
    );
    let s = kepler::propagate(kep, MU_EARTH, 0.0);
    let back = kepler::state_to_kepler(s.pos, s.vel, MU_EARTH);
    assert!(rel(back.a, kep.a) < 1e-9, "a: {} vs {}", back.a, kep.a);
    assert!(rel(back.e, kep.e) < 1e-9, "e: {} vs {}", back.e, kep.e);
    assert!((back.i - kep.i).abs() < 1e-9);
    assert!((back.omega_asc - kep.omega_asc).abs() < 1e-9);
    assert!((back.arg_peri - kep.arg_peri).abs() < 1e-9);
    // re-propagating recovered elements reproduces the same state after T/4
    let period = kep.period(MU_EARTH);
    let s1 = kepler::propagate(kep, MU_EARTH, period / 4.0);
    let s2 = kepler::propagate(back, MU_EARTH, period / 4.0);
    assert!((s1.pos - s2.pos).norm() < 1e-3, "pos drift {} m", (s1.pos - s2.pos).norm());
    assert!((s1.vel - s2.vel).norm() < 1e-6);
}

// --- (d) elliptical orbit: vis-viva energy conserved under RK4 ----------------

#[test]
fn rk4_elliptical_energy_conserved() {
    let a = 1.2e7; // periapsis 8.4e6 m: above Earth's surface
    let e = 0.3;
    let kep = obcore::KeplerElements::new(a, e, 0.0, 0.0, 0.0, 0.0);
    let start = kepler::propagate(kep, MU_EARTH, 0.0);
    let e0 = start.specific_energy(MU_EARTH);
    // -mu/2a exact from vis-viva
    assert!(rel(e0, -MU_EARTH / (2.0 * a)) < 1e-9);

    let sources = earth_field();
    let end = newton::advance(start, kep.period(MU_EARTH), 10.0, &sources);
    let e1 = end.specific_energy(MU_EARTH);
    assert!(rel(e1, e0) < 1e-6, "energy drift {} (e0={e0})", rel(e1, e0));
}

// --- (e) SimTime seconds -> MJD ------------------------------------------------

#[test]
fn simtime_matches_obcore_mjd() {
    let mut t = clock::SimTime::new(Mjd(57451.0));
    let secs = 86399.7;
    t.advance(secs);
    // same arithmetic as `Mjd::add`, so bit-exact
    assert_eq!(t.mjd, Mjd(57451.0) + secs / clock::SECONDS_PER_DAY);
    // round trip through MJD loses ulp(57451 d) ~ 6e-7 s
    let elapsed = t.elapsed_since(clock::SimTime::new(Mjd(57451.0)));
    assert!((elapsed - secs).abs() < 1e-5, "elapsed {elapsed} vs {secs}");
    // full day lands exactly on MJD + 1
    let mut u = clock::SimTime::new(Mjd(57451.0));
    u.advance(clock::SECONDS_PER_DAY);
    assert_eq!(u.mjd, Mjd(57452.0));
    // wrap helpers
    assert_eq!(u.floor_day().mjd, Mjd(57452.0));
    assert_eq!(clock::SimTime::new(Mjd(57451.5)).seconds_of_day(), 43200.0);
    assert_eq!(clock::SimTime::new(Mjd(57451.0)).seconds_of_day(), 0.0);
}

// --- (f) scenario bridge over the golden fixture -------------------------------

#[test]
fn bridge_fixture_yields_finite_states() {
    let path = format!(
        "{}/../../tests/fixtures/solar_system.scn",
        env!("CARGO_MANIFEST_DIR")
    );
    let sc = scn::parse_file(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    // deliberate T11 change: initial_states now takes the scenario date —
    // landed vessels ride the rotating planet (surface frame, no longer a
    // static +X point). Assertions below still hold: radius >= R_earth.
    let states = bridge::initial_states(&sc, &sol(), &Mjd(57492.6690198077));
    assert!(!states.is_empty(), "no vessels produced from fixture");
    for (name, s) in &states {
        for v in [s.pos, s.vel] {
            assert!(
                v.x.is_finite() && v.y.is_finite() && v.z.is_finite(),
                "non-finite state for {name}"
            );
        }
    }
    // fixture's only vessel is `GL-01S` Landed Earth -> static point at >= R_earth
    let (name, s) = &states[0];
    assert_eq!(name, "GL-01S");
    assert!(s.distance() >= R_EARTH);
}

// --- extra: acceleration direction sanity --------------------------------------

#[test]
fn acceleration_points_at_source() {
    let sources = earth_field();
    let a = newton::acceleration(Vec3::new(1.0e7, 0.0, 0.0), &sources);
    assert!(a.x < 0.0 && a.y.abs() < 1e-15 && a.z.abs() < 1e-15);
    assert!(rel(a.x, -MU_EARTH / 1.0e14) < 1e-12);
}
