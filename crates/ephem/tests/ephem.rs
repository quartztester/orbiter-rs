// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Acceptance tests for the ephem crate (T10).

use ephem::Ephemeris;
use obcore::{KeplerElements, Mat3, Mjd, Vec3};

const AU: f64 = 149_597_870_700.0;
const TAU: f64 = std::f64::consts::TAU;

/// MJD 57492.669 = 2016-04-14 ~16:03 UT (the Horizons epoch used below).
const MJD_2016_04_14: f64 = 57492.669;

fn clamp_acos(x: f64) -> f64 {
    x.clamp(-1.0, 1.0).acos()
}

// ---- (a) Earth heliocentric distance sanity --------------------------------

#[test]
fn earth_distance_matches_registry_au_and_inline_kepler() {
    let eph = Ephemeris::new();
    let r = eph
        .heliocentric("Earth", &Mjd(MJD_2016_04_14))
        .unwrap()
        .norm();

    // Registry-derived length unit: semimajor axis of a circular orbit with
    // a sidereal-year period around the registry Sun mu (Kepler III).
    let mu_sun = eph.body("Sun").unwrap().mu; // planetary/src/sol.rs:73
    let year_s = 3.155_815e7; // sidereal year, same constant obcore kepler.rs uses
    let a_reg = (mu_sun * (year_s / TAU) * (year_s / TAU)).cbrt();
    let dev = (r - a_reg).abs() / a_reg;
    assert!(
        dev < 0.01,
        "Earth r={r:.6} m vs registry a={a_reg:.6} m, dev {dev:.2e}"
    );

    // Independent rough Keplerian: JPL/Duffett-Smith mean elements at J2000
    // with linear rates per Julian century (Earth-Moon barycentre),
    // https://ssd.jpl.nasa.gov/planets/approx_pos.html
    let t = (MJD_2016_04_14 - 51544.5) / 36525.0;
    let a_m = (1.000_002_61 + 0.000_005_62 * t) * AU;
    let e = 0.016_710_22 - 0.000_043_92 * t;
    let l = (100.464_571_66 + 35_999.372_449_8 * t)
        .to_radians()
        .rem_euclid(TAU);
    let varpi = (102.947_19 + 0.323_274 * t).to_radians();
    let m = (l - varpi).rem_euclid(TAU);
    let el = KeplerElements::new(a_m, e, 0.0, 0.0, varpi, m);
    let ea = el.eccentric_anomaly(m);
    let r_kep = el.a * (1.0 - el.e * ea.cos()); // focus distance
    let dev2 = (r - r_kep).abs() / r_kep;
    assert!(
        dev2 < 0.005,
        "VSOP r={r:.6} vs Kepler r={r_kep:.6}, dev {dev2:.2e}"
    );
}

// ---- (b) Saturn-Earth distance vs JPL Horizons ------------------------------

#[test]
fn saturn_earth_distance_vs_horizons() {
    // JPL Horizons (DE441), geocentre -> Saturn centre, 2016-Apr-14 16:00 UT:
    // apparent range delta = 9.36110718259494 AU. Queried live via
    // https://ssd.jpl.nasa.gov/api/horizons.api (EPHEM_TYPE=OBSERVER,
    // CENTER=500@399, COMMAND=699, QUANTITIES=1,2,19,20); cross-checked
    // against VECTORS CENTER=399 geometric RG = 1.400405097496787e9 km
    // = 9.36060 AU. NOTE: the task brief's "9.054 AU" is Saturn's 2016
    // *closest-approach* distance (opposition 2016-06-03), not this date;
    // Saturn's heliocentric r on this date is 10.0234 AU (Horizons "r").
    // The test asserts against the geocentre-Saturn value actually checked.
    const HORIZONS_AU: f64 = 9.361_107;
    let eph = Ephemeris::new();
    let mjd = Mjd(MJD_2016_04_14);
    let re = eph.heliocentric("Earth", &mjd).unwrap();
    let rs = eph.heliocentric("Saturn", &mjd).unwrap();
    let d_au = (rs - re).norm() / AU;
    let dev = (d_au - HORIZONS_AU).abs() / HORIZONS_AU;
    // Parent re-check 2026-12-10 vs live Horizons delta @04:00 = 9.367607 AU
    // (drift -5.4e-4 AU/h matches); measured deviation here ~1e-4. Tightened.
    assert!(
        dev < 1e-3,
        "Saturn-Earth {d_au:.5} AU vs Horizons {HORIZONS_AU}, dev {dev:.2e}"
    );
}

// ---- (c) Earth rotation advances 2pi per sidereal day -----------------------

