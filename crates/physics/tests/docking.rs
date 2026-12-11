// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T30 docking rigidity v0: DOCKINFO-driven rigid attachment through the
//! bridge + `VesselSim` dock state. Fixture: `tests/fixtures/upstream_iss.scn`
//! (STS-101 Atlantis docked to ISS; both `STATUS Orbiting Earth` with
//! RPOS/RVEL ~21 m apart and identical RVEL).

use obcore::{Mjd, Vec3};
use physics::{
    bridge::{self, DockPair},
    vessel::{quat_conj, quat_mul},
    BurnDir, Primary, VesselConfig, VesselSim,
};

const MU_EARTH: f64 = 3.986004418e14;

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

/// (parent ISS, child STS-101 docked to it) at the scenario initial states.
fn docked_pair() -> (VesselSim, VesselSim) {
    let sc = scenario();
    let mjd = sc.environment.date.unwrap_or(Mjd(0.0));
    let states = bridge::initial_states(&sc, &planetary::sol(), &mjd);
    let get = |n: &str| states.iter().find(|(s, _)| s == n).unwrap().1;
    let primary = earth_primary();
    let parent = VesselSim::orbital(VesselConfig::default(), primary, get("ISS"));
    let mut child = VesselSim::orbital(VesselConfig::default(), primary, get("STS-101"));
    // dock links must come from the scenario, names exactly as in DOCKINFO
    assert_eq!(
        bridge::dock_links(&sc),
        vec![DockPair {
            vessel: "STS-101".into(),
            partner: "ISS".into(),
            own_port: "0".into(),
            partner_port: "1".into(),
        }],
        "reciprocal DOCKINFO records dedupe to one directed edge"
    );
    child.dock_to(&parent, "ISS", "0", "1");
    (parent, child)
}

fn kepler_period(state: obcore::BodyState) -> f64 {
    let (r, v) = (state.pos.norm(), state.vel.norm());
    let a = 1.0 / (2.0 / r - v * v / MU_EARTH);
    std::f64::consts::TAU * (a * a * a / MU_EARTH).sqrt()
}

/// One full step loop: parent integrates freely, child is partner-derived
/// (the coupling contract documented on `DockLink`).
fn step_pair(parent: &mut VesselSim, child: &mut VesselSim, dt: f64, seconds: f64) {
    for _ in 0..(seconds / dt) as usize {
        parent.step(dt);
        child.step(dt); // kinematic while docked
        child.apply_dock(parent);
    }
}

#[test]
fn docked_pair_is_rigid_over_one_orbit() {
    let (mut parent, mut child) = docked_pair();
    let d0 = child.dock.as_ref().expect("dock link captured").d_off;
    let q_off0 = child.dock.as_ref().unwrap().q_off;
    let t = kepler_period(parent.state);
    let dt = 10.0;

    for mark in [t / 2.0, t] {
        let elapsed = mark - parent.t;
        step_pair(&mut parent, &mut child, dt, elapsed);
        // separation |r_A - r_I - R_I*d0| — rigid to float round-off
        let r_i = parent.att().to_mat3() * d0;
        let sep = ((child.state.pos - parent.state.pos) - r_i).norm();
        println!("t={:.0} s: rigid separation error {sep:.3e} m", parent.t);
        assert!(
            sep < 1e-6,
            "t={:.0}s: separation error {sep:.3e} m",
            parent.t
        );
        // velocity rigidity: v_dock - v_p == R_p (omega x d_off) == 0 here
        assert!(
            (child.state.vel - parent.state.vel).norm() < 1e-9,
            "t={:.0}s: velocity not rigid",
            parent.t
        );
        // quat delta constant: conj(q_I) * q_A == q_off (captured)
        let dq = quat_mul(quat_conj(parent.att()), child.att());
        let dv = Vec3::new(
            dq.v.x - q_off0.v.x,
            dq.v.y - q_off0.v.y,
            dq.v.z - q_off0.v.z,
        );
        assert!(dv.norm() < 1e-12 && (dq.s - q_off0.s).abs() < 1e-12);
    }
    // full orbit elapsed
    assert!((parent.t - t).abs() < dt && (child.t - t).abs() < dt);
}

#[test]
fn captured_offset_is_nontrivial_and_stable() {
    let (mut parent, mut child) = docked_pair();
    // Scenario proves this is rigidity, not a coincidence of identical states:
    // the initial RPOS of Atlantis differs from ISS by a real offset.
    let sep0 = (child.state.pos - parent.state.pos).norm();
    assert!(
        (10.0..100.0).contains(&sep0),
        "fixture initial separation {sep0:.3} m not in (10,100) m"
    );
    let link = child.dock.as_ref().unwrap();
    assert!(
        (link.d_off.norm() - sep0).abs() < 1e-9,
        "d_off matches RPOS delta"
    );
    assert!(link.d_off.norm() > 1.0, "d_off must be nonzero");
    let d0 = link.d_off;
    println!("captured d_off |{:.4}| m at t=0", d0.norm());

    // ...and the partner-body-frame offset never changes while docked.
    step_pair(&mut parent, &mut child, 10.0, 1800.0);
    let d_t = parent
        .att()
        .to_mat3()
        .tmul(child.state.pos - parent.state.pos);
    assert!(
        (d_t - d0).norm() < 1e-6,
        "body-frame offset drifted by {:.3e} m",
        (d_t - d0).norm()
    );
}

#[test]
fn undock_then_prograde_burn_separates() {
    let (mut parent, mut child) = docked_pair();
    step_pair(&mut parent, &mut child, 10.0, 600.0);
    assert!(child.is_docked());
    let sep0 = (child.state.pos - parent.state.pos).norm();
    // dock is truly rigid until undock (sanity, not the assertion below)
    assert!(sep0 > 1.0);

    child.undock();
    assert!(!child.is_docked());
    let t0 = child.t;
    child.set_burn(t0, t0 + 60.0, BurnDir::Prograde);
    for _ in 0..6 {
        parent.step(10.0);
        child.step(10.0); // free now: integrates with the burn
        child.apply_dock(&parent); // no-op after undock
    }
    let sep1 = (child.state.pos - parent.state.pos).norm();
    println!("undock+60s prograde: sep {sep0:.1} m -> {sep1:.1} m");
    assert!(
        sep1 - sep0 > 100.0,
        "separation grew only {:.1} m (< 100 m) after 60 s prograde burn",
        sep1 - sep0
    );
    // and the child actually paid for it in propellant
    assert!(
        child.fuel < child.config.fuel_mass - 1.0,
        "burn not applied"
    );
}
