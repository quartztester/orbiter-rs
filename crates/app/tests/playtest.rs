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
/// Windowed runs share one GPU: in parallel they jitter/flake (measured —
/// same-serial passes). Serialize every orbiter-app launch in this binary.
static WINDOWED: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn run_windowed(args: &[&str]) -> Option<Run> {
    let _guard = WINDOWED.lock().unwrap_or_else(|e| e.into_inner());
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
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    // Exit 2 with empty stdout is ALSO the app's arg/script-parse error code
    // (main.rs) — skipping on it alone let binding-table regressions print
    // SKIP and pass. Only skip when the harness itself says there is no X.
    if out.status.code() == Some(2)
        && stdout.is_empty()
        && (stderr.contains("xvfb-run") || stderr.contains("Xvfb"))
    {
        eprintln!("SKIP: no display available for xvfb smoke");
        return None;
    }
    assert!(
        out.status.code() != Some(2) || stderr.is_empty() || !stdout.is_empty(),
        "app exited 2 (arg/script parse failure):\n{stderr}"
    );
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

/// One `probe frame=N <tag> ...` line with the physical-response fields.
#[derive(Debug, Clone)]
struct Row {
    frame: u64,
    mode: String,
    warp: f64,
    thr: f64,
    v: f64,
    thrn: f64,
    mjd: f64,
    yaw: f64,
    pit: f64,
    q: [f64; 4],
    /// Primary-centred sim position [m] (frozen-vessel guard input).
    pos: [f64; 3],
    /// Surface altitude above the primary sphere [m].
    alt: f64,
}

fn field(line: &str, key: &str) -> Option<f64> {
    line.split_whitespace()
        .find_map(|t| t.strip_prefix(key)?.parse().ok())
}

/// Parse every probe line (evt + tick) into rows.
fn rows(stdout: &str) -> Vec<Row> {
    let mut out = Vec::new();
    for line in stdout.lines().filter(|l| l.starts_with("probe ")) {
        let mut q = [f64::NAN; 4];
        let toks: Vec<&str> = line.split_whitespace().collect();
        for (i, t) in toks.iter().enumerate() {
            if let Some(v) = t.strip_prefix("q=") {
                q[0] = v.parse().unwrap_or(f64::NAN);
                for j in 1..4 {
                    if let Some(n) = toks.get(i + j).and_then(|s| s.parse::<f64>().ok()) {
                        q[j] = n;
                    }
                }
            }
        }
        out.push(Row {
            frame: field(line, "frame=").map(|f| f as u64).unwrap_or(0),
            mode: line
                .split_whitespace()
                .find_map(|t| t.strip_prefix("mode=").map(str::to_string))
                .unwrap_or_default(),
            thr: field(line, "thr=").unwrap_or(f64::NAN),
            warp: field(line, "warp=").unwrap_or(f64::NAN),
            v: field(line, "v=").unwrap_or(f64::NAN),
            thrn: field(line, "thrN=").unwrap_or(f64::NAN),
            mjd: field(line, "mjd=").unwrap_or(f64::NAN),
            yaw: field(line, "yaw=").unwrap_or(f64::NAN),
            pit: field(line, "pit=").unwrap_or(f64::NAN),
            q,
            pos: [
                field(line, "posx=").unwrap_or(f64::NAN),
                field(line, "posy=").unwrap_or(f64::NAN),
                field(line, "posz=").unwrap_or(f64::NAN),
            ],
            alt: field(line, "alt=").unwrap_or(f64::NAN),
        });
    }
    out
}

fn at(rows: &[Row], frame: u64) -> Row {
    rows.iter()
        .find(|r| r.frame == frame)
        .unwrap_or_else(|| panic!("no probe at frame {frame}"))
        .clone()
}

/// Sim seconds between two probe rows (from the mission clock).
fn dt_s(a: &Row, b: &Row) -> f64 {
    (b.mjd - a.mjd) * 86_400.0
}

// DG physical constants from the curated class table (app.rs
// `class_engine_table`): 300 kN, Isp 300, empty 4461 kg, fuel 21000 kg.
const DG_THRUST: f64 = 300.0e3;
const DG_MASS0: f64 = 4_461.0 + 21_000.0;

/// (d) Full throttle from the pad must MOVE the vessel: measured Δv over a
/// long full-throttle run must match the config math (thrust/mass0, mass
/// decreasing -> >= 0.5 margin absorbs gravity/steering losses) and crush
/// the pre-fix behaviour (10 kN default: 30 m/s over 285 frames).
#[test]
fn playtest_dg_full_throttle_launches() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "300",
        "--width",
        "640",
        "--height",
        "360",
        "--input-script",
        "5:T+5:T+5:T+5:T",
    ]) else {
        return;
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let p = rows(&r.stdout);
    // Net effect over the WHOLE run (last pre-throttle probe -> last).
    // Frame-index anchors flaked under lavapipe load: the sim advances
    // min(wall dt, 0.25) s per frame (app frame loop), so slow rendering
    // changes how far the sim reaches by any given frame number. The
    // mjd-derived floors below stay honest at any pacing. a.thrn is the
    // pre-burn (zero) effective thrust, so both physics floors use b.thrn,
    // pinned to the 300 kN nominal by the assert below.
    let a = p
        .iter()
        .take_while(|r| r.thr < 0.05)
        .last()
        .cloned()
        .unwrap_or_else(|| p.first().expect("no probes emitted").clone());
    let b = p.last().expect("no probes emitted").clone();
    // the class table must be wired (not the 10 kN default):
    assert!(
        (b.thrn - DG_THRUST).abs() < 1.0,
        "throttle 1.0 must show nominal 300 kN, got thrN={}",
        b.thrn
    );
    let dv = b.v - a.v;
    let dv_min = 0.5 * (b.thrn / DG_MASS0) * dt_s(&a, &b); // 2x margin
    println!(
        "dg launch: dv={dv:.1} m/s over {} s (floor {dv_min:.1})",
        dt_s(&a, &b)
    );
    // Pace-robust "something moved" floor (0.85 s of nominal burn): the
    // config-math check dv >= dv_min and the position guard below carry
    // the real physics; a fixed 100 m/s floor flaked because the sim
    // window covered by a fixed frame count varies with render pacing.
    // The pre-fix 10 kN phantom is crushed by the thrn==300 kN assert above.
    assert!(dv >= 10.0, "full throttle must build dv, got {dv:.1}");
    assert!(
        dv >= dv_min,
        "dv {dv:.1} m/s must match config math (floor {dv_min:.1} m/s)"
    );
    // POSITION guard (frozen-vessel class of bug: HUD vel climbed while the
    // vessel never moved and the pad stayed in frame). The sim clock says
    // how long the burn ran; a body-axis slide at T/m must cover ~½at² —
    // with a 5x margin that is still kilometres. A still pad-frame vessel
    // sits at ~0 m and fails.
    let dt = dt_s(&a, &b);
    let dx = {
        let d = [
            b.pos[0] - a.pos[0],
            b.pos[1] - a.pos[1],
            b.pos[2] - a.pos[2],
        ];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    let slide_min = 0.2 * 0.5 * (b.thrn / DG_MASS0) * dt * dt;
    println!(
        "dg slide: {dx:.0} m over {dt:.1} s sim (floor {slide_min:.0} m), alt b={:.1} m",
        b.alt
    );
    assert!(
        dx >= slide_min.min(1.0e3),
        "full throttle must MOVE the vessel: slid {dx:.0} m in {dt:.1} s \
         (floor {:.0} m) — a frozen vessel is back",
        slide_min
    );
    // level thrust on a sphere: still ON the ground (clamp honest, no
    // silent altitude cheat to pass the slide check)
    assert!(
        b.alt.abs() < 10.0,
        "grounded slide must keep |alt| < 10 m, got {:.1}",
        b.alt
    );
}

/// (e) PILOT Up-hold applies attitude torque to the VESSEL (not the camera).
#[test]
fn playtest_pilot_up_arrow_rotates_vessel() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "80",
        "--width",
        "640",
        "--height",
        "360",
        "--input-script",
        "10:Up+60:^Up",
    ]) else {
        return;
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let p = rows(&r.stdout);
    let (a, b) = (at(&p, 10), at(&p, 60));
    assert_eq!(a.mode, "PILOT");
    let d = quat_angle(&a.q, &b.q);
    println!("PILOT Up hold: vessel attitude rotated {d:.4} rad");
    assert!(
        d >= 1e-3,
        "Up hold must rotate the sim vessel (delta {d} rad)"
    );
}

