// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T17 golden tests: the ELP2000-82 port in `ephem::luna` vs embedded JPL
//! Horizons (DE441) snapshots. Fetched live 2026-12-10 via
//! https://ssd.jpl.nasa.gov/api/horizons.api (TARGET Moon 301, CENTER
//! 500@399 = geocentre, EPHEM_TYPE OBSERVER) — CI stays offline: the three
//! epochs below are embedded constants.
//!
//! Snapshot rows (`R.A.(ICRF) DEC` = astrometric ICRF/J2000; `delta` AU;
//! the apparent of-date columns are quoted in the comments for spot checks):
//!
//! | MJD        | ICRF RA/Dec        | apparent RA/Dec    | delta [AU]     |
//! |------------|--------------------|--------------------|----------------|
//! | 57492.6667 | 08 08 52.92 +16 01 47.9 | 08 09 48.07 +15 58 44.8 | 0.00259150304587 |
//! | 57972.4167 | 20 52 10.01 -16 20 32.8 | 20 53 09.79 -16 16 22.9 | 0.00264645555543 |
//! | 60408.7500 | 01 09 04.27 +07 41 16.5 | 01 10 18.53 +07 48 53.5 | 0.00240498560967 |
//!
//! Gate per the task brief: direction <= 0.05 deg, range <= 5000 km. This
//! is the honest gate for the upstream default truncation (worst-case
//! truncation 20"/17"/19 km over 2016-2026, `luna.rs` module docs) plus the
//! deliberately unmodelled UT->TT (~69 s) and ELP82's 1983 fit epoch —
//! measured agreement is <= 74" (0.021 deg) and <= 43 km.

use ephem::{luna, Ephemeris};
use obcore::Mjd;

const AU: f64 = 149_597_870_700.0;
const DEG: f64 = std::f64::consts::PI / 180.0;

struct Snapshot {
    mjd: f64,
    ra_deg: f64,
    dec_deg: f64,
    delta_km: f64,
}

/// RA given as HMS degrees-of-time -> degrees of arc.
const fn ra_hms(h: f64, m: f64, s: f64) -> f64 {
    (h + m / 60.0 + s / 3600.0) * 15.0
}
/// Dec given as DMS degrees -> degrees.
const fn dec_dms(d: f64, m: f64, s: f64) -> f64 {
    let a = (if d < 0.0 { -d } else { d }) + m / 60.0 + s / 3600.0;
    if d < 0.0 {
        -a
    } else {
        a
    }
}

const SNAPSHOTS: [Snapshot; 3] = [
    // 2016-04-14 16:00 UT
    Snapshot {
        mjd: 57_492.666_666_666_664,
        ra_deg: ra_hms(8.0, 8.0, 52.92),
        dec_deg: dec_dms(16.0, 1.0, 47.9),
        delta_km: 0.002_591_503_045_87 * AU / 1e3,
    },
    // 2017-08-07 10:00 UT
    Snapshot {
        mjd: 57_972.416_666_666_664,
        ra_deg: ra_hms(20.0, 52.0, 10.01),
        dec_deg: dec_dms(-16.0, 20.0, 32.8),
        delta_km: 0.002_646_455_555_43 * AU / 1e3,
    },
    // 2024-04-08 18:00 UT
    Snapshot {
        mjd: 60_408.75,
        ra_deg: ra_hms(1.0, 9.0, 4.27),
        dec_deg: dec_dms(7.0, 41.0, 16.5),
        delta_km: 0.002_404_985_609_67 * AU / 1e3,
    },
];

#[test]
fn luna_matches_horizons_snapshots() {
    let eph = Ephemeris::new();
    let (ce, se) = (luna::OBLIQUITY_J2000.cos(), luna::OBLIQUITY_J2000.sin());
    for (
        i,
        Snapshot {
            mjd,
            ra_deg,
            dec_deg,
            delta_km,
        },
    ) in SNAPSHOTS.iter().enumerate()
    {
        // geocentric ecliptic J2000 -> equatorial J2000 (Rx(obliquity))
        let p = luna::geocentric_ecliptic(*mjd);
        let (x, y, z) = (p.x, p.y * ce - p.z * se, p.y * se + p.z * ce);
        let r = (x * x + y * y + z * z).sqrt();
        let ra = (y.atan2(x) / DEG + 360.0).rem_euclid(360.0);
        let dec = (z / r).asin() / DEG;
        let dra = (ra - ra_deg + 180.0).rem_euclid(360.0) - 180.0;
        let dra_proj = dra * dec_deg.to_radians().cos();
        let ddec = dec - dec_deg;
        let ddir = (dra_proj * dra_proj + ddec * ddec).sqrt();
        let drange_km = r / 1e3 - delta_km;
        println!(
            "MJD {mjd:.6}: model RA/Dec = {ra:.6} {dec:+.6} deg, delta = {:.1} km \
             | Horizons dRA*cosD = {:+.2}\" dDec = {:+.2}\" dir = {:.4} deg, range err = {:+.1} km",
            r / 1e3,
            dra_proj * 3600.0,
            ddec * 3600.0,
            ddir,
            drange_km
        );
        assert!(
            ddir <= 0.05,
            "epoch {i}: direction {ddir:.4} deg > 0.05 deg"
        );
        assert!(
            drange_km.abs() <= 5000.0,
            "epoch {i}: range err {drange_km:+.1} km > 5000 km"
        );

        // The registry composition must reproduce the same geocentric
        // vector: heliocentric("Moon"/"Luna") - heliocentric("Earth").
        for name in ["Moon", "Luna"] {
            let helio = eph.heliocentric(name, &Mjd(*mjd)).expect("T17: Moon");
            let earth = eph.heliocentric("Earth", &Mjd(*mjd)).unwrap();
            let geo = helio - earth;
            let dev = (geo - p).norm();
            assert!(dev < 1.0, "epoch {i} {name}: composition dev {dev} m");
        }
    }
}

/// Truncation self-check baked-vs-full is reported in `luna.rs` module docs
/// (20"/17"/19 km, 2000 random epochs 2016-2026, generator-time measurement);
/// at runtime the snapshot gate above is the accuracy contract. Additionally
/// pin that the series keeps the Earth-Moon range sane over a decade.
#[test]
fn luna_range_sane_over_a_decade() {
    for k in 0..11u64 {
        let mjd = 57_492.0 + k as f64 * 365.25;
        let d = luna::geocentric_ecliptic(mjd).norm();
        assert!((3.56e8..4.07e8).contains(&d), "MJD {mjd}: |r| = {d:.3e} m");
    }
}
