// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Ground-station frames: geodetic -> body-fixed (ECEF) -> inertial (ECI).
//!
//! **Sphere approximation**: the body is treated as a perfect sphere of the
//! registry `radius` (no flattening, no geoid); `latitude` is then both
//! geocentric and geodetic latitude. For Earth this introduces up to
//! ~21 km ECEF position error vs the WGS84 ellipsoid — acceptable for
//! celestial/background purposes, not for metre-accurate ranging.
//!
//! The inertial frame returned by [`ecef_to_eci`] is the body's *equatorial*
//! frame with the spin axis along +z (the same frame `bodies::Ephemeris::
//! rotation_angle` advances in). To combine with the heliocentric
//! **ecliptic** J2000 positions of [`crate::vsop87`], rotate by the body's
//! obliquity: `v_ecl = Rx(obliquity) * v_eq` (obliquity values in
//! `planetary::Body::obliquity`, cited to the Celbody cfgs there).

use obcore::{Mat3, Vec3};

/// Geodetic (sphere) -> body-fixed ECEF metres.
///
/// `lat`/`lon` radians (+lon east), `alt` metres above the reference sphere
/// of `radius` metres. x-axis = intersection of equator and prime meridian,
/// z = spin axis (north).
pub fn geodetic_to_ecef(lat: f64, lon: f64, alt: f64, radius: f64) -> Vec3 {
    let r = radius + alt;
    let (sl, cl) = (lat.sin(), lat.cos());
    Vec3::new(r * cl * lon.cos(), r * cl * lon.sin(), r * sl)
}

/// Body-fixed ECEF [m] -> equatorial inertial ECI [m], given the sidereal
/// rotation angle of the prime meridian (i.e. ECEF = ECI rotated by
/// `rot_angle` about +z, so ECI = Rz(rot_angle) * ECEF).
pub fn ecef_to_eci(r_ecef: Vec3, rot_angle: f64) -> Vec3 {
    Mat3::rotation_z(rot_angle) * r_ecef
}

/// Convenience: geodetic directly to equatorial ECI.
pub fn geodetic_to_eci(
    lat: f64,
    lon: f64,
    alt: f64,
    radius: f64,
    rot_angle: f64,
) -> Vec3 {
    ecef_to_eci(geodetic_to_ecef(lat, lon, alt, radius), rot_angle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecef_radius_preserved_and_rotation_roundtrip() {
        let v = geodetic_to_ecef(0.9, -1.7, 5.0e5, 6.37101e6);
        let r = 6.37101e6 + 5.0e5;
        assert!((v.norm() - r).abs() < 1e-6 * r);
        // rotating by the same angle back maps ECI -> ECEF
        let eci = ecef_to_eci(v, 1.23);
        let back = Mat3::rotation_z(-1.23) * eci;
        assert!((back - v).norm() < 1e-6);
        // zero angle = identity
        assert!((ecef_to_eci(v, 0.0) - v).norm() < 1e-9);
    }
}
