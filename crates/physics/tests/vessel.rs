// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T11 vessel flight-model acceptance tests (task list a–d).

use obcore::{BodyState, Mjd, Vec3};
use physics::{bridge, kepler, vessel};

const MU_EARTH: f64 = 3.986004418e14;
const R_EARTH: f64 = 6.37101e6;
const AU: f64 = 1.495978707e11;

fn earth_primary() -> vessel::Primary {
    vessel::Primary {
        mu: MU_EARTH,
        radius: R_EARTH,
        rot_period: 86164.10132,
    }
}

// --- (a) circular LEO 700 km + 60 s prograde burn -> a grows by ~2a²vΔv/μ ----

#[test]
fn prograde_burn_60s_raises_semi_major_axis() {
    let r0 = R_EARTH + 700e3;
    let v0 = (MU_EARTH / r0).sqrt();
    let start = BodyState::new(Vec3::new(r0, 0.0, 0.0), Vec3::new(0.0, v0, 0.0));

    // thrust/mass tuned so the 60 s burn spends ~50 m/s of Δv
    let cfg = vessel::VesselConfig {
        mass: 10_000.0,
        fuel_mass: 1_000.0,
        thrust_n: 8_330.0,
        isp_s: 300.0,
        ..Default::default()
    };
    let mut sim = vessel::VesselSim::orbital(cfg, earth_primary(), start);
    sim.set_burn(0.0, 60.0, vessel::BurnDir::Prograde);
    for _ in 0..60 {
        sim.step(1.0); // burn (dt = 1 s)
    }
    for _ in 0..300 {
        sim.step(1.0); // coast 300 s, a must stay put afterwards
    }

    let dv = sim.delta_v_used();
    assert!((dv - 50.0).abs() < 2.5, "burn Δv {dv:.3} m/s, want ~50");

    // Kepler a re-derived from the post-burn state (state <-> elements path)
    let s = sim.state;
    let a_kep = kepler::state_to_kepler(s.pos, s.vel, MU_EARTH).a;
    // independent vis-viva a from the same state
    let a_vv = 1.0 / (2.0 / s.distance() - s.vel.length_sqr() / MU_EARTH);
    assert!(
        ((a_kep - a_vv) / a_vv).abs() < 1e-9,
        "a_kep {a_kep} vs a_vv {a_vv}"
    );

    // analytic first-order growth for a tangential burn on a circular orbit
    let a_exp = r0 + 2.0 * r0 * r0 * v0 * dv / MU_EARTH;
    assert!(a_kep > r0, "semi-major axis must increase: {a_kep} vs {r0}");
    assert!(
        (a_kep - a_exp).abs() < 0.005 * a_exp,
        "a {a_kep} vs analytic {a_exp} (Δa {} vs expected {})",
        a_kep - r0,
        a_exp - r0
    );
    // prograde at periapsis-ish point: e stays small; finite (60 s) burns
    // yield e ≈ 1.9x the impulsive dv/v0 estimate (thrust direction follows
    // the curving velocity while the orbit already starts to rise)
    let e = kepler::state_to_kepler(s.pos, s.vel, MU_EARTH).e;
    assert!(e < 0.02, "eccentricity {e}");
}

// --- (b) landed equatorial vessel: ~465 m/s inertial, constant radius --------

