// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! R2-B1 perf keep: warp-up while LANDED must not collapse the frame
//! rate. The shipped bug: each sim-time beacon blink re-uploaded the
//! whole DG-S class through `VesselModels::set_group_visible`, and the
//! blink flips-per-second scale with warp — a warp-2 landed run cost
//! ~1.8 s/frame vs 0.35 s at warp 1 (debug, llvmpipe, 320x200). With the
//! R2-B1 part-set cache the flips are buffer swaps; warp-2 landed frames
//! cost the same as warp-1.
//!
//! Windowed leg only (skips without xvfb-run / display, like the
//! playability siblings). The bound is wall-clock generous (90 s for 60
//! frames vs the ~24 s the fixed build measures locally) so it trips on
//! the ~110 s regression, never on host noise.

use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .to_path_buf()
}

#[test]
fn warp2_landed_60_frames_under_90s() {
    if Command::new("xvfb-run").arg("--version").output().is_err() {
        eprintln!("SKIP: xvfb-run not installed (R2-B1 warp perf keep)");
        return;
    }
    let t0 = Instant::now();
    let out = Command::new("xvfb-run")
        .arg("-a")
        .arg("-s")
        .arg("-screen 0 640x400x24")
        .arg(env!("CARGO_BIN_EXE_orbiter-app"))
        .arg("scenarios/dg_launch.scn")
        .arg("--frames")
        .arg("60")
        .arg("--width")
        .arg("320")
        .arg("--height")
        .arg("200")
        .arg("--input-script")
        .arg("5:]")
        .current_dir(repo_root())
        .output()
        .expect("spawn xvfb-run + orbiter-app");
    let wall = t0.elapsed();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if stdout.is_empty() && (stderr.contains("xvfb-run") || stderr.contains("Xvfb")) {
        eprintln!("SKIP: no display available for xvfb smoke");
        return;
    }
    assert_eq!(out.status.code(), Some(0), "app must exit 0\n{stdout}");
    // The script must actually have warped (guard against a binding
    // regression silently turning this into a warp-1 timing test).
    assert!(
        stdout.contains("warp=2.0"),
        "expected a warp-2 landed run\n{stdout}"
    );
    assert!(
        stdout.contains("frames: 60"),
        "60 frames must complete\n{stdout}"
    );
    // Landed state must stay healthy while warped (R2-B1 was pure perf).
    assert!(
        stdout.contains("v=407.863"),
        "braked hull must keep its pad ground speed\n{stdout}"
    );
    assert!(
        wall.as_secs() < 90,
        "R2-B1 regression: warp-2 landed 60 frames took {wall:?} \
         (blink re-upload collapse? bound 90 s)"
    );
}
