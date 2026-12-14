// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #30: the real TransX maneuver workflow through the new shim2024
//! hosts — scripted input box + file-backed scenario read/write.
//!
//! Flow (all through the production registry + MFD host):
//!   1. open TransX, feed LEO state, pump past the boot page;
//!   2. navigate (keys '.', 'W') to the manoeuvre variable "Prograde vel.",
//!      press 'E' -> MFDvarfloat::enter_variable -> oapiOpenInputBox; the
//!      input host pops the scripted queue file (ORBITER2024_INPUT_FILE)
//!      and runs TransX's own SelectVariableFloat callback with "150.5" —
//!      the measured commit path (no clbkEvent needed: TransX consumes
//!      buffered keys, never raw events);
//!   3. drive MFD::WriteStatus over a temp scenario file: the file gains
//!      TransX's own save format (Ship line, FNumber, "Prograde vel." +
//!      value line, Finvars, Finish BaseFunction);
//!   4. full close/reopen: drop the registry (dlclose) + fresh scan
//!      (dlopen, all TransX statics reset) -> MFD::ReadStatus over the same
//!      file -> the maneuver value 150.5 renders again on the MFD page.
//!
//! Same capability gates + host serialization as sdk2024_transx.rs. No
//! literal /tmp paths.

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

/// Measured from include2024/OrbiterAPI.h (scancode layout):
/// OAPI_KEY_W=0x11 (view cycle), OAPI_KEY_E=0x12 (enter value ->
/// oapiOpenInputBox), OAPI_KEY_PERIOD=0x34 (next variable).
const KEY_W: u32 = 0x11;
const KEY_E: u32 = 0x12;
const KEY_EQUALS: u32 = 0x0d;
const KEY_PERIOD: u32 = 0x34;

type Mfd = orbitersdk_shim::loader::MfdExports;

