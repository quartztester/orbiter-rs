// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T80 (issue #24): the GAME spawns and steps addon vessels. `spawn_addon_
//! vessels` + `step_addon_sims` are the exact functions `build_scene` and
//! `draw_frame` call — driven here headless (no window, no GPU), same flow
//! the Launchpad run button triggers: scenario -> bridge sims -> addon
//! spawn (VESSEL block in memory) -> per-frame pre/post-step + caps-driven
//! physics body. The second test pins that for a native-only scenario the
//! refactored step is bit-identical to the old inline draw_frame sequence
//! (regression guard for every golden).
//!
//! Capability gates mirror orbitersdk_shim/tests/ssv_in_game.rs: unix only
//! (the SSV addon build is), g++ present, SSV tree reachable — else SKIP.
//! Temp dirs: temp_dir() + PID (no literal /tmp; Windows runners).

/// Process-global shim host slot + CWD: addon tests in this binary serialize.
fn t80_serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Same gate as orbitersdk_shim/tests/ssv_in_game.rs::prepared_ssv_addon —
/// build the staged SSV addon; None = capability skip (printed).
#[cfg(unix)]
fn prepared_ssv_addon() -> Option<std::path::PathBuf> {
    let raw = std::env::var("SSV_SRC")
        .unwrap_or_else(|_| "/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel/SSVlib".into());
    let p = std::path::PathBuf::from(raw);
    let modules = if p.file_name().is_some_and(|n| n == "SSVlib") {
        p.parent().map(|x| x.to_path_buf()).unwrap_or(p)
    } else {
        p
    };
    if !modules.is_dir() {
        eprintln!("SKIP: SSV tree not reachable ({modules:?})");
        return None;
    }
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    if std::process::Command::new(&cxx)
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIP: no C++ compiler ({cxx}) for the SSV addon build");
        return None;
    }
    let out = std::process::Command::new("bash")
        .arg(repo_root().join("scripts/build_ssv_addon.sh"))
        .env("CXX", &cxx)
        .output()
        .expect("run scripts/build_ssv_addon.sh");
    if out.status.code() == Some(2) {
        eprintln!(
            "SKIP: build_ssv_addon.sh capability gate: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return None;
    }
    assert!(
        out.status.success(),
        "SSV addon build failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let so = repo_root().join("Addon/ext/SSV_Atlantis.so");
    so.exists().then_some(so)
}

/// The game path end-to-end on a real SSV Atlantis: mini scenario ->
/// app::seed_sims -> app::spawn_addon_vessels (in-memory VESSEL block +
/// classic Config/Vessels/Atlantis.cfg seam) -> app::step_addon_sims ticks
/// -> real caps (mass > 0 after first step), orbit integrates, no crash.
#[cfg(unix)]
#[test]
fn t80_app_spawns_and_steps_ssv_atlantis() {
    let _g = t80_serial();
    let Some(so) = prepared_ssv_addon() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("orbiter-t80-app-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let addon_dir = dir.join("Addon");
    std::fs::create_dir_all(&addon_dir).unwrap();
    std::fs::copy(&so, addon_dir.join("SSV_Atlantis.so")).unwrap();

    // Classic CWD = Orbiter root: stage SSV's own literal-backslash data
    // files and the user-authored vessel cfg (same file the shim in-game
    // test writes — Atlantis.cfg ships with NO SSV checkout, classic model).
    let ssv_root = repo_root().join("SSV");
    for (src, lit) in [
        ("Config/SSV_RunwayDB.csv", "Config\\SSV_RunwayDB.csv"),
        ("Missions/SSV/STS-61G.json", "Missions\\SSV\\STS-61G.json"),
    ] {
        let from = ssv_root.join(src);
        if !from.exists() {
            eprintln!("SKIP: SSV data file missing ({from:?}) — fixture stale");
            return;
        }
        std::fs::copy(&from, dir.join(lit)).expect("stage classic-relative data");
    }
    std::fs::create_dir_all(dir.join("Config/Vessels")).unwrap();
    std::fs::write(
        dir.join("Config/Vessels/Atlantis.cfg"),
        "# SSV Atlantis vessel cfg (classic flat-key form)\n\
         EIUDataRecorder TRUE\n\
         PositionLabelTime 7\n\
         AutoActionLandingGear TRUE\n\
         AutoActionDragChute FALSE\n\
         RHCRate 0.25\n\
         RPTARate 0.5\n\
         BrakeRate 1.5\n\
         Alarm1x TRUE\n",
    )
    .unwrap();
    std::env::set_current_dir(&dir).expect("chdir to classic-CWD scratch");

    // Mini scenario wrapping the verbatim STS-61G Atlantis VESSEL block
    // (fixture shared with the shim in-game test).
    let block = std::fs::read_to_string(
        repo_root().join("crates/orbitersdk_shim/tests/fixtures/ssv_sts61g_atlantis_vessel.scn"),
    )
    .expect("VESSEL block fixture");
    let scn_text = format!("BEGIN_HEADER\nDATE 52000.5\nEND_HEADER\nBEGIN_SHIPS\nAtlantis:Atlantis\n{block}END\nEND_SHIPS\n");
    let scn_path = dir.join("t80_atlantis.scn");
    std::fs::write(&scn_path, &scn_text).unwrap();
    let scenario = scn::parse_file(&scn_path).expect("t80 scenario parses");

    let addons = orbitersdk_shim::registry::AddonRegistry::scan(&addon_dir);
    assert_eq!(addons.class("Atlantis"), Some("SSV_Atlantis.so"));

    // The exact build_scene sequence, headless.
    let eph = ephem::Ephemeris::new();
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    let mut sims = app::app::seed_sims(&scenario, &eph, &mjd);
    app::app::wire_docks(&mut sims, &scenario);
    assert_eq!(sims.len(), 1, "bridge must seed the Atlantis sim");
    let mut live = app::app::spawn_addon_vessels(&scenario, &sims, mjd, &addons, &scn_text);
    assert_eq!(
        live.len(),
        1,
        "addon vessel must spawn through the game path"
    );
    assert_eq!(live[0].0, "Atlantis");
    let _ = addons.take_log();

    // Per-frame pump on the app's clocks (0.1 s ticks, focus = Atlantis,
    // throttle 0 — coast like the STS-61G in-orbit fixture).
    let mut nominal: Vec<(String, f64)> = Vec::new();
    let p0 = sims[0].1.state.pos;
    for _ in 0..50 {
        app::app::step_addon_sims(
            &mut sims,
            &mut live,
            &mut nominal,
            &addons,
            Some("Atlantis"),
            0.0,
            0.1,
            59000.0,
        );
        assert!(!sims[0].1.state.pos.x.is_nan(), "Atlantis state NaN");
    }

    // Real caps after the first clbkPreStep (SSV UpdateMassAndCoG,
    // Atlantis.cpp:1268/5597) — and the physics body adopted them.
    let caps = addons.caps(&live[0].1);
    let mass = sims[0].1.config.mass;
    eprintln!(
        "T80 app-path Atlantis: caps mass={} size={} thrusters={} | sim mass={} nominal={:?}",
        caps.empty_mass_kg,
        caps.size_m,
        caps.thrusters.len(),
        mass,
        nominal
    );
    assert!(caps.empty_mass_kg > 0.0, "addon mass never landed");
    assert!(
        (mass - (caps.empty_mass_kg + orbitersdk_shim::physics_bridge::ADDON_FUEL_KG)).abs() < 1e-9,
        "sim mass must equal vessel_config from caps: {mass} vs {}",
        caps.empty_mass_kg + orbitersdk_shim::physics_bridge::ADDON_FUEL_KG
    );
    assert_eq!(
        nominal
            .iter()
            .find(|(n, _)| n == "Atlantis")
            .map(|(_, t)| *t),
        Some(caps.thrusters[0].1),
        "throttle baseline must be the addon's main-engine thrust"
    );
    // Orbit integrates through the addon-backed body.
    let moved = (sims[0].1.state.pos - p0).length();
    assert!(moved > 1.0, "Atlantis did not integrate ({moved} m)");
    println!("T80 app-path Atlantis: flew {} m, mass {mass:.0} kg", moved);

    drop(live); // shim destroy path clean
    drop(addons);
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(not(unix))]
#[test]
fn t80_app_spawns_and_steps_ssv_atlantis() {
    eprintln!("SKIP: SSV addon app path is unix-only");
}

/// Regression guard: for a NATIVE-only scenario, `step_addon_sims` must be
/// bit-identical to the pre-T80 inline draw_frame sequence (throttle sync +
/// RK4 substeps + docked re-derivation, replicated verbatim here). Runs
/// without any addon capability — pure CPU, every leg, every CI runner.
#[test]
fn t80_native_step_bitwise_identical_to_inline_sequence() {
    let path = repo_root().join("tests/fixtures/upstream_iss.scn");
    let scenario = scn::parse_file(&path).expect("iss fixture parses");
    let eph = ephem::Ephemeris::new();
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    let mut a = app::app::seed_sims(&scenario, &eph, &mjd);
    app::app::wire_docks(&mut a, &scenario);
    assert!(!a.is_empty());
    let mut b = a.clone();
    assert!(b.len() >= 2, "fixture must exercise the docked path");

    let addons = orbitersdk_shim::registry::AddonRegistry::new();
    let mut live: Vec<(String, orbitersdk_shim::registry::AddonVessel)> = Vec::new();
    let mut nominal: Vec<(String, f64)> = Vec::new();
    let focus = a[0].0.clone();
    let throttle = 0.5;
    let dt_sim = 30.0f64; // 3 RK4 substeps
    let n_sub = (dt_sim / 10.0).ceil().max(1.0) as usize;

    for _ in 0..30 {
        app::app::step_addon_sims(
            &mut a,
            &mut live,
            &mut nominal,
            &addons,
            Some(&focus),
            throttle,
            dt_sim,
            59000.0,
        );
        // --- pre-T80 inline sequence, verbatim (app.rs @ 8b24e4d) ---
        let nominal_ref = physics::VesselConfig::default().thrust_n;
        if let Some(i) = b.iter().position(|(s, _)| s == &focus) {
            ref_sync_flight(&mut b[i].1, throttle, nominal_ref);
        }
        for (_, sim) in b.iter_mut() {
            for _ in 0..n_sub {
                sim.step(dt_sim / n_sub as f64);
            }
        }
        for c in 0..b.len() {
            let Some(partner) = b[c].1.dock.as_ref().map(|d| d.partner.clone()) else {
                continue;
            };
            let Some(p) = b.iter().position(|(n, _)| *n == partner) else {
                continue;
            };
            if p == c {
                continue;
            }
            let psim = b[p].1.clone();
            b[c].1.apply_dock(&psim);
        }
    }
    for (x, y) in a.iter().zip(b.iter()) {
        assert_eq!(x.0, y.0);
        let (xs, ys) = (&x.1, &y.1);
        assert_eq!(xs.t.to_bits(), ys.t.to_bits(), "sim clock diverged {}", x.0);
        for (label, u, v) in [
            ("pos", xs.state.pos, ys.state.pos),
            ("vel", xs.state.vel, ys.state.vel),
        ] {
            assert_eq!(
                (u.x.to_bits(), u.y.to_bits(), u.z.to_bits()),
                (v.x.to_bits(), v.y.to_bits(), v.z.to_bits()),
                "{} {label} diverged",
                x.0
            );
        }
        assert_eq!(xs.config.mass.to_bits(), ys.config.mass.to_bits());
        assert_eq!(xs.config.thrust_n.to_bits(), ys.config.thrust_n.to_bits());
    }
    println!("T80 native step: {} sims bit-identical over 900 s", a.len());
}

/// `sync_flight` (app-private) — verbatim copy for the reference leg.
fn ref_sync_flight(sim: &mut physics::VesselSim, throttle: f64, nominal_thrust: f64) {
    sim.config.thrust_n = throttle * nominal_thrust;
    if throttle <= 0.0 {
        sim.burn = None;
    } else if sim.burn.is_none() {
        let dir = match sim.attitude {
            Some(physics::AttitudeMode::Retrograde) => physics::BurnDir::Retrograde,
            Some(physics::AttitudeMode::Radial) => physics::BurnDir::Radial,
            _ => physics::BurnDir::Prograde,
        };
        sim.burn = Some((sim.t, f64::INFINITY, dir));
    }
}
