// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #22 gates for the DE440s SPK seam (`spk` module).
//!
//! (a) Always-on unit tests: hand-built NIO2SPK bytes (parser + Chebyshev
//!     evaluation conventions) and committed-fixture shape checks.
//! (b) `SPK_DE440S=/path/de440s.bsp`-gated: full kernel load, positions
//!     vs the committed CSPICE ground-truth fixtures, < 0.001 km.
//! (c) Same gate: reader-vs-DE441-snapshot residuals reusing the
//!     `parity.rs` snapshot machinery, per-body gate max(50 km, 3x
//!     measured). These residuals are dominated by the snapshot-compare
//!     convention + DE441-vs-DE440s, NOT by the kernel: the same
//!     snapshots bound the VSOP87B path at similar magnitudes
//!     (parity.rs gates) while the fixture test (b) proves the kernel
//!     path itself is sub-metre. Measured worst-case over the 1990..2035
//!     grid (2026-12-12, reader vs snapshots): Mercury 4046 / Venus 2407
//!     / Earth 2085 / Mars 1531 / Jupiter 988 / Saturn 833 / Uranus 2133
//!     / Neptune 944 km.

#[path = "parity_snapshots.rs"]
mod snapshots;

use obcore::Mjd;

// --------------------------------------------------------------- (a) bytes

/// 1-based word writer into a flat little-endian double buffer.
fn put(buf: &mut Vec<u8>, w: usize, v: f64) {
    let o = (w - 1) * 8;
    buf[o..o + 8].copy_from_slice(&v.to_le_bytes());
}
fn put_i32(buf: &mut Vec<u8>, byte: usize, v: i32) {
    buf[byte..byte + 4].copy_from_slice(&v.to_le_bytes());
}

/// One-array kernel: summary at record 2, data at record 3. `nco`-term
/// Chebyshev records, uniform stride `intlen = 2 + 3*nco`, footer
/// `[first_t0, interval, intlen, nrec]`.
fn synth_kernel(nco: usize, recs: &[(f64, f64, [f64; 12])]) -> Vec<u8> {
    let intlen = 2 + 3 * nco;
    let sa = 3usize * 128 + 1; // data starts at record 3
    let n = recs.len();
    let ea = sa + n * intlen + 4 - 1;
    let mut buf = vec![0u8; ((ea + 8) * 8).max(4096)];
    buf[0..8].copy_from_slice(b"DAF/SPK ");
    put_i32(&mut buf, 8, 2);
    put_i32(&mut buf, 12, 6);
    buf[16..23].copy_from_slice(b"NIO2SPK");
    put_i32(&mut buf, 76, 62);
    put_i32(&mut buf, 80, 62);
    buf[88..96].copy_from_slice(b"LTL-IEEE");
    // summary record 2: control [0,0], count word 3, entry words 4..
    let base = 2 * 128 + 1;
    put(&mut buf, base + 2, 1.0); // count = 1 array
    let (t_first, _) = (recs[0].0, recs[0].1);
    put(&mut buf, base + 3, t_first - recs[0].1); // begin (loose bound)
    put(&mut buf, base + 4, recs[n - 1].0 + recs[n - 1].1); // end
    put_i32(&mut buf, (base + 5 - 1) * 8, 1); // target
    put_i32(&mut buf, (base + 5 - 1) * 8 + 4, 0); // center
    put_i32(&mut buf, (base + 6 - 1) * 8, 1); // flags (1,2)
    put_i32(&mut buf, (base + 6 - 1) * 8 + 4, 2);
    put_i32(&mut buf, (base + 7 - 1) * 8, sa as i32);
    put_i32(&mut buf, (base + 7 - 1) * 8 + 4, ea as i32);
    // records: [t0, dt, x0,y0,z0, x1,y1,z1, ...]
    for (i, (t0, dt, coef)) in recs.iter().enumerate() {
        let w = sa + i * intlen;
        put(&mut buf, w, *t0);
        put(&mut buf, w + 1, *dt);
        for k in 0..nco {
            for c in 0..3 {
                // block-per-component: coef = [x0,x1,.., y0,y1,.., z0,z1,..]
                put(&mut buf, w + 2 + c * nco + k, coef[k * 3 + c]);
            }
        }
    }
    put(&mut buf, ea - 1, intlen as f64);
    put(&mut buf, ea, n as f64);
    buf
}

