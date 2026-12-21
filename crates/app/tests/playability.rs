// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! End-to-end PLAYABILITY suite: scripted real-input events (`--input-script`
//! -> `App::route_key`, the exact winit key path) must produce OBSERVABLE
//! physics/behavior deltas on real shipped scenarios — throttle moves the
//! vessel, Pilot arrows rotate the VESSEL (not the camera), Look-mode arrows
//! rotate the camera (not the vessel), `]` advances the sim epoch faster,
//! Esc/O/F drive their state flags.
//!
//! Unlike tests/playtest.rs (attitude + throttle), this suite reads the
//! extended probe fields added for it: `v=` focus-vessel |vel|, `thrN=`
//! effective sim thrust, `mjd=` sim epoch, `warp=`, `yaw=`/`pit=` orbit
//! camera, `fi=` focus index, `panel=` time panel flag. Skips honestly when
//! xvfb-run / a scenario is absent (same pattern as playtest.rs).
//!
//! SSV thrust finding (measured here, 2026-12, FIXED since): the shipped
//! SSV scenarios spawn Atlantis with class `SSV_OV`. That class used to
//! miss the addon registry (the glue only registered `Atlantis`), so the
//! sim burned on the native phantom (`VesselConfig::default()` = 10 t /
//! 10 kN) — and on builds where a zero-thrust caps read DID reach
//! `addon_nominal`, throttle latched to 0 N forever (app.rs
//! step_addon_sims had no zero guard) — the user-reported "T doesn't move
//! me" on windows-ssv-edge. Now: the SSV glue registers `SSV_OV` as an
//! alias, `physics_bridge::vessel_config` supplies per-class real numbers
//! (never zero) when caps read unusable, and `step_addon_sims` only
//! adopts/re-adopts positive nominals. See `ssv_atlantis_runs_on_real_caps_not_phantom`.

use std::path::PathBuf;
use std::process::Command;

/// Windowed runs share one GPU (and one Xvfb pool): concurrent probe runs
/// flake on the GTX 1060 box (panicked winit/wgpu or truncated stdout
/// under 9 parallel windows — measured). One mutex serializes every
/// windowed launch in this binary (same spirit as t80.rs's `t80_serial`).
static WINDOWED: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One machine-readable probe line, fully parsed.
#[derive(Debug, Clone)]
struct Probe {
    frame: u64,
    mode: String,
    thr: f64,
    q: [f64; 4],
    v: Option<f64>,
    thr_n: Option<f64>,
    mjd: f64,
    warp: f64,
    yaw: f64,
    pitch: f64,
    dist: f64,
    chase: f64,
    fi: i64,
    panel: u8,
}

struct Run {
    stdout: String,
    code: i32,
}

/// `xvfb-run -a orbiter-app <args>`; None = environment cannot run windows.
fn run_windowed(args: &[&str]) -> Option<Run> {
    run_windowed_env(args, &[], None)
}

