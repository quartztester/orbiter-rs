// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! LIVEQA-2 regression: at the chase-zoom clamps the vessel must stay a
//! centred, class-coloured speck — never lost (sub-pixel, indistinguishable
//! from the terrain it sits on) and never ballooned.
//!
//! Pre-fix behaviour at the max clamp (chase=5000 m):
//!   * the true-scale hull projects ~2 px of terrain-coloured pixels — the
//!     ship visually vanishes; and
//!   * dg_launch's cut engine (thrust_n 0, stale sim throttle) drew a
//!     full-length exhaust flame down the chase axis, painting over the
//!     hull position (the "ballooned vessel" in the QA capture; the huge
//!     pale quad beside it is the LC-39 apron at true scale and unrelated).
//!
//! Fix: pilot chase passes the existing `locator_scale` floor
//! (`vessel_min_px`) and the plume loop skips cut engines. These tests drive
//! the real windowed binary with the repro input scripts and decode the
//! captured PNG (same `image` idiom as renderer golden_pixels.rs).
//!
//! Pixel thresholds are calibrated on the deterministic lavapipe render
//! (pre-fix class-colour speck count 14 / flame 2; post-fix 19 / 0).

use std::path::PathBuf;
use std::process::Command;

/// One GPU + Xvfb pool: serialize windowed runs (playability.rs precedent).
static WINDOWED: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `xvfb-run -a orbiter-app <args> ... --frames N --capture <path>`;
/// returns (stdout, capture path). None = environment cannot run windows.
fn run_captured(frames: u32, script: Option<&str>, capture: &str) -> Option<String> {
    let _serial = WINDOWED.lock().unwrap_or_else(|e| e.into_inner());
    if Command::new("xvfb-run").arg("--version").output().is_err() {
        eprintln!("SKIP: xvfb-run not installed (chase_zoom_keep)");
        return None;
    }
    let mut cmd = Command::new("xvfb-run");
    cmd.arg("-a")
        .arg(env!("CARGO_BIN_EXE_orbiter-app"))
        .arg("scenarios/dg_launch.scn")
        .args(["--frames", &frames.to_string()])
        .args(["--width", "640", "--height", "400"])
        .current_dir(repo_root());
    if let Some(s) = script {
        cmd.args(["--input-script", s]);
    }
    cmd.args(["--capture", capture]);
    let out = cmd.output().expect("spawn xvfb-run + orbiter-app");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.code() == Some(2)
        && stdout.is_empty()
        && (stderr.contains("xvfb-run") || stderr.contains("Xvfb"))
    {
        eprintln!("SKIP: no display available for xvfb smoke");
        return None;
    }
    assert!(
        out.status.success() || !stdout.is_empty(),
        "app failed:\n{stderr}"
    );
    Some(stdout)
}

fn press_seq(action: char, count: usize) -> String {
    (0..count)
        .map(|i| format!("{}:{action}", 5 + 2 * i))
        .collect::<Vec<_>>()
        .join("+")
}

fn last_probe_chase(stdout: &str) -> f64 {
    stdout
        .lines()
        .filter(|l| l.starts_with("probe frame=120"))
        .next_back()
        .unwrap_or_else(|| panic!("no frame-120 probe line in:\n{stdout}"))
        .split_whitespace()
        .find_map(|t| t.strip_prefix("chase="))
        .and_then(|v| v.parse().ok())
        .expect("chase= field on probe line")
}

/// (w, h, rgb8)
fn decode(path: &str) -> (u32, u32, Vec<u8>) {
    let img = image::open(path)
        .unwrap_or_else(|e| panic!("decode {path}: {e}"))
        .to_rgb8();
    let (w, h) = img.dimensions();
    (w, h, img.into_raw())
}

/// Pixels in the central 50% of the frame wearing the vessel's class
/// colours: the DG-S red/cockpit parts (r>140, r-g>60, r-b>60) or the
/// neutral blue-grey class-tint ramp (fallback/locator sphere + hull greys:
/// |r-g|<=4, 1<=b-r<=12, 60<=r<=204 — the pale terrain apron colour
/// (209,209,218) and the sky blues both fall outside).
fn class_px(px: &[u8], w: u32, h: u32) -> usize {
    let mut n = 0;
    for y in h / 4..3 * h / 4 {
        for x in w / 4..3 * w / 4 {
            let o = ((y * w + x) * 3) as usize;
            let (r, g, b) = (px[o] as i32, px[o + 1] as i32, px[o + 2] as i32);
            let red = r > 140 && r - g > 60 && r - b > 60;
            let tint = (r - g).abs() <= 4 && (1..=12).contains(&(b - r)) && (60..=204).contains(&r);
            n += usize::from(red || tint);
        }
    }
    n
}

