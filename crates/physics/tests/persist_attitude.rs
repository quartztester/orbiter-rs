// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T32 attitude persistence: `AROT`/`VROT` records survive
//! `to_scn_text → parse → from_scn_text`, dock links restore over a
//! non-identity attitude, and post-reload free evolution tracks a no-save
//! control run. Fixture: `tests/fixtures/upstream_iss.scn` (see
//! `docking.rs`).

use obcore::{Mjd, Quat, Vec3};
use physics::{
    bridge::{self, DockPair},
    persist,
    vessel::{quat_conj, quat_mul, RcsInput, VesselConfig, VesselSim},
    Primary,
};

fn scenario() -> scn::Scenario {
    let path = format!(
        "{}/../../tests/fixtures/upstream_iss.scn",
        env!("CARGO_MANIFEST_DIR")
    );
    scn::parse_file(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn earth_primary() -> Primary {
    Primary::from_body(planetary::sol().lookup("Earth").unwrap())
}

/// (parent ISS, child STS-101 docked, mjd), same bridge path as T30/T31.
fn docked_pair() -> (VesselSim, VesselSim, Mjd) {
    let sc = scenario();
    let mjd = sc.environment.date.unwrap_or(Mjd(0.0));
    let states = bridge::initial_states(&sc, &planetary::sol(), &mjd);
    let get = |n: &str| states.iter().find(|(s, _)| s == n).unwrap().1;
    let primary = earth_primary();
    let parent = VesselSim::orbital(VesselConfig::default(), primary, get("ISS"));
    let mut child = VesselSim::orbital(VesselConfig::default(), primary, get("STS-101"));
    let links = bridge::dock_links(&sc);
    assert_eq!(
        links,
        vec![DockPair {
            vessel: "STS-101".into(),
            partner: "ISS".into(),
            own_port: "0".into(),
            partner_port: "1".into(),
        }]
    );
    let d = &links[0];
    child.dock_to(&parent, &d.partner, &d.own_port, &d.partner_port);
    (parent, child, mjd)
}

fn step_pair(parent: &mut VesselSim, child: &mut VesselSim, dt: f64, seconds: f64) {
    for _ in 0..(seconds / dt) as usize {
        parent.step(dt);
        child.step(dt);
        child.apply_dock(parent);
    }
}

fn sep_error(parent: &VesselSim, child: &VesselSim) -> f64 {
    let d0 = child.dock.as_ref().expect("docked").d_off;
    ((child.state.pos - parent.state.pos) - parent.att().to_mat3() * d0).norm()
}

/// Quaternion distance, sign-invariant (q and -q are the same rotation).
fn quat_err(a: Quat, b: Quat) -> f64 {
    let direct = (a.v - b.v).norm().max((a.s - b.s).abs());
    let flipped = (a.v + b.v).norm().max((a.s + b.s).abs());
    direct.min(flipped)
}

/// Quaternion angle distance between two attitudes, sign-invariant:
/// `2 * atan2(|vec(conj(a)*b)|, |scalar(conj(a)*b)|)`.
fn quat_angle(a: Quat, b: Quat) -> f64 {
    let d = quat_mul(quat_conj(a), b);
    2.0 * d.v.norm().atan2(d.s.abs())
}

fn take(sims: &mut Vec<(String, VesselSim)>, name: &str) -> VesselSim {
    let i = sims.iter().position(|(n, _)| n == name).unwrap();
    sims.swap_remove(i).1
}

#[test]
fn attitude_survives_docked_save_reload_and_free_evolution() {
    let (mut parent, mut child, mjd0) = docked_pair();

    // 15 s RCS attitude maneuver on the parent (child follows rigidly),
    // then cutoff so the post-reload window is true free evolution.
    parent.rcs_input = RcsInput(RcsInput::UP | RcsInput::RIGHT);
    step_pair(&mut parent, &mut child, 1.0, 15.0);
    parent.rcs_input = RcsInput(0);
    step_pair(&mut parent, &mut child, 1.0, 1.0);

    // attitude must be decidedly non-identity (else the test proves nothing)
    let q_p = parent.att();
    assert!(
        quat_err(q_p, Quat::IDENTITY) > 1e-3,
        "maneuver left identity attitude: {q_p:?}"
    );
    assert!(
        parent.omega.length() > 1e-3,
        "no residual rate: {:?}",
        parent.omega
    );
    let q_c = child.att();
    assert!(
        quat_err(q_c, Quat::IDENTITY) > 1e-3,
        "child identity: {q_c:?}"
    );

    // no-save control: same state integrated without a persist round-trip
    let (mut ctrl_p, mut ctrl_c) = (parent.clone(), child.clone());

    let mjd1 = Mjd(mjd0.0 + 16.0 / 86400.0);
    let text = persist::to_scn_text(
        &[("ISS", "Earth", &parent), ("STS-101", "Earth", &child)],
        mjd1,
        Some("ISS"),
    );
    // one AROT per vessel; VROT present on both (child rate = parent rate
    // through the rigid link, above the 1e-8 rad^2/s^2 write threshold)
    assert_eq!(text.matches("AROT").count(), 2, "text:\n{text}");
    assert_eq!(text.matches("VROT").count(), 2, "text:\n{text}");

    let mut sims = persist::from_scn_text(&text, &planetary::sol(), VesselConfig::default())
        .expect("from_scn_text");
    let mut parent2 = take(&mut sims, "ISS");
    let mut child2 = take(&mut sims, "STS-101");

    // (1) attitude + rate restored
    let dq_p = quat_err(parent2.att(), q_p);
    let dq_c = quat_err(child2.att(), q_c);
    println!("quat round-trip error: ISS {dq_p:.3e}, STS-101 {dq_c:.3e}");
    assert!(dq_p < 1e-9, "parent quat drifted {dq_p:.3e} across reload");
    assert!(dq_c < 1e-9, "child quat drifted {dq_c:.3e} across reload");
    let dw_p = (parent2.omega - parent.omega).norm();
    println!("omega round-trip error {dw_p:.3e} rad/s");
    assert!(dw_p < 1e-12, "omega drifted {dw_p:.3e} rad/s");

    // (2) dock link still restores over a non-identity attitude (T31 path)
    assert!(child2.is_docked(), "reloaded child must be docked");
    let link0 = child.dock.as_ref().unwrap();
    let link2 = child2.dock.as_ref().unwrap();
    let d_err = (link2.d_off - link0.d_off).norm();
    let qo_err = quat_err(link2.q_off, link0.q_off);
    println!("dock link reload: d_off err {d_err:.3e} m, q_off err {qo_err:.3e}");
    assert!(d_err < 1e-9 && qo_err < 1e-9, "dock link drifted");

    // (3) 600 s post-reload: rigid separation + free attitude evolution
    //     must track the no-save control run
    step_pair(&mut parent2, &mut child2, 10.0, 600.0);
    step_pair(&mut ctrl_p, &mut ctrl_c, 10.0, 600.0);
    let sep = sep_error(&parent2, &child2);
    println!(
        "post-reload rigid separation error {sep:.3e} m @ t={:.0} s",
        parent2.t
    );
    assert!(sep < 1e-6, "post-reload separation error {sep:.3e} m");

    // Measured divergence reloaded-vs-control over 600 s: 4.9e-12 rad
    // (quat), 9.7e-15 rad/s (omega). Gate 1e-6 rad keeps ~5 orders of
    // margin for forward-Euler divergence growth.
    let ea = quat_angle(parent2.att(), ctrl_p.att());
    let eb = quat_angle(child2.att(), ctrl_c.att());
    println!(
        "600 s attitude divergence reloaded-vs-control: ISS {ea:.3e} rad, STS-101 {eb:.3e} rad"
    );
    assert!(ea < 1e-6, "parent free evolution diverged {ea:.3e} rad");
    assert!(eb < 1e-6, "child free evolution diverged {eb:.3e} rad");
    let ew = (parent2.omega - ctrl_p.omega).norm();
    println!("600 s omega divergence {ew:.3e} rad/s");
    assert!(ew < 1e-6, "free rotation diverged {ew:.3e} rad/s");
}

#[test]
fn saved_text_attitude_matches_upstream_arot_semantics() {
    // A sim loaded from the upstream fixture (AROT 110 -10 80 on ISS) must
    // hand the same attitude back out on save: text-level check of the
    // exact degrees round-trip, incl. the sign convention.
    let mut sims =
        persist::from_scn_text(&scenario_raw(), &planetary::sol(), VesselConfig::default())
            .unwrap();
    let iss = take(&mut sims, "ISS");
    // fixture AROT 110.00 -10.00 80.00 deg -> quat via upstream matrix formula
    let d = std::f64::consts::PI / 180.0;
    let want = Quat::from_euler_arot(Vec3::new(110.0 * d, -10.0 * d, 80.0 * d));
    assert!(quat_err(iss.att(), want) < 1e-12, "loaded quat {iss:?}");
    let text = iss.to_scn_text("ISS", "Earth", Mjd(52000.0));
    let line = text.lines().find(|l| l.trim().starts_with("AROT")).unwrap();
    let vals: Vec<f64> = line
        .split_whitespace()
        .skip(1)
        .map(|t| t.parse().unwrap())
        .collect();
    let e = Vec3::new(vals[0], vals[1], vals[2]);
    assert!(
        (e - Vec3::new(110.0, -10.0, 80.0)).norm() < 1e-9,
        "AROT line: {line}"
    );
}

fn scenario_raw() -> String {
    let path = format!(
        "{}/../../tests/fixtures/upstream_iss.scn",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).unwrap()
}