/// [`run_windowed`] with extra env/cwd (SSV tests need the classic-CWD
/// staging below; everything else passes None = repo root).
fn run_windowed_env(
    args: &[&str],
    envs: &[(String, String)],
    cwd: Option<&std::path::Path>,
) -> Option<Run> {
    let _serial = WINDOWED.lock().unwrap_or_else(|e| e.into_inner());
    if Command::new("xvfb-run").arg("--version").output().is_err() {
        eprintln!("SKIP: xvfb-run not installed (windowed playability test)");
        return None;
    }
    let mut cmd = Command::new("xvfb-run");
    cmd.arg("-a")
        .arg(env!("CARGO_BIN_EXE_orbiter-app"))
        .args(args)
        .current_dir(cwd.unwrap_or(&repo_root()));
    for (k, v) in envs {
        cmd.env(k, v);
    }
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

/// Run a scenario headless-windowed with a script; returns parsed probes.
/// `None` = environment cannot run windows (see [`run_windowed_env`]) — the
/// caller must SKIP, not assert: an empty probe vec from a skipped run is
/// indistinguishable from a missing probe otherwise (Windows/macOS CI bug:
/// no xvfb-run -> empty vec -> `at()` panicked "probe at frame N missing").
fn scripted(scn: &str, frames: u32, script: &str) -> Option<Vec<Probe>> {
    scripted_env(scn, frames, script, &[], None)
}

/// [`scripted`] with extra env/cwd.
fn scripted_env(
    scn: &str,
    frames: u32,
    script: &str,
    envs: &[(String, String)],
    cwd: Option<&std::path::Path>,
) -> Option<Vec<Probe>> {
    let Some(r) = run_windowed_env(
        &[
            scn,
            "--frames",
            &frames.to_string(),
            "--width",
            "320",
            "--height",
            "200",
            "--input-script",
            script,
        ],
        envs,
        cwd,
    ) else {
        return None;
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    Some(parse_probes(&r.stdout))
}

fn parse_probes(stdout: &str) -> Vec<Probe> {
    let mut out = Vec::new();
    for line in stdout.lines().filter(|l| l.starts_with("probe ")) {
        let mut p = Probe {
            frame: 0,
            mode: String::new(),
            thr: f64::NAN,
            q: [f64::NAN; 4],
            v: None,
            thr_n: None,
            mjd: f64::NAN,
            warp: f64::NAN,
            yaw: f64::NAN,
            pitch: f64::NAN,
            dist: f64::NAN,
            chase: f64::NAN,
            fi: i64::MIN,
            panel: 0,
        };
        let mut qi = 0usize;
        for tok in line.split_whitespace().skip(1) {
            let (k, val) = match tok.split_once('=') {
                Some(kv) => kv,
                None => {
                    // bare quaternion components following `q=<w>`
                    if p.q[0].is_nan() || qi >= 3 {
                        continue;
                    }
                    if let Ok(v) = tok.parse::<f64>() {
                        p.q[qi + 1] = v;
                        qi += 1;
                    }
                    continue;
                }
            };
            match k {
                "frame" => p.frame = val.parse().unwrap_or(0),
                "mode" => p.mode = val.to_string(),
                "thr" => p.thr = val.parse().unwrap_or(f64::NAN),
                "q" => {
                    if val != "none" {
                        p.q[0] = val.parse().unwrap_or(f64::NAN);
                    }
                }
                "v" => p.v = val.parse().ok(),
                "thrN" => p.thr_n = val.parse().ok(),
                "mjd" => p.mjd = val.parse().unwrap_or(f64::NAN),
                "warp" => p.warp = val.parse().unwrap_or(f64::NAN),
                "yaw" => p.yaw = val.parse().unwrap_or(f64::NAN),
                "pit" => p.pitch = val.parse().unwrap_or(f64::NAN),
                "dist" => p.dist = val.parse().unwrap_or(f64::NAN),
                "chase" => p.chase = val.parse().unwrap_or(f64::NAN),
                "fi" => p.fi = val.parse().unwrap_or(i64::MIN),
                "panel" => p.panel = val.parse().unwrap_or(0),
                _ => (),
            }
        }
        out.push(p);
    }
    out
}

fn at<'a>(ps: &'a [Probe], frame: u64, scn: &str) -> &'a Probe {
    ps.iter()
        .find(|p| p.frame == frame)
        .unwrap_or_else(|| panic!("probe at frame {frame} missing ({scn})"))
}

/// Quaternion angular distance (rad).
fn quat_angle(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    2.0 * dot.abs().min(1.0).acos()
}

const ATLANTIS: &str =
    "SSV/Scenarios/Space Shuttle Vessel/Theoretical missions/STS-61G/Atlantis in orbit.scn";

