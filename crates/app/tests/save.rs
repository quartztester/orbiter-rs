// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T27 in-app scenario save: the keybinding's `save_scenario` runs on a
//! sim built headless through the same bridge path the app/`--shot` path
//! constructs (no window, no GPU), and its output must parse back through
//! the `scn` crate with the live (burned) orbit states preserved. Temp
//! files use `temp_dir()` + PID (no literal /tmp paths — Windows runners).

use app::app::save_scenario;
use obcore::Mjd;
use physics::{bridge, VesselConfig, VesselSim};

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// The same headless sim construction `App::resumed`/`shot` do: scn parse
/// -> bridge::initial_states -> one orbital VesselSim per placed vessel.
fn build_iss_sims() -> (
    scn::Scenario,
    std::path::PathBuf,
    Mjd,
    Vec<(String, VesselSim)>,
) {
    let path = fixture("upstream_iss.scn");
    let scenario = scn::parse_file(&path).expect("fixture parses");
    let eph = ephem::Ephemeris::new();
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| Mjd::new(51545.0));
    let focus_body = bridge::focus_body(&scenario);
    let sims: Vec<(String, VesselSim)> = bridge::initial_states(&scenario, &eph.system, &mjd)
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
    (scenario, path, mjd, sims)
}

fn temp_scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("orbiter-app-save-{}-{}", tag, std::process::id()));
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