#[test]
fn earth_rotation_sidereal_rate() {
    let eph = Ephemeris::new();
    let day = eph.body("Earth").unwrap().rot_period; // 86164.10132 s, Earth.cfg:27
    let a1 = eph.rotation_angle("Earth", &Mjd(57492.0)).unwrap();
    let a2 = eph
        .rotation_angle("Earth", &Mjd(57492.0 + day / 86400.0))
        .unwrap();
    let d = (a2 - a1 + std::f64::consts::PI).rem_euclid(TAU) - std::f64::consts::PI;
    assert!(
        d.abs() < 1e-4,
        "advance over one sidereal day: {d:.3e} rad off 2pi"
    );
    // angle stays wrapped into [0, 2pi)
    assert!((0.0..TAU).contains(&a1) && (0.0..TAU).contains(&a2));
}

// ---- (d) Kepler <-> state round trip at epoch -------------------------------

/// Classical elements -> inertial state at epoch (units consistent with mu).
fn elements_to_state(k: &KeplerElements, mu: f64) -> (Vec3, Vec3) {
    let ea = k.eccentric_anomaly(k.mean_anom);
    let b = k.a * (1.0 - k.e * k.e).sqrt();
    let n = k.mean_motion(mu);
    let rfac = 1.0 - k.e * ea.cos();
    let rp = Vec3::new(k.a * (ea.cos() - k.e), b * ea.sin(), 0.0);
    let vp = Vec3::new(-k.a * n * ea.sin() / rfac, b * n * ea.cos() / rfac, 0.0);
    // perifocal -> inertial: Rz(Omega) * Rx(i) * Rz(omega)
    let rot = Mat3::rotation_z(k.omega_asc)
        .mat_mul(Mat3::rotation_x(k.i))
        .mat_mul(Mat3::rotation_z(k.arg_peri));
    (rot * rp, rot * vp)
}

/// Inertial state -> classical elements at epoch (inverse of the above).
fn state_to_elements(pos: Vec3, vel: Vec3, mu: f64) -> KeplerElements {
    let r = pos.norm();
    let a = 1.0 / (2.0 / r - vel.length_sqr() / mu);
    let h = pos.cross(vel);
    let e_vec = (pos * (vel.length_sqr() - mu / r) - vel * pos.dot(vel)) * (1.0 / mu);
    let e = e_vec.norm();
    let i = clamp_acos(h.z / h.norm());
    let nvec = Vec3::Z.cross(h); // node vector
    let omega_asc = if nvec.norm() > 1e-12 {
        if nvec.y >= 0.0 {
            clamp_acos(nvec.x / nvec.norm())
        } else {
            TAU - clamp_acos(nvec.x / nvec.norm())
        }
    } else {
        0.0
    };
    let arg_peri = if e > 1e-12 && nvec.norm() > 1e-12 {
        let mut w = clamp_acos(nvec.dot(e_vec) / (nvec.norm() * e));
        if e_vec.z < 0.0 {
            w = TAU - w;
        }
        w
    } else {
        0.0
    };
    let nu = if e > 1e-12 {
        let mut nu = clamp_acos(e_vec.dot(pos) / (e * r));
        if pos.dot(vel) < 0.0 {
            nu = TAU - nu;
        }
        nu
    } else {
        0.0
    };
    let ea = ((1.0 - e * e).sqrt() * nu.sin()).atan2(e + nu.cos());
    let mean_anom = (ea - e * ea.sin()).rem_euclid(TAU);
    KeplerElements::new(a, e, i, omega_asc, arg_peri, mean_anom)
}

#[test]
fn kepler_state_roundtrip_at_epoch() {
    let mu = 3.986_004_418e14;
    let k0 = KeplerElements::new(1.0e7, 0.31, 0.42, 1.13, 2.24, 3.35);
    let (p, v) = elements_to_state(&k0, mu);
    let k1 = state_to_elements(p, v, mu);
    assert!(
        ((k1.a - k0.a) / k0.a).abs() < 1e-9,
        "a {} vs {}",
        k1.a,
        k0.a
    );
    assert!((k1.e - k0.e).abs() < 1e-9, "e {} vs {}", k1.e, k0.e);
    assert!((k1.i - k0.i).abs() < 1e-9, "i");
    assert!((k1.omega_asc - k0.omega_asc).abs() < 1e-9, "Omega");
    assert!((k1.arg_peri - k0.arg_peri).abs() < 1e-9, "omega");
    assert!((k1.mean_anom - k0.mean_anom).abs() < 1e-9, "M");
}