/// 1. dg_launch.scn + native DG throttle: T presses must change the focus
/// vessel's |vel| measurably within tens of frames (measured +2.95 m/s over
/// 50 frames at ramping throttle; the un-throttled coast drift is +0.001).
#[test]
fn throttle_t_actually_accelerates_the_dg() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "90",
        "--width",
        "320",
        "--height",
        "200",
        "--input-script",
        "10:T+20:T+30:T+60:X",
    ]) else {
        return;
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let ps = parse_probes(&r.stdout);
    let before = at(&ps, 10, "dg_launch");
    let after = at(&ps, 60, "dg_launch");
    assert!(
        after.thr < before.thr,
        "X at frame 60 must cut the throttle below the T-ramped level (before={}, after={})",
        before.thr,
        after.thr
    );
    // `thrN` is the sim's effective thrust as of the PREVIOUS frame's
    // sync_flight (the probe prints after routing, sync runs in draw):
    // frame 30 must already show the 2 x step burn armed.
    let armed = at(&ps, 30, "dg_launch");
    assert!(
        armed.thr_n.unwrap_or(0.0) >= 2500.0,
        "throttle must arm real thrust, thrN={:?}",
        armed.thr_n
    );
    let dv = after.v.unwrap_or(0.0) - before.v.unwrap_or(0.0);
    println!("dg throttle dv = {dv:.3} m/s");
    assert!(dv > 1.0, "T must accelerate the vessel (dv {dv} m/s)");
}

/// 2a. Pilot-mode UP arrow: the VESSEL attitude changes, the orbit camera
/// yaw/pitch do NOT (Pilot owns a chase view; arrows are vessel attitude,
/// user report (b) claimed arrows always felt like camera).
#[test]
fn pilot_arrows_rotate_the_vessel_not_the_camera() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(ps) = scripted(scn.to_str().unwrap(), 160, "30:Up+150:^Up") else {
        return;
    };
    let (a, b) = (at(&ps, 30, "dg_launch"), at(&ps, 150, "dg_launch"));
    assert_eq!(a.mode, "PILOT");
    assert_eq!(b.mode, "PILOT");
    let dq = quat_angle(&a.q, &b.q);
    println!("pilot Up: vessel rotation {dq:.3} rad");
    assert!(dq > 1e-3, "Pilot Up must rotate the vessel ({dq} rad)");
    assert_eq!(
        (a.yaw, a.pitch),
        (b.yaw, b.pitch),
        "Pilot arrows must not touch the orbit camera"
    );
}

/// 2b. C -> Look mode: the SAME Up key now moves the CAMERA (orbit pitch),
/// and the vessel attitude stays exactly frozen. Both halves together pin
/// the mode-dependent arrow binding.
#[test]
fn look_mode_arrows_move_camera_not_vessel() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(ps) = scripted(scn.to_str().unwrap(), 160, "10:C+30:Up+150:^Up") else {
        return;
    };
    let (a, b) = (at(&ps, 30, "dg_launch"), at(&ps, 150, "dg_launch"));
    assert_eq!(a.mode, "LOOK");
    assert_eq!(b.mode, "LOOK");
    let dpitch = (b.pitch - a.pitch).abs();
    assert!(
        dpitch > 1e-3,
        "Look-mode Up must orbit the camera (dpitch {dpitch})"
    );
    let dq = quat_angle(&a.q, &b.q);
    assert!(
        // 1e-3 floor: a braked hull on the pad legitimately PRECESSES with
        // the CO-ROTATING ground (world-drift fix): ω_earth * 4 s of hold ≈
        // 3e-4 rad of quat motion over the probe window. The probe prints at
        // 10 decimals (identical prints bottom out ~4e-5). Real arrow-key RCS
        // motion is >= 1e-2 rad within 120 frames, so 1e-3 keeps teeth while
        // tolerating the physical ground co-rotation.
        dq < 1e-3,
        "Look-mode Up must not rotate the vessel ({dq}): a={:?} b={:?}",
        a.q,
        b.q
    );
}

/// 3. `]` doubles the warp rate AND the epoch actually advances faster:
/// sim seconds per rendered frame after the press must exceed the pre-press
/// rate by a clear margin (measured ratio ~5 vs threshold 1.5 — the post-
/// press frames also render slower at 2x warp, only the floor is pinned).
#[test]
fn warp_faster_advances_the_epoch_faster() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(ps) = scripted(scn.to_str().unwrap(), 60, "10:Up+20:]+50:Up") else {
        return;
    };
    let (a, w, b) = (
        at(&ps, 10, "dg_launch"),
        at(&ps, 20, "dg_launch"),
        at(&ps, 50, "dg_launch"),
    );
    assert_eq!((a.warp, w.warp), (1.0, 2.0), "] doubles the warp rate");
    let rate_slow = (w.mjd - a.mjd) / (w.frame - a.frame) as f64;
    let rate_fast = (b.mjd - w.mjd) / (b.frame - w.frame) as f64;
    println!("epoch rate {rate_slow:.3e} -> {rate_fast:.3e} d/frame");
    assert!(
        rate_fast > 1.5 * rate_slow,
        "warp 2x must advance the epoch measurably faster ({rate_slow} -> {rate_fast})"
    );
}