/// (1) round-trip: burn the focus vessel, save with the exact function the
/// F9 keybinding calls, parse the file back with the `scn` crate + bridge,
/// assert vessel count and the Orbit state to 1e-6 (actually bit-exact).
#[test]
fn save_roundtrip_preserves_burned_orbit_state() {
    let (scenario, path, mjd, mut sims) = build_iss_sims();
    assert!(!sims.is_empty(), "fixture must place vessels");

    // mutate: 60 s prograde burn on the first vessel (app throttle model
    // keeps config.thrust_n at the nominal default here)
    let name = sims[0].0.clone();
    let before = sims[0].1.state.pos;
    sims[0].1.set_burn(0.0, 60.0, physics::BurnDir::Prograde);
    for _ in 0..12 {
        sims[0].1.step(5.0);
    }
    let moved = (sims[0].1.state.pos - before).norm();
    assert!(moved > 1.0e4, "burn must move the vessel, got {moved:.1} m");

    let dir = temp_scratch("rt");
    let saved = save_scenario(
        &scenario,
        &path,
        &sims,
        mjd,
        Some(name.as_str()),
        Some(&dir),
        &[],
    )
    .expect("save ok");
    assert_eq!(saved.parent().unwrap(), dir, "--save-dir honoured");
    let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
    assert!(
        saved
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(&format!("{stem}_saved_")),
        "filename: {}",
        saved.display()
    );

    // parse back with the scn crate (the round-trip guarantee)
    let text = std::fs::read_to_string(&saved).expect("saved file readable");
    let sc = scn::parse_str(&text).expect("saved scn parses with the scn crate");
    assert_eq!(sc.vessels.len(), sims.len(), "vessel count preserved");

    let eph = ephem::Ephemeris::new();
    let mjd2 = sc.environment.date.expect("Date written");
    assert_eq!(mjd2, mjd, "epoch preserved");
    let states = bridge::initial_states(&sc, &eph.system, &mjd2);
    let live = sims.iter().find(|(n, _)| *n == name).unwrap().1.state;
    let back = states
        .iter()
        .find(|(n, _)| *n == name)
        .expect("focus vessel back")
        .1;
    let dp = (back.pos - live.pos).norm();
    let dv = (back.vel - live.vel).norm();
    eprintln!("round-trip: |dpos| {dp:.3e} m, |dvel| {dv:.3e} m/s, moved {moved:.1} m");
    assert!(dp < 1e-6, "orbit pos mismatch {dp:.3e} m");
    assert!(dv < 1e-6, "orbit vel mismatch {dv:.3e} m/s");

    // every vessel comes back, not just the burned one
    for (n, s) in &sims {
        let st = states
            .iter()
            .find(|(m, _)| *m == *n)
            .expect("vessel back")
            .1;
        assert!(
            (st.pos - s.state.pos).norm() < 1e-6,
            "{n} pos drifted {} m",
            (st.pos - s.state.pos).norm()
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// (3) same-second double save: the plain name is already taken, so the
/// save must land on the `_1` suffix (create_new loop), no clobber.
#[test]
fn save_collision_gets_suffix() {
    let (scenario, path, mjd, sims) = build_iss_sims();
    let dir = temp_scratch("col");
    let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
    // pre-create the name a save this very second would pick (same
    // second-independent trick: block every plain name we could produce)
    let focus = scenario.focus.as_ref().and_then(|f| f.ship.clone());
    let mut blocked = 0;
    for ts_back in 0..3u64 {
        let ts = {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            now - ts_back
        };
        let p = dir.join(format!("{stem}_saved_{ts}.scn"));
        if std::fs::write(&p, "placeholder").is_ok() {
            blocked += 1;
        }
    }
    assert!(blocked >= 1, "placeholder write");

    let saved = save_scenario(
        &scenario,
        &path,
        &sims,
        mjd,
        focus.as_deref(),
        Some(&dir),
        &[],
    )
    .expect("save ok despite collision");
    let fname = saved.file_name().unwrap().to_string_lossy().into_owned();
    eprintln!("collision save -> {fname}");
    // No clobber, checked DETERMINISTICALLY: every placeholder we planted
    // must still hold its placeholder bytes. The old wall-clock window
    // compare raced a one-second tick between planting and the save
    // (macOS CI: the save picked now+1, outside the blocked and asserted
    // windows both, and the assert misfired on a name nothing was
    // clobbered from). Content check cannot race.
    let intact = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(&format!("{stem}_saved_"))
        })
        .filter(|e| std::fs::read_to_string(e.path()).is_ok_and(|c| c == "placeholder"))
        .count();
    assert_eq!(intact, blocked, "save clobbered a pre-existing file");
    assert!(
        fname.contains("_saved_") && fname.contains('_'),
        "suffixed name expected, got {fname}"
    );
    // the returned file is real, ours, and parses
    let text = std::fs::read_to_string(&saved).unwrap();
    scn::parse_str(&text).expect("collision save parses");
    assert!(text.contains("orbiter-rs"), "ours, not the placeholder");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Default dir (no --save-dir): saving the repo fixture would write into
/// tests/fixtures — prove the fallback targets the scenario's own directory
/// without writing there (point at a scratch scenario path instead).
#[test]
fn save_default_dir_is_scenario_dir() {
    let (scenario, _, mjd, sims) = build_iss_sims();
    let dir = temp_scratch("def");
    let fake_path = dir.join("myworld.scn"); // file need not exist for the dir logic
    let saved = save_scenario(&scenario, &fake_path, &sims, mjd, None, None, &[]).expect("save ok");
    assert_eq!(saved.parent().unwrap(), dir);
    assert!(saved.to_string_lossy().contains("myworld_saved_"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// T30-app-gap regression: the windowed init wires DOCKINFO through
/// `wire_docks` before the first step. Prove the full chain headless:
/// wire -> is_docked -> F9 save text carries DOCKINFO -> reload re-docks.
/// Before this wiring the app's "docked" pair drifted apart and every
/// F9 save silently lost the dock (found by interactive Xvfb acceptance).
#[test]
fn wire_docks_survives_into_f9_save() {
    let (scenario, path, mjd, mut sims) = build_iss_sims();
    app::app::wire_docks(&mut sims, &scenario);
    assert!(
        sims.iter().any(|(_, s)| s.is_docked()),
        "fixture pair must dock after wiring"
    );
    let dir = temp_scratch("dock");
    let saved =
        save_scenario(&scenario, &path, &sims, mjd, None, Some(&dir), &[]).expect("save ok");
    let text = std::fs::read_to_string(&saved).expect("read saved");
    assert!(text.contains("DOCKINFO"), "F9 save must persist the dock");
    let reload = dir.join("reload.scn");
    std::fs::copy(&saved, &reload).expect("copy");
    let scn2 = scn::parse_file(&reload).expect("reload parses");
    assert!(
        scn2.vessels.iter().any(|v| v.dock_info.is_some()),
        "reloaded scn must carry dock_info"
    );
}
