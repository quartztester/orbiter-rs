// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Active SSV spawn gate (previously the in-game spawn aborted): with the
//! built `Addon/SSV_Atlantis.so` present, spawning the scenario Atlantis
//! ("Atlantis in orbit.scn") must run clbkPostCreation clean and integrate
//! >=60 frames exit 0 — the literal-backslash `Config\\SSV_RunwayDB.csv`
//! open in dps::LandingSite::LoadLandingSiteList threw and clbkPostCreation
//! turned it into abort() (exit 134; patches/ssv-msvc-isms.patch hunk 6).
//! Also pins the orbital state: the final probe line must show alt > 100 km.
//!
//! Skips (never fails) when the SSV legs are absent: no .so, no SSV tree,
//! no xvfb — CI without SSV stays green, like ssv_in_game.rs's capability
//! gates. Windowed runs serialize on one mutex (playability.rs precedent).

use std::path::PathBuf;
use std::process::Command;

static WINDOWED: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn ssv_atlantis_in_orbit_spawns_no_abort_60_frames() {
    let _serial = WINDOWED.lock().unwrap_or_else(|e| e.into_inner());
    let root = repo_root();
    if !root.join("Addon/SSV_Atlantis.so").exists() {
        eprintln!("SKIP: Addon/SSV_Atlantis.so not built (scripts/build_ssv_addon.sh)");
        return;
    }
    if !root.join("SSV/Meshes/SSV/OV/OV.msh").exists() {
        eprintln!("SKIP: SSV tree not present");
        return;
    }
    if Command::new("xvfb-run").arg("--version").output().is_err() {
        eprintln!("SKIP: xvfb-run not installed");
        return;
    }
    let xdg = std::env::temp_dir().join(format!("ssv_noabort_xdg_{}", std::process::id()));
    std::fs::create_dir_all(&xdg).expect("fresh XDG dir");
    let out = Command::new("xvfb-run")
        .arg("-a")
        .arg(env!("CARGO_BIN_EXE_orbiter-app"))
        .arg(
            "SSV/Scenarios/Space Shuttle Vessel/Theoretical missions/STS-61G/Atlantis in orbit.scn",
        )
        .args(["--frames", "60", "--width", "320", "--height", "200"])
        .current_dir(&root)
        .env("XDG_CONFIG_HOME", &xdg)
        .output()
        .expect("spawn xvfb-run + orbiter-app");
    let _ = std::fs::remove_dir_all(&xdg);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.code() == Some(2) && stdout.is_empty() && stderr.contains("xvfb") {
        eprintln!("SKIP: no display available");
        return;
    }
    assert!(
        out.status.success(),
        "Atlantis spawn aborted (clbkPostCreation wall?): exit {:?}\n--- stdout\n{stdout}\n--- stderr\n{stderr}",
        out.status.code()
    );
    let probes: Vec<&str> = stdout
        .lines()
        .filter(|l| l.starts_with("probe frame="))
        .collect();
    assert!(
        probes.len() >= 60,
        "expected >=60 probe frames, got {}",
        probes.len()
    );
    let last = probes.last().expect("probe lines");
    eprintln!("ssv no-abort gate, last probe: {last}");
    let alt: f64 = last
        .split_whitespace()
        .find_map(|w| w.strip_prefix("alt="))
        .and_then(|v| v.parse().ok())
        .expect("alt= on probe line");
    assert!(
        alt > 1.0e5,
        "in-orbit spawn must show alt > 100 km, got {alt}"
    );
    assert!(
        !stderr.contains("[FATAL ERROR]") && !stdout.contains("[FATAL ERROR]"),
        "SSV logged a FATAL ERROR despite exit 0:\n{stderr}"
    );
}