/// 4. SSV Atlantis in the shipped STS-61G "Atlantis in orbit.scn": T must
/// produce a velocity change vs a no-throttle coast over the same window,
/// WITHOUT the addon visible (native class-table engine spec, real OMD
/// numbers: 2x2403 N on an 86 t orbiter -> the burn is Shuttle-small and
/// Shuttle-honest; measured +0.19 m/s vs -0.03 coast, the old +3.87 was
/// the 10 kN phantom). With the addon the real caps take over — see
/// `ssv_atlantis_runs_on_real_caps_not_phantom`.
#[test]
fn ssv_atlantis_throttle_changes_velocity() {
    let scn = repo_root().join(ATLANTIS);
    if !scn.is_file() {
        eprintln!("SKIP: STS-61G scenario not present");
        return;
    }
    let Some(burn) = scripted(scn.to_str().unwrap(), 150, "30:T+40:T+120:G") else {
        return;
    };
    let Some(coast) = scripted(scn.to_str().unwrap(), 150, "30:G+120:G") else {
        return;
    };
    let d_burn = at(&burn, 120, ATLANTIS).v.unwrap() - at(&burn, 30, ATLANTIS).v.unwrap();
    let d_coast = at(&coast, 120, ATLANTIS).v.unwrap() - at(&coast, 30, ATLANTIS).v.unwrap();
    println!("SSV Atlantis dv: burn {d_burn:.3} m/s, coast {d_coast:.3} m/s");
    assert!(
        d_burn > 0.1 && d_burn.abs() > 4.0 * d_coast.abs(),
        "T must thrust the SSV vessel (burn {d_burn}, coast {d_coast})"
    );
    // effective thrust_n at 2 T presses (throttle 0.5, probe shows the
    // prior frame's sync): records WHERE the nominal lives — native
    // class-table OMD spec (2 x 2403 N), not the 10 kN default.
    let thrn = at(&burn, 40, ATLANTIS).thr_n.unwrap_or(f64::NAN);
    println!("SSV Atlantis effective thrN at throttle 0.25-0.5: {thrn} N");
}

/// Classic-CWD scratch for the real STS-61G scenario (same staging the t80
/// test does): SSV opens `Config\SSV_RunwayDB.csv` and
/// `Missions\SSV\STS-61G.json` as LITERAL-backslash names relative to the
/// process cwd, and abort()s in `clbkPostCreation` when absent ("SSV_-
/// RunwayDB.csv not found!" — measured). Returns (scratch dir, env) with
/// `ORBITER_ADDON_DIR` on the built addon so class `SSV_OV` resolves
/// through the shim (`Atlantis` + `SSV_OV` alias registration). `None` =
/// skip honestly (addon or SSV data not present).
fn ssv_rig(tag: &str) -> Option<(PathBuf, Vec<(String, String)>)> {
    let so = repo_root().join("Addon/ext/SSV_Atlantis.so");
    if !so.is_file() {
        eprintln!("SKIP: Addon/ext/SSV_Atlantis.so not built (scripts/build_ssv_addon.sh)");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("orbiter-play-ssv-{}-{}", std::process::id(), tag));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).ok()?;
    for (src, lit) in [
        ("Config/SSV_RunwayDB.csv", "Config\\SSV_RunwayDB.csv"),
        ("Missions/SSV/STS-61G.json", "Missions\\SSV\\STS-61G.json"),
    ] {
        let from = repo_root().join("SSV").join(src);
        if !from.is_file() {
            eprintln!("SKIP: SSV data file missing ({from:?})");
            return None;
        }
        std::fs::copy(&from, dir.join(lit)).ok()?;
        // d87b3fb's patched .so opens the SLASH form (Config/... with an
        // SSV/Config/... repo fallback) — the rig cwd has neither, so also
        // stage the real subdirs; the literal names stay for old .so.
        let slash = dir.join(src);
        if let Some(p) = slash.parent() {
            std::fs::create_dir_all(p).ok()?;
        }
        std::fs::copy(&from, slash).ok()?;
    }
    let envs = vec![(
        "ORBITER_ADDON_DIR".to_string(),
        repo_root()
            .join("Addon/ext")
            .to_str()
            .expect("utf8")
            .to_string(),
    )];
    Some((dir, envs))
}

