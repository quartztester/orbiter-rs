// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T37: bridge support for legacy `ELEMENTS` vessel blocks (unblocks 30 of
//! 139 Orbiter 2024 scenarios). Synthetic text tests always run; the
//! real-file tests read /root/data/orbiter2024/scenarios_staged and skip
//! cleanly (print a note) when that directory does not exist (CI-safe).

use obcore::Mjd;
use physics::bridge;

const STAGED_DIR: &str = "/root/data/orbiter2024/scenarios_staged";

/// Synthetic `ELEMENTS` block on a bare-name vessel: resolved at the
/// scenario date, epoch-offset advanced by the Kepler mean-anomaly rate.
fn synthetic_scenario() -> scn::Scenario {
    scn::parse_str(concat!(
        "BEGIN_ENVIRONMENT\n",
        "  System Sol\n",
        "  Date MJD 51982.12678799\n",
        "END_ENVIRONMENT\n",
        "BEGIN_SHIPS\n",
        "ISS\n",
        "  STATUS Orbiting Earth\n",
        "  ELEMENTS 6734918.9 0.00090 74.51300 169.03400 328.27205 361.47656 51982.10678799\n",
        "END\n",
        "END_SHIPS\n",
    ))
    .unwrap()
}

#[test]
fn elements_vessel_resolves_through_bridge() {
    let sc = synthetic_scenario();
    let mjd = sc.environment.date.unwrap();
    let sol = planetary::sol();
    let states = bridge::initial_states(&sc, &sol, &mjd);
    assert_eq!(states.len(), 1, "bare-name ELEMENTS vessel must resolve");
    let (name, st) = &states[0];
    assert_eq!(name, "ISS");
    let earth = sol.lookup("Earth").unwrap();
    let (a, e) = (6734918.9f64, 0.0009f64);
    let r = st.pos.norm();
    assert!(
        r >= a * (1.0 - e) * (1.0 - 1e-9) && r <= a * (1.0 + e) * (1.0 + 1e-9),
        "|r| = {r:.1} outside a(1±e) = [{} , {}]",
        a * (1.0 - e),
        a * (1.0 + e)
    );
    let v_viva = (earth.mu * (2.0 / r - 1.0 / a)).sqrt();
    assert!(
        (st.speed() - v_viva).abs() / v_viva < 1e-9,
        "vis-viva: |v| = {} vs {v_viva}",
        st.speed()
    );
    // Not the 300 km fallback circle (fallback sits exactly on +X).
    assert!(
        st.pos.y.abs() > 1e3 || st.pos.z.abs() > 1e3,
        "fallback? {st:?}"
    );
}

#[test]
fn elements_epoch_advance_moves_the_vessel() {
    // Same scenario two orbital periods + a third of a period apart: the
    // mean-anomaly advance must actually move the state, and 2 full periods
    // must return it to the epoch+0.12-day position (unperturbed Kepler).
    let sc = synthetic_scenario();
    let mjd0 = sc.environment.date.unwrap();
    let s0 = bridge::initial_states(&sc, &planetary::sol(), &mjd0)
        .remove(0)
        .1;
    let a = 6734918.9f64;
    let period_days = (std::f64::consts::TAU
        * (a * a * a / planetary::sol().lookup("Earth").unwrap().mu).sqrt())
        / 86400.0;
    let s_after = bridge::initial_states(&sc, &planetary::sol(), &Mjd(mjd0.0 + 2.0 * period_days))
        .remove(0)
        .1;
    let drift = (s_after.pos - s0.pos).norm();
    assert!(
        drift < 1.0,
        "2 periods must return to start, drift = {drift} m"
    );
    let s_moved = bridge::initial_states(&sc, &planetary::sol(), &Mjd(mjd0.0 + period_days / 3.0))
        .remove(0)
        .1;
    assert!((s_moved.pos - s0.pos).norm() > 1e6, "epoch offset ignored?");
}

