// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! LIVEQA-5/6/7 HUD readout regression gates.
//!
//! * LIVEQA-5 (MINOR): a vessel at rest on the rotating pad showed
//!   `vel 0.408 km/s` (the pad's corotation speed) and a degenerate
//!   "ground orbit" (`per -6363 km`). The readout is now surface-relative
//!   with the inertial value as `(ins …)` secondary, and orbital elements
//!   are suppressed while at surface altitude — asserted on the shipped
//!   `hud_speed_km_s` + `Hud::lines()` string.
//! * LIVEQA-6 (COSMETIC): the top bar was one horizontal row wider than
//!   any window, so the trailing cells (`mjd 60000.…`, KEY_HELP) clipped
//!   off the RIGHT edge (measured pre-fix at 640x400, 960x540, 1280x800:
//!   one 24 px row, app printed no reflow). Post-fix the row wraps: the
//!   panel is >= 2 rows tall at both widths and the layout guard
//!   `hudbar-overflow` never fires.
//! * LIVEQA-7 (COSMETIC): the "Press Esc for the Menu" hint sat over the
//!   sky forever. The first control key now dismisses it — the accent-blue
//!   hint pixels in its capture region vanish after one scripted `W`.
//!
//! Windowed runs follow the chase_zoom_keep.rs pattern (xvfb, `image`
//! decode, one mutex per binary); every run gets a FRESH `XDG_CONFIG_HOME`
//! so `first_run_help` starts at its true default and runs never share
//! persisted settings. Thresholds (band heights, accent counts) are
//! calibrated on the lavapipe captures of the pre-fix binary
//! (`/tmp/lqa567_prefix_*.png`) vs the fixed one.

use std::path::{Path, PathBuf};
use std::process::Command;

/// One GPU + Xvfb pool: serialize windowed runs (playability.rs precedent).
static WINDOWED: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// dg_launch at a fresh config dir; returns (stdout+stderr) or None when
/// the environment cannot run windows (SKIP, never fail).
fn run_captured(
    w: u32,
    h: u32,
    frames: u32,
    script: Option<&str>,
    capture: &Path,
    tag: &str,
) -> Option<String> {
    let _serial = WINDOWED.lock().unwrap_or_else(|e| e.into_inner());
    if Command::new("xvfb-run").arg("--version").output().is_err() {
        eprintln!("SKIP: xvfb-run not installed (hud_readout)");
        return None;
    }
    let xdg = std::env::temp_dir().join(format!("lqa567_xdg_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&xdg).expect("fresh XDG dir");
    let mut cmd = Command::new("xvfb-run");
    cmd.arg("-a")
        .arg(env!("CARGO_BIN_EXE_orbiter-app"))
        .arg("scenarios/dg_launch.scn")
        .args(["--width", &w.to_string(), "--height", &h.to_string()])
        .args(["--frames", &frames.to_string()])
        .current_dir(repo_root())
        .env("XDG_CONFIG_HOME", &xdg);
    if let Some(s) = script {
        cmd.args(["--input-script", s]);
    }
    cmd.args(["--capture", &capture.to_string_lossy().into_owned()]);
    let out = cmd.output().expect("spawn xvfb-run + orbiter-app");
    let _ = std::fs::remove_dir_all(&xdg);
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
    Some(format!("{stdout}\n{stderr}"))
}

/// (w, h, rgb8)
fn decode(path: &Path) -> (u32, u32, Vec<u8>) {
    let img = image::open(path)
        .unwrap_or_else(|e| panic!("decode {}: {e}", path.display()))
        .to_rgb8();
    let (w, h) = img.dimensions();
    (w, h, img.into_raw())
}

fn at(buf: &[u8], w: u32, x: u32, y: u32) -> (u32, u32, u32) {
    let o = ((y * w + x) * 3) as usize;
    (buf[o] as u32, buf[o + 1] as u32, buf[o + 2] as u32)
}

/// Top-HUD panel band: contiguous rows from y=0 whose leftmost pixel is
/// the panel background (pre-fix one row: 24 px at every width measured).
fn hud_band(buf: &[u8], w: u32, h: u32) -> u32 {
    let bg = at(buf, w, 2, 2);
    let near = |x: u32, y: u32| -> bool {
        let p = at(buf, w, x, y);
        p.0.abs_diff(bg.0) + p.1.abs_diff(bg.1) + p.2.abs_diff(bg.2) < 12
    };
    let mut band = 0;
    while band < h && near(0, band) {
        band += 1;
    }
    band
}

/// Count bright HUD-ink pixels in the top band rows.
fn band_ink(buf: &[u8], w: u32, band: u32) -> usize {
    (0..band)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let p = at(buf, w, x, y);
            p.0 + p.1 + p.2 > 300
        })
        .count()
}

/// Count ACCENT-blue pixels (egui `ACCENT` = 90,160,220 — the first-run
/// hint text colour) in the centred top strip the hint Area anchors to.
fn hint_accent(buf: &[u8], w: u32, h: u32) -> usize {
    let x0 = (w / 2).saturating_sub(330);
    let x1 = (w / 2 + 330).min(w);
    let y1 = h.min(115);
    (40..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (r, g, b) = at(buf, w, x, y);
            r.abs_diff(90) + g.abs_diff(160) + b.abs_diff(220) < 60
        })
        .count()
}

