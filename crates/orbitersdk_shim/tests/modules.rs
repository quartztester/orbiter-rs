// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T64 (issue #24): Modules-dialog backend — enable-state persistence
//! (Config/addons.cfg format), scan-with-disabled, the class/spawn choke
//! point gating, and the live-enable dlopen delta. Capability-gated like
//! shim_smoke.rs: no C++ toolchain and no prebuilt `.so` -> skip with note.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

/// One process-global shim host slot (v0): addon-touching tests in this
/// binary share this lock (same rule as shim_smoke.rs).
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

/// Build/locate the test addon; None = skip (printed).
fn prepared_addon() -> Option<PathBuf> {
    let so = repo_root().join("Addon/testaddon_vessel.so");
    if so.exists() {
        return Some(so);
    }
    // Unix-only g++/bash build path (same rule as shim_smoke.rs).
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
    assert!(out.status.success(), "addon build failed");
    so.exists().then_some(so)
}

fn temp_scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orbiter-modules-{}-{}", tag, std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Pure persistence round-trip + lenient parsing (no toolchain needed).
#[test]
fn addons_cfg_roundtrip_and_lenient_lines() {
    let dir = temp_scratch("cfg");
    let path = dir.join("addons.cfg");
    let rows = vec![("a.so".to_string(), true), ("b.so".to_string(), false)];
    orbitersdk_shim::registry::write_cfg_rows(&path, &rows).unwrap();
    let disabled = orbitersdk_shim::registry::load_disabled_cfg(&path);
    assert_eq!(disabled, vec!["b.so".to_string()]);
    // Lenient: comments, blanks, garbage and bad values are skipped, the
    // one good `false` line still disables its module.
    let text = "# comment\n\nnot-a-kv-line\nx.so=maybe\nc.so = FALSE \n";
    let d = orbitersdk_shim::registry::parse_disabled_cfg(text);
    assert_eq!(d, vec!["c.so".to_string()]);
    // Missing file = nobody disabled.
    assert!(orbitersdk_shim::registry::load_disabled_cfg(&dir.join("absent.cfg")).is_empty());
}

/// The full dialog flow on the REAL testaddon .so: start-disabled scan
/// lists the module without dlopen, resolution/spawn refuse, live-enable
/// dlopens and resolves, disable refuses again, cfg round-trips state.
#[test]
fn disabled_module_refuses_until_live_enabled() {
    let _g = host_lock();
    let Some(so) = prepared_addon() else { return };
    let dir = temp_scratch("toggle");
    let addon_dir = dir.join("Addon");
    std::fs::create_dir_all(&addon_dir).unwrap();
    std::fs::copy(&so, addon_dir.join("testaddon_vessel.so")).unwrap();
    let cfg = dir.join("Config/addons.cfg");

    use orbitersdk_shim::registry::AddonRegistry;
    // Disabled at scan: listed, classes unknown (no dlopen), refuses.
    let mut reg = AddonRegistry::scan_with(&addon_dir, &["testaddon_vessel.so".to_string()]);
    assert_eq!(reg.modules().len(), 1);
    let m = &reg.modules()[0];
    assert!(!m.enabled && m.classes.is_empty());
    assert!(
        reg.class("TestVessel").is_none(),
        "disabled must not resolve"
    );
    assert!(
        reg.spawn("TestVessel", 51549.0).is_none(),
        "disabled must not spawn"
    );

    // Enable (the dialog's live delta): dlopen NOW, class resolves.
    reg.set_enabled(&addon_dir, "testaddon_vessel.so", true)
        .unwrap();
    assert!(reg.modules()[0].classes.iter().any(|c| c == "TestVessel"));
    assert_eq!(reg.class("testvessel"), Some("testaddon_vessel.so"));

    // Persist, re-read: still enabled after restart-equivalent scan.
    reg.write_cfg(&cfg).unwrap();
    assert!(
        orbitersdk_shim::registry::load_disabled_cfg(&cfg).is_empty(),
        "enabled must persist as absence-from-disabled"
    );

    // Disable: resolution refused immediately, spawn refused too.
    reg.set_enabled(&addon_dir, "testaddon_vessel.so", false)
        .unwrap();
    assert!(reg.class("TestVessel").is_none());
    assert!(reg.spawn("TestVessel", 51549.0).is_none());
    reg.write_cfg(&cfg).unwrap();
    assert_eq!(
        orbitersdk_shim::registry::load_disabled_cfg(&cfg),
        vec!["testaddon_vessel.so".to_string()]
    );
}

/// Unlisted-in-cfg = enabled (classic Modules semantics): a plain scan
/// resolves exactly like before T64 (empty-Add-on / default path intact).
#[test]
fn unlisted_module_is_enabled_by_default() {
    let _g = host_lock();
    let Some(so) = prepared_addon() else { return };
    let dir = temp_scratch("default");
    std::fs::create_dir_all(dir.join("Addon")).unwrap();
    std::fs::copy(&so, dir.join("Addon/testaddon_vessel.so")).unwrap();
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir.join("Addon"));
    assert!(reg.modules()[0].enabled);
    assert_eq!(reg.class("TestVessel"), Some("testaddon_vessel.so"));
    assert!(reg.is_enabled("whatever-not-listed.so"));
}
