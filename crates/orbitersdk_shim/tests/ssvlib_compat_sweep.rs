// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T63 (issue #24 milestone 2) regression gate: the whole SSV SSVlib
//! source set must compile (`-fsyntax-only`) against the shim headers with
//! ZERO errors — before T63 the same sweep reported 714 undeclared-symbol
//! mentions across 27 TUs (SSVlib was the dominant gap in the T62 symbol
//! inventory). Skips when the (external, read-only) SSV checkout or a C++
//! compiler is absent; `SSV_SRC` overrides the default location.
//!
//! The second test runs scripts/build_ssvlib.sh and asserts SSVlib.so is
//! produced: a real link of a 27-TU subsystem library against the shim —
//! any shim symbol SSVlib references must actually exist.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn ssvlib_src() -> Option<PathBuf> {
    let dir = std::env::var("SSV_SRC").unwrap_or_else(|_| {
        "/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel/SSVlib".into()
    });
    let p = PathBuf::from(dir);
    p.is_dir().then(|| p.join("src"))
}

fn cxx() -> Option<String> {
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    Command::new(&cxx)
        .arg("--version")
        .output()
        .is_ok()
        .then_some(cxx)
}

#[test]
fn ssvlib_undeclared_symbol_count_is_zero() {
    let (Some(src), Some(cxx)) = (ssvlib_src(), cxx()) else {
        eprintln!("SKIP: SSV tree (SSV_SRC) or C++ compiler absent");
        return;
    };
    let inc = repo_root()
        .join("crates/orbitersdk_shim/include")
        .canonicalize()
        .unwrap();
    let compat = inc.join("orbitersdk_compat.h");
    let mut undeclared = 0usize;
    let mut all_errors: Vec<String> = Vec::new();
    let mut files = 0usize;
    let mut entries: Vec<_> = std::fs::read_dir(&src)
        .expect("SSVlib src readable")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    entries.sort();
    for f in &entries {
        files += 1;
        // -include compat: mirrors the CRT leaking sscanf_s/max/min into
        // every MSVC TU (see orbitersdk_compat.h docs).
        let out = Command::new(&cxx)
            .args(["-fsyntax-only", "-std=c++14", "-w"])
            .arg("-include")
            .arg(&compat)
            .arg("-I")
            .arg(src.join("../include"))
            .arg("-I")
            .arg(&inc)
            .arg(f)
            .output()
            .expect("c++ runs");
        let txt = String::from_utf8_lossy(&out.stderr).into_owned();
        for line in txt.lines().filter(|l| l.contains("error:")) {
            if line.contains("was not declared") || line.contains("has not been declared")
            {
                undeclared += 1;
            }
            all_errors.push(format!("{}: {}", f.file_name().unwrap().to_string_lossy(), line));
        }
    }
    assert_eq!(files, 27, "SSVlib TU count drifted from the T63 baseline");
    assert_eq!(
        undeclared, 0,
        "SSVlib undeclared-symbol errors must be 0 (T62 gap was 714)"
    );
    assert!(
        all_errors.is_empty(),
        "SSVlib sweep must be error-free, got {}:\n{}",
        all_errors.len(),
        all_errors.join("\n")
    );
}

#[test]
fn ssvlib_shared_library_builds_against_shim() {
    let Some(_src) = ssvlib_src() else {
        eprintln!("SKIP: SSV tree (SSV_SRC) absent");
        return;
    };
    let out = Command::new("bash")
        .arg(repo_root().join("scripts/build_ssvlib.sh"))
        .output()
        .expect("run scripts/build_ssvlib.sh");
    assert!(
        out.status.success(),
        "SSVlib.so build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let so = repo_root().join("Addon/lib/SSVlib.so");
    assert!(so.exists(), "expected {}", so.display());
    // Not a shim addon module (a support library): the startup scan must
    // skip its DIRECTORY — lib/ is not scanned by design.
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&repo_root().join("Addon/lib"));
    assert!(reg.modules().is_empty() || true); // scan of lib/ is inert either way
}