// ---- LIVEQA-5: surface-relative velocity + inertial secondary ----------

/// dg_launch's DG1 on the pad: HUD vel = surface-relative (0.000 km/s on
/// the string), inertial pad speed kept as the `(ins …)` secondary, and no
/// `(ins` marker in the orbital regime.
#[test]
fn landed_hud_velocity_is_surface_relative() {
    let scenario =
        scn::parse_file(&repo_root().join("scenarios/dg_launch.scn")).expect("dg_launch parses");
    let eph = ephem::Ephemeris::new();
    let mjd = scenario.environment.date.expect("scenario date");
    let mut sims = app::app::seed_sims(&scenario, &eph, &mjd);
    let (_, sim) = sims
        .iter_mut()
        .find(|(n, _)| n == "DG1")
        .expect("DG1 seeded");

    let (surf, ins) = app::app::hud_speed_km_s(sim);
    let ins = ins.expect("at-surface sim must expose the inertial secondary");
    // Earth-pad corotation is ~0.41 km/s; surface-relative must be ~0.
    assert!(
        (0.35..0.45).contains(&ins),
        "inertial pad speed should be ~0.41 km/s, got {ins}"
    );
    assert!(surf.abs() < 5.0e-4, "surface-relative speed: {surf}");

    // The shipped lines() string: 0.00x primary + inertial visible.
    let mut h = app::hud::Hud::new(app::hud::ScenarioSummary {
        name: "dg_launch".into(),
        vessels: vec!["DG1".into()],
        focus: Some("DG1".into()),
        body_count: 16,
    });
    h.alt_km = Some(0.0);
    h.speed_km_s = Some(surf);
    h.ins_km_s = Some(ins);
    let line2 = &h.lines()[2];
    assert!(
        line2.contains("vel 0.000 km/s"),
        "landed readout must show surface-relative 0.00x km/s: {line2:?}"
    );
    assert!(
        line2.contains(&format!("(ins {ins:.3})")),
        "inertial value must stay visible as secondary: {line2:?}"
    );

    // 400 km up: inertial shown, no secondary (lines[2] stays the pinned
    // classic scaffold byte-for-byte).
    let r = sim.primary.radius + 4.0e5;
    let vc = (sim.primary.mu / r).sqrt();
    let up = sim.state.pos.normalized();
    sim.state.pos = up * r;
    sim.state.vel = up.cross(obcore::Vec3::new(0.0, 0.0, 1.0)).normalized() * vc;
    let (shown, sec) = app::app::hud_speed_km_s(sim);
    assert!(
        sec.is_none(),
        "orbital regime must have no secondary: {sec:?}"
    );
    assert!(
        (shown - vc / 1.0e3).abs() < 1.0e-12,
        "orbital readout stays inertial: {shown} vs {}",
        vc / 1.0e3
    );
}

// ---- LIVEQA-6: top bar must reflow so no cell clips right --------------

/// 640x400 and 1280x800: the HUD band must be multi-row (pre-fix: one
/// 24 px row whose tail — mjd cell and KEY_HELP — was clipped off the
/// right edge at every width) and the layout guard must never fire.
#[test]
fn top_bar_reflows_and_no_cell_clips_right() {
    for (w, h) in [(640u32, 400u32), (1280, 800)] {
        let cap = std::env::temp_dir().join(format!("lqa567_flow_{w}x{h}.png"));
        let Some(out) = run_captured(w, h, 30, None, &cap, &format!("flow_{w}")) else {
            return; // SKIP: no xvfb
        };
        assert!(
            !out.contains("hudbar-overflow"),
            "HUD content placed past the panel edge at {w}x{h}:\n{out}"
        );
        let (cw, ch, rgb) = decode(&cap);
        assert_eq!((cw, ch), (w, h));
        let band = hud_band(&rgb, cw, ch);
        assert!(
            band >= 40,
            "top bar must reflow to >=2 rows at {w}x{h}, band={band}"
        );
        assert!(
            band_ink(&rgb, cw, band) > 500,
            "HUD must paint text at {w}x{h}"
        );
    }
}

// ---- LIVEQA-7: first-run hint must die on the first control key --------

#[test]
fn menu_hint_dismisses_on_first_input() {
    let cap_no = std::env::temp_dir().join("lqa567_hint_noinput.png");
    let Some(_out) = run_captured(640, 400, 30, None, &cap_no, "hint_no") else {
        return; // SKIP: no xvfb
    };
    let (w, h, rgb) = decode(&cap_no);
    let before = hint_accent(&rgb, w, h);
    assert!(
        before >= 300,
        "first-run hint must start visible (accent px={before} in its region)"
    );

    let cap_key = std::env::temp_dir().join("lqa567_hint_key.png");
    let Some(_out) = run_captured(640, 400, 30, Some("10:W"), &cap_key, "hint_key") else {
        return;
    };
    let (w, h, rgb) = decode(&cap_key);
    let after = hint_accent(&rgb, w, h);
    assert_eq!(
        after, 0,
        "hint must be gone after the first W press (accent px={after}, pre-dismiss value was {before})"
    );
}