/// Read every recorded text op after a redraw.
fn text_ops(m: &Mfd) -> Vec<String> {
    let n = (m.op_count)();
    let mut out = Vec::new();
    for k in 0..n {
        if (m.op)(k) != 1 {
            continue;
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

/// Pump redraws (each doubles as a frame) until the "Sirius" boot page is
/// replaced by real TransX content (same detector as sdk2024_transx.rs).
fn pump_past_boot(m: &Mfd) -> Vec<String> {
    let mut texts = Vec::new();
    for _frame in 0..120 {
        let ops = (m.redraw)(0);
        assert!(ops >= 0, "redraw recorded ops: {ops}");
        texts = text_ops(m);
        if ops > 0 && !texts.iter().any(|t| t.contains("Sirius")) {
            break;
        }
    }
    texts
}

/// Cycle views ('W') + variables ('.') until the current variable renders
/// as `needle` (TransxMFD::Update draws ONLY the current variable, so an
/// op containing the name means it is current). Returns the ops at arrival.
fn goto_variable(m: &Mfd, needle: &str) -> Vec<String> {
    let key = m.key.expect("#30 mfd key export must be present");
    let mut dots = 0;
    for step in 0..400 {
        (m.redraw)(0);
        let texts = text_ops(m);
        if texts.iter().any(|t| t.contains(needle)) {
            return texts;
        }
        if dots % 12 == 0 {
            key(0, KEY_W);
        }
        key(0, KEY_PERIOD);
        dots += 1;
        assert!(
            step < 399,
            "never reached variable {needle:?}; last: {texts:?}"
        );
    }
    unreachable!()
}

#[test]
fn sdk2024_transx_maneuver_commits_and_survives_reopen() {
    let Some(dir) = prepared_ext2024() else {
        return;
    };
    let _g = host_lock();

    let work = std::env::temp_dir().join(format!("orbiter-t30-maneuver-{}", std::process::id()));
    std::fs::remove_dir_all(&work).ok();
    std::fs::create_dir_all(&work).unwrap();
    // Scripted input queue: one answer for the one input box TransX opens
    // on the commit path (delta-V 150.5 m/s prograde).
    let input = work.join("TransX.input");
    std::fs::write(&input, "150.5\n").unwrap();
    // Single-flight via HOST_TEST_LOCK; the queue is read lazily on the
    // first input box, so ordering inside this process is fine.
    std::env::set_var("ORBITER2024_INPUT_FILE", &input);
    let scn = work.join("TransX.scn");

    // ---------- phase 1: open -> scripted commit -> save -------------------
    {
        let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);
        let m = reg.lib_mfd("TransX.so").expect("TransX mfd exports");
        let pos = [6.571e6f64, 0.0, 0.0];
        let vel = [0.0f64, 7788.6, 0.0];
        if let Some(set_focus) = m.set_focus {
            set_focus(pos.as_ptr(), vel.as_ptr(), 98000.0);
        }
        assert_eq!((m.open)(0, 512, 384), 1, "MFD open");
        pump_past_boot(m);

        // TransX hides the manoeuvre variables until Manoeuvre mode is On
        // (basefunction.cpp: m_prograde.setshow(false), re-shown by
        // switchmanoeuvremode when m_manoeuvremode changes). The discrete
        // variable has no execute-nugget, so flip it with '=' (inc_variable).
        goto_variable(m, "Manoeuvre mode");
        let key = m.key.unwrap();
        assert_eq!(
            key(0, KEY_EQUALS),
            1,
            "'=' increments 'Manoeuvre mode' -> On"
        );
        let on = {
            (m.redraw)(0);
            text_ops(m)
        };
        assert!(
            on.iter()
                .any(|t| t.contains("Manoeuvre mode") && t.contains("On"))
                || on.iter().any(|t| t.trim_end() == "On"),
            "Manoeuvre mode must flip to On: {on:?}"
        );

        // Navigate to the manoeuvre variable, commit via the input box.
        let before = goto_variable(m, "Prograde vel.");
        assert!(
            !before.iter().any(|t| t.contains("150.5")),
            "150.5 must not be set before injection: {before:?}"
        );
        assert_eq!(key(0, KEY_E), 1, "'E' opens the input box (enter_variable)");
        let after = {
            (m.redraw)(0);
            text_ops(m)
        };
        assert!(
            after.iter().any(|t| t.trim() == "150.5"),
            "injected 150.5 must render on the MFD page: {after:?}"
        );

        // ESC path: queue is exhausted; a second 'E' must be survivable
        // (real host contract: callback NOT called, value unchanged).
        assert_eq!(
            key(0, KEY_E),
            1,
            "'E' again with empty queue -> ESC, no crash"
        );
        let esc = {
            (m.redraw)(0);
            text_ops(m)
        };
        assert!(
            esc.iter().any(|t| t.trim() == "150.5"),
            "ESC leaves the committed value intact: {esc:?}"
        );

        // Save through the real scenario-writer host.
        let write = m.write_status.expect("#30 write_status export");
        let cpath = std::ffi::CString::new(scn.to_str().unwrap()).unwrap();
        assert_eq!(write(0, cpath.as_ptr()), 1, "WriteStatus -> file");
        let body = std::fs::read_to_string(&scn).expect("scenario file");
        eprintln!("--- scenario file ---\n{body}\n---------------------");
        for token in [
            "Ship",
            "Shuttle",
            "FNumber 1",
            "Prograde vel.",
            " 150.5",
            "Finvars",
            "Finish BaseFunction",
        ] {
            assert!(
                body.contains(token),
                "scenario must contain {token:?}:\n{body}"
            );
        }

        assert_eq!((m.close)(0), 1, "MFD close");
        // reg drops here -> dlclose: TransX's process-statics die with the image.
    }

    // ---------- phase 2: fresh image -> reopen from scenario ---------------
    {
        let reg = orbitersdk_shim::registry::AddonRegistry::scan(&dir);
        let m = reg
            .lib_mfd("TransX.so")
            .expect("TransX mfd exports (reopened)");
        let pos = [6.571e6f64, 0.0, 0.0];
        let vel = [0.0f64, 7788.6, 0.0];
        if let Some(set_focus) = m.set_focus {
            set_focus(pos.as_ptr(), vel.as_ptr(), 98000.0);
        }
        assert_eq!((m.open)(0, 512, 384), 1, "MFD open (fresh image)");

        // Real in-game order: ReadStatus runs at load, before the frame
        // pumps that bring the solar-system map up.
        let read = m.read_status.expect("#30 read_status export");
        let cpath = std::ffi::CString::new(scn.to_str().unwrap()).unwrap();
        assert_eq!(read(0, cpath.as_ptr()), 1, "ReadStatus <- file");

        pump_past_boot(m);
        let texts = goto_variable(m, "Prograde vel.");
        assert!(
            texts.iter().any(|t| t.contains("Prograde vel."))
                && texts.iter().any(|t| t.trim() == "150.5"),
            "maneuver 150.5 m/s must be RESTORED from the scenario file: {texts:?}"
        );

        assert_eq!((m.close)(0), 1, "MFD close (reopen)");
        assert!(reg.lib_exit_module("TransX.so"), "ExitModule clean");
    }

    // input queue file must have been consumed lazily, never rewritten
    assert_eq!(std::fs::read_to_string(&input).unwrap(), "150.5\n");
    std::fs::remove_dir_all(&work).ok();
}
