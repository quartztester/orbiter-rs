// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! A1 + A2 (AUDIT_TODOS): F9 save/reload persistence regression.
//!
//! Spawns an addon vessel with genuinely MUTABLE per-vessel state
//! (`fixtures/save_probe_vessel.cpp`: a counter ticked by clbkPreStep),
//! mutates sim fuel masses, drives the app's F9 save path
//! (`app::app::save_scenario` + the addon `save_state` capture the
//! Command::Save arm runs), reloads the saved file through the exact
//! headless boot functions `build_scene` runs
//! (`seed_sims` -> `spawn_addon_vessels` -> `apply_engine_specs`) and
//! asserts:
//!   A1: the DLL state is in the save (versioned `ADDON_STATE` record)
//!       and reaches clbkLoadStateEx again on reload (host log line);
//!   A2: the saved `FUEL` record beats the full-tank class fill for both
//!       the native and the addon-backed vessel, while a FRESH scenario
//!       (no record) still loads full tanks.
//!
//! Capability gates mirror t81: unix + C++ compiler + GPU adapter, else
//! honest SKIP. Temp dirs: temp_dir() + PID. Single #[test] in this
//! binary, so the process-global shim host slot needs no lock.

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Build the SaveProbe fixture addon (same recipe as
/// scripts/build_addon.sh); `None` = capability skip (printed).
#[cfg(unix)]
fn built_saveprobe(addon_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    if std::process::Command::new(&cxx)
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIP: no C++ compiler ({cxx}) for the save-probe addon");
        return None;
    }
    let so = addon_dir.join("saveprobe_vessel.so");
    let out = std::process::Command::new(&cxx)
        .arg("-std=c++17")
        .arg("-O1")
        .arg("-fPIC")
        .arg("-shared")
        .arg("-Wno-unused-parameter")
        .arg("-I")
        .arg(repo_root().join("crates/orbitersdk_shim/include"))
        .arg(repo_root().join("crates/app/tests/fixtures/save_probe_vessel.cpp"))
        .arg(repo_root().join("crates/orbitersdk_shim/src/shim.cpp"))
        .arg("-o")
        .arg(&so)
        .output()
        .expect("compile saveprobe fixture");
    assert!(
        out.status.success(),
        "saveprobe fixture build failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Some(so)
}

/// Save -> reload of one save file, through the app's real functions.
/// Returns the parsed scenario, the reloaded sims and the reload log.
#[cfg(unix)]
fn reload(
    saved: &std::path::Path,
    addons: &orbitersdk_shim::registry::AddonRegistry,
    renderer: &renderer::Renderer,
) -> (
    scn::Scenario,
    Vec<(String, physics::VesselSim)>,
    Vec<(String, orbitersdk_shim::registry::AddonVessel)>,
    Vec<String>,
) {
    let saved_text = std::fs::read_to_string(saved).expect("read saved scn");
    let scenario = scn::parse_file(saved).expect("saved scn parses");
    let eph = ephem::Ephemeris::new();
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    let mut sims = app::app::seed_sims(&scenario, &eph, &mjd);
    let live = app::app::spawn_addon_vessels(&scenario, &sims, mjd, addons, &saved_text);
    // The full-tank fill runs FIRST on every boot; the A2 restore pass
    // inside apply_engine_specs must win over it.
    let roots = vec![repo_root().join("tests/fixtures")];
    let models = renderer::VesselModels::new(renderer, &roots, &scenario.vessels);
    let addon_names: Vec<String> = live.iter().map(|(n, _)| n.clone()).collect();
    app::app::apply_engine_specs(&mut sims, &scenario, &models, &addon_names);
    let log = addons.take_log();
    (scenario, sims, live, log)
}

#[cfg(unix)]
#[test]
fn f9_save_reload_keeps_addon_state_and_fuel() {
    let dir = std::env::temp_dir().join(format!("orbiter-save-reload-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    let addon_dir = dir.join("Addon");
    std::fs::create_dir_all(&addon_dir).unwrap();
    if built_saveprobe(&addon_dir).is_none() {
        return; // capability skip printed
    }
    // GPU adapter gate first (roundtrip pattern): apply_engine_specs
    // needs VesselModels, which needs a device.
    let renderer = match renderer::Renderer::headless(64, 64) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };

    // Scenario: one addon-backed vessel + one native DG, both orbiting.
    let scn_text = "BEGIN_HEADER\nDATE 52000.5\nEND_HEADER\nBEGIN_FOCUS\n  Ship DG\nEND_FOCUS\nBEGIN_SHIPS\nProbe:SaveProbe\n  STATUS Orbiting Earth\n  RPOS 7000000 0 0\n  RVEL 0 7500 0\nEND\nDG:DeltaGlider\n  STATUS Orbiting Earth\n  RPOS 7100000 0 0\n  RVEL 0 7450 0\nEND\nEND_SHIPS\n";
    let scn_path = dir.join("probe.scn");
    std::fs::write(&scn_path, scn_text).unwrap();
    let scenario = scn::parse_file(&scn_path).expect("scenario parses");
    let eph = ephem::Ephemeris::new();
    let mjd = obcore::Mjd::new(52000.5);

    let addons = orbitersdk_shim::registry::AddonRegistry::scan(&addon_dir);
    assert!(
        addons.class("SaveProbe").is_some(),
        "saveprobe addon must register its class"
    );
    let _ = addons.take_log();

    // ---- fresh boot: tanks come from the class spec (fallback intact) ----
    let mut sims = app::app::seed_sims(&scenario, &eph, &mjd);
    assert_eq!(sims.len(), 2, "both vessels seed");
    let mut live = app::app::spawn_addon_vessels(&scenario, &sims, mjd, &addons, scn_text);
    assert_eq!(
        live.len(),
        1,
        "the addon vessel spawns through the game path"
    );

    // ---- MUTATE state: DLL counter via stepping, sim fuel directly ----
    let mut nominal: Vec<(String, f64)> = Vec::new();
    for _ in 0..3 {
        app::app::step_addon_sims(
            &mut sims,
            &mut live,
            &mut nominal,
            &addons,
            None,
            0.0,
            10.0,
            mjd.0,
        );
    }
    for (name, sim) in sims.iter_mut() {
        // burn-down: DG partially spent, probe tank low
        sim.fuel = if name == "DG" { 9000.0 } else { 500.0 };
    }

    // ---- F9 save, exactly the Command::Save arm's capture + call ----
    let blobs: Vec<(String, String)> = live
        .iter()
        .filter_map(|(n, v)| {
            v.save_state()
                .map(|b| (n.clone(), physics::persist::encode_addon_block(&b)))
        })
        .collect();
    assert_eq!(blobs.len(), 1, "clbkSaveState capture must reach the save");
    let captured = physics::persist::decode_addon_block(&blobs[0].1).expect("payload decodes");
    assert!(
        captured.contains("PROBE_COUNTER 3"),
        "capture must carry the mutated DLL counter, got {captured:?}"
    );
    let refs: Vec<(&str, &str)> = blobs
        .iter()
        .map(|(n, p)| (n.as_str(), p.as_str()))
        .collect();
    let saved = app::app::save_scenario(
        &scenario,
        &scn_path,
        &sims,
        mjd,
        Some("DG"),
        Some(&dir),
        &refs,
    )
    .expect("save ok");
    let saved_text = std::fs::read_to_string(&saved).expect("read save");
    assert!(
        saved_text.contains("ADDON_STATE 1 "),
        "save must carry the versioned addon-state record:\n{saved_text}"
    );
    assert!(
        saved_text.contains("FUEL 9000.000000") && saved_text.contains("FUEL 500.000000"),
        "save must carry BOTH current fuel records:\n{saved_text}"
    );

    // ---- reload through the boot functions build_scene runs ----
    let (scenario2, sims2, live2, log) = reload(&saved, &addons, &renderer);
    assert_eq!(live2.len(), 1, "addon vessel re-spawns on reload");
    assert!(
        log.iter()
            .any(|l| l.contains("saveprobe: restored counter=3")),
        "A1: reloaded clbkLoadStateEx must see the saved DLL state, log: {log:?}"
    );
    let fuel = |n: &str| {
        scenario2
            .vessels
            .iter()
            .find(|v| v.name == n)
            .and_then(physics::persist::saved_fuel_kg)
    };
    assert_eq!(fuel("DG"), Some(9000.0));
    assert_eq!(fuel("Probe"), Some(500.0));
    for (name, sim) in &sims2 {
        let want = if name == "DG" { 9000.0 } else { 500.0 };
        assert!(
            (sim.fuel - want).abs() < 1e-6,
            "A2: {name} reloads with saved fuel {want}, got {}",
            sim.fuel
        );
    }

    // ---- A2 fallback: a FRESH scenario (no FUEL record) = full tank ----
    let fresh = app::app::seed_sims(&scenario, &eph, &mjd);
    assert_eq!(fresh.len(), 2);
    let dg = fresh.iter().find(|(n, _)| n == "DG").expect("DG seeded");
    assert!(
        scenario
            .vessels
            .iter()
            .find(|v| v.name == "DG")
            .and_then(physics::persist::saved_fuel_kg)
            .is_none(),
        "fresh scenario carries no FUEL record"
    );
    assert!(dg.1.fuel > 0.0, "fresh seed fills tanks from the config");

    drop(live);
    drop(live2);
    drop(addons);
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(not(unix))]
#[test]
fn f9_save_reload_keeps_addon_state_and_fuel() {
    eprintln!("SKIP: shim addon fixtures are unix-only");
}
