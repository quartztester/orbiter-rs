// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T35: VSOP87E loader against the REAL IMCCE E5 file format.
//! Synthetic offline tests write hand-built `VSOP87E.<body>` files (real
//! header/term record layout) to a temp dir, parse them with
//! `ephem::vsop87e::load_vsop87e_dir` and check evaluated heliocentric
//! positions (planet series minus Sun series) against hand-computed
//! values, plus format-error cases.
//!
//! The real-data test (d) is env-gated on `VSOP87E_DIR` (directory of
//! downloaded IMCCE files); it skips cleanly on CI.

#[path = "parity_snapshots.rs"]
mod snapshots;

use ephem::vsop87e::load_vsop87e_dir;
use ephem::Ephemeris;
use obcore::Mjd;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const AU: f64 = 149_597_870_700.0;

fn tmpdir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!(
        "orbiter-vsop87e-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&p).unwrap();
    p
}

/// Real IMCCE header record for one series.
fn hdr(body: &str, ic: u32, alpha: u32, nterms: u32) -> String {
    format!(
        " VSOP87 VERSION E5   {body:<9} VARIABLE {ic} (XYZ)       *T**{alpha} {nterms:>5} TERMS    \
         BARYCENTRIC  DYNAMICAL ECLIPTIC AND EQUINOX J2000\n"
    )
}

/// Header record with an arbitrary theory tag (for E/D/A rejection cases).
fn hdr_tag(tag: &str, body: &str, ic: u32, alpha: u32, nterms: u32) -> String {
    format!(
        " VSOP87 VERSION {tag:<2}   {body:<9} VARIABLE {ic} (XYZ)       *T**{alpha} {nterms:>5} \
         TERMS    BARYCENTRIC  DYNAMICAL ECLIPTIC AND EQUINOX J2000\n"
    )
}

/// One term record: packed `iv ib ic it`, rank, `nfreq` frequency
/// integers, then reals S K A B C (only A B C are used).
fn term(packed: u32, rank: u32, nfreq: u32, a: f64, b: f64, c: f64) -> String {
    format!(
        " {packed:4} {rank:4} {}  0.00000000000  0.00000000000 {a:14.11} {b:13.11} {c:19.11}\n",
        "  0".repeat(nfreq as usize)
    )
}

/// Default body file: one X0 series with a single zero term -> position
/// (0,0,0). Harmless baseline for bodies under test.
fn default_file(body: &str, ib: u32) -> String {
    format!(
        "{}{}",
        hdr(body, 1, 0, 1),
        term(5000 + ib * 100 + 10, 1, 13, 0.0, 0.0, 0.0)
    )
}

/// Write a complete set (8 planets + Sun, all zero); returns dir.
fn full_set(tag: &str) -> PathBuf {
    let dir = tmpdir(tag);
    for (ext, body, ib) in [
        ("mer", "MERCURY", 1),
        ("ven", "VENUS", 2),
        ("ear", "EARTH", 3),
        ("mar", "MARS", 4),
        ("jup", "JUPITER", 5),
        ("sat", "SATURN", 6),
        ("ura", "URANUS", 7),
        ("nep", "NEPTUNE", 8),
        ("sun", "SUN", 9),
    ] {
        fs::write(dir.join(format!("VSOP87E.{ext}")), default_file(body, ib)).unwrap();
    }
    dir
}

fn overwrite(dir: &Path, name: &str, body: &str) {
    fs::write(dir.join(name), body).unwrap();
}

