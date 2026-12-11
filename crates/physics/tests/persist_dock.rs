// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T31 dock persistence: docked pair saved via `persist::to_scn_text`
//! reloads docked with exact DOCKINFO records and rigid kinematics;
//! undocked vessels save with no DOCKINFO line and reload free-flight.
//! Fixture: `tests/fixtures/upstream_iss.scn` (see `docking.rs`).

use obcore::Mjd;
use physics::{
    bridge::{self, DockPair},
    persist,
    vessel::{quat_conj, quat_mul, VesselConfig, VesselSim},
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

/// (parent ISS, child STS-101 docked to it, scenario date) from the
/// fixture's initial states, docked through the same bridge path the CLI
/// uses (dock_links -> dock_to, ports verbatim from DOCKINFO).
fn docked_pair() -> (VesselSim, VesselSim, Mjd) {
    let sc = scenario();
    let mjd = sc.environment.date.unwrap_or(Mjd(0.0));
    let states = bridge::initial_states(&sc, &planetary::sol(), &mjd);
    let get = |n: &str| states.iter().find(|(s, _)| s == n).unwrap().1;
    let primary = earth_primary();
    let parent = VesselSim::orbital(VesselConfig::default(), primary, get("ISS"));
    let mut child = VesselSim::orbital(VesselConfig::default(), primary, get("STS-101"));
    assert_eq!(
        bridge::dock_links(&sc),
        vec![DockPair {
            vessel: "STS-101".into(),
            partner: "ISS".into(),
            own_port: "0".into(),
            partner_port: "1".into(),
        }],
        "fixture dock links"
    );
    let d = &bridge::dock_links(&sc)[0];
    child.dock_to(&parent, &d.partner, &d.own_port, &d.partner_port);
    (parent, child, mjd)
}

/// One full step loop (same coupling contract as `docking.rs`).
fn step_pair(parent: &mut VesselSim, child: &mut VesselSim, dt: f64, seconds: f64) {
    for _ in 0..(seconds / dt) as usize {
        parent.step(dt);
        child.step(dt);
        child.apply_dock(parent);
    }
}

/// Rigid separation error |r_c - r_p - R_p d_off| using the link on `child`.
fn sep_error(parent: &VesselSim, child: &VesselSim) -> f64 {
    let d0 = child.dock.as_ref().expect("docked").d_off;
    ((child.state.pos - parent.state.pos) - parent.att().to_mat3() * d0).norm()
}

#[test]
fn docked_pair_round_trips_through_scn_text() {
    let (mut parent, mut child, mjd0) = docked_pair();
    let d0 = child.dock.as_ref().unwrap().d_off;
    let q_off0 = child.dock.as_ref().unwrap().q_off;

    // 100 s of docked integration before the save
    step_pair(&mut parent, &mut child, 10.0, 100.0);
    assert!(sep_error(&parent, &child) < 1e-6);
    let dq_pre = quat_mul(quat_conj(parent.att()), child.att());

    let mjd1 = Mjd(mjd0.0 + 100.0 / 86400.0);
    let text = persist::to_scn_text(
        &[("ISS", "Earth", &parent), ("STS-101", "Earth", &child)],
        mjd1,
        Some("ISS"),
    );
    // one record per side of the pair (upstream writes both vessels)
    assert_eq!(text.matches("DOCKINFO").count(), 2, "text:\n{text}");
    for line in text.lines().filter(|l| l.contains("DOCKINFO")) {
        println!("emitted:{line}");
    }

    // (1) scn side: exact DockInfo fields on BOTH vessels
    let sc = scn::parse_str(&text).expect("saved scn must parse");
    let di = |n: &str| {
        sc.vessels
            .iter()
            .find(|v| v.name == n)
            .unwrap()
            .dock_info
            .clone()
    };
    assert_eq!(
        di("STS-101"),
        Some(scn::DockInfo {
            own_port: "0".into(),
            partner_port: "1".into(),
            partner_name: "ISS".into(),
        })
    );
    assert_eq!(
        di("ISS"),
        Some(scn::DockInfo {
            own_port: "1".into(),
            partner_port: "0".into(),
            partner_name: "STS-101".into(),
        })
    );

    // (2) physics side: rebuild through the same bridge path (from_scn_text
    // applies dock_links itself) — the new sims must come up docked
    let mut sims = persist::from_scn_text(&text, &planetary::sol(), VesselConfig::default())
        .expect("from_scn_text");
    let mut take = |name: &str| {
        let i = sims.iter().position(|(n, _)| n == name).unwrap();
        sims.swap_remove(i).1
    };
    let mut parent2 = take("ISS");
    let mut child2 = take("STS-101");
    assert!(child2.is_docked(), "reloaded child must be docked");
    assert!(!parent2.is_docked(), "v0 marks only the child docked");
    assert_eq!(child2.dock.as_ref().unwrap().partner, "ISS");
    assert_eq!(child2.dock.as_ref().unwrap().own_port, "0");
    assert_eq!(child2.dock.as_ref().unwrap().partner_port, "1");

    // dock link fields survive the round trip
    let d_err = (child2.dock.as_ref().unwrap().d_off - d0).norm();
    println!("d_off round-trip error {d_err:.3e} m");
    assert!(d_err < 1e-6, "d_off drifted {d_err:.3e} m");
    let q_off2 = child2.dock.as_ref().unwrap().q_off;
    let q_err = (q_off2.v - q_off0.v)
        .norm()
        .max((q_off2.s - q_off0.s).abs());
    println!("q_off round-trip error {q_err:.3e}");
    assert!(q_err < 1e-12, "q_off drifted {q_err:.3e}");

    // quat delta (conj(q_p) * q_c) preserved across reload
    let dq_post = quat_mul(quat_conj(parent2.att()), child2.att());
    let dq_err = (dq_post.v - dq_pre.v)
        .norm()
        .max((dq_post.s - dq_pre.s).abs());
    println!("quat delta error across reload {dq_err:.3e}");
    assert!(dq_err < 1e-12, "quat delta drifted {dq_err:.3e}");

    // (3) post-reload rigidity over another integration segment
    step_pair(&mut parent2, &mut child2, 10.0, 600.0);
    let sep = sep_error(&parent2, &child2);
    println!(
        "post-reload rigid separation error {sep:.3e} m @ t={:.0} s",
        parent2.t
    );
    assert!(sep < 1e-6, "post-reload separation error {sep:.3e} m");
    assert!(
        (child2.state.vel - parent2.state.vel).norm() < 1e-9,
        "post-reload velocity not rigid"
    );
}

#[test]
fn undocked_vessels_save_without_dockinfo_and_reload_free() {
    let (mut parent, mut child, mjd0) = docked_pair();
    step_pair(&mut parent, &mut child, 10.0, 100.0);
    child.undock();
    assert!(!child.is_docked());

    // a third, never-docked vessel: must also get no DOCKINFO line
    let free = VesselSim::orbital(VesselConfig::default(), earth_primary(), child.state);
    let text = persist::to_scn_text(
        &[
            ("ISS", "Earth", &parent),
            ("STS-101", "Earth", &child),
            ("Freebird", "Earth", &free),
        ],
        Mjd(mjd0.0 + 100.0 / 86400.0),
        Some("ISS"),
    );
    assert!(
        !text.contains("DOCKINFO"),
        "undocked save has lines:\n{text}"
    );

    let sc = scn::parse_str(&text).unwrap();
    for n in ["ISS", "STS-101", "Freebird"] {
        assert_eq!(
            sc.vessels.iter().find(|v| v.name == n).unwrap().dock_info,
            None,
            "{n} dock_info must be None after undock+save"
        );
    }

    let mut sims =
        persist::from_scn_text(&text, &planetary::sol(), VesselConfig::default()).unwrap();
    let mut take = |name: &str| {
        let i = sims.iter().position(|(n, _)| n == name).unwrap();
        sims.swap_remove(i).1
    };
    let mut parent2 = take("ISS");
    let mut child2 = take("STS-101");
    assert!(!child2.is_docked(), "undocked vessel must reload undocked");
    assert!(!parent2.is_docked());

    // free flight: both integrate independently (no partner derivation)
    let sep0 = (child2.state.pos - parent2.state.pos).norm();
    for _ in 0..120 {
        parent2.step(10.0);
        child2.step(10.0);
        child2.apply_dock(&parent2); // no-op
    }
    assert!(!child2.is_docked());
    let sep1 = (child2.state.pos - parent2.state.pos).norm();
    println!("undocked 1200 s drift: sep {sep0:.3} m -> {sep1:.3} m");
    let drift = (sep1 - sep0).abs();
    assert!(
        drift > 1e-3,
        "states must drift apart once free (near-rigid reuse would mean a \
         dock link silently survived): {drift:.3e} m"
    );
}