/// 6. Real caps, not the phantom (un-parked): with the addon loaded, the
/// STS-61G Atlantis flies on the caps the addon reported from
/// `clbkSetClassCaps` — the effective thrust at throttle 0.25 must exceed
/// the FULL 10 kN phantom nominal, i.e. it can only come from SSV's real
/// engine data (SSV_OV alias + zero-guarded nominal adoption + the
/// physics_bridge SSV fallback for builds whose caps read zero).
/// Measured here: thrN 542 683 N at throttle 0.25 (SSME caps 2 170 732 N).
#[test]
fn ssv_atlantis_runs_on_real_caps_not_phantom() {
    let scn = repo_root().join(ATLANTIS);
    if !scn.is_file() {
        eprintln!("SKIP: STS-61G scenario not present");
        return;
    }
    let Some((dir, envs)) = ssv_rig("caps") else {
        return;
    };
    let Some(burn) = scripted_env(
        scn.to_str().unwrap(),
        150,
        "30:T+40:T+120:G",
        &envs,
        Some(&dir),
    ) else {
        return;
    };
    let thrn = at(&burn, 40, ATLANTIS).thr_n.unwrap_or(0.0);
    println!("SSV Atlantis thrN at throttle 0.25: {thrn} N (real caps)");
    assert!(
        thrn > 10_000.0,
        "thrust must come from SSV caps (> full 10 kN phantom nominal), got {thrn}"
    );
}

/// 7. Pilot-mode UP arrow on the real-caps Atlantis: the VESSEL quaternion
/// rotates (SSV RCS numbers from the bridge), the orbit camera stays put
/// — the exact DG binding, now through the addon path.
#[test]
fn ssv_pilot_arrows_rotate_atlantis_not_the_camera() {
    let scn = repo_root().join(ATLANTIS);
    if !scn.is_file() {
        eprintln!("SKIP: STS-61G scenario not present");
        return;
    }
    let Some((dir, envs)) = ssv_rig("arrows") else {
        return;
    };
    let Some(ps) = scripted_env(
        scn.to_str().unwrap(),
        160,
        "30:Up+150:^Up",
        &envs,
        Some(&dir),
    ) else {
        return;
    };
    let (a, b) = (at(&ps, 30, ATLANTIS), at(&ps, 150, ATLANTIS));
    assert_eq!((a.mode.as_str(), b.mode.as_str()), ("PILOT", "PILOT"));
    let dq = quat_angle(&a.q, &b.q);
    println!(
        "SSV pilot Up: vessel rotation {:.4} rad ({:.2} deg)",
        dq,
        dq.to_degrees()
    );
    assert!(dq > 1e-3, "Pilot Up must rotate Atlantis ({dq} rad)");
    assert_eq!(
        (a.yaw, a.pitch),
        (b.yaw, b.pitch),
        "Pilot arrows must not touch the orbit camera on an SSV vessel"
    );
}

/// 8. Mode-toggle regression on SSV: C -> Look, the SAME Up key orbits the
/// CAMERA (pitch moves) and Atlantis' attitude stays exactly frozen —
/// proving the SSV fix did not fork arrow routing away from `classify`.
#[test]
fn ssv_look_mode_arrows_orbit_camera() {
    let scn = repo_root().join(ATLANTIS);
    if !scn.is_file() {
        eprintln!("SKIP: STS-61G scenario not present");
        return;
    }
    let Some((dir, envs)) = ssv_rig("look") else {
        return;
    };
    let Some(ps) = scripted_env(
        scn.to_str().unwrap(),
        160,
        "10:C+30:Up+150:^Up",
        &envs,
        Some(&dir),
    ) else {
        return;
    };
    let (a, b) = (at(&ps, 30, ATLANTIS), at(&ps, 150, ATLANTIS));
    assert_eq!((a.mode.as_str(), b.mode.as_str()), ("LOOK", "LOOK"));
    let dpitch = (b.pitch - a.pitch).abs();
    assert!(
        dpitch > 1e-3,
        "Look-mode Up must orbit the camera on SSV (dpitch {dpitch})"
    );
    let dq = quat_angle(&a.q, &b.q);
    // 1e-4 = probe-print rounding floor (see look_mode_arrows… note)
    assert!(dq < 1e-4, "Look-mode Up must not rotate Atlantis ({dq})");
}

