// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T17 lunar ephemeris: analytical Moon position, killing the static-Luna
//! shortcut (T10/T16 `heliocentric -> None` moon path).
//!
//! # Method (upstream, cited)
//! ELP2000-82 (Chapront-Touzé & Chapront, A&A 103 (1982) 304; 190 (1988) 342)
//! exactly as implemented by upstream Orbiter Celbody:
//! `orbiter-ref/Src/Celbody/Moon/ELP82.cpp` reading
//! `orbiter-ref/Src/Celbody/Moon/ELP82.dat`. This is a faithful port of the
//! main problem only (`INCLUDE_TIDAL_PERT` is NOT defined upstream,
//! ELP82.cpp:10), including the DE200/LE200 constant corrections and the
//! default precision `def_prec = 1e-5` (ELP82.cpp:38) baked into
//! [`crate::luna_data`] by `scripts/gen_luna_data.py` (46 + 34 + 36 kept of
//! the 318 / 278 / 233 file terms; the filter drops raw amplitudes below
//! 2.06 arcsec in longitude/latitude and 3.85 km in distance — exactly what
//! the upstream runtime uses).
//!
//! # Measured accuracy (this port vs JPL Horizons DE441, geocentre)
//! * Full series vs baked (truncated) series, 2000 random epochs over
//!   2016-2026: max |dl| = 20.0", |db| = 16.7", |dDelta| = 19 km.
//! * Baked series vs live Horizons snapshots (see
//!   `tests/luna_golden.rs`, 2016/2017/2024): direction within 0.022 deg
//!   (largest components 73"/27") and range within 43 km. Adding UT->TT
//!   (~69 s DT, NOT modelled here — repo-wide MJD-as-time-parameter
//!   shortcut, same as the VSOP87 module) reduces the direction residuals
//!   to <= 35"; the rest is ELP82's 1983 fit-to-DE200 drift (upstream has
//!   the same bias).
//!
//! # Frame
//! ELP82 emits the geocentric position in the J2000 mean **ecliptic** frame
//! with the two in-plane axes permuted upstream (`"swap y and z to conform
//! with orbiter convention"`, ELP82.cpp:337): ecliptic (X, Y, Z) = the C
//! slots (r[0], r[2], r[1]). This mapping was verified against live Horizons
//! geocentric ICRF astrometric RA/Dec at three epochs (rotation by the
//! J2000 obliquity completes the check; all other permutations are wrong by
//! degrees). Output of [`geocentric_ecliptic`] is metres, ecliptic J2000 —
//! the frame of [`crate::vsop87`] — ready to add to the VSOP Earth vector.

use crate::luna_data::{LUNA_B, LUNA_L, LUNA_R};
use obcore::Vec3;

/// Arcsec per radian (ELP82.cpp:19 `rad`).
const RAD: f64 = 648_000.0 / std::f64::consts::PI;
/// ELP82.cpp:24-25 mean-distance constants.
const ATH: f64 = 384_747.980_674_316_5;
const A0: f64 = 384_747.980_644_895_4;
/// Days per Julian century (ELP82.cpp:28 `sc`).
const SC: f64 = 36_525.0;
/// Lunar mean-longitude polynomial W0, phases [rad] then rates [rad/century]
/// and higher orders (ELP82.cpp:55, 62, 69, 74, 79 column w[0][*]).
const W0: [f64; 5] = [
    (218.0 + 18.0 / 60.0 + 59.955_71 / 3600.0) * (std::f64::consts::PI / 180.0),
    1732559343.736_04 / RAD,
    -5.8883 / RAD,
    0.6604e-2 / RAD,
    -0.3169e-4 / RAD,
];
/// Precession-matrix polynomials p, q (ELP82.cpp:103-112).
const P: [f64; 5] = [
    0.101_803_91e-4,
    0.470_204_39e-6,
    -0.541_736_7e-9,
    -0.250_794_8e-11,
    0.463_486e-14,
];
const Q: [f64; 5] = [
    -0.113_469_002e-3,
    0.123_726_74e-6,
    0.126_541_7e-8,
    -0.137_180_8e-11,
    -0.320_334e-14,
];

/// IAU J2000 mean obliquity of the ecliptic, 84381.448" [rad] — used by the
/// golden test to carry the ecliptic vector into the equatorial frame for
/// the Horizons RA/Dec comparison.
pub const OBLIQUITY_J2000: f64 = 84_381.448 / RAD;

/// Sum one ELP series: `x * sin(y0 + c1*T + c2*T^2 + c3*T^3 + c4*T^4)`
/// (the accumulation order of `ELP82()`'s main-sequence loop, ELP82.cpp:303-317).
fn series(terms: &[[f64; 6]], t: f64) -> f64 {
    let (t2, t3, t4) = (t * t, t * t * t, t * t * t * t);
    let mut acc = 0.0;
    for row in terms {
        let y = row[1] + row[2] * t + row[3] * t2 + row[4] * t3 + row[5] * t4;
        acc += row[0] * y.sin();
    }
    acc
}

/// Geocentric Moon position [m], ecliptic J2000 frame (matches
/// [`crate::vsop87`] output), at `mjd` (time scale taken verbatim, see
/// module docs). Port of `ELP82(mjd, r)` position part (ELP82.cpp:283-379)
/// with the upstream y/z slot permutation undone; velocities are computed
/// by central difference at the call site (`Ephemeris::heliocentric_velocity`).
pub fn geocentric_ecliptic(mjd: f64) -> Vec3 {
    let t = (mjd - crate::vsop87::MJD_J2000) / SC;
    let (t2, t3, t4) = (t * t, t * t * t, t * t * t * t);

    // ecliptic-of-date longitude [rad], latitude [rad], distance [km]
    let lam = series(LUNA_L, t) / RAD + W0[0] + W0[1] * t + W0[2] * t2 + W0[3] * t3 + W0[4] * t4;
    let bet = series(LUNA_B, t) / RAD;
    let del = series(LUNA_R, t) * (A0 / ATH);

    // ELP82.cpp:339-341 intermediates + precession matrix (352-365), with
    // the upstream slot swap: ecliptic (X, Y, Z) = C slots (r[0], r[2], r[1]).
    let x1 = del * bet.cos();
    let x2 = x1 * lam.sin();
    let x1 = x1 * lam.cos();
    let x3 = del * bet.sin();
    let mut pw = (P[0] + P[1] * t + P[2] * t2 + P[3] * t3 + P[4] * t4) * t;
    let mut qw = (Q[0] + Q[1] * t + Q[2] * t2 + Q[3] * t3 + Q[4] * t4) * t;
    let ra = 2.0 * (1.0 - pw * pw - qw * qw).sqrt();
    let pwqw = 2.0 * pw * qw;
    let pw2 = 1.0 - 2.0 * pw * pw;
    let qw2 = 1.0 - 2.0 * qw * qw;
    pw *= ra;
    qw *= ra;
    Vec3::new(
        pw2 * x1 + pwqw * x2 + pw * x3,
        pwqw * x1 + qw2 * x2 - qw * x3,
        -pw * x1 + qw * x2 + (pw2 + qw2 - 1.0) * x3,
    ) * 1e3 // ELP82.cpp `pscale`: km -> m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_stays_in_lunar_range() {
        // mean lunar distance 384 400 km, extremes ~356 400..406 700 km
        for year_mjd in [51_544.5, 55_000.0, 58_000.0, 61_000.0] {
            let d = geocentric_ecliptic(year_mjd).norm();
            assert!(
                (3.56e8..4.07e8).contains(&d),
                "MJD {year_mjd}: |r| = {d:.3e} m outside lunar range"
            );
        }
    }
}
