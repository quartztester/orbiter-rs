// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Epoch arbitration probe. Prints the crate's Earth heliocentric vector at
//! 2016-04-14 04:00 UT (the epoch Horizons values below are quoted at) plus
//! the live-verified DE441 reference, so any DATA_EPOCH_SHIFT regression is
//! visible as a printed delta — never as an unlabeled side-by-side row
//! (a mislabeled pair like that is how a T11 probe drew the wrong verdict).
//!
//! Verdict recorded 2026-12-10 (DATA_EPOCH_SHIFT = 0.0, canonical VSOP87B
//! J2000.0 epoch): crate agrees with Horizons to ~1.0e2 km. A +0.5 d shift
//! errs ~1.28e6 km along-track.
use ephem::Ephemeris;
use obcore::Mjd;

/// Horizons DE441, heliocentric Earth @ 2016-04-14 04:00 UT, J2000 ecliptic
/// (live query 2026-12-10, EPHEM_TYPE=VECTOR CENTER=@10, X Y Z in km).
const HORIZONS_KM: [f64; 3] = [-1.366305825596689e8, -6.203930815025359e7, 3.282144774e3];

fn main() {
    let e = Ephemeris::new();
    let mjd = Mjd::from_calendar_time(2016, 4, 14, 4.0 / 24.0);
    let v = e.heliocentric("Earth", &mjd).expect("earth");
    let crate_km = [v.x / 1e3, v.y / 1e3, v.z / 1e3];
    let d: Vec<f64> = crate_km
        .iter()
        .zip(HORIZONS_KM)
        .map(|(a, b)| a - b)
        .collect();
    let err = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    println!(
        "crate |r|={:.6} AU; |crate - Horizons| = {:.1} km (expect ~1e2 km at shift=0)",
        v.norm() / 1.495_978_707e11,
        err
    );
    assert!(err < 5e2, "epoch regression: {err:.0} km off Horizons");
}
