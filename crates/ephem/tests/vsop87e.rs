// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T34: VSOP87E user-supplied data path — synthetic offline tests.
//! No real IMCCE data exists on CI; these tests write hand-picked
//! E-format files to a temp dir, parse them with
//! `ephem::vsop87e::load_vsop87e_dir` and check evaluated positions
//! against hand-computed polynomial values, plus format-error cases.

use ephem::vsop87e::load_vsop87e_dir;
use ephem::Ephemeris;
use obcore::Mjd;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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

const TAG: &str = "#  Test file: the VSOP87E solution for the variable X\n";
/// Every non-test body gets L=B=R=1.0 (one term), harmless but distinct
/// from the embedded VSOP87B values.
const ONE: &str = "0 1.0 0.0 0.0 0.0 0.0 0.0\n";

/// Write a complete 8-body set (all default `ONE`); returns dir.
fn full_set(tag: &str) -> PathBuf {
    let dir = tmpdir(tag);
    for body in ["m3", "v4", "e2", "mar", "jup", "sat", "ura", "nep"] {
        for var in ["l", "b", "r"] {
            fs::write(
                dir.join(format!("{body}_{var}.series")),
                format!("{TAG}{ONE}"),
            )
            .unwrap();
        }
    }
    dir
}

fn overwrite(dir: &Path, name: &str, body: &str) {
    fs::write(dir.join(name), body).unwrap();
}

#[test]
fn synthetic_table_matches_hand_computed_polynomial() {
    let dir = full_set("eval");
    // Mercury L(tau) = 1 + 2*cos(0.5) + 0.5*cos(10*tau)  [7-col records]
    overwrite(
        &dir,
        "m3_l.series",
        &format!(
            "{TAG}{}\
             0 1.0 0.0 0.0 0.0 0.0 0.0\n\
             0 2.0 0.5 0.0 0.0 0.0 0.0\n\
             1 0.5 0.0 10.0 0.0 0.0 0.0\n",
            TAG
        ),
    );
    // B = 0.1 ; R(tau) = 2 + 0.1*cos(2*tau)
    overwrite(
        &dir,
        "m3_b.series",
        &format!("{TAG}0 0.1 0.0 0.0 0.0 0.0 0.0\n"),
    );
    overwrite(
        &dir,
        "m3_r.series",
        &format!("{TAG}0 2.0 0.0 0.0 0.0 0.0 0.0\n1 0.1 0.0 2.0 0.0 0.0 0.0\n"),
    );

    let table = load_vsop87e_dir(&dir).expect("synthetic table must load");
    let eph = Ephemeris::new().with_vsop87e(table);

    // tau = 0.1  ->  MJD = 51544.5 + 365250*0.1
    let mjd = Mjd(51544.5 + 36525.0);
    // Hand-computed with term = A*cos(ALPHA + BETA*tau), series value =
    // sum_tauorder tau^order * (terms): at tau = 0.1,
    //   L = 1 + 2*cos(0.5) + 0.1 * 0.5*cos(1.0)   = 2.7821802390741524 rad
    //   B = 0.1 rad
    //   R = 2 + 0.1 * 0.1*cos(0.2)                = 2.009800665778412 AU
    // x = R cosB cosL * AU etc. (AU = 149597870700 m):
    let (x, y, z) = (
        -280044621935.2877_f64,
        105221772328.43767,
        30016104745.694294,
    );
    let p = eph.heliocentric("Mercury", &mjd).unwrap();
    for (got, want) in [(p.x, x), (p.y, y), (p.z, z)] {
        assert!(
            (got - want).abs() <= want.abs() * 1e-12 + 1e-6,
            "Mercury coordinate mismatch: {got} vs {want}"
        );
    }

    // Default path (no table) is the untouched embedded VSOP87B — must
    // NOT agree with the synthetic mini-series.
    let b = Ephemeris::new();
    let pb = b.heliocentric("Mercury", &mjd).unwrap();
    assert!((pb.x - x).abs() > 1e9, "B default must stay embedded data");

    // The table also feeds the Moon (Earth series + ELP2000 geocentric).
    let moon = eph.heliocentric("Moon", &mjd).unwrap();
    let earth = eph.heliocentric("Earth", &mjd).unwrap();
    let dmoon = (moon - earth).norm();
    assert!(
        (3.5e8..4.2e8).contains(&dmoon),
        "Moon-attached ELP vector must survive table swap: {dmoon}"
    );
    // Synthetic Earth is L=B=R=1.0 rad/AU: sanity vs R*cos() geometry.
    let au = 149597870700.0_f64;
    assert!(
        (earth.norm() - 1.0 * au * 1.0).abs() < 1e3,
        "R=1 AU exactly"
    );
}

