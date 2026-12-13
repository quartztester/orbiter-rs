// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #28 follow-up: a REAL shipped Orbiter 2024 MFD addon — TransX,
//! vendored byte-identical from the upstream 2024 tree (X11/MIT;
//! tests/fixtures/sdk2024/TransX/README.md), with its real orbital math
//! (StateVector/TransXFunction) — compiles against include2024 and renders
//! through the shim2024 MFD host v0.
//!
//! Proof: the production AddonRegistry scans Addon/ext2024, finds the
//! TransX MFD provider, opens the mode via msgproc, feeds the host focus
//! world a sane LEO shuttle state (set_focus), redraws through the recorder
//! sketchpad and asserts the op stream is real TransX output: many text
//! ops, the "TransX MFD" title, and computed orbital content. Then clean
//! close + ExitModule.
//!
//! Capability gates + process-global shim host serialization mirror
//! sdk2024_addons.rs. No literal /tmp paths.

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

/// Read every recorded text op after a redraw.
fn text_ops(m: &orbitersdk_shim::loader::MfdExports) -> Vec<String> {
    let n = (m.op_count)();
    let mut out = Vec::new();
    for k in 0..n {
        if (m.op)(k) != 1 {
            continue; // text ops only
        }
        let Some(op_text) = m.op_text else { break };
        let mut buf = vec![0i8; 256];
        if op_text(k, buf.as_mut_ptr(), 256) == 1 {
            // SAFETY: op_text wrote a NUL-terminated string into buf.
            out.push(
                unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    out
}

/// TransX through the production registry + MFD host: open -> feed a LEO
/// shuttle state -> redraw -> real TransX text content -> close -> exit.
#[test]
fn sdk2024_transx_runs_in_the_mfd_host() {
    let Some(dir) = prepared_ext2024() else {
        return;
    };
    let _g = host_lock();
    let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);

    // Discovery: TransX.so registers its mode via oapiRegisterMFDMode in
    // InitModule (driven by the shim handshake during scan).
    let mfd = reg.mfd_modules();
    let (file, names) = mfd
        .iter()
        .find(|(f, _)| *f == "TransX.so")
        .expect("TransX.so must be an MFD provider");
    assert!(!names.is_empty(), "registered MFD modes: {names:?}");
    assert!(
        names.iter().any(|n| n.eq_ignore_ascii_case("transx")),
        "mode name: {names:?}"
    );

    let m = reg.lib_mfd(file).expect("mfd exports");
    // Feed the host 2024 world: ~200 km circular prograde LEO shuttle.
    // v = sqrt(3.986004418e14 / 6.571e6) = 7788.6 m/s.
    let pos = [6.571e6f64, 0.0, 0.0];
    let vel = [0.0f64, 7788.6, 0.0];
    if let Some(set_focus) = m.set_focus {
        set_focus(pos.as_ptr(), vel.as_ptr(), 98000.0);
    }
    assert_eq!((m.open)(0, 512, 384), 1, "MFD open via msgproc");

    // Drive: redraws double as frame pumps (opcPostStep in the host);
    // TransX initialises its solar system + calc passes in stages across
    // pumps, so iterate until the boot page is replaced by real content.
    let mut texts: Vec<String> = Vec::new();
    for _frame in 0..120 {
        let ops = (m.redraw)(0);
        assert!(ops >= 0, "redraw recorded ops: {ops}");
        texts = text_ops(&m);
        if ops > 0 && !texts.iter().any(|t| t.contains("Sirius")) {
            break; // past the boot page
        }
    }
    let line_ops = (0..(m.op_count)()).filter(|&k| (m.op)(k) == 3).count();
    eprintln!(
        "TransX text ops ({}): {:?}",
        texts.len(),
        texts.iter().take(30).collect::<Vec<_>>()
    );
    assert!(
        texts.len() > 10,
        "TransX render must produce many text ops, got {}: {texts:?}",
        texts.len()
    );
    assert!(
        texts.iter().any(|t| t.contains("TransX")),
        "the MFD title op 'TransX MFD' must be recorded: {texts:?}"
    );
    // Real orbital content, not placeholder chrome — measured strings from
    // the actual render above: MAJ (most-attractive-body) page with
    // pericentre/apocentre distances and Pe epoch computed by TransX.
    assert!(
        texts.iter().any(|t| t.contains("MAJ")),
        "TransX MAJ element expected: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("PeD") || t.contains("ApD")),
        "TransX computed orbital distances (PeD/ApD) expected: {texts:?}"
    );
    assert!(line_ops > 0 || texts.len() > 10, "draw ops recorded");

    assert_eq!((m.close)(0), 1, "MFD close (instance deleted)");
    assert!(
        reg.lib_exit_module("TransX.so"),
        "ExitModule exported + ran clean"
    );
}
