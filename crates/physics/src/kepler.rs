// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Closed-form two-body (Keplerian) propagation.
//!
//! Orbiter keeps uninformed vessels in Kepler state and only integrates
//! Newtonian when gravity sources beyond the primary act (see `TimeStep`
//! in `Src/Orbiter/Orbiter.cpp`); [`propagate`] and [`state_to_kepler`] are
//! the two halves of that switch here.

use obcore::{BodyState, KeplerElements, Mat3, Vec3};

const TAU: f64 = std::f64::consts::TAU;

/// Perifocal-frame -> ECI rotation `Rz(Omega) * Rx(i) * Rz(omega)`
/// (ascending node, inclination, argument of periapsis).
pub fn perifocal_to_eci(kep: &KeplerElements) -> Mat3 {
    Mat3::rotation_z(kep.omega_asc)
        .mat_mul(Mat3::rotation_x(kep.i))
        .mat_mul(Mat3::rotation_z(kep.arg_peri))
}

/// Propagate `kep` by `dt` seconds around a body with parameter `mu`:
/// advance the mean anomaly, solve Kepler's equation (obcore), build the
/// perifocal position/velocity and rotate to ECI.
pub fn propagate(kep: KeplerElements, mu: f64, dt: f64) -> BodyState {
    let m = kep.mean_anomaly_at(mu, dt);
    let e_anom = kep.eccentric_anomaly(m);
    let n = kep.mean_motion(mu);
    let b = kep.a * (1.0 - kep.e * kep.e).sqrt(); // semi-minor axis
    let r = kep.a * (1.0 - kep.e * e_anom.cos());
    // perifocal velocity: d/dt (a(cosE-e), b sinE) with Edot = n*a/r
    let ea = kep.a * n / r;
    let r_peri = Vec3::new(kep.a * (e_anom.cos() - kep.e), b * e_anom.sin(), 0.0);
    let v_peri = Vec3::new(-ea * kep.a * e_anom.sin(), ea * b * e_anom.cos(), 0.0);
    let rot = perifocal_to_eci(&kep);
    BodyState::new(rot * r_peri, rot * v_peri)
}

/// Inverse of [`propagate`]'s state view: state vector (pos [m], vel [m/s])
/// around a body with parameter `mu` -> classical elements.
///
/// Valid for bound orbits (energy < 0) only; degenerate cases resolve as
/// `Omega = 0` (equatorial) and `omega = 0` (circular). `mean_anom` is the
/// anomaly at the epoch of the given state, wrapped to `[0, 2pi)`.
pub fn state_to_kepler(pos: Vec3, vel: Vec3, mu: f64) -> KeplerElements {
    let r = pos.norm();
    let v2 = vel.length_sqr();
    let a = 1.0 / (2.0 / r - v2 / mu); // vis-viva, requires bound orbit
    let e_vec = (pos * (v2 - mu / r) - vel * pos.dot(vel)) * (1.0 / mu);
    let e = e_vec.norm();
    let h = pos.cross(vel);
    let h_norm = h.norm();
    let h_hat = h * (1.0 / h_norm);
    let i = (h.z / h_norm).clamp(-1.0, 1.0).acos();

    // Ascending node vector n = Z x h (degenerate for equatorial orbits).
    let node = Vec3::Z.cross(h);
    let node_n = node.norm();
    let equatorial = node_n < 1e-12 * h_norm;
    let omega_asc = if equatorial {
        0.0
    } else {
        node.y.atan2(node.x).rem_euclid(TAU)
    };

    // In-plane reference direction: periapsis vector, or the node when the
    // orbit is circular; the X axis when both e ~ 0 and orbit is equatorial.
    let circular = e < 1e-12;
    let e_hat = e_vec * (1.0 / e);
    let (arg_peri, mean_anom) = if !circular && !equatorial {
        let w = ((node.dot(e_vec) / (node_n * e)).clamp(-1.0, 1.0)).acos();
        let w = if e_vec.z < 0.0 { TAU - w } else { w };
        (w, mean_anom_since_periapsis(e_hat, pos, h_hat, e))
    } else if !circular {
        // Eccentric equatorial: periapsis lies in the (equatorial) plane;
        // true anomaly from periapsis needs no reference plane.
        (0.0, mean_anom_since_periapsis(e_hat, pos, h_hat, e))
    } else if !equatorial {
        // Circular inclined: mean anomaly == argument of latitude u.
        let up = h_hat.cross(node); // in-plane, +90 deg from node
        (0.0, pos.dot(up).atan2(pos.dot(node)).rem_euclid(TAU))
    } else {
        // Circular equatorial: only true longitude is defined.
        (0.0, pos.y.atan2(pos.x).rem_euclid(TAU))
    };

    KeplerElements::new(a, e, i, omega_asc, arg_peri, mean_anom)
}

/// Mean anomaly from the true anomaly measured from periapsis direction
/// `e_hat` within the orbital plane (no reference plane needed).
fn mean_anom_since_periapsis(e_hat: Vec3, pos: Vec3, h_hat: Vec3, e: f64) -> f64 {
    let p_dir = h_hat.cross(e_hat); // in-plane, +90 deg from periapsis
    let nu = pos.dot(p_dir).atan2(pos.dot(e_hat));
    // Eccentric anomaly via atan2 form (robust at nu = pi), then M = E - e sin E.
    let e_anom = ((1.0 - e * e).sqrt() * nu.sin()).atan2(e + nu.cos());
    (e_anom - e * e_anom.sin()).rem_euclid(TAU)
}
