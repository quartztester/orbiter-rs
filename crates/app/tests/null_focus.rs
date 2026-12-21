// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T41 / issue #4: null-focus guards. A `FOCUS Ship` naming a vessel that
//! does not exist (or a scenario with zero vessels) must boot, step and
//! save without panicking: the HUD shows the unfocused state and the F9
//! save writes the scenario WITHOUT the FOCUS block (our decision —
//! upstream Orbiter 14 crashes; its PR 761 refuses the save outright).
//! Headless by construction: same bridge path `save.rs` pins, no window,
//! no GPU, temp files under `temp_dir()` + PID.

use app::app::save_scenario;
use app::{controls, hud};
use obcore::Mjd;
use physics::{bridge, VesselConfig, VesselSim};

/// Scenario with one real orbiting vessel and `FOCUS Ship <focus_ship>`
/// (upstream ISS orbit block, so the bridge places it for real).
fn scn_with_focus(focus_ship: &str) -> String {
    format!(
        "BEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 51982.0304054282\nEND_ENVIRONMENT\n\
         BEGIN_FOCUS\n  Ship {focus_ship}\nEND_FOCUS\n\
         BEGIN_SHIPS\nISS:ProjectAlpha_ISS\n  STATUS Orbiting Earth\n\
         \x20 RPOS 6604547.60 32785.98 -1288983.25\n  RVEL 431.660 -7419.871 2010.494\nEND\n\
         END_SHIPS\n"
    )
}

/// The same headless sim construction `build_scene`/`shot` do (save.rs
/// pattern): bridge::initial_states -> one orbital VesselSim per vessel.
fn build_sims(scenario: &scn::Scenario, mjd: Mjd) -> Vec<(String, VesselSim)> {
    let eph = ephem::Ephemeris::new();
    let focus_body = bridge::focus_body(scenario);
    bridge::initial_states(scenario, &eph.system, &mjd)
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
        .collect()
}

fn temp_scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "orbiter-app-nullfocus-{}-{}",
        tag,
        std::process::id()
    ));
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

/// (a) FOCUS naming a non-existent vessel: parses, bridge boot + step do
/// not panic, HUD + MFD report the unfocused state, F-cycle still works.
#[test]
fn ghost_focus_boots_unfocused_no_panic() {
    let sc = scn::parse_str(&scn_with_focus("Ghost")).expect("ghost focus parses");
    assert_eq!(
        sc.focus.as_ref().and_then(|f| f.ship.as_deref()),
        Some("Ghost")
    );
    let mjd = sc.environment.date.unwrap();
    let mut sims = build_sims(&sc, mjd);
    assert_eq!(sims.len(), 1, "real vessel must still bridge-seed");
    sims[0].1.step(60.0); // boot-then-step, no panic

    let eph = ephem::Ephemeris::new();
    let summary = hud::summarize("ghostfocus", &sc, &eph);
    assert_eq!(summary.focus, None, "dangling focus dropped at summarize");
    let h = hud::Hud::new(summary.clone());
    assert_eq!(h.focused, None, "HUD starts unfocused");
    assert!(
        h.lines()[0].contains("focus -"),
        "top line: {}",
        h.lines()[0]
    );
    assert!(
        h.mfd_lines()[0].contains("focus -"),
        "mfd: {}",
        h.mfd_lines()[0]
    );
    // F from the unfocused state selects the only real vessel
    assert_eq!(controls::next_focus(&summary.vessels, None), Some(0));
}

/// (b) F9 save with no valid focus: the file carries no FOCUS block at all
/// — even when a stale dangling name is handed in — reloads cleanly, and
/// the remaining vessels survive intact.
#[test]
fn save_without_focus_writes_no_focus_block() {
    let sc = scn::parse_str(&scn_with_focus("Ghost")).expect("parses");
    let mjd = sc.environment.date.unwrap();
    let sims = build_sims(&sc, mjd);
    let dir = temp_scratch("save");
    let fake_path = dir.join("nullfocus.scn");

    // stale dangling focus (e.g. focus name carried over from a deleted
    // vessel) must be filtered out by save_scenario itself
    let saved = save_scenario(&sc, &fake_path, &sims, mjd, Some("Ghost"), Some(&dir), &[])
        .expect("save ok without focus");
    let text = std::fs::read_to_string(&saved).expect("readable");
    assert!(
        !text.contains("BEGIN_FOCUS"),
        "no FOCUS block expected:\n{text}"
    );
    assert!(
        !text.contains("Ship Ghost"),
        "no dangling Ship line expected"
    );

    let back = scn::parse_str(&text).expect("saved scn reloads");
    assert_eq!(back.focus, None, "reloaded scenario is unfocused");
    assert_eq!(back.vessels.len(), sc.vessels.len(), "vessels intact");
    assert_eq!(back.vessels[0].name, "ISS");
    // reloaded state matches the live sim (round-trip, as in save.rs)
    let eph = ephem::Ephemeris::new();
    let states = bridge::initial_states(&back, &eph.system, &mjd);
    let live = sims[0].1.state;
    let got = states.iter().find(|(n, _)| n == "ISS").expect("ISS back").1;
    assert!((got.pos - live.pos).norm() < 1e-6, "orbit pos drifted");
    assert!((got.vel - live.vel).norm() < 1e-6, "orbit vel drifted");
    let _ = std::fs::remove_dir_all(&dir);
}

/// (c) Zero-vessel scenario: boot + step + save all no-panic; the HUD is
/// fully unfocused and the saved file still parses.
#[test]
fn zero_vessel_scenario_boot_step_save() {
    let text = "BEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 51982.0\nEND_ENVIRONMENT\n";
    let sc = scn::parse_str(text).expect("empty scenario parses");
    let mjd = sc.environment.date.unwrap();
    let mut sims = build_sims(&sc, mjd);
    assert!(sims.is_empty());
    for (_, sim) in sims.iter_mut() {
        sim.step(10.0); // loop body must simply not run
    }

    let eph = ephem::Ephemeris::new();
    let summary = hud::summarize("empty", &sc, &eph);
    assert_eq!(summary.focus, None);
    let h = hud::Hud::new(summary.clone());
    assert!(h.lines()[0].contains("focus -"));
    assert!(h.lines()[1].contains("vessels []"));
    assert_eq!(
        controls::next_focus(&summary.vessels, None),
        None,
        "F no-ops"
    );

    let dir = temp_scratch("zero");
    let fake_path = dir.join("empty.scn");
    let saved =
        save_scenario(&sc, &fake_path, &sims, mjd, None, Some(&dir), &[]).expect("empty save ok");
    let saved_text = std::fs::read_to_string(&saved).expect("readable");
    let back = scn::parse_str(&saved_text).expect("empty save reloads");
    assert!(back.vessels.is_empty());
    assert_eq!(back.focus, None);
    let _ = std::fs::remove_dir_all(&dir);
}
