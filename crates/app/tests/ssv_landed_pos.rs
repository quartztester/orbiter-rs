// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! R2-A1 gate: addon-class landed hulls that carry only `ATTACHED` (SSV
//! OV on the MLP on the pad) spawn at the bridge default lat/lon (0,0) —
//! equator, v=464.581 — because the legacy `ATTACHED` token was never
//! modelled, so the hull got neither a dock edge nor an inherited anchor.
//! The focused vessel of `LC39 Test scenario.scn` (Discovery:SSV_OV,
//! ATTACHED MLP-3 -> LC-39B at POS -80.6209 28.6272) must probe at the
//! pad: lat within 0.05° of 28.6272 and surface co-rotation speed
//! |v − 407.86| < 1.0 m/s on the final probe line. MUST FAIL pre-fix
//! (probe shows posz=0 v=464.581).
//!
//! Skips (never fails) when the SSV legs are absent, like
//! ssv_spawn_no_abort.rs. Windowed runs serialize on one mutex.

use std::path::PathBuf;
use std::process::Command;

static WINDOWED: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn field(line: &str, key: &str) -> f64 {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(key))
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("{key}= missing on probe line: {line}"))
}

#[test]
fn ssv_landed_attached_vessel_spawns_at_pad() {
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
    let xdg = std::env::temp_dir().join(format!("ssv_padpos_xdg_{}", std::process::id()));
    std::fs::create_dir_all(&xdg).expect("fresh XDG dir");
    let mut cmd = Command::new("xvfb-run");
    cmd.arg("-a");
    // rootless xkb tree (orbiter-env.sh); other boxes have the system one
    if std::path::Path::new("/home/coder/.local/usr/share/X11/xkb").exists() {
        cmd.arg("-s")
            .arg("-screen 0 640x400x24 -xkbdir /home/coder/.local/usr/share/X11/xkb");
    }
    let out = cmd
        .arg(env!("CARGO_BIN_EXE_orbiter-app"))
        .arg("SSV/Scenarios/Space Shuttle Vessel/Testing scenarios/LC39 Test scenario.scn")
        .args(["--frames", "150", "--width", "640", "--height", "400"])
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
        "LC39 Test run failed: exit {:?}\n--- stderr\n{stderr}",
        out.status.code()
    );
    let last = stdout
        .lines()
        .filter(|l| l.starts_with("probe frame="))
        .next_back()
        .expect("probe lines");
    eprintln!("R2-A1 gate, last probe: {last}");
    let (posx, posy, posz) = (
        field(last, "posx="),
        field(last, "posy="),
        field(last, "posz="),
    );
    let v = field(last, "v=");
    let lat = (posz / (posx * posx + posy * posy + posz * posz).sqrt())
        .asin()
        .to_degrees();
    assert!(
        (lat - 28.6272).abs() < 0.05,
        "ATTACHED vessel must ride the LC-39B pad anchor (lat 28.6272), got lat={lat:.4} (posz={posz})"
    );
    assert!(
        (v - 407.86).abs() < 1.0,
        "pad vessel must co-rotate at ~407.86 m/s, got v={v:.3}"
    );
    // R3-A1 gate: same probe line carries the focus hull's attitude. The
    // ATTACHED path used to seed IDENTITY (no own AROT/HEADING): the stack
    // lay in the ecliptic and the camera faced space. With anchor
    // inheritance the hull must stand zenith-up at the pad HEADING 270.
    let toks: Vec<&str> = last.split_whitespace().collect();
    let qi = toks
        .iter()
        .position(|t| t.starts_with("q="))
        .expect("q= on probe line");
    let q: [f64; 4] = [
        toks[qi][2..].parse().unwrap(),
        toks[qi + 1].parse().unwrap(),
        toks[qi + 2].parse().unwrap(),
        toks[qi + 3].parse().unwrap(),
    ];
    // v' = v + 2w(qv × v) + 2 qv × (qv × v)
    let rot = |v: [f64; 3]| {
        let qv = [q[1], q[2], q[3]];
        let c = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let t = c(qv, v).map(|x| 2.0 * x);
        let tt = c(qv, t);
        [
            v[0] + q[0] * t[0] + tt[0],
            v[1] + q[0] * t[1] + tt[1],
            v[2] + q[0] * t[2] + tt[2],
        ]
    };
    let r = (posx * posx + posy * posy + posz * posz).sqrt();
    let up = [posx / r, posy / r, posz / r];
    let body_y = rot([0.0, 1.0, 0.0]);
    let body_z = rot([0.0, 0.0, 1.0]);
    let zenith = body_y[0] * up[0] + body_y[1] * up[1] + body_y[2] * up[2];
    // Same ENU frame as bridge::landed_surface_rot: east = ẑ × up = (-y, x, 0)/|..|.
    let n = (up[0] * up[0] + up[1] * up[1]).sqrt();
    let en = [-up[1] / n, up[0] / n, 0.0];
    let north = [
        up[1] * en[2] - up[2] * en[1],
        up[2] * en[0] - up[0] * en[2],
        up[0] * en[1] - up[1] * en[0],
    ];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let heading = (dot(body_z, en).atan2(dot(body_z, north)))
        .to_degrees()
        .rem_euclid(360.0);
    eprintln!("R3-A1 gate: zenith={zenith:.4} heading={heading:.2}");
    assert!(
        zenith > 0.99,
        "ATTACHED hull must stand zenith-up on the pad (identity quat gives ~0.67), got dot(bodyY, up)={zenith:.4}"
    );
    let dh = (heading - 270.0 + 180.0).rem_euclid(360.0) - 180.0;
    assert!(
        dh.abs() < 5.0,
        "nose must ride the anchor pad's HEADING 270, got {heading:.2} (Δ{dh:.2})"
    );
}
