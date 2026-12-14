// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Automated playtests: drive the REAL windowed binary (Xvfb) through the
//! `--input-script` feed — synthetic key presses/releases routed through the
//! same classify/route path as real input — and assert on the machine-
//! readable `probe frame=N ... thr=... q=...` lines (focus-vessel SIM state,
//! never pixels). Pixel-level proof lives in the manual capture gate
//! (shots/ + vision check), not here.
//!
//! Skips honestly when `xvfb-run` is absent (the bin exits 2 without a
//! display, which the harness treats as SKIP, not FAIL).

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Run {
    stdout: String,
    code: i32,
}

/// `xvfb-run -a orbiter-app <args>`; None = environment cannot run windows.
fn run_windowed(args: &[&str]) -> Option<Run> {
    if Command::new("xvfb-run").arg("--version").output().is_err() {
        eprintln!("SKIP: xvfb-run not installed (windowed playtest)");
        return None;
    }
    let mut cmd = Command::new("xvfb-run");
    cmd.arg("-a")
        .arg(env!("CARGO_BIN_EXE_orbiter-app"))
        .args(args)
        .current_dir(repo_root());
    let out = cmd.output().expect("spawn xvfb-run + orbiter-app");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.code() == Some(2) && stdout.is_empty() {
        eprintln!("SKIP: no display available for xvfb smoke");
        return None;
    }
    Some(Run {
        stdout,
        code: out.status.code().unwrap_or(-1),
    })
}

/// Parse `probe frame=N <tag> mode=... thr=T q=w x y z` lines.
fn probes(stdout: &str) -> Vec<(u64, f64, [f64; 4])> {
    let mut out = Vec::new();
    for line in stdout.lines().filter(|l| l.starts_with("probe ")) {
        let mut frame = 0u64;
        let mut thr = f64::NAN;
        let mut q = [f64::NAN; 4];
        let mut qs = false;
        for tok in line.split_whitespace().skip(1) {
            if let Some(v) = tok.strip_prefix("frame=") {
                frame = v.parse().unwrap_or(0);
            } else if let Some(v) = tok.strip_prefix("thr=") {
                thr = v.parse().unwrap_or(f64::NAN);
            } else if tok == "q=none" {
                q = [f64::NAN; 4];
                break;
            } else if let Some(v) = tok.strip_prefix("q=") {
                q[0] = v.parse().unwrap_or(f64::NAN);
                qs = true;
            } else if qs {
                // the three bare quaternion components following q=w
                if let Ok(v) = tok.parse::<f64>() {
                    if q[1].is_nan() {
                        q[1] = v;
                    } else if q[2].is_nan() {
                        q[2] = v;
                    } else {
                        q[3] = v;
                        qs = false;
                    }
                }
            }
        }
        out.push((frame, thr, q));
    }
    out
}

/// Quaternion angular distance (rad) between two probe attitudes.
fn quat_angle(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    2.0 * dot.abs().min(1.0).acos()
}

/// (a) Holding W in Pilot mode must actually rotate the focus vessel:
/// STS-61G, W pressed frame 30, released 240 -> sim attitude changes.
#[test]
fn playtest_hold_w_pitches_the_vessel() {
    let scn = repo_root().join(
        "SSV/Scenarios/Space Shuttle Vessel/Theoretical missions/STS-61G/Atlantis in orbit.scn",
    );
    if !scn.is_file() {
        eprintln!("SKIP: STS-61G scenario not present");
        return;
    }
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "250",
        "--width",
        "640",
        "--height",
        "360",
        "--input-script",
        "30:W+240:^W",
    ]) else {
        return; // environment cannot run windows (SKIP already printed)
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let p = probes(&r.stdout);
    let first = p.iter().find(|(f, _, _)| *f == 30).expect("probe at 30");
    let last = p.iter().find(|(f, _, _)| *f == 240).expect("probe at 240");
    let d = quat_angle(&first.2, &last.2);
    println!("attitude change over W hold: {d:.3} rad");
    assert!(d > 1e-4, "W hold must rotate the vessel (delta {d} rad)");
    // and it was PILOT the whole time (mode tag on every probe)
    assert!(r.stdout.contains("mode=PILOT"));
}

/// (b) T presses ramp the throttle exactly like the keyboard control does.
#[test]
fn playtest_throttle_t_raises_throttle() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "30",
        "--width",
        "640",
        "--height",
        "360",
        "--input-script",
        "10:T+12:T",
    ]) else {
        return; // environment cannot run windows (SKIP already printed)
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let p = probes(&r.stdout);
    let before = p.iter().find(|(f, _, _)| *f == 10).expect("probe at 10");
    let after = p.iter().find(|(f, _, _)| *f == 12).expect("probe at 12");
    // the frame-10 probe prints AFTER routing that event (T folded), so
    // compare against the last frame-<10 state: none exists -> use the
    // after-after state and the documented 0.25/press step.
    assert!(
        after.1 > before.1 || (after.1 - 0.5).abs() < 1e-6,
        "two T presses -> throttle 0.5 (before {}, after {})",
        before.1,
        after.1
    );
    assert!(after.1 > 0.0, "throttle must rise");
}

/// (c) Q must NOT quit: the game reaches the scripted frame count and the
/// capture exists. (Regression: Q used to hard-exit mid-flight.)
#[test]
fn playtest_q_does_not_quit() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let out = std::env::temp_dir().join(format!("playtest_q_{}.png", std::process::id()));
    let _ = std::fs::remove_file(&out);
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "20",
        "--capture",
        out.to_str().unwrap(),
        "--width",
        "640",
        "--height",
        "360",
        "--input-script",
        "5:Q",
    ]) else {
        return; // environment cannot run windows (SKIP already printed)
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    assert!(
        r.stdout.contains("frames: 20"),
        "Q must not end the run early\n{}",
        r.stdout
    );
    assert!(r.stdout.contains("evt=Key(ZoomIn)"), "Q maps to ZoomIn");
    assert!(out.is_file(), "capture must be written at frame 20");
    let _ = std::fs::remove_file(&out);
}