#[test]
fn landed_equatorial_vessel_rides_rotation() {
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd(57492.669);
    let s = bridge::landed_surface_state(&eph, "Earth", 0.0, 0.0, 0.0, &mjd).unwrap();

    // equatorial ground speed: 2π R / 86164.10132 ≈ 464.6 m/s (registry day
    // is 86164.10132 s; task quotes 86164.0905 -> 465.1 m/s)
    let speed = s.vel.norm();
    assert!(
        speed > 440.0 && speed < 490.0,
        "equatorial inertial speed {speed}"
    );
    // relative to the planet centre the speed is constant and radius too
    assert!((s.distance() - R_EARTH).abs() < 1e-6);

    // 6 h of simulated surface advection (kinematic): radius drift < 1e-3
    let mut sim = vessel::VesselSim::landed(
        vessel::VesselConfig::default(),
        earth_primary(),
        0.0,
        0.0,
        0.0,
        eph.rotation_angle("Earth", &mjd).unwrap(),
    );
    let r0 = sim.state.distance();
    let mut max_drift = 0.0f64;
    for _ in 0..360 {
        sim.step(60.0);
        max_drift = max_drift.max((sim.state.distance() - r0).abs());
        assert!(
            (sim.state.vel.norm() - speed).abs() < 1e-6,
            "ground speed drift"
        );
    }
    assert!(max_drift < 1e-3, "radius drift over 6 h: {max_drift} m");

    // bridge over the golden fixture: GL-01S Landed Earth at KSC lat 28.6 —
    // now a rotating surface state, not a static +X point
    let path = format!(
        "{}/../../tests/fixtures/solar_system.scn",
        env!("CARGO_MANIFEST_DIR")
    );
    let sc = scn::parse_file(&path).unwrap();
    let states = bridge::initial_states(&sc, &eph.system, &mjd);
    let (_, gl) = states.iter().find(|(n, _)| n == "GL-01S").unwrap();
    let v_ksc = std::f64::consts::TAU * R_EARTH * 28.5969240f64.to_radians().cos() / 86164.10132;
    assert!(
        (gl.vel.norm() - v_ksc).abs() < 1.0,
        "GL-01S ground speed {} vs {v_ksc}",
        gl.vel.norm()
    );
    // old shortcut put it at (R+ALT, 0, 0); lat 28.6 deg puts z = R sin(lat)
    assert!(
        gl.pos.z.abs() > 1e6,
        "still the static +X point: {:?}",
        gl.pos
    );
}

// --- (c) dropped vessel: comes to rest AT the radius, no sink, no bounce -----

#[test]
fn dropped_vessel_lands_and_rests_at_radius() {
    let start = BodyState::new(Vec3::new(R_EARTH + 100.0, 0.0, 0.0), Vec3::ZERO);
    let mut sim =
        vessel::VesselSim::orbital(vessel::VesselConfig::default(), earth_primary(), start);
    let dt = 0.5;
    let mut first_contact = None;
    let mut min_r = f64::MAX;
    let mut max_r_after_contact = 0.0f64;
    for i in 0..400 {
        sim.step(dt);
        let r = sim.state.distance();
        min_r = min_r.min(r);
        if first_contact.is_none() && r <= R_EARTH + 1e-6 {
            first_contact = Some(i as f64 * dt + dt);
        }
        if first_contact.is_some() {
            max_r_after_contact = max_r_after_contact.max(r);
        }
    }
    let t_land = first_contact.expect("never reached the ground within 200 s");
    assert!(t_land < 50.0, "touched down at {t_land}s");
    assert!(min_r >= R_EARTH - 1e-6, "sank below radius: {min_r}");
    assert!(
        max_r_after_contact <= R_EARTH + 1e-6,
        "bounced off the ground: peak {max_r_after_contact}"
    );
    let s = sim.state;
    assert!(
        (s.distance() - R_EARTH).abs() < 1e-3,
        "rest radius {}",
        s.distance()
    );
    assert!(s.vel.norm() < 1e-9, "still moving: {}", s.vel.norm());
}

// --- (d) bridge Earth heliocentric state matches Horizons range ---------------

#[test]
fn bridge_earth_heliocentric_matches_horizons() {
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd(57492.6667);
    let s = bridge::heliocentric_state(&eph, "Earth", &mjd).unwrap();
    // JPL Horizons Earth-Sun range r at MJD 57492.6667 (= 2016-04-14 16:00 UT):
    // 1.003185088558 AU (live query 2026-12-10, legend-verified 'r' column).
    // Crate (canonical epoch) gives 1.0032002 -> +1.5e-5 AU = 2.3e3 km.
    let r_au = s.pos.norm() / AU;
    assert!(
        (r_au - 1.0031851).abs() < 1e-4,
        "r = {r_au} AU vs 1.0031851 AU"
    );
    // sanity on the finite-difference velocity: Earth moves at ~30 km/s
    let v = s.vel.norm();
    assert!(v > 2.8e4 && v < 3.1e4, "Earth orbital speed {v} m/s");
    // velocity is finite-diff consistent: |v| ≈ 2πa/T for near-circular Earth
    let expect = 2.0 * std::f64::consts::PI * s.pos.norm() / (365.256 * 86400.0);
    assert!(
        (v / expect - 1.0).abs() < 0.03,
        "fd velocity vs circular estimate"
    );
}