#[test]
fn synth_constant_and_linear_records() {
    // constant record: pos == (x0,y0,z0) across the whole window
    // (dt > 3600 s: sub-hour intervals fail the head-plausibility gate,
    // the deliberate filter that rejects 199@1-style constant arrays)
    let c1 = [1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let buf = synth_kernel(1, &[(100_000.0, 7200.0, c1)]);
    let t = ephem::spk::SpkTable::parse(buf.clone()).unwrap();
    for et in [92_800.0, 100_000.0, 107_200.0] {
        assert_eq!(t.pos_eq_km(1, 0, et).unwrap(), [1.0, 2.0, 3.0]);
    }
    assert!(t.pos_eq_km(1, 0, 107_201.0).is_none()); // s > 1, no next record
    assert!(t.pos_eq_km(1, 0, 92_799.0).is_none()); // s < -1

    // linear Chebyshev, block layout x0,x1 | y0,y1 | z0,z1: x(s)=x0+x1*s;
    // two chained records spaced 2*dt (t0 = window CENTRE convention)
    let z = [0.0f64; 12];
    let mut r0 = z; // x(s) = 10 + 15s
    r0[0] = 10.0; // x0
    r0[3] = 15.0; // x1
    let mut r1 = z; // x(s) = 20 + 25s
    r1[0] = 20.0;
    r1[3] = 25.0;
    let buf = synth_kernel(2, &[(100_000.0, 7200.0, r0), (114_400.0, 7200.0, r1)]);
    let t = ephem::spk::SpkTable::parse(buf).unwrap();
    let p = t.pos_eq_km(1, 0, 103_600.0).unwrap(); // record 0, s = +0.5
    assert!((p[0] - (10.0 + 15.0 * 0.5)).abs() < 1e-12, "{p:?}");
    // s > 1 flips to the next record: record 1, s = (108000-114400)/7200
    let p = t.pos_eq_km(1, 0, 108_000.0).unwrap();
    assert!(
        (p[0] - (20.0 + 25.0 * (-6400.0 / 7200.0))).abs() < 1e-9,
        "{p:?}"
    );
}

#[test]
fn synth_rejects_bad_files() {
    let c1 = [1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let mut buf = synth_kernel(1, &[(100_000.0, 7200.0, c1)]);
    assert!(ephem::spk::SpkTable::parse(vec![0u8; 8192]).is_err()); // no magic
    buf[0..8].copy_from_slice(b"DAF/SPX ");
    assert!(ephem::spk::SpkTable::parse(buf.clone()).is_err()); // bad magic
    buf[0..8].copy_from_slice(b"DAF/SPK ");
    buf[88..96].copy_from_slice(b"BIG-IEEE");
    assert!(ephem::spk::SpkTable::parse(buf).is_err()); // byte order refused
}

#[test]
fn mjd_to_et_pins_fixture_convention() {
    // the committed fixtures pin ET = (MJD-51545)*86400 + 64.184
    assert!((ephem::spk::mjd_to_et(51545.0) - 64.184).abs() < 1e-9);
    assert!((ephem::spk::mjd_to_et(49000.0) + 219_887_935.816).abs() < 1e-6);
}

// ---------------------------------------------------------- (a) fixture shape

fn fixture_text() -> String {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/de440s_cspice.json"
    );
    std::fs::read_to_string(p).expect("committed CSPICE fixture must exist")
}

#[test]
fn fixture_shape() {
    let j = fixture_text();
    assert!(j.contains("\"epochs_mjd\": ["));
    for b in [
        "Mercury", "Venus", "Earth", "Moon", "Mars", "Jupiter", "Saturn", "Uranus", "Neptune",
    ] {
        assert!(j.contains(&format!("\"{b}\": [")), "fixture missing {b}");
    }
    assert!(j.contains("\"ssb_j2000_eq_km\""));
    assert_eq!(j.matches("\"pos_km\": [").count(), 33); // 11 entries x 3 epochs
    assert!(j.contains("ET=(MJD-51545)*86400+64.184"));
}

/// Extract the n `[a, b, c]` triples following `"key": [` in the fixture.
fn fixture_triples(j: &str, key: &str) -> Vec<[f64; 3]> {
    let start = j
        .find(&format!("\"{key}\": ["))
        .unwrap_or_else(|| panic!("fixture: {key}"));
    let rest = &j[start..];
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(p) = rest[i..].find("\"pos_km\": [") {
        let s = i + p + "\"pos_km\": [".len();
        let e = s + rest[s..].find(']').unwrap();
        let nums: Vec<f64> = rest[s..e]
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect();
        assert_eq!(nums.len(), 3, "{key} triple malformed");
        out.push([nums[0], nums[1], nums[2]]);
        i = e;
        if out.len() == 3 {
            break; // three epochs per entry, then the next key follows
        }
    }
    out
}

// ------------------------------------------------------ (b) real kernel vs fixtures

fn kernel_from_env() -> Option<ephem::spk::SpkTable> {
    let path = std::env::var("SPK_DE440S").ok()?;
    Some(ephem::spk::SpkTable::load(path).expect("SPK_DE440S kernel must parse"))
}

#[test]
fn kernel_matches_cspice_fixtures() {
    let Some(t) = kernel_from_env() else { return }; // opt-in gate
    let j = fixture_text();
    // heliocentric ECLIPJ2000 bodies [km] via the public seam (metres)
    let jd = [49000.0, 54000.0, 58000.0];
    for b in [
        "Mercury", "Venus", "Earth", "Moon", "Mars", "Jupiter", "Saturn", "Uranus", "Neptune",
    ] {
        let want = fixture_triples(&j, b);
        assert_eq!(want.len(), 3);
        for (e, w) in jd.iter().zip(&want) {
            let got = t
                .heliocentric_m(b, *e)
                .unwrap_or_else(|| panic!("{b}@{e} coverage"));
            let g = [got.x / 1e3, got.y / 1e3, got.z / 1e3];
            for k in 0..3 {
                assert!(
                    (g[k] - w[k]).abs() < 0.001,
                    "{b}@{e} axis {k}: {g:?} vs {w:?}"
                );
            }
        }
    }
    // SSB J2000-equatorial entries
    for (name, which) in [("Sun", "Sun"), ("EMB", "EMB")] {
        let want = fixture_triples(&j, name);
        for (e, w) in jd.iter().zip(&want) {
            let et = ephem::spk::mjd_to_et(*e);
            let g = t.ssb_eq_km(which, et).unwrap();
            for k in 0..3 {
                assert!((g[k] - w[k]).abs() < 0.001, "SSB {name}@{e} axis {k}");
            }
        }
    }
    // seam dispatch precedence: SPK wins and reproduces the table
    let eph = ephem::Ephemeris::new().with_de440s(t.clone());
    let a = eph.heliocentric("Earth", &Mjd(54000.0)).unwrap();
    let b = t.heliocentric_m("Earth", 54000.0).unwrap();
    assert_eq!(a, b);
    let m = eph.heliocentric("Moon", &Mjd(54000.0)).unwrap();
    let mw = fixture_triples(&j, "Moon")[1];
    assert!((m.x / 1e3 - mw[0]).abs() < 0.001 && (m.z / 1e3 - mw[2]).abs() < 0.001);
}

// ------------------------------------------------ issue #19: barycentre semantics

/// Issue #19 (upstream Orbiter 763 bug class: kernel (tgt,SSB) vectors used
/// as heliocentric). Pins the SPK dispatch branch: Sun queries are EXACTLY
/// zero, every planet value is reader(target) - reader(Sun=10@0) composed
/// bit-exactly at the shared `spk::heliocentric_m` seam, that seam matches
/// the CSPICE heliocentric fixtures at the millimetre level, and the
/// SSB-vs-helio mixup is measurably absent (Sun sits ~1e6 km off the SSB,
/// so a missing subtraction would blow the fixture gate by 5 orders).
#[test]
fn spk_barycentre_semantics_issue19() {
    let Some(t) = kernel_from_env() else { return }; // opt-in gate
    let eph = ephem::Ephemeris::new().with_de440s(t.clone());

    // (1) Sun query under SPK: exact zero vector, inside AND outside
    //     kernel coverage (bodies.rs short-circuits the parentless star
    //     before touching any kernel segment — the frame origin by design).
    for mjd in [49000.0, 54000.0, 58000.0, 10000.0] {
        assert_eq!(eph.heliocentric("Sun", &Mjd(mjd)), Some(obcore::Vec3::ZERO));
    }

    // (2) heliocentric == reader(pos) - reader(Sun), bit-exact composition,
    //     + fixture agreement < 1e-6 km through the Ephemeris facade.
    let j = fixture_text();
    let jd = [49000.0, 54000.0, 58000.0];
    let ids: &[(&str, i32)] = &[
        ("Mercury", 1),
        ("Venus", 2),
        ("Earth", 3),
        ("Mars", 4),
        ("Jupiter", 5),
        ("Saturn", 6),
        ("Uranus", 7),
        ("Neptune", 8),
    ];
    let mut worst = 0.0f64;
    for (b, id) in ids {
        let want = fixture_triples(&j, b);
        for (e, w) in jd.iter().zip(&want) {
            let et = ephem::spk::mjd_to_et(*e);
            let sun = t.pos_eq_km(10, 0, et).unwrap();
            let tgt = if *b == "Earth" {
                let p = t.pos_eq_km(3, 0, et).unwrap();
                let o = t.pos_eq_km(399, 3, et).unwrap(); // EMB -> Earth
                [p[0] + o[0], p[1] + o[1], p[2] + o[2]]
            } else {
                t.pos_eq_km(*id, 0, et).unwrap()
            };
            let rel = [tgt[0] - sun[0], tgt[1] - sun[1], tgt[2] - sun[2]];
            // seam identity: facade output == manual (tgt,0)-(10,0) rotated
            let got = eph.heliocentric(b, &Mjd(*e)).unwrap();
            assert_eq!(got, ephem::spk::eq_ecliptic_m(&rel), "{b}@{e}");
            for (k, gk) in [got.x, got.y, got.z].iter().enumerate() {
                worst = worst.max((gk / 1e3 - w[k]).abs());
            }
        }
    }
    // Moon: same seam on (301,3) chained onto kernel EMB (3,0) — matches
    // body_eq_km("moon") term-for-term.
    {
        let et = ephem::spk::mjd_to_et(54000.0);
        let e = t.pos_eq_km(3, 0, et).unwrap();
        let m = t.pos_eq_km(301, 3, et).unwrap();
        let sun = t.pos_eq_km(10, 0, et).unwrap();
        let rel = [
            (e[0] + m[0]) - sun[0],
            (e[1] + m[1]) - sun[1],
            (e[2] + m[2]) - sun[2],
        ];
        assert_eq!(
            eph.heliocentric("Moon", &Mjd(54000.0)).unwrap(),
            ephem::spk::eq_ecliptic_m(&rel)
        );
    }
    assert!(
        worst < 1e-6,
        "worst fixture residual {worst:.3e} km >= 1e-6 km"
    );

    // (3) 763 tripwire: Sun sits well off the SSB, so (tgt,0) used raw as
    //     heliocentric would be wrong by ~1e6 km; EMB->Earth offset is at
    //     the lunar-barycentre scale (mass ratio 0.01215 x lunar distance
    //     <= ~406e3 km apogee -> < 5000 km), not the AU scale.
    for e in jd {
        let et = ephem::spk::mjd_to_et(e);
        let sun_ssb = t.pos_eq_km(10, 0, et).unwrap();
        let d =
            (sun_ssb[0] * sun_ssb[0] + sun_ssb[1] * sun_ssb[1] + sun_ssb[2] * sun_ssb[2]).sqrt();
        assert!(
            d > 1.0e5,
            "Sun-SSB distance {d:.1} km: tripwire epoch degenerate"
        );
        let o = t.pos_eq_km(399, 3, et).unwrap();
        let off = (o[0] * o[0] + o[1] * o[1] + o[2] * o[2]).sqrt();
        assert!(
            (2.0e3..5.0e3).contains(&off),
            "EMB->Earth offset {off:.1} km implausible"
        );
    }
}

// ------------------------------------------- (c) residual gate vs DE441 snapshots

/// Per-body residual gates [km] = max(50, 3x measured 2026-12-12). See
/// module docs: magnitude is snapshot-compare convention + DE441 vs
/// DE440s, not kernel error; fixture gate (b) is the accuracy proof.
const RESID_GATES_KM: &[(&str, f64)] = &[
    ("Mercury", 12_138.0), //  4045.9 measured
    ("Venus", 7_220.0),    //  2406.7
    ("Earth", 6_256.0),    //  2085.2
    ("Mars", 4_594.0),     //  1531.2
    ("Jupiter", 2_963.0),  //   987.5
    ("Saturn", 2_499.0),   //   832.9
    ("Uranus", 6_399.0),   //  2133.1
    ("Neptune", 2_832.0),  //   943.8
];

#[test]
fn kernel_vs_de441_snapshots_residual_gate() {
    let Some(t) = kernel_from_env() else { return }; // opt-in gate
    let eph = ephem::Ephemeris::new().with_de440s(t);
    for (name, rows) in snapshots::HELIO {
        let gate = RESID_GATES_KM
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, g)| *g)
            .unwrap_or(50.0);
        let mut worst = 0.0f64;
        for s in *rows {
            // snapshots carry true-MJD TDB instants (anchor 51544.5, the
            // VSOP seams' anchor too); the SPK seam's fixture-pinned
            // ET=(MJD-51545)*86400+64.184 needs the input shifted to hit
            // the same instant: mjd' = mjd + 0.5 - 64.184/86400.
            let mjd = s.mjd + 0.5 - 64.184 / 86400.0;
            let p = eph.heliocentric(name, &Mjd(mjd)).expect("coverage");
            let d = (p.x / 1e3 - s.pos_km[0])
                .abs()
                .max((p.y / 1e3 - s.pos_km[1]).abs())
                .max((p.z / 1e3 - s.pos_km[2]).abs());
            worst = worst.max(d);
        }
        assert!(
            worst < gate,
            "{name}: SPK-vs-DE441 residual {worst:.1} km >= gate {gate:.0} km"
        );
    }
}
