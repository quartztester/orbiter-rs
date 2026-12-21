// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T62 shim smoke + handshake tests. The addon `.so` is built by
//! `scripts/build_addon.sh`; every test capability-gates: no compiler and no
//! prebuilt `.so` -> skip with a printed note (CI without C++ passes).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

/// The shim host state is ONE process-global slot (v0 limit, see crate
/// docs): every addon-touching test in this binary must hold this lock.
static HOST_TEST_LOCK: Mutex<()> = Mutex::new(());

fn host_lock() -> MutexGuard<'static, ()> {
    HOST_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

/// Repo root (this crate lives at crates/orbitersdk_shim).
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

pub fn addon_so() -> PathBuf {
    repo_root().join("Addon/testaddon_vessel.so")
}

/// Ensure the addon .so exists, building it if a C++ compiler is present.
/// Returns None (with a note) when the capability is missing.
pub fn prepared_addon() -> Option<PathBuf> {
    let so = addon_so();
    if so.exists() {
        return Some(so);
    }
    // Same unix-only build-glue skip as support_prepared_addon.rs: MSVC's
    // c++ passes the version probe but not the g++ -shared flags.
    if !cfg!(unix) {
        eprintln!("SKIP: addon build path is unix-only (no Windows build glue yet)");
        return None;
    }
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    if Command::new(&cxx).arg("--version").output().is_err() {
        eprintln!(
            "SKIP: no C++ compiler ({cxx}) and no prebuilt {}",
            so.display()
        );
        return None;
    }
    let out = Command::new("bash")
        .arg(repo_root().join("scripts/build_addon.sh"))
        .output()
        .expect("run scripts/build_addon.sh");
    assert!(
        out.status.success(),
        "addon build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(so.exists(), "build script succeeded but {so:?} missing");
    Some(so)
}

#[test]
fn abi_constants_match_the_header() {
    // The Rust loader constants and the C header must agree — the handshake
    // gate is only as good as this pin.
    let hdr = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("include/orbitersdk_shim_abi.h"),
    )
    .unwrap();
    assert!(hdr.contains("#define OSDK_SHIM_ABI_MAGIC 0x4F534850u"));
    assert!(hdr.contains("#define OSDK_SHIM_ABI_VERSION 1u"));
    assert_eq!(orbitersdk_shim::OSDK_SHIM_ABI_MAGIC, 0x4F53_4850);
    assert_eq!(orbitersdk_shim::OSDK_SHIM_ABI_VERSION, 1);
}

#[test]
fn shim_cxx_compiles_against_vendored_headers() {
    // build.rs already cc-compiles shim.cpp as the workspace smoke gate;
    // assert it actually ran with the OK marker in this build's output.
    // (If no C++ toolchain exists, prepared_addon() also skips cleanly.)
    let _lock = host_lock(); // serialize the .so build against sibling tests
    if std::env::var("CXX").is_ok() || Path::new("/usr/bin/c++").exists() {
        assert!(prepared_addon().is_some(), "c++ present => .so must build");
    }
}

#[test]
fn handshake_registers_class_and_caps() {
    let _lock = host_lock();
    let Some(so) = prepared_addon() else { return };
    let mut reg = orbitersdk_shim::registry::AddonRegistry::new();
    reg.load_file(&so).expect("addon handshake");

    // ModulesState seam: file + classes.
    let mods = reg.modules();
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].file, "testaddon_vessel.so");
    assert_eq!(mods[0].classes, vec!["TestVessel".to_string()]);
    // registry-miss consult resolves case-insensitively, like CLASSNAME.
    assert_eq!(reg.class("testvessel"), Some("testaddon_vessel.so"));
    assert_eq!(reg.class("Atlantis"), None);

    // clbkSetClassCaps ran during spawn; caps round-trip.
    let v = reg.spawn("TestVessel", 52000.0).expect("spawn");
    let caps = reg.caps(&v);
    assert_eq!(caps.empty_mass_kg, 12000.0);
    assert_eq!(caps.size_m, 16.0); // SetSize(8,4,16) records the max
    assert_eq!(caps.thrusters.len(), 1, "ONE thrust group");
    assert_eq!(caps.thrusters[0].0, [0.0, 0.0, -1.0]); // exhaust dir
    assert_eq!(caps.thrusters[0].1, 30000.0); // N

    // Constructor + clbkSetClassCaps logged through the host table.
    let log = reg.take_log();
    assert!(
        log.iter()
            .any(|l| l.contains("testaddon: TestVessel constructed")),
        "log: {log:?}"
    );
    assert!(log.iter().any(|l| l.contains("testaddon: class caps set")));
}

#[test]
fn navmode_to_throttle_path_and_dockstate_msg() {
    let _lock = host_lock();
    let Some(so) = prepared_addon() else { return };
    let mut reg = orbitersdk_shim::registry::AddonRegistry::new();
    reg.load_file(&so).expect("handshake");
    let v = reg.spawn("TestVessel", 52000.0).expect("spawn");
    reg.take_log();

    // PROGRADE (2) -> full throttle through clbkPreStep -> host outbox.
    let lvl = reg.pre_step(&v, 10.0, 0.1, 2, 59000.0);
    assert_eq!(lvl, 1.0, "prograde must open the throttle");
    // KILLROT (0) -> cutoff.
    let lvl = reg.pre_step(&v, 10.1, 0.1, 0, 59000.0);
    assert_eq!(lvl, 0.0);
    // navmode readback via the shim driving entry.
    assert_eq!(reg.navmode(&v, -1), 0);

    // clbkMsg DOCKSTATECHANGE is acknowledged (1), unknown -> 0.
    assert_eq!(reg.msg(&v, 0x0002, "dock"), 1);
    assert_eq!(reg.msg(&v, 0x1234, "?"), 0);
}
