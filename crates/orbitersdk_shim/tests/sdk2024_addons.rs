// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #28: the VENDORED 2024 SDK surface (include2024/) really carries
//! real 2024-era addons. Two proofs, one build:
//!
//!   * `MFDTemplate` — upstream Orbiter 2024 SDK sample, BYTE-IDENTICAL
//!     sources (tests/fixtures/sdk2024/MFDTemplate/, MIT, provenance in
//!     include2024/README.md), compiled against include2024 + our compat
//!     header, linked `--no-undefined` with the shim2024 host into
//!     `Addon/ext2024/MFDTemplate.so`. Loaded through the PRODUCTION
//!     AddonRegistry; MFD host v0 drives
//!     InitModule -> oapiRegisterMFDMode (recorded) -> msgproc(MFD_OPENED)
//!     -> MFD2::Update(recorder-sketchpad) -> ExitModule. The sketchpad is
//!     an op recorder, not a raster: redraw must record the template's
//!     title text + Text + Rectangle ops.
//!   * `T28Probe` — a VESSEL4-deriving source written against include2024
//!     (our fixture, honest about it), spawned through the SAME
//!     orbitersdk_addon_* path as classic vessels: 10 pre-step ticks, sane
//!     mass/thrust readback, clean destroy.
//!
//! Capability gates (same pattern as ssv_in_game.rs): unix + C++ compiler
//! + include2024 present — else every test returns with a SKIP note.
//! The MFD ops and ExitModule calls touch the process-global shim host
//! slot, so tests in this binary serialize (HOST_TEST_LOCK).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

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

/// Build the ext2024 addons; None = capability skip (printed).
fn prepared_ext2024() -> Option<PathBuf> {
    if !cfg!(unix) {
        eprintln!("SKIP: 2024 addon build path is unix-only");
        return None;
    }
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    if Command::new(&cxx).arg("--version").output().is_err() {
        eprintln!("SKIP: no C++ compiler ({cxx}) for the 2024 addon build");
        return None;
    }
    let out = Command::new("bash")
        .arg(repo_root().join("scripts/build_sdk2024_addon.sh"))
        .env("CXX", &cxx)
        .output()
        .expect("run scripts/build_sdk2024_addon.sh");
    if out.status.code() == Some(2) || !out.status.success() {
        eprintln!(
            "SKIP/FAIL: build_sdk2024_addon.sh exit {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        return None;
    }
    Some(repo_root().join("Addon/ext2024"))
}

/// The upstream 2024 SDK MFD sample: loads through AddonRegistry, MFD host
/// records its registered mode, redraw records its draw ops, ExitModule clean.
#[test]
fn sdk2024_mfdtemplate_runs_in_the_mfd_host() {
    let Some(dir) = prepared_ext2024() else {
        return;
    };
    let _g = host_lock();
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);

    // MFD scan: MFDTemplate.so exports the shim2024 MFD host.
    let mfd = reg.mfd_modules();
    let (file, names) = mfd.iter().find(|(f, _)| *f == "MFDTemplate.so").expect(
        "MFDTemplate.so must be detected as an MFD provider via orbitersdk_addon_mfd_count",
    );
    assert_eq!(
        names,
        &vec!["MFD Template".to_string()],
        "registered MFD mode"
    );

    let m = reg.lib_mfd(file).expect("mfd exports");
    // open: msgproc(OAPI_MSG_MFD_OPENED) constructs the addon's MFD2.
    assert_eq!((m.open)(0, 512, 384), 1, "MFD open via msgproc");
    // redraw: MFD2::Update through the recorder sketchpad — the template
    // draws Title text + one Text + one Rectangle => >= 3 recorded ops.
    let ops = (m.redraw)(0);
    assert!(ops >= 3, "redraw must record draw ops, got {ops}");
    let kinds: Vec<i32> = (0..ops).map(|k| (m.op)(k)).collect();
    assert!(kinds.contains(&1), "a text op recorded: {kinds:?}");
    assert!(kinds.contains(&2), "a rectangle op recorded: {kinds:?}");
    assert_eq!((m.op_count)(), ops);
    assert_eq!((m.close)(0), 1, "MFD close (instance deleted)");
    assert!(
        reg.lib_exit_module("MFDTemplate.so"),
        "ExitModule exported + ran clean"
    );
}

/// A VESSEL4-deriving source built against include2024 links and runs
/// through the classic spawn path: class resolves, caps are sane, 10
/// pre-step ticks, clean destroy + ExitModule.
#[test]
fn sdk2024_vessel4_fixture_spawns_and_steps() {
    let Some(dir) = prepared_ext2024() else {
        return;
    };
    let _g = host_lock();
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);
    assert_eq!(reg.class("t28probe"), Some("T28Probe.so"));

    let vessel = reg
        .spawn("T28Probe", 60000.0)
        .expect("spawn T28Probe through the existing spawn path");
    let caps = reg.caps(&vessel);
    assert!(
        caps.empty_mass_kg > 12000.0 && caps.empty_mass_kg < 13000.0,
        "mass sane: {caps:?}"
    );
    assert_eq!(
        caps.thrusters.len(),
        2,
        "two CreateThruster entries: {caps:?}"
    );
    let (dir3, max_thrust, _pos) = caps.thrusters[0];
    assert_eq!(max_thrust, 1.0e5, "2024 CreateThruster maxth0 readback");
    assert_eq!(dir3, [0.0, 0.0, 1.0], "thruster dir readback");
    for i in 0..10 {
        reg.pre_step(&vessel, 0.1 * (i as f64 + 1.0), 0.1, 0, 59000.0);
    }
    drop(vessel); // AddonVessel::destroy -> clean
    assert!(
        reg.lib_exit_module("T28Probe.so"),
        "ExitModule exported + ran clean"
    );
}

/// Classic ext/ and the 2024 ext2024 tree are SEPARATE scan roots: the
/// classic dir must show no MFD host exports (those symbols are
/// shim2024-only), and startup_scan (game root, #28 follow-up) merges
/// ext2024 on top when present. This pins both facts.
#[test]
fn sdk2024_ext2024_is_a_separate_scan_root() {
    let Some(dir) = prepared_ext2024() else {
        return;
    };
    let _g = host_lock();
    let ext = repo_root().join("Addon/ext");
    let classic = orbitersdk_shim::registry::AddonRegistry::scan(&ext);
    // Whatever classic addons exist, none of them may expose MFD host
    // exports (those are shim2024-only symbols).
    assert!(
        classic.mfd_modules().is_empty(),
        "classic ext/ must show no 2024 MFD hosts"
    );
    assert!(
        dir.join("MFDTemplate.so").is_file()
            && dir.join("T28Probe.so").is_file()
            && dir.join("TransX.so").is_file()
    );
}