#[test]
fn four_column_planet_records_accepted() {
    let dir = full_set("cols4");
    // Classic 4-col (TAU A ALPHA BETA) planet records with E tag: accepted.
    overwrite(&dir, "v4_l.series", &format!("{TAG}0 1.0 0.0 0.0\n"));
    let table = load_vsop87e_dir(&dir).expect("4-column records are the classic column set");
    let eph = Ephemeris::new().with_vsop87e(table);
    // tau=0: L=B=R=1.0 -> same geometry as the ONE rows above.
    let au = 149597870700.0_f64;
    let p = eph.heliocentric("Venus", &Mjd(51544.5)).unwrap();
    assert!((p.norm() - au).abs() < 1e3);
}

#[test]
fn vsop87d_header_rejected_with_reason() {
    let dir = tmpdir("dtag");
    overwrite(
        &dir,
        "nep_l.series",
        "# the VSOP87D solution\n0 1.0 0.0 0.0 0.0 0.0 0.0\n",
    );
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(e.contains("VSOP87D") && e.contains("fixed equinox"), "{e}");
}

#[test]
fn missing_theory_tag_rejected() {
    let dir = full_set("notag");
    overwrite(&dir, "jup_r.series", "0 1.0 0.0 0.0 0.0 0.0 0.0\n");
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(e.contains("no VSOP87 theory tag"), "{e}");
    assert!(e.contains("jup_r.series"), "error must name the file: {e}");
}

#[test]
fn malformed_record_precise_error() {
    let dir = full_set("badrec");
    overwrite(
        &dir,
        "sat_b.series",
        &format!("{TAG}0 1.0 0.0 0.0 0.0 0.0\n"), // 6 columns
    );
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(e.contains("sat_b.series:2"), "expected file:line: {e}");
    assert!(e.contains("4 (TAU A ALPHA BETA) or 7"), "{e}");
    assert!(e.contains("got 6"), "{e}");

    // Non-numeric field also names file:line.
    let dir2 = full_set("badnum");
    overwrite(
        &dir2,
        "sat_b.series",
        &format!("{TAG}0 1.0e 0.0 0.0 0.0 0.0 0.0\n"),
    );
    let e = load_vsop87e_dir(&dir2).unwrap_err();
    assert!(
        e.contains("sat_b.series:2") && e.contains("non-numeric"),
        "{e}"
    );
}

#[test]
fn nonzero_pq_marks_satellite_series_error() {
    let dir = full_set("satpq");
    overwrite(
        &dir,
        "ura_r.series",
        &format!("{TAG}0 1.0 0.0 0.0 0.0 1.0 0.0\n"),
    );
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(e.contains("satellite series not supported"), "{e}");
}

#[test]
fn incomplete_set_and_duplicates_error() {
    let dir = full_set("incomplete");
    fs::remove_file(dir.join("nep_r.series")).unwrap();
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(
        e.contains("incomplete VSOP87E set") && e.contains("Neptune"),
        "{e}"
    );

    overwrite(&dir, "nep_r.series", &format!("{TAG}{ONE}"));
    overwrite(&dir, "mercury_r.series", &format!("{TAG}{ONE}")); // alias dup
    let e = load_vsop87e_dir(&dir).unwrap_err();
    assert!(e.contains("duplicate series file for Mercury"), "{e}");
}