/// 5. State-level chrome on the shipped 2-vessel iss_rendezvous.scn:
/// F cycles focus (fi changes + wraps), O toggles the time panel flag. The
/// Esc menu flag is asserted here through the exact function the winit
/// Escape handler calls (`menu::press_escape` — Escape is intentionally not
/// routable through --input-script, see `key_action`).
#[test]
fn focus_cycles_time_panel_opens_esc_menu_state() {
    use app::menu::{press_escape, UiState};
    assert_eq!(press_escape(UiState::Sim), (UiState::SimEsc, false));
    assert_eq!(press_escape(UiState::SimEsc), (UiState::Sim, false));

    let scn = repo_root().join("scenarios/iss_rendezvous.scn");
    let Some(ps) = scripted(scn.to_str().unwrap(), 30, "10:F+20:F+25:O") else {
        return;
    };
    let (f1, f2, o) = (
        at(&ps, 10, "iss_rendezvous"),
        at(&ps, 20, "iss_rendezvous"),
        at(&ps, 25, "iss_rendezvous"),
    );
    assert!(f1.fi >= 0 && f2.fi >= 0, "focus resolves to a vessel");
    assert_ne!(f1.fi, f2.fi, "F must cycle the focus vessel");
    assert_eq!(f1.panel, 0);
    assert_eq!(o.panel, 1, "O must open the time panel");
}

/// I-3 (test audit): Pilot-mode zoom (Q/E drive `chase_dist`, app
/// `run_command` Pilot branch) was invisible to probes — the only zoom
/// path in the default flight mode had zero coverage. Pins direction,
/// monotonicity and the CHASE_MIN..CHASE_MAX clamps.
#[test]
fn pilot_q_e_zoom_changes_chase_distance() {
    let scn = repo_root().join("scenarios/dg_launch.scn");
    let Some(r) = run_windowed(&[
        scn.to_str().unwrap(),
        "--frames",
        "90",
        "--width",
        "320",
        "--height",
        "200",
        "--input-script",
        // One press = one discrete zoom step (no hold-repeat by design), so
        // the E leg presses twice like the Q leg: frame-60 must read a step
        // strictly beyond frame-40.
        "10:Q+12:Q+30:^Q+40:E+42:E+60:^E",
    ]) else {
        return;
    };
    assert_eq!(r.code, 0, "binary must exit 0\n{}", r.stdout);
    let ps = parse_probes(&r.stdout);
    let q1 = at(&ps, 10, "dg_launch");
    let q2 = at(&ps, 12, "dg_launch");
    let held = at(&ps, 30, "dg_launch");
    let e1 = at(&ps, 40, "dg_launch");
    let e2 = at(&ps, 60, "dg_launch");
    assert_eq!(q1.mode, "PILOT", "dg_launch spawns in Pilot");
    assert!(
        q2.chase <= q1.chase && held.chase <= q1.chase,
        "Q must pull the chase cam in: {} -> {} -> {}",
        q1.chase,
        q2.chase,
        held.chase
    );
    assert!(
        e2.chase > e1.chase && e1.chase > held.chase,
        "E must push the chase cam back out: {} -> {} -> {}",
        held.chase,
        e1.chase,
        e2.chase
    );
    for p in &ps {
        assert!(
            p.chase >= 20.0 - 1e-6 && p.chase <= 5000.0 + 1e-6,
            "chase={} outside CHASE_MIN..CHASE_MAX",
            p.chase
        );
    }
}
