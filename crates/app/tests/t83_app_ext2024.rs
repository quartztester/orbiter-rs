// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T83 (issue #28 follow-up): the GAME's startup addon scan picks up the
//! 2024-SDK tree. `App::new` runs the exact production `startup_scan`; with
//! `Addon/ext2024/*.so` staged next to the classic root, the real shipped
//! TransX MFD bundle must be discovered (`mfd_modules()`) and stay
//! resident across sim ticks (the frame pump path from t80). Classic t80/
//! t81 semantics untouched: ext/ scanning still never sees the 2024 MFD
//! host exports.
//!
//! Capability gates mirror t80/shim sdk2024 tests: unix + g++ + build
//! script success, else SKIP. Temp dirs: temp_dir() + PID.

/// Process-global shim host slot + CWD: serialize with addon tests.
fn t83_serial() -> std::sync::MutexGuard<'static, ()> {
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

/// Build ext2024 through the production script; None = capability skip.
#[cfg(unix)]
fn prepared_ext2024() -> Option<std::path::PathBuf> {
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    if std::process::Command::new(&cxx)
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIP: no C++ compiler ({cxx}) for the 2024 addon build");
        return None;
    }
    let out = std::process::Command::new("bash")
        .arg(repo_root().join("scripts/build_sdk2024_addon.sh"))
        .env("CXX", &cxx)
        .output()
        .expect("run scripts/build_sdk2024_addon.sh");
    if out.status.code() == Some(2) {
        eprintln!(
            "SKIP: build_sdk2024_addon.sh capability gate: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return None;
    }
    assert!(
        out.status.success(),
        "2024 addon build failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let dir = repo_root().join("Addon/ext2024");
    dir.exists().then_some(dir)
}

/// App::new startup_scan sees Addon/ext2024; the TransX MFD provider is
/// resident through ticks of the game's addon frame pump.
#[cfg(unix)]
#[test]
fn t83_game_scan_finds_ext2024_mfd_and_survives_ticks() {
    let _g = t83_serial();
    let Some(built) = prepared_ext2024() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("orbiter-t83-app-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(dir.join("Addon/ext2024")).unwrap();
    for so in ["MFDTemplate.so", "T28Probe.so", "TransX.so"] {
        std::fs::copy(built.join(so), dir.join("Addon/ext2024").join(so))
            .expect("stage built ext2024 bundle");
    }
    std::env::set_current_dir(&dir).expect("chdir to classic-CWD scratch");

    // The EXACT game boot path: App::new -> registry::startup_scan().
    let app = app::app::App::new(app::app::Args::default());
    let mfd = app.addons.mfd_modules();
    let names: Vec<&str> = mfd.iter().map(|(f, _)| *f).collect();
    assert!(
        names.contains(&"TransX.so"),
        "game scan must discover the ext2024 MFD providers, got {names:?}"
    );
    let modes = &mfd.iter().find(|(f, _)| *f == "TransX.so").unwrap().1;
    assert!(
        modes.iter().any(|n| n.eq_ignore_ascii_case("transx")),
        "TransX mode registered in-game: {modes:?}"
    );
    // Classic-side module list unaffected: 2024 bundles listed, no ext/ file
    // claims an MFD host.
    assert!(
        app.addons
            .modules()
            .iter()
            .all(|m| !m.file.ends_with("/TransX.so")),
        "module rows stay file-name-only"
    );

    // Resident across ticks: the t80 frame pump with the 2024 registry
    // attached (no addon VESSEL classes among them -> live list empty;
    // the bundle stays dlopened and answers MFD drives after the ticks).
    let scn_text = "BEGIN_HEADER\nDATE 52000.5\nEND_HEADER\nBEGIN_SHIPS\nEND_SHIPS\n";
    let scn_path = dir.join("t83.scn");
    std::fs::write(&scn_path, scn_text).unwrap();
    let scenario = scn::parse_file(&scn_path).expect("t83 scenario parses");
    let eph = ephem::Ephemeris::new();
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    let mut sims = app::app::seed_sims(&scenario, &eph, &mjd);
    let mut live: Vec<(String, orbitersdk_shim::registry::AddonVessel)> = Vec::new();
    let mut nominal: Vec<(String, f64)> = Vec::new();
    for _ in 0..2 {
        app::app::step_addon_sims(
            &mut sims,
            &mut live,
            &mut nominal,
            &app.addons,
            None,
            0.0,
            0.1,
            59000.0,
        );
    }
    // Bundle still resident + drivable after the ticks.
    let reg = &app.addons;
    let m = reg
        .lib_mfd("TransX.so")
        .expect("TransX still resident after ticks");
    assert!((m.count)() >= 1, "MFD mode still registered");
    assert_eq!((m.open)(0, 512, 384), 1, "open after ticks");
    assert!((m.redraw)(0) > 0, "redraw records ops after ticks");
    assert_eq!((m.close)(0), 1, "close after ticks");
}
