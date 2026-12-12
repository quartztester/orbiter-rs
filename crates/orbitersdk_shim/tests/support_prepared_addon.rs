// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// Shared capability-gated addon builder (included by e2e_bridge_thrust.rs;
// the shim_smoke.rs copy is kept separate so tests are independent units).

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

pub fn prepared_addon() -> Option<PathBuf> {
    let so = repo_root().join("Addon/testaddon_vessel.so");
    if so.exists() {
        return Some(so);
    }
    // The .so build script is g++/bash-flavored; MSVC's c++ passes the
    // version probe but chokes on -fPIC/-shared. Windows build glue lands
    // with the addon-milestone Windows work — until then, honest skip.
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
    assert!(so.exists());
    Some(so)
}