/// Dead-engine exhaust flame colour (plume blend over terrain,
/// ~(248,200,130)) — must never appear with thrust cut.
fn flame_px(px: &[u8], w: u32, h: u32) -> usize {
    let mut n = 0;
    for y in h / 4..3 * h / 4 {
        for x in w / 4..3 * w / 4 {
            let o = ((y * w + x) * 3) as usize;
            let (r, g, b) = (px[o] as i32, px[o + 1] as i32, px[o + 2] as i32);
            n += usize::from(r > 230 && (170..=215).contains(&g) && (100..=150).contains(&b));
        }
    }
    n
}

/// Centroid of class-coloured pixels (for centring), in px.
fn class_centroid(px: &[u8], w: u32, h: u32) -> (f64, f64) {
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for y in h / 4..3 * h / 4 {
        for x in w / 4..3 * w / 4 {
            let o = ((y * w + x) * 3) as usize;
            let (r, g, b) = (px[o] as i32, px[o + 1] as i32, px[o + 2] as i32);
            let red = r > 140 && r - g > 60 && r - b > 60;
            let tint = (r - g).abs() <= 4 && (1..=12).contains(&(b - r)) && (60..=204).contains(&r);
            if red || tint {
                sx += x as f64;
                sy += y as f64;
                n += 1.0;
            }
        }
    }
    assert!(n > 0.0, "no class-coloured pixels to centroid");
    (sx / n, sy / n)
}

fn tmp_capture(tag: &str) -> String {
    std::env::temp_dir()
        .join(format!("chase_zoom_keep_{tag}.png"))
        .to_string_lossy()
        .into_owned()
}

#[test]
fn max_zoom_clamp_keeps_centred_class_speck_no_phantom_flame() {
    let cap = tmp_capture("clamp_out");
    let stdout = match run_captured(120, Some(&press_seq('E', 18)), &cap) {
        Some(s) => s,
        None => return,
    };
    let chase = last_probe_chase(&stdout);
    assert!(
        (chase - 5000.0).abs() < 1.0,
        "18 zoom-out presses must reach the CHASE_MAX clamp, chase={chase}"
    );
    let (w, h, px) = decode(&cap);
    // (a) the vessel is PRESENT at the clamp as class-coloured pixels
    // (pre-fix the count is 14 of terrain-blend edge px with a flame
    // covering the ship; the locator speck adds the solid tinted disc).
    let cp = class_px(&px, w, h);
    assert!(
        cp >= 17,
        "vessel-class pixels at max zoom-out clamp = {cp} (pre-fix 14: ship lost)"
    );
    // no phantom flame from the cut engine over the hull position
    let fp = flame_px(&px, w, h);
    assert_eq!(
        fp, 0,
        "phantom exhaust flame pixels at max clamp (pre-fix 2)"
    );
    // craft stays centred: class-pixel centroid within 40 px of frame centre
    let (cx, cy) = class_centroid(&px, w, h);
    let (dx, dy) = (cx - w as f64 / 2.0, cy - h as f64 / 2.0);
    assert!(
        dx.hypot(dy) <= 40.0,
        "vessel off-centre at max clamp: centroid ({cx:.0},{cy:.0}) vs ({},{})",
        w / 2,
        h / 2
    );
}

#[test]
fn min_zoom_clamp_hull_fills_the_frame() {
    let cap = tmp_capture("clamp_in");
    let stdout = match run_captured(120, Some(&press_seq('Q', 18)), &cap) {
        Some(s) => s,
        None => return,
    };
    let chase = last_probe_chase(&stdout);
    assert!(
        (chase - 20.0).abs() < 1.0,
        "18 zoom-in presses must reach the CHASE_MIN clamp, chase={chase}"
    );
    let (w, h, px) = decode(&cap);
    // red DG parts dominate the centre — the hull is huge and centred here,
    // never culled/lost at the min clamp.
    let red = class_px(&px, w, h);
    assert!(
        red > 1000,
        "hull should fill the frame at chase=20, class px={red}"
    );
    let (cx, cy) = class_centroid(&px, w, h);
    assert!(
        (cx - w as f64 / 2.0).hypot(cy - h as f64 / 2.0) <= 40.0,
        "vessel off-centre at min clamp: ({cx:.0},{cy:.0})"
    );
}

#[test]
fn hull_shrinks_monotonically_to_a_speck_not_a_balloon() {
    // default chase (150 m) -> mid (~1.1 km) -> max clamp (5 km): class-
    // coloured pixel count must fall monotonically and end speck-sized.
    let mut counts = Vec::new();
    for (tag, frames, presses) in [("d0", 60, 0usize), ("d8", 120, 8), ("d18", 120, 18)] {
        let cap = tmp_capture(tag);
        let script = (presses > 0).then(|| press_seq('E', presses));
        if run_captured(frames, script.as_deref(), &cap).is_none() {
            return;
        }
        let (w, h, px) = decode(&cap);
        counts.push(class_px(&px, w, h));
    }
    assert!(
        counts[0] > counts[1] && counts[1] >= counts[2],
        "hull pixels must shrink monotonically default->clamp: {counts:?}"
    );
    assert!(
        counts[2] <= 200,
        "hull at max clamp must be a speck, not a balloon: {} px",
        counts[2]
    );
}