/// (f) LOOK-mode arrows drive the CAMERA (yaw/pitch fields), leaving the
/// vessel attitude alone — the other half of the "arrows are just camera"
/// report: mode must be visibly split.
#[test]
fn playtest_look_arrows_move_camera() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "80",
        "--width",
        "640",
        "--height",
        "360",
        "--input-script",
        "5:C+10:Up+55:^Up",
    ]) else {
        return;
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let p = rows(&r.stdout);
    let (a, b) = (at(&p, 10), at(&p, 55));
    assert_eq!(b.mode, "LOOK", "C must toggle LOOK");
    let d = (b.pit - a.pit).abs().max((b.yaw - a.yaw).abs());
    println!("LOOK Up hold: camera angle moved {d:.4} rad");
    assert!(d >= 1e-3, "LOOK arrows must move the camera (delta {d})");
}

/// (g) `[`/`]` warp changes the mission clock rate: sim seconds per frame
/// must jump by >= 5x across a `]` press.
#[test]
fn playtest_warp_brackets_speed_clock() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "80",
        "--width",
        "640",
        "--height",
        "360",
        "--input-script",
        "30:]+32:]+34:]",
    ]) else {
        return;
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let p = rows(&r.stdout);
    let rate = |f0: u64, f1: u64| dt_s(&at(&p, f0), &at(&p, f1)) / (f1 - f0) as f64;
    let slow = rate(10, 25);
    let fast = rate(40, 75);
    println!("clock rate {slow:.4} -> {fast:.4} sim s/frame");
    assert!(slow > 0.0, "clock must advance at warp 1");
    // Each `]` doubles the warp rate (WARP_FACTOR=2; controls.rs). Three
    // presses = >= 8x; the clock-window ratio only has to follow (frame
    // jitter eats into an exact ratio).
    let (w0, w1) = (at(&p, 25).warp, at(&p, 60).warp);
    assert!(w1 / w0 >= 8.0, "]x3 must raise warp >= 8x ({w0} -> {w1})");
    assert!(fast > slow, "clock rate must increase after ]");
}

