// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T18 ephemeris parity gate: `Ephemeris` vs embedded JPL Horizons DE441
//! snapshots (see `parity_snapshots.rs` for provenance + frame pinning).
//! Offline: the snapshots are committed data, CI runs no network.
//!
//! Gates are per-body, ~20 % above the measured worst-case over the
//! 1990..2035 grid (measured values recorded next to each gate). They
//! encode the known truncation floor of the VSOP87B table and ELP82
//! shortcut chain — tightening them requires improving the series, not
//! the gates. Run `scripts/update_ephem_snapshots.py` when re-basing.

#[path = "parity_snapshots.rs"]
mod snapshots;

use ephem::Ephemeris;
use obcore::Mjd;

struct Gate {
    name: &'static str,
    pos_km: f64,
    vel_m_s: f64,
}

/// Position gate [km] / velocity gate [m/s] per body (max over 25 epochs).
/// Measured worst-case (2026-12-11 T28 rebase, FULL VSOP87B series vs
/// DE441) in comments; gates are the next round number ~15-25 % above it.
/// Worst bodies are now Neptune 3.8e4 km / Uranus 2.0e4 km — the VSOP87B
/// theory floor vs DE441 (residuals drift secularly toward the 2035 grid
/// edge; every term of the Orbiter-shipped B tables is already embedded,
/// further improvement needs the 1e-8-truncated VSOP87E tables, not more
/// of these). Earth residual ~2e3 km is dominated by the VSOP87
/// Earth-Moon-barycentre vs Horizons-geocentre convention offset (max
/// ~4.7e3 km projection). Frame/unit artifacts excluded: Earth cos-frame
/// tripwire below passes at every epoch; km units pinned at fetch time vs
/// the ephem.rs golden (rel dev 3e-6).
const GATES: &[Gate] = &[
    Gate {
        name: "Mercury",
        pos_km: 4.8e3,
        vel_m_s: 5.0,
    }, // 4036.4 km, 4.27 m/s
    Gate {
        name: "Venus",
        pos_km: 2.9e3,
        vel_m_s: 0.95,
    }, // 2378.7 km, 0.77 m/s
    Gate {
        name: "Earth",
        pos_km: 2.5e3,
        vel_m_s: 0.5,
    }, // 2041.7 km, 0.41 m/s
    Gate {
        name: "Mars",
        pos_km: 1.8e3,
        vel_m_s: 0.2,
    }, // 1462.2 km, 0.15 m/s
    Gate {
        name: "Jupiter",
        pos_km: 6.0e2,
        vel_m_s: 2.8,
    }, // 495.6 km, 2.31 m/s
    Gate {
        name: "Saturn",
        pos_km: 2.7e3,
        vel_m_s: 1.7,
    }, // 2199.8 km, 1.40 m/s
    Gate {
        name: "Uranus",
        pos_km: 2.4e4,
        vel_m_s: 0.45,
    }, // 20303.6 km, 0.36 m/s
    Gate {
        name: "Neptune",
        pos_km: 4.6e4,
        vel_m_s: 1.2,
    }, // 38172.3 km, 0.96 m/s
    Gate {
        name: "Luna",
        pos_km: 1.5e2,
        vel_m_s: 0.4,
    }, // 127.2 km, 0.31 m/s (geo; ELP2000-82 path, unchanged by T28)
];

fn gate(name: &str) -> &'static Gate {
    GATES.iter().find(|g| g.name == name).unwrap()
}

/// Model position [km] for a heliocentric body (Luna compares via the
/// geocentric composition helio(Luna) - helio(Earth)).
fn model_pos_km(eph: &Ephemeris, name: &str, mjd: &Mjd) -> [f64; 3] {
    let p = if name == "Luna" {
        eph.heliocentric("Luna", mjd).unwrap() - eph.heliocentric("Earth", mjd).unwrap()
    } else {
        eph.heliocentric(name, mjd).unwrap()
    };
    [p.x / 1e3, p.y / 1e3, p.z / 1e3]
}

fn model_vel_m_s(eph: &Ephemeris, name: &str, mjd: &Mjd) -> [f64; 3] {
    let v = if name == "Luna" {
        eph.heliocentric_velocity("Luna", mjd).unwrap()
            - eph.heliocentric_velocity("Earth", mjd).unwrap()
    } else {
        eph.heliocentric_velocity(name, mjd).unwrap()
    };
    [v.x, v.y, v.z]
}

fn dist(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// For every body and epoch: model vs DE441 snapshot position [km] and
/// velocity [m/s]; print the per-body max table, then gate. Luna compares
/// the geocentric composition, including its range (delta) error.
#[test]
fn model_vs_de441_snapshots() {
    let eph = Ephemeris::new();
    println!("T18 parity: model vs Horizons DE441 (25 epochs, 1990..2035)");
    println!("body      max pos err [km]   max vel err [m/s]   gate pos/vel");
    let mut all = Vec::new();
    all.extend(snapshots::HELIO.iter().map(|(n, r)| (*n, &r[..])));
    all.push(("Luna", snapshots::LUNA_GEO));
    for (name, rows) in all {
        let (mut dp, mut dv, mut dr) = (0.0f64, 0.0f64, 0.0f64);
        for w in rows {
            let mjd = Mjd(w.mjd);
            dp = dp.max(dist(&model_pos_km(&eph, name, &mjd), &w.pos_km));
            dv = dv.max(dist(
                &model_vel_m_s(&eph, name, &mjd),
                &[
                    w.vel_km_s[0] * 1e3,
                    w.vel_km_s[1] * 1e3,
                    w.vel_km_s[2] * 1e3,
                ],
            ));
            if name == "Luna" {
                // delta/range cross-check (km)
                let p = model_pos_km(&eph, name, &mjd);
                let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                dr = dr.max((r - w.rg_km).abs());
            }
        }
        let g = gate(name);
        println!(
            "{:<9} {:>16.1} {:>18.3}   {:>9.0} / {:.0}{}",
            name,
            dp,
            dv,
            g.pos_km,
            g.vel_m_s,
            if name == "Luna" {
                format!("   (Luna range err {dr:.1} km)")
            } else {
                String::new()
            }
        );
        assert!(
            dp <= g.pos_km,
            "{name}: pos err {dp:.1} km > gate {:.0} km",
            g.pos_km
        );
        assert!(
            dv <= g.vel_m_s,
            "{name}: vel err {dv:.3} m/s > gate {:.0} m/s",
            g.vel_m_s
        );
        if name == "Luna" {
            assert!(dr <= 20.0, "Luna range err {dr:.1} km > 20 km");
        }
    }
}

/// Frame-mismatch tripwire (T17 ELP y/z-swap bug class): the model Earth
/// vector must be co-directional with the ecliptic-J2000 snapshot to
/// better than 1e-6 in cosine — a frame rotation, axis permutation or
/// unit error shows up here long before the km gates trip.
#[test]
fn earth_frame_tripwire() {
    let eph = Ephemeris::new();
    for w in snapshots::HELIO
        .iter()
        .find(|(n, _)| *n == "Earth")
        .unwrap()
        .1
    {
        let m = model_pos_km(&eph, "Earth", &Mjd(w.mjd));
        let (mm, ss) = (dist(&m, &[0.0; 3]), dist(&w.pos_km, &[0.0; 3]));
        let dot = m[0] * w.pos_km[0] + m[1] * w.pos_km[1] + m[2] * w.pos_km[2];
        let cos = dot / (mm * ss);
        assert!(
            cos > 0.999999,
            "MJD {}: cos(model,snapshot) = {cos:.9} — frame/axis/unit mismatch",
            w.mjd
        );
    }
}