/// (a) Hand-built mini table incl. an alpha=1 series and a nonzero Sun:
/// evaluated X/Y/Z must match hand-computed values to <=1e-12 relative.
#[test]
fn synthetic_table_matches_hand_computed_positions() {
    let dir = full_set("eval");
    // Mercury (ib=1):
    //   X(tau) = 1 + 2*cos(0.5) + tau * 0.5*cos(10*tau)      (two X0 terms, one X1)
    //   Y(tau) = 0.25*cos(1.0) + tau * 0.1*cos(3*tau)
    //   Z(tau) = 0.125*cos(2.0)
    let mer = format!(
        "{}{}{}{}{}{}{}{}{}{}{}",
        hdr("MERCURY", 1, 0, 2),
        term(5110, 1, 13, 1.0, 0.0, 0.0),
        term(5110, 2, 13, 2.0, 0.5, 0.0),
        hdr("MERCURY", 1, 1, 1),
        term(5111, 1, 13, 0.5, 0.0, 10.0),
        hdr("MERCURY", 2, 0, 1),
        term(5120, 1, 13, 0.25, 1.0, 0.0),
        hdr("MERCURY", 2, 1, 1),
        term(5121, 1, 13, 0.1, 0.0, 3.0),
        hdr("MERCURY", 3, 0, 1),
        term(5130, 1, 13, 0.125, 2.0, 0.0),
    );
    overwrite(&dir, "VSOP87E.mer", &mer);
    // Sun (ib=9): constant X offset 0.001 AU -> subtracted from planets.
    let sun = format!(
        "{}{}",
        hdr("SUN", 1, 0, 1),
        term(5910, 1, 13, 0.001, 0.0, 0.0)
    );
    overwrite(&dir, "VSOP87E.sun", &sun);

    let table = load_vsop87e_dir(&dir).expect("synthetic E5 table must load");
    let eph = Ephemeris::new().with_vsop87e(table);

    // tau = T = 0.1 -> MJD = 51544.5 + 365250*0.1
    let mjd = Mjd(51544.5 + 36525.0);
    // Hand-computed (AU * AU_M), incl. the -0.001 AU Sun subtraction:
    //   X = (1 + 2*cos(0.5) + 0.1*0.5*cos(1.0) - 0.001) AU
    //   Y = (0.25*cos(1.0) + 0.1*0.1*cos(0.3)) AU
    //   Z = 0.125*cos(2.0) AU
    let (x, y, z) = (
        416_058_641_798.41016_f64,
        21_636_181_668.795498,
        -7_781_835_080.749181,
    );
    let p = eph.heliocentric("Mercury", &mjd).unwrap();
    for (got, want) in [(p.x, x), (p.y, y), (p.z, z)] {
        assert!(
            (got - want).abs() <= want.abs() * 1e-12,
            "Mercury coordinate mismatch: {got} vs {want}"
        );
    }

    // Sun-subtraction bookkeeping: Earth (zero series) sits at -r_sun.
    let e = eph.heliocentric("Earth", &mjd).unwrap();
    assert!(
        (e.x + 0.001 * AU).abs() <= 0.001 * AU * 1e-12,
        "Earth must equal (zero - sun): x={}",
        e.x
    );
    // The Moon path keeps its ELP2000 geocentric vector on top of the
    // table's Earth even in rectangular mode.
    let moon = eph.heliocentric("Moon", &mjd).unwrap();
    let dmoon = (moon - e).norm();
    assert!(
        (3.5e8..4.2e8).contains(&dmoon),
        "Moon-attached ELP vector must survive table swap: {dmoon}"
    );
    // Default path (no table) is the untouched embedded VSOP87B.
    let pb = Ephemeris::new();
    let q = pb.heliocentric("Mercury", &mjd).unwrap();
    assert!((q.x - x).abs() > 1e9, "B default must stay embedded data");
}

/// (b) 12-integer legacy term records (tag `E`, 1996 files) and 13-int
/// E5 records both parse; 11 integers -> precise error.
#[test]
fn frequency_column_count_detects_12_and_13_accepts_both_rejects_11() {
    let dir = full_set("cols");
    // Legacy 12-column file (original E tag, tag "E" without the 5).
    let ven = format!(
        "{}{}{}{}",
        hdr_tag("E", "VENUS", 1, 0, 1),
        term(5210, 1, 12, 0.5, 0.25, 0.0),
        hdr_tag("E", "VENUS", 2, 0, 1),
        term(5220, 1, 12, 0.0, 0.0, 0.0),
    );
    overwrite(&dir, "VSOP87E.ven", &ven);
    let table = load_vsop87e_dir(&dir).expect("12-column legacy + 13-column E5 must both load");
    let eph = Ephemeris::new().with_vsop87e(table);
    // tau = 0: X = 0.5*cos(0.25) AU.
    let p = eph.heliocentric("Venus", &Mjd(51544.5)).unwrap();
    let want = 0.5_f64.mul_add(0.25f64.cos(), 0.0) * AU;
    assert!(
        (p.x - want).abs() <= want * 1e-12,
        "Venus X {} vs {want}",
        p.x
    );

    // 11 frequency columns -> precise file:line error naming the counts.
    let bad = format!(
        "{}{}",
        hdr("VENUS", 1, 0, 1),
        term(5210, 1, 11, 0.0, 0.0, 0.0)
    );
    overwrite(&dir, "VSOP87E.ven", &bad);
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(e.contains("VSOP87E.ven:2"), "expected file:line: {e}");
    assert!(
        e.contains(
            "expected 12 (original 1996 files) or 13 (E5 revision) frequency columns, \
                    found 11"
        ),
        "{e}"
    );
}

/// (c) Missing Sun -> precise REQUIRED error; missing planet listed;
/// `VSOP87D` rejected (wrong variables AND wrong frame); other non-E
/// tags rejected.
#[test]
fn missing_files_and_rejected_theory_tags_error_precisely() {
    let dir = full_set("nosun");
    fs::remove_file(dir.join("VSOP87E.sun")).unwrap();
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(e.contains("missing: Sun"), "{e}");
    assert!(e.contains("VSOP87E.sun is REQUIRED"), "{e}");

    let dir = full_set("nonep");
    fs::remove_file(dir.join("VSOP87E.nep")).unwrap();
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(
        e.contains("incomplete VSOP87E set, missing: Neptune"),
        "{e}"
    );

    let dir = full_set("dtag");
    let d = format!(
        "{}{}",
        hdr_tag("D", "URANUS", 1, 0, 1),
        term(5710, 1, 13, 0.0, 0.0, 0.0)
    );
    overwrite(&dir, "VSOP87E.ura", &d);
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(
        e.contains("VSOP87D") && e.contains("wrong variables AND wrong frame"),
        "{e}"
    );

    let dir = full_set("atag");
    let a = format!(
        "{}{}",
        hdr_tag("A", "URANUS", 1, 0, 1),
        term(5710, 1, 13, 0.0, 0.0, 0.0)
    );
    overwrite(&dir, "VSOP87E.ura", &a);
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(e.contains("unsupported theory tag \"A\""), "{e}");
}

