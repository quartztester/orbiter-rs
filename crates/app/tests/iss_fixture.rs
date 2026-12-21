// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! LIVEQA-4: the ISS scenario fixtures claimed "upstream ISS fixture"
//! (i ≈ 51.6°, apo/peri ≈ 370/358 km) but the transcribed state vectors sat
//! in a 161.1° RETROGRADE plane. The fix rigidly rotated every vessel's
//! RPOS/RVEL/AROT in the affected .scn files (SO(3): all orbit scalars and
//! inter-vessel separation preserved exactly). This test pins the corrected
//! planes through the same headless bridge path `save.rs` uses.

use obcore::Mjd;
use physics::{bridge, kepler_elements, VesselConfig, VesselSim};

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// `save.rs` headless construction: scn parse -> bridge::initial_states ->
/// orbital VesselSim per placed vessel.
fn sims_for(rel: &str) -> (ephem::Ephemeris, Vec<(String, VesselSim)>) {
    let path = repo_root().join("scenarios").join(rel);
    let scenario = scn::parse_file(&path).unwrap_or_else(|e| panic!("{rel} parses: {e}"));
    let eph = ephem::Ephemeris::new();
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| Mjd::new(51545.0));
    let focus_body = bridge::focus_body(&scenario);
    let sims = bridge::initial_states(&scenario, &eph.system, &mjd)
        .into_iter()
        .filter_map(|(vname, st)| {
            let v = scenario.vessels.iter().find(|x| x.name == vname)?;
            let base = bridge::primary_body(v, focus_body.as_deref());
            let body = eph.system.lookup(base)?;
            Some((
                vname,
                VesselSim::orbital(
                    VesselConfig::default(),
                    physics::Primary::from_body(body),
                    st,
                ),
            ))
        })
        .collect();
    (eph, sims)
}

#[test]
fn iss_rendezvous_plane_is_prograde_iss() {
    let (eph, mut sims) = sims_for("iss_rendezvous.scn");
    assert_eq!(sims.len(), 2, "ISS + STS-101 placed");
    let earth = eph.system.lookup("earth").expect("earth");
    for sim in sims.iter_mut() {
        for _ in 0..5 {
            sim.1.step(60.0); // propagate 5 min: plane must not drift
        }
    }
    let els: Vec<_> = sims
        .iter()
        .map(|(n, s)| {
            (
                n.clone(),
                kepler_elements(s.state.pos, s.state.vel, earth.mu, earth.radius)
                    .expect("bound orbit"),
            )
        })
        .collect();
    for (n, o) in &els {
        let i = o.inclination.to_degrees();
        println!(
            "{n}: i {i:.3}° peri {:.1} km apo {:.1} km",
            o.periapsis_alt / 1e3,
            o.apoapsis_alt / 1e3
        );
        assert!(
            (51.0..52.2).contains(&i),
            "{n} inclination {i:.2}° not prograde ISS ~51.6° (161.1 = unfixed)"
        );
        assert!(
            o.periapsis_alt / 1e3 > 340.0,
            "{n} peri {} km",
            o.periapsis_alt / 1e3
        );
        assert!(
            o.apoapsis_alt / 1e3 < 420.0,
            "{n} apo {} km",
            o.apoapsis_alt / 1e3
        );
    }
    // both vessels share the plane (docking geometry): h-hat angle tiny
    let a0 = sims[0].1.state.pos.cross(sims[0].1.state.vel);
    let a1 = sims[1].1.state.pos.cross(sims[1].1.state.vel);
    let ang = (a0.cross(a1).norm() / a0.dot(a1)).atan2(1.0).to_degrees();
    assert!(ang < 0.05, "vessels out of plane by {ang:.4}°");
}

#[test]
fn dg_iss_approach_plane_is_prograde_iss() {
    let (eph, sims) = sims_for("2024/Demo/DG ISS Approach.scn");
    assert_eq!(sims.len(), 2, "ISS + DG-01 placed");
    let earth = eph.system.lookup("earth").expect("earth");
    for (n, s) in &sims {
        let o = kepler_elements(s.state.pos, s.state.vel, earth.mu, earth.radius).expect("bound");
        let i = o.inclination.to_degrees();
        println!(
            "{n}: i {i:.3}° peri {:.1} km apo {:.1} km",
            o.periapsis_alt / 1e3,
            o.apoapsis_alt / 1e3
        );
        assert!(
            (51.0..52.2).contains(&i),
            "{n} inclination {i:.2}° (161.1 = unfixed)"
        );
        assert!(o.periapsis_alt / 1e3 > 340.0 && o.apoapsis_alt / 1e3 < 420.0);
    }
}
