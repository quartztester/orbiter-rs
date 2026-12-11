// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T37: `KeplerElements::to_state_vector` round-trip + bridge ELEMENTS
//! support. Inverse check uses `physics::kepler::state_to_kepler` (the same
//! state->elements math the app HUD uses, kept here in-repo so the test does
//! not import from `crates/app`).

use obcore::KeplerElements;

const MU_EARTH: f64 = 3.986004418e14;

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-300)
}

fn roundtrip(kep: KeplerElements, mu: f64, dt: f64) -> (f64, f64) {
    let st = kep.to_state_vector(mu, dt).expect("elliptic");
    let back = physics::kepler::state_to_kepler(st.pos, st.vel, mu);
    // a, e direct; angles wrap-safe via |sin(x-y)| (monotone angle metric).
    let ang_err = |x: f64, y: f64| ((x - y) / 2.0).sin().abs();
    // mean anomaly: state_to_kepler wraps to [0, 2pi); compare mod 2pi.
    let m_err = ang_err(back.mean_anom, kep.mean_anom + kep.mean_motion(mu) * dt);
    let worst = rel(back.a, kep.a)
        .max(rel(back.e, kep.e))
        .max(ang_err(back.i, kep.i))
        .max(ang_err(back.omega_asc, kep.omega_asc))
        .max(ang_err(back.arg_peri, kep.arg_peri))
        .max(m_err);
    // state-onward state: the recovered `mean_anom` is already at the state
    // time, so re-converting at dt = 0 must reproduce the original state.
    let st2 = back.to_state_vector(mu, 0.0).expect("elliptic round 2");
    let s_err =
        ((st2.pos - st.pos).norm() / st.pos.norm()).max((st2.vel - st.vel).norm() / st.vel.norm());
    (worst, s_err)
}

#[test]
fn roundtrip_iss_like() {
    // Real ISS line from `Demo__Earth.scn` (mean longitude 361.47656 deg,
    // longitude of periapsis 328.27205 deg -> M = l - lPeri), epoch = state
    // time (dt = 0).
    let kep = KeplerElements::new(
        6734918.9,
        0.00090,
        74.513f64.to_radians(),
        169.034f64.to_radians(),
        (328.27205f64 - 169.034).to_radians(),
        (361.47656f64 - 328.27205).to_radians(),
    );
    let (e_kep, e_state) = roundtrip(kep, MU_EARTH, 0.0);
    println!("ISS-like: elements rel-err = {e_kep:.3e}, state rel-err = {e_state:.3e}");
    assert!(e_kep < 1e-6, "elements round-trip: {e_kep:e}");
    assert!(e_state < 1e-6, "state round-trip: {e_state:e}");
}

#[test]
fn roundtrip_molniya_like() {
    // Molniya: a = 26600 km, e = 0.7, i = 63.4 deg; mid-orbit dt (a quarter
    // period) exercises the anomaly advance too.
    let kep = KeplerElements::new(
        2.66e7,
        0.7,
        63.4f64.to_radians(),
        45.0f64.to_radians(),
        25.0f64.to_radians(),
        120.0f64.to_radians(),
    );
    let dt = kep.period(MU_EARTH) / 4.0;
    for (tag, t) in [("epoch", 0.0), ("quarter-period", dt)] {
        let (e_kep, e_state) = roundtrip(kep, MU_EARTH, t);
        println!("Molniya {tag}: elements rel-err = {e_kep:.3e}, state rel-err = {e_state:.3e}");
        assert!(e_kep < 1e-6, "{tag} elements round-trip: {e_kep:e}");
        assert!(e_state < 1e-6, "{tag} state round-trip: {e_state:e}");
    }
}
