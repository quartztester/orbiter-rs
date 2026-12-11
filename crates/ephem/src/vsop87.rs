// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! VSOP87 truncated series evaluation (data-driven).
//!
//! Each body provides its L/B/R series (one slice per power of `tau`) in
//! [`vsop87_data`], extracted from the real VSOP87B `.dat` files of the
//! Orbiter reference tree. The summation mirrors
//! `orbiter-ref/Src/Celbody/Vsop87/Vsop87.cpp` (`VsopEphem`, line 151):
//!
//! ```text
//! tau = (MJD - 51544.5) / 365250          (Julian millennia / 10)
//! X   = sum_alpha  tau^alpha * sum_terms A * cos(B + C*tau)
//! ```
//!
//! with L (longitude) and B (latitude) in radians and R (radius) in AU;
//! output is converted to metres and cartesian ecliptic J2000 components
//! `x = R cos B cos L, y = R cos B sin L, z = R sin B`.
//!
//! This path was chosen over a Keplerian/proper-elements propagator because
//! the reference tree ships genuine VSOP87B coefficient sets for all eight
//! planets (`Src/Celbody/Vsop87/Data/Vsop87B_*.dat`), giving arcsecond-level
//! positions from ~1700-2200 AD without any per-body tuning.

use obcore::Vec3;

/// One VSOP87 term `A * cos(B + C*tau)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Term {
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

impl Term {
    pub const fn new(a: f64, b: f64, c: f64) -> Self {
        Term { a, b, c }
    }
}

pub use crate::vsop87_data::{
    EARTH_B, EARTH_L, EARTH_R, JUPITER_B, JUPITER_L, JUPITER_R, MARS_B, MARS_L, MARS_R, MERCURY_B,
    MERCURY_L, MERCURY_R, NEPTUNE_B, NEPTUNE_L, NEPTUNE_R, SATURN_B, SATURN_L, SATURN_R, URANUS_B,
    URANUS_L, URANUS_R, VENUS_B, VENUS_L, VENUS_R,
};

/// MJD of epoch J2000.0 (Vsop87.cpp:143 `mjd2000`). The shipped
/// `Vsop87B_*.dat` coefficient files are canonical VSOP87B referenced to
/// this epoch (their L0 lead term 1.75347045673 matches the published
/// J2000.0 series exactly).
pub const MJD_J2000: f64 = 51544.5;
/// Parent arbitration 2026-12-10 vs live Horizons DE441 vectors
/// (heliocentric Earth @ 2016-04-14 04:00 UT, examples/epoch_arb.rs):
/// shift=0 agrees to ~1.0e2 km; shift=+0.5 d errs 1.28e6 km along-track.
/// (A T11 probe had these two rows mislabeled; Orbiter's own
/// Vsop87.cpp:164 uses 51544.5 and is correct.)
pub const DATA_EPOCH_SHIFT: f64 = 0.0;
/// Days per (Julian) millennium (Vsop87.cpp:144 `a1000`).
pub const DAYS_PER_MILLENNIUM: f64 = 365250.0;
/// Astronomical Unit in metres (IAU 2012 exact).
pub const AU_M: f64 = 149_597_870_700.0;

/// A complete VSOP87 solution: L/B/R series, indexed by power of tau.
/// Borrowed slices so the embedded `'static` VSOP87B arrays feed the same
/// evaluator; the runtime-loaded [`crate::vsop87e::Vsop87Table`] is
/// rectangular and evaluates through [`eval`] directly.
#[derive(Clone, Debug)]
pub struct VsopSolution<'a> {
    pub l: Vec<&'a [Term]>,
    pub b: Vec<&'a [Term]>,
    pub r: Vec<&'a [Term]>,
}

impl<'a> VsopSolution<'a> {
    /// View over fixed L/B/R order arrays (embedded static data).
    pub fn from_arrays(
        l: &'a [&'a [Term]; 6],
        b: &'a [&'a [Term]; 6],
        r: &'a [&'a [Term]; 6],
    ) -> Self {
        VsopSolution {
            l: l.to_vec(),
            b: b.to_vec(),
            r: r.to_vec(),
        }
    }
}

