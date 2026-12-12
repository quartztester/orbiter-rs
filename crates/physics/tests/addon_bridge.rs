// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T62 (issue #24) bridge test: a scenario that spawns a C++ addon vessel
//! class (`TestVessel`, provided by Addon/testaddon_vessel.so when built)
//! flows through `physics::bridge::initial_states` exactly like built-in
//! classes — the bridge is class-agnostic by design, so the addon vessel is
//! spawnable via BEGIN_SHIPS CLASSNAME with zero physics-side changes.

use obcore::Mjd;
use physics::bridge;

fn scenario() -> scn::Scenario {
    let path = format!(
        "{}/../../tests/fixtures/addon_demo.scn",
        env!("CARGO_MANIFEST_DIR")
    );
    scn::parse_file(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn addon_class_vessel_gets_a_bridge_state() {
    let sc = scenario();
    assert_eq!(sc.vessels.len(), 1);
    assert_eq!(sc.vessels[0].class_name.as_deref(), Some("TestVessel"));
    let mjd = sc.environment.date.unwrap_or(Mjd(52000.0));
    let states = bridge::initial_states(&sc, &planetary::sol(), &mjd);
    assert_eq!(states.len(), 1, "addon-class vessel must place");
    let (name, st) = &states[0];
    assert_eq!(name, "TestVessel-1");
    // Fixture: RPOS 7e6 m on +X, circular 7546 m/s on +Y (LEO).
    assert!((st.pos.norm() - 7.0e6).abs() < 1.0);
    assert!((st.vel.norm() - 7546.08).abs() < 1.0);
}
