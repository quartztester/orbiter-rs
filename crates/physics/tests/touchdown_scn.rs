// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T61 (issue #15): `TOUCHDOWN` records survive a save round-trip —
//! `to_scn_text` writes them from the sim, `from_scn_text` restores the
//! gear points (same sim-serialised pattern as AROT/DOCKINFO).

use obcore::{Mjd, Vec3};
use physics::{
    persist,
    touchdown::TDPoint,
    vessel::{VesselConfig, VesselSim},
};
use planetary::sol;

#[test]
fn touchdown_gear_roundtrips_through_scn_text() {
    let system = sol();
    let mjd = Mjd(61000.0);
    let earth = physics::Primary::from_body(system.lookup("Earth").unwrap());
    let mut landed = VesselSim::landed(VesselConfig::default(), earth, 0.5, -1.4, 0.0, 0.0);
    let mut orb = VesselSim::orbital(
        VesselConfig::default(),
        earth,
        obcore::BodyState::new(Vec3::new(0.0, 6.971e6, 0.0), Vec3::new(7560.0, 0.0, 0.0)),
    );
    let gear = vec![
        TDPoint {
            pos: Vec3::new(3.0, 3.0, -2.0),
            stiffness: 1e6,
            damping: 1e5,
        },
        TDPoint {
            pos: Vec3::new(-3.0, -3.0, -2.0),
            stiffness: 2.5e6,
            damping: 3e4,
        },
    ];
    landed.touchdown_points = gear.clone();
    orb.touchdown_points = gear.clone();

    let text = persist::to_scn_text(
        &[
            ("GearLanded", "Earth", &landed),
            ("GearOrbit", "Earth", &orb),
        ],
        mjd,
        Some("GearOrbit"),
    );
    let parsed = scn::parse_str(&text).expect("emitted scn parses");
    for name in ["GearLanded", "GearOrbit"] {
        let v = parsed.vessels.iter().find(|v| v.name == name).unwrap();
        assert_eq!(v.touchdown.len(), 2, "{name}: gear must round-trip");
    }
    let sims = persist::from_scn_text(&text, &system, VesselConfig::default())
        .expect("reload")
        .into_iter()
        .collect::<Vec<_>>();
    for (name, sim) in sims {
        assert_eq!(sim.touchdown_points.len(), 2, "{name} gear lost");
        for (a, b) in sim.touchdown_points.iter().zip(&gear) {
            assert!((a.pos - b.pos).norm() < 1e-9, "{name} pos");
            assert_eq!(a.stiffness, b.stiffness);
            assert_eq!(a.damping, b.damping);
        }
    }
}