/// Sum one series set at `tau`, per VsopEphem's triple loop. Shared with
/// the VSOP87E rectangular loader (same `A * cos(B + C*tau)` term shape;
/// E's time variable T is numerically identical to this `tau` — both are
/// days-from-J2000 divided by 365250).
pub(crate) fn eval(series: &[impl AsRef<[Term]>], tau: f64) -> f64 {
    let mut sum = 0.0;
    let mut tpow = 1.0;
    for order in series.iter() {
        let order = order.as_ref();
        if !order.is_empty() {
            let mut s = 0.0;
            for t in order.iter() {
                s += t.a * (t.b + t.c * tau).cos();
            }
            sum += tpow * s;
        }
        tpow *= tau;
    }
    sum
}

impl<'a> VsopSolution<'a> {
    /// Spherical heliocentric position at `mjd`: (longitude, latitude) rad,
    /// radius AU.
    pub fn spherical_au(&self, mjd: f64) -> (f64, f64, f64) {
        let tau = (mjd - (MJD_J2000 + DATA_EPOCH_SHIFT)) / DAYS_PER_MILLENNIUM;
        (eval(&self.l, tau), eval(&self.b, tau), eval(&self.r, tau))
    }

    /// Heliocentric ecliptic J2000 position at `mjd`, in metres.
    pub fn heliocentric_m(&self, mjd: f64) -> Vec3 {
        let (l, b, r) = self.spherical_au(mjd);
        let (cb_sl, cb_cl, sb) = (b.cos() * l.sin(), b.cos() * l.cos(), b.sin());
        Vec3::new(r * cb_cl * AU_M, r * cb_sl * AU_M, r * sb * AU_M)
    }
}

/// Lookup a planet's embedded solution by name (case-insensitive;
/// `Luna`-style aliases not resolved here — see `bodies::Ephemeris`).
pub fn solution(name: &str) -> Option<VsopSolution<'static>> {
    let n = name.to_ascii_lowercase();
    let s: (&[_; 6], &[_; 6], &[_; 6]) = match n.as_str() {
        "mercury" => (&MERCURY_L, &MERCURY_B, &MERCURY_R),
        "venus" => (&VENUS_L, &VENUS_B, &VENUS_R),
        "earth" => (&EARTH_L, &EARTH_B, &EARTH_R),
        "mars" => (&MARS_L, &MARS_B, &MARS_R),
        "jupiter" => (&JUPITER_L, &JUPITER_B, &JUPITER_R),
        "saturn" => (&SATURN_L, &SATURN_B, &SATURN_R),
        "uranus" => (&URANUS_L, &URANUS_B, &URANUS_R),
        "neptune" => (&NEPTUNE_L, &NEPTUNE_B, &NEPTUNE_R),
        _ => return None,
    };
    Some(VsopSolution::from_arrays(s.0, s.1, s.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earth_radius_sane_over_years() {
        // Earth-Moon barycentre distance stays inside [0.983, 1.017] AU.
        let sol = solution("Earth").unwrap();
        let mut mjd = 45000.0;
        while mjd < 58000.0 {
            let r = sol.spherical_au(mjd).2;
            assert!((0.983..=1.017).contains(&r), "r={r} AU at mjd={mjd}");
            mjd += 31.0;
        }
    }

    #[test]
    fn outer_planet_orbit_radii_sane() {
        let au = |n: &str, m: f64| solution(n).unwrap().spherical_au(m).2;
        assert!((3.0..=5.5).contains(&au("Jupiter", 57492.7)));
        assert!((8.9..=10.2).contains(&au("Saturn", 57492.7)));
        assert!((18.9..=20.1).contains(&au("Uranus", 57492.7)));
        assert!((29.7..=30.5).contains(&au("Neptune", 57492.7)));
    }
}