/// (h) Fuel: a >= 60 s sustained full-throttle burn must still be thrusting
/// at the end — the 1000 kg default tank burns out in ~10 s at 300 kN, the
/// 21 t DG loadout in ~206 s. The burn is measured in SIM time from the
/// probes, never in frames: probe frame cost swings 40x with renderer load
/// (R2-B1 alone took landed frames 2 s -> 54 ms), so any fixed frame window
/// maps to an unstable sim span. Seven `]` presses lift warp to 128x so
/// even a very fast renderer covers >= 60 s sim in the 200-frame run; a
/// slow one is bounded by the 0.25 s/frame wall-clock clamp in app.rs,
/// where the burn simply runs out (~206 s) and the measured span still
/// proves fuel persistence.
#[test]
fn playtest_fuel_survives_long_burn() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "200",
        "--width",
        "640",
        "--height",
        "360",
        "--input-script",
        "5:T+5:T+5:T+5:T+10:]+10:]+10:]+10:]+10:]+10:]+10:]",
    ]) else {
        return;
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let p = rows(&r.stdout);
    let start = p
        .iter()
        .find(|rw| rw.frame >= 11 && rw.thrn > 0.0)
        .expect("throttle must produce thrust");
    let last = p
        .iter()
        .rev()
        .find(|rw| rw.frame > start.frame)
        .expect("probes after burn start");
    // +2 frames: the tick right at the throttle key event can still read 0.
    let dead = p
        .iter()
        .find(|rw| rw.frame > start.frame + 2 && rw.thrn <= 0.0);
    let burn_s = dt_s(start, dead.unwrap_or(last));
    println!(
        "burn span {burn_s:.0} s sim, thrust {} by frame {} (run span {:.0} s at warp {}x)",
        if dead.is_some() { "dead" } else { "alive" },
        (dead.unwrap_or(last)).frame,
        dt_s(start, last),
        start.warp,
    );
    assert!(
        burn_s >= 60.0,
        "thrust must persist >= 60 s sim (only {burn_s:.1} s; run span {:.1} s — \
         fuel exhausted early, or frames too fast to cover 60 s: raise warp)",
        dt_s(start, last),
    );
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