/// (d) REAL IMCCE data (env-gated): all 8 planets at the SAME 25 DE441
/// epochs as tests/parity.rs. Prints B-vs-E residuals side by side and
/// asserts each body's E residual stays under that body's B-path gate
/// (E can only improve; a regression shows up as a failing assert with
/// the measured numbers printed). Also asserts the barycentric frame:
/// |r_sun| must stay below 0.01 AU (Sun orbits the barycentre inside the
/// solar disc-ish; a frame/units bug is orders of magnitude off).
#[test]
fn real_imcce_vsop87e_vs_de441() {
    let Some(dir) = std::env::var_os("VSOP87E_DIR") else {
        println!("VSOP87E_DIR unset — skipping real IMCCE VSOP87E test");
        return;
    };
    let table = load_vsop87e_dir(&dir).expect("real IMCCE VSOP87E files must load");
    let eph_e = Ephemeris::new().with_vsop87e(table.clone());
    let eph_b = Ephemeris::new();

    // Frame sanity: Sun barycentric offset magnitude, all epochs.
    let mut sun_max_au = 0.0f64;
    for (_, rows) in snapshots::HELIO {
        for w in rows.iter() {
            let r = table.barycentric_m("Sun", w.mjd).unwrap().norm() / AU;
            sun_max_au = sun_max_au.max(r);
        }
    }
    println!("frame sanity: max |r_sun| = {sun_max_au:.6} AU (gate 0.01 AU)");
    assert!(
        sun_max_au <= 0.01,
        "Sun barycentric offset {sun_max_au:.6} AU — frame/units/subtraction bug"
    );

    // Per-body B-path gates from tests/parity.rs (pos km / vel m/s).
    let gates: &[(&str, f64, f64)] = &[
        ("Mercury", 4.8e3, 5.0),
        ("Venus", 2.9e3, 0.95),
        ("Earth", 2.5e3, 0.5),
        ("Mars", 1.8e3, 0.2),
        ("Jupiter", 6.0e2, 2.8),
        ("Saturn", 2.7e3, 1.7),
        ("Uranus", 2.4e4, 0.45),
        ("Neptune", 4.6e4, 1.2),
    ];
    println!("real VSOP87E vs DE441 (25 epochs, same grid as parity.rs)");
    println!("body       B max err   E max err    gate km  |  vel B     vel E    gate m/s");
    for (name, rows) in snapshots::HELIO {
        let name: &str = name;
        let (_, gp, gv) = gates.iter().find(|e| e.0 == name).unwrap();
        let (mut db, mut de, mut vb, mut ve) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for w in rows.iter() {
            let mjd = Mjd(w.mjd);
            for (eph, acc) in [(&eph_b, &mut db), (&eph_e, &mut de)] {
                let p = eph.heliocentric(name, &mjd).unwrap();
                let d = [
                    p.x / 1e3 - w.pos_km[0],
                    p.y / 1e3 - w.pos_km[1],
                    p.z / 1e3 - w.pos_km[2],
                ];
                *acc = acc.max((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt());
            }
            for (eph, acc) in [(&eph_b, &mut vb), (&eph_e, &mut ve)] {
                let v = eph.heliocentric_velocity(name, &mjd).unwrap();
                let d = [
                    v.x - 1e3 * w.vel_km_s[0],
                    v.y - 1e3 * w.vel_km_s[1],
                    v.z - 1e3 * w.vel_km_s[2],
                ];
                *acc = acc.max((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt());
            }
            // Frame tripwire on the E path (same class as parity.rs Earth).
            if name == "Earth" {
                let p = eph_e.heliocentric("Earth", &mjd).unwrap();
                let m = [p.x / 1e3, p.y / 1e3, p.z / 1e3];
                let (mm, ss): (f64, f64) = (
                    (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt(),
                    (w.pos_km[0].powi(2) + w.pos_km[1].powi(2) + w.pos_km[2].powi(2)).sqrt(),
                );
                let cos =
                    (m[0] * w.pos_km[0] + m[1] * w.pos_km[1] + m[2] * w.pos_km[2]) / (mm * ss);
                assert!(
                    cos > 0.999999,
                    "E path Earth cos = {cos:.9} — frame mismatch"
                );
            }
        }
        println!(
            "{name:<9} {db:>10.1} km {de:>10.1} km {gp:>10.0}  | {vb:>7.3}  {ve:>7.3}  {gv:>6.2}"
        );
        assert!(
            de <= *gp,
            "{name}: E pos err {de:.1} km > B-path gate {gp:.0} km"
        );
        assert!(
            ve <= *gv,
            "{name}: E vel err {ve:.3} m/s > B-path gate {gv:.2} m/s"
        );
    }
}
