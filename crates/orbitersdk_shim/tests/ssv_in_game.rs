// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T75 (issue #24): the STAGED SSV build as a real in-game addon. Same
//! flow ext_addons.rs proves for HR1/Luna3, now for `Addon/ext/
//! SSV_Atlantis.so` (scripts/build_ssv_addon.sh): startup `/Addon` scan ->
//! AddonRegistry -> class `Atlantis` resolves through the class chain ->
//! spawn + clbkSetClassCaps + clbkPreStep ticks -> Modules live-enable +
//! Config/addons.cfg persistence (the exact T64 dialog machinery).
//!
//! T78 wall update (issue #25): the SCENARIO STREAM is now grounded.
//! `oapiReadScenario_nextline` is a real reader (classic 2024 contract:
//! `char *&` set to an internal buffer, EOF = 0), fed by the OPTIONAL
//! export `orbitersdk_addon_load_state(void*, const char *block)`: the
//! host hands over a scenario VESSEL block, the shim queues the lines and
//! drives clbkLoadStateEx over them. Spawn order = classic (2024
//! Vessel.cpp create -> SetClassCaps -> Read(scn){LoadStateEx ->
//! SetStateEx}): registry `spawn` drives set_caps -> load_state ->
//! set_state whenever the export exists AND the host seam
//! `ORBITER_VESSEL_STATE` names a readable block file; HR1/Luna3 (no
//! seam set) keep the exact pre-T78 path. Fixture: the verbatim Atlantis
//! body of SSV's own `STS-61G/Atlantis in orbit.scn` — its `MISSION
//! STS-61G` line takes SSV down the CreateSubsystems branch
//! (Atlantis.cpp:1048), so subsystems, payload bay and the orbit
//! configuration all become real before clbkSetStateEx runs. Measured
//! caps/limits of this drive are pinned below; if the drive regresses,
//! the pins fail with the exact values.
//! T78 activation requirements this test carries (both were spawn
//! SIGSEGVs found under gdb): (1) SSV opens classic CWD-relative data
//! with LITERAL backslashes (`Config\\SSV_RunwayDB.csv` throw-and-abort,
//! `Missions\\SSV\\<mission>.json`) — the test stages SSV's own shipped
//! files under those literal names in the scan dir and chdirs there,
//! like the real install's Orbiter-root CWD. (2) SSV's MSVC-era
//! `sscanf_s(buf, 32, ...)` size words must be dropped, not passed on —
//! the shim .so interposes a real sscanf_s (see shim.cpp), pinned by
//! tests/t78_sscanf_s_pin.rs.
//! What IS proven: the real SSV OV code runs (its own (SSV_OV) log lines
//! arrive through the host log), the real Atlantis.cfg is opened and
//! parsed, 50 clbkPreStep ticks integrate without crash or NaN, destroy
//! is clean.
//!
//! Capability gates (skip cleanly, like ssv_staged_sweep.rs): unix only
//! (addon build is), g++ present, SSV tree reachable — else the build
//! script exits 2 and every test below returns with a SKIP note.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

/// Process-global shim host slot (v0): tests in this binary serialize.
static HOST_TEST_LOCK: Mutex<()> = Mutex::new(());

fn host_lock() -> MutexGuard<'static, ()> {
    HOST_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Same helper as ssv_staged_sweep.rs — absent SSV tree skips.
fn ssv_modules_root() -> Option<PathBuf> {
    let raw = std::env::var("SSV_SRC")
        .unwrap_or_else(|_| "/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel/SSVlib".into());
    let p = PathBuf::from(raw);
    let modules = if p.file_name().is_some_and(|n| n == "SSVlib") {
        p.parent().map(|x| x.to_path_buf()).unwrap_or(p)
    } else {
        p
    };
    modules.is_dir().then_some(modules)
}