#[test]
fn rpos_rvel_still_wins_over_elements() {
    let sc = scn::parse_str(concat!(
        "BEGIN_SHIPS\n",
        "V1:Mir\n",
        "  STATUS Orbiting Earth\n",
        "  RPOS 6800000 0 0\n",
        "  RVEL 0 7663 0\n",
        "  ELEMENTS 9999999 0.5 10 20 30 40 51982.0\n",
        "END\n",
        "END_SHIPS\n",
    ))
    .unwrap();
    let st = bridge::initial_states(&sc, &planetary::sol(), &Mjd(51982.0))
        .remove(0)
        .1;
    assert_eq!(st.pos.x, 6800000.0, "RPOS must take precedence");
}

/// Assertions shared by the real-file tests: every vessel that carries an
/// ELEMENTS line and `STATUS Orbiting` must yield a bridge state whose |r|
/// sits inside a(1±e) (few-% band check) and whose |v| matches vis-viva
/// around the *status body* to 0.1 %. Prints the vis-viva table.
fn check_staged_file(fname: &str) {
    let path = format!("{STAGED_DIR}/{fname}");
    let sc = scn::parse_file(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mjd = sc
        .environment
        .date
        .unwrap_or_else(|| panic!("{fname}: no scenario date"));
    let sol = planetary::sol();
    let states = bridge::initial_states(&sc, &sol, &mjd);
    let mut checked = 0;
    println!("== {fname} (date MJD {})", mjd.0);
    for v in &sc.vessels {
        let Some(el) = v.elements else { continue };
        let body_name = v
            .status
            .as_ref()
            .and_then(|s| s.text.as_deref())
            .and_then(|t| t.split_whitespace().nth(1))
            .expect("ELEMENTS implies Orbiting <body>");
        let body = sol.lookup(body_name).expect(body_name);
        let (_, st) = states
            .iter()
            .find(|(n, _)| *n == v.name)
            .unwrap_or_else(|| panic!("{}: no bridge state", v.name));
        let r = st.pos.norm();
        let v_viva = (body.mu * (2.0 / r - 1.0 / el.a)).sqrt();
        let rel = (st.speed() - v_viva).abs() / v_viva;
        println!(
            "{:<12} {:<6} a={:>10.1}  |r|={:>10.1}  |v|={:>8.1}  v_viva={:>8.1}  rel={:.2e}",
            v.name,
            body_name,
            el.a,
            r,
            st.speed(),
            v_viva,
            rel
        );
        assert!(
            r >= el.a * (1.0 - el.e) * 0.97 && r <= el.a * (1.0 + el.e) * 1.03,
            "{}: |r| = {r:.1} far outside a(1±e) = [{}, {}]",
            v.name,
            el.a * (1.0 - el.e),
            el.a * (1.0 + el.e)
        );
        assert!(rel < 1e-3, "{}: vis-viva rel = {rel:.3e}", v.name);
        checked += 1;
    }
    assert!(checked > 0, "{fname}: no ELEMENTS vessels seen");
}

fn staged_available() -> bool {
    std::path::Path::new(STAGED_DIR).is_dir()
}

#[test]
fn staged_demo_earth() {
    if !staged_available() {
        eprintln!("skipping: {STAGED_DIR} not present (CI-safe)");
        return;
    }
    check_staged_file("Demo__Earth.scn");
}

#[test]
fn staged_atlantis_in_orbit() {
    if !staged_available() {
        eprintln!("skipping: {STAGED_DIR} not present (CI-safe)");
        return;
    }
    check_staged_file("Navigation__Space Physics__Atlantis in orbit.scn");
}

#[test]
fn staged_dg_mk4_in_orbit() {
    if !staged_available() {
        eprintln!("skipping: {STAGED_DIR} not present (CI-safe)");
        return;
    }
    check_staged_file("Delta-glider__DG Mk4 in orbit.scn");
}