/// Build the addon; None = capability skip (printed). Unix-only build path.
fn prepared_ssv_addon() -> Option<PathBuf> {
    if !cfg!(unix) {
        eprintln!("SKIP: SSV addon build path is unix-only");
        return None;
    }
    ssv_modules_root()?;
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    if Command::new(&cxx).arg("--version").output().is_err() {
        eprintln!("SKIP: no C++ compiler ({cxx}) for the SSV addon build");
        return None;
    }
    let out = Command::new("bash")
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

fn temp_scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orbiter-ssv-{}-{}", tag, std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// T77: the two tests in this file share PROCESS-global state — the
/// AddonRegistry singleton, the warn_once set, and (decisively) dlopen
/// state: `enable_persist` disables + dlclose()s while `spawn` may be
/// mid-call in that same .so, which SIGSEGVs (measured under the default
/// parallel harness; --test-threads=1 passes). The workspace gate runs
/// serial, but the tests must not depend on that: serialize here.
fn ssv_serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// The end-to-end in-game path for the staged SSV build. Steps reported:
/// build / load / classlist / spawn / integrate / destroy — each asserted,
/// not assumed.
#[test]
fn ssv_atlantis_loads_resolves_spawns_and_steps() {
    let _g = host_lock();
    let _serial = ssv_serial();
    let Some(so) = prepared_ssv_addon() else {
        return;
    };

    // Isolated scan dir (same convention as ext_addons.rs — never disturb
    // the built-in Addon/ scan).
    let dir = temp_scratch("scan");
    std::fs::copy(&so, dir.join("SSV_Atlantis.so")).unwrap();

    // T78: the classic host's CWD is the Orbiter root, and SSV opens a few
    // data files by classic RELATIVE path (LandingSite.cpp now opens
    // "Config/SSV_RunwayDB.csv" — the Linux abort fix, see
    // patches/ssv-msvc-isms.patch hunk 6; MissionFileManagement still opens
    // `Missions\\SSV\\<name>.json` with literal backslashes). Stage SSV's
    // own shipped files under those names and run from the scan dir, so
    // CWD-relative opens resolve like the real install.
    let ssv_root = repo_root().join("SSV");
    for (src, lit) in [
        ("Config/SSV_RunwayDB.csv", "Config/SSV_RunwayDB.csv"),
        ("Missions/SSV/STS-61G.json", "Missions\\SSV\\STS-61G.json"),
    ] {
        let from = ssv_root.join(src);
        if !from.exists() {
            eprintln!("SKIP: SSV data file missing ({from:?}) — fixture stale");
            return;
        }
        if let Some(p) = dir.join(lit).parent() {
            std::fs::create_dir_all(p).ok();
        }
        std::fs::copy(&from, dir.join(lit)).expect("stage classic-relative data");
    }
    std::env::set_current_dir(&dir).expect("chdir to scan dir (classic CWD)");

    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);
    let _ = reg.take_log(); // spawn logs start clean

    // Modules row (the dialog list) + class table advertised honestly.
    let row = reg
        .modules()
        .iter()
        .find(|m| m.file == "SSV_Atlantis.so")
        .expect("SSV_Atlantis.so row in ModulesState");
    assert!(row.enabled, "unlisted-in-cfg default = enabled");
    assert!(
        row.classes.iter().any(|c| c == "Atlantis"),
        "class table must advertise Atlantis (honest name from the .so), got {:?}",
        row.classes
    );

    // Class-resolution chain (NOT the procedural fallback): the registry
    // gate answers, case-insensitively per the upstream CLASSNAME rule.
    assert_eq!(reg.class("Atlantis"), Some("SSV_Atlantis.so"));
    assert_eq!(reg.class("atlantis"), Some("SSV_Atlantis.so"));

    // T76: real Atlantis.cfg through the host cfg seam. The classic host
    // opens Config/Vessels/<class>.cfg before clbkSetClassCaps; here the
    // test IS that host (ORBITER_VESSEL_CFG, same seam spirit as
    // ORBITER_ADDON_DIR), writing the exact flat-key file SSVOptions::Parse
    // consumes. Tests in this binary serialize on HOST_TEST_LOCK, so the
    // process-global env write is safe.
    let vessel_cfg = dir.join("Atlantis.cfg");
    std::fs::write(
        &vessel_cfg,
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
    std::env::set_var("ORBITER_VESSEL_CFG", &vessel_cfg);

    // T78: the scenario VESSEL block seam (issue #25). Fixture = verbatim
    // Atlantis body of SSV's own scenario
    // Scenarios/Space Shuttle Vessel/Theoretical missions/STS-61G/
    // "Atlantis in orbit.scn" (lines between `Atlantis:SSV_OV` and its END;
    // the classic host consumes both terminators itself, so they are not
    // part of the fed stream).
    let scn_block =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ssv_sts61g_atlantis_vessel.scn");
    std::env::set_var("ORBITER_VESSEL_STATE", &scn_block);

    // Spawn: create + clbkSetClassCaps + clbkLoadStateEx(scenario stream)
    // + clbkSetStateEx through the shim — classic spawn order, real SSV code.
    let v = reg.spawn("Atlantis", 52000.0).expect("Atlantis spawn");
    let boot_log = reg.take_log();
    std::env::remove_var("ORBITER_VESSEL_CFG");
    std::env::remove_var("ORBITER_VESSEL_STATE");
    assert!(
        boot_log
            .iter()
            .any(|l| l.contains("clbkLoadStateEx: 1039 scenario lines")),
        "spawn must drive clbkLoadStateEx over the grounded scenario stream \
         (1039 fixture lines), got: {boot_log:?}"
    );
    assert!(
        boot_log
            .iter()
            .any(|l| l.contains("Loading mission STS-61G")),
        "the MISSION fixture line must reach SSV's clbkLoadStateEx parser \
         (subsystem creation gate, Atlantis.cpp:1048), got: {boot_log:?}"
    );
    assert!(
        boot_log
            .iter()
            .any(|l| l.contains("Set Orbiter configuration")),
        "clbkSetStateEx must run AFTER the scenario load (subsystems exist), \
         got: {boot_log:?}"
    );
    assert!(
        boot_log.iter().any(|l| l.contains("(SSV_OV)")),
        "the addon's own (SSV_OV) init lines must reach the host log (proof \
         the staged SSV code ran), got: {boot_log:?}"
    );
    assert!(
        boot_log.iter().any(|l| l.contains("(shim-cfg) opened")),
        "clbkSetClassCaps must run against the OPENED Atlantis.cfg stream \
         (grounded in scripts/../shim set_caps), got: {boot_log:?}"
    );

    // T78 measured lifecycle (issue #25): the scenario drive put SSV's own
    // SetOrbiterConfiguration in charge — spawn delivers the REAL capsule
    // (19.6 m) and thruster battery (8 registered) through clbkSetStateEx.
    // Mass is deliberately not here yet: SSV defers UpdateMassAndCoG to
    // the first clbkPreStep (Atlantis.cpp:1268, `firstStep`), so the
    // honest spawn-time readback is size+thrusters with empty mass 0.
    let caps = reg.caps(&v);
    eprintln!(
        "SSV spawn caps: mass={} size={} thrusters={}",
        caps.empty_mass_kg,
        caps.size_m,
        caps.thrusters.len()
    );
    assert!(
        caps.size_m == 19.6 && caps.thrusters.len() == 8 && caps.empty_mass_kg == 0.0,
        "spawn caps changed: {} / {} / {} — SSV's deferred-mass lifecycle \
         (UpdateMassAndCoG on first clbkPreStep) no longer holds",
        caps.empty_mass_kg,
        caps.size_m,
        caps.thrusters.len()
    );

    // T79 (issue #26): the hull + fittings meshes must be attached as REAL
    // requested meshes (resolved from SSV/Meshes through the shim mesh
    // search path), read back through the OPTIONAL exports — a fallback
    // sphere has NO mesh names at all, so count > 0 + the exact classic
    // hull key is the honest "real orbiter, not a stand-in" assertion.
    let meshes = reg.mesh_names(&v);
    eprintln!(
        "T79 Atlantis mesh readback: {} names, first = {:?}",
        meshes.len(),
        meshes.first()
    );
    assert!(
        !meshes.is_empty(),
        "Atlantis attached NO meshes — draw path would fall back to a sphere"
    );
    assert!(
        meshes.iter().any(|m| m == "SSV\\OV\\OV"),
        "the hull key SSV\\OV\\OV (ParameterValues.h:170) must be among the \
         AddMesh keys, got {meshes:?}"
    );
    assert!(
        !meshes
            .iter()
            .any(|m| m.contains("fallback") || m.contains("sphere")),
        "no synthetic/fallback mesh names may be recorded, got {meshes:?}"
    );

    // Integrate: 50 clbkPreStep ticks through the shim, no crash. Tick 0
    // runs SSV's UpdateMassAndCoG -> SetEmptyMass(pMission->GetOrbiterMass()
    // + subsystems + payload), so caps carry real mass right after.
    for i in 0..50 {
        reg.pre_step(&v, i as f64 * 0.1, 0.1, 0, 59000.0);
        reg.post_step(&v, i as f64 * 0.1, 0.1);
    }
    let caps = reg.caps(&v);
    let cfg = orbitersdk_shim::physics_bridge::vessel_config(&caps);
    eprintln!(
        "SSV post-first-step caps: mass={} size={} thrusters={} -> vessel_config {}",
        caps.empty_mass_kg,
        caps.size_m,
        caps.thrusters.len(),
        if cfg.is_some() { "SOME" } else { "None" }
    );
    assert!(
        caps.empty_mass_kg > 0.0,
        "UpdateMassAndCoG (SSV Atlantis.cpp:1268/5597) must have set a real \
         empty mass via SetEmptyMass; got {}",
        caps.empty_mass_kg
    );
    let cfg = cfg.expect("vessel_config from real SSV mass/size/thrusters");
    {
        use obcore::BodyState;
        let primary = physics::Primary::from_body(planetary::sol().lookup("Earth").unwrap());
        let st = BodyState {
            pos: obcore::Vec3::new(7.0e6, 0.0, 0.0),
            vel: obcore::Vec3::new(0.0, 7546.08, 0.0),
            ..Default::default()
        };
        let mut sim = physics::VesselSim::orbital(cfg, primary, st);
        let p0 = sim.state.pos;
        for i in 0..50 {
            reg.pre_step(&v, sim.t, 0.1, 0, 59000.0);
            reg.post_step(&v, sim.t, 0.1);
            sim.step(0.1);
            assert!(!sim.state.pos.x.is_nan(), "Atlantis state NaN at {i}");
        }
        assert!(
            (sim.state.pos - p0).length() > 1.0,
            "Atlantis did not integrate"
        );
    }

    // Honest warn inventory: every host function SSV hit that v0 stubs
    // (spawn-time warns land in boot_log, stepping warns in post_log).
    let post_log = reg.take_log();
    let warn: Vec<String> = boot_log
        .iter()
        .chain(post_log.iter())
        .filter(|l| l.contains("NOT IMPLEMENTED") || l.contains("ssv-addon-stub"))
        .cloned()
        .collect();
    eprintln!(
        "SSV runtime stub-warn inventory ({} lines):\n{}",
        warn.len(),
        warn.join("\n")
    );
    // T76: the grounded caps-stream family must have dropped OFF the warn
    // log (real parses, no stub hit) — while the STILL-missing surface
    // keeps warning (no silent lies).
    for grounded in [
        "oapiReadItem_bool",
        "oapiReadItem_int",
        "oapiReadItem_float",
    ] {
        assert!(
            !warn.iter().any(|l| l.contains(grounded)),
            "{grounded} is grounded (file-backed cfg reader) — its warn must \
             be gone, got: {warn:?}"
        );
    }
    assert!(
        warn.iter()
            .any(|l| l.contains("NOT IMPLEMENTED") || l.contains("ssv-addon-stub")),
        "the warn-once wall must remain for the STILL-stubbed surface; an \
         empty inventory means warn routing broke"
    );

    drop(v); // shim destroy path must run clean
    std::fs::remove_dir_all(&dir).ok();
}

/// Modules-dialog flow on the SSV row: disable-at-scan refuses class+spawn,
/// live-enable dlopens and resolves, Config/addons.cfg round-trips both
/// states (the exact T64 persistence path the UI calls).
#[test]
fn ssv_atlantis_enable_persist_through_addons_cfg() {
    let _g = host_lock();
    let _serial = ssv_serial();
    let Some(so) = prepared_ssv_addon() else {
        return;
    };
    let dir = temp_scratch("toggle");
    // SSV's EIU subsystem dumps EIU_data_ch*.txt into the process CWD
    // every step; run from the scan dir (classic Orbiter-root CWD) so
    // scratch output never lands in the source tree.
    std::env::set_current_dir(&dir).ok();
    let addon_dir = dir.join("Addon");
    std::fs::create_dir_all(&addon_dir).unwrap();
    std::fs::copy(&so, addon_dir.join("SSV_Atlantis.so")).unwrap();
    let cfg = dir.join("Config/addons.cfg");

    use orbitersdk_shim::registry::AddonRegistry;
    let mut reg = AddonRegistry::scan_with(&addon_dir, &["SSV_Atlantis.so".to_string()]);
    let row = reg
        .modules()
        .iter()
        .find(|m| m.file == "SSV_Atlantis.so")
        .expect("row listed while disabled");
    assert!(
        !row.enabled && row.classes.is_empty(),
        "disabled: listed, not dlopened"
    );
    assert!(reg.class("Atlantis").is_none(), "disabled must not resolve");
    assert!(
        reg.spawn("Atlantis", 52000.0).is_none(),
        "disabled must not spawn"
    );
    reg.write_cfg(&cfg).unwrap();
    assert_eq!(
        orbitersdk_shim::registry::load_disabled_cfg(&cfg),
        vec!["SSV_Atlantis.so".to_string()]
    );

    // Live enable (the dialog's in-session toggle): dlopen NOW, resolve.
    reg.set_enabled(&addon_dir, "SSV_Atlantis.so", true)
        .unwrap();
    assert!(reg
        .modules()
        .iter()
        .any(|m| m.file == "SSV_Atlantis.so" && m.classes.iter().any(|c| c == "Atlantis")));
    assert_eq!(reg.class("Atlantis"), Some("SSV_Atlantis.so"));
    reg.write_cfg(&cfg).unwrap();
    assert!(
        orbitersdk_shim::registry::load_disabled_cfg(&cfg).is_empty(),
        "enabled persists as absence-from-disabled"
    );
    let _ = reg.take_log();
    std::fs::remove_dir_all(&dir).ok();
}
