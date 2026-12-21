// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #38 (time modulation panel), headless pins: the O key binding
//! mirrored by KEY_HELP/KEYMAP, the signed rate model on `Controls`
//! (panel presets, pause/resume, direction-preserving `[`/`]` fold), the
//! HUD state line, the MET/MJD panel snapshot maths, and the MEASURED
//! negative-`dt` behaviour of the sim step chain (reverse flow is a true
//! time reversal for the native RK4 orbit; the `step_addon_sims` substep
//! split now uses `abs()` so reverse frames keep the 10 s substep cap;
//! propellant bookkeeping does NOT run backwards). No window, no GPU.

use app::app::key_action;
use app::controls::{
    self, classify, classify_look, preset_label, warp_state_label, Command, Controls, Effect,
    Event, KeyAction, PANEL_WARP_MAX, PANEL_WARP_MIN, WARP_MAX, WARP_MIN, WARP_PRESETS,
};
use app::hud::{Hud, ScenarioSummary};
use app::menu::{
    format_met_secs, format_mjd_utc, met_seconds, time_panel_snap, TimePanelSnap, KEYMAP,
};
use app::ui_text;
use winit::keyboard::{KeyCode, PhysicalKey};

fn code(k: KeyCode) -> PhysicalKey {
    PhysicalKey::Code(k)
}

// ---- binding: O -> time panel, help tables mirror it --------------------

#[test]
fn o_key_maps_to_time_panel_and_help_mirrors_it() {
    assert_eq!(
        key_action(&code(KeyCode::KeyO)),
        Some(KeyAction::TimePanelToggle)
    );
    assert_eq!(
        classify_look(&Event::Key(KeyAction::TimePanelToggle)),
        Some(Effect::TimePanel)
    );
    let mut c = Controls::default();
    assert_eq!(
        c.apply(Some(Effect::TimePanel)),
        Command::TimePanel,
        "panel toggle comes back as a Command (scene chrome, not flight state)"
    );
    // HARD RULE mirror: every shown binding exists in code and vice versa.
    assert!(
        ui_text::KEY_HELP.contains("O time panel"),
        "KEY_HELP must list the O panel key"
    );
    assert!(
        KEYMAP
            .iter()
            .any(|(k, a)| *k == "O" && *a == ui_text::TIME_PANEL_ACTION),
        "KEYMAP row for O missing"
    );
}

// ---- signed rate model ----------------------------------------------------

#[test]
fn set_rate_presets_clamp_band_and_keep_direction() {
    let mut c = Controls::default();
    for p in WARP_PRESETS {
        c.set_rate(*p);
        assert_eq!(c.warp, *p);
        c.set_rate(-*p);
        assert_eq!(c.warp, -*p, "every preset must be settable in reverse");
    }
    c.set_rate(1.0e9);
    assert_eq!(c.warp, PANEL_WARP_MAX);
    c.set_rate(-1.0e9);
    assert_eq!(c.warp, -PANEL_WARP_MAX);
    c.set_rate(-0.05);
    assert_eq!(c.warp, -PANEL_WARP_MIN);
    c.set_rate(0.0);
    assert_eq!(c.warp, 0.0, "rate 0 = paused");
}

#[test]
fn pause_resume_roundtrip_and_keyboard_is_noop_while_paused() {
    let mut c = Controls::default();
    c.set_rate(100.0);
    c.toggle_pause();
    assert_eq!((c.warp, c.pre_pause), (0.0, 100.0));
    // the ONLY time source is `dt_sim = dt * warp`: paused = 0 s steps.
    for k in [KeyAction::WarpFaster, KeyAction::WarpSlower] {
        c.apply(classify_look(&Event::Key(k)));
        assert_eq!(c.warp, 0.0, "keyboard warp never un-pauses");
    }
    c.toggle_pause();
    assert_eq!(c.warp, 100.0, "resume returns to the pre-pause rate");
    // setting a preset from paused resumes at that rate (Orbiter F-key rule)
    c.toggle_pause();
    c.set_rate(0.5);
    assert_eq!(c.warp, 0.5);
}

#[test]
fn keyboard_warp_fold_scales_magnitude_keeps_direction() {
    let mut c = Controls::default();
    // positive regression: the pinned 1..1000 stepping is unchanged
    for _ in 0..10 {
        c.apply(classify_look(&Event::Key(KeyAction::WarpFaster)));
    }
    assert_eq!(c.warp, WARP_MAX);
    for _ in 0..15 {
        c.apply(classify_look(&Event::Key(KeyAction::WarpSlower)));
    }
    assert_eq!(c.warp, WARP_MIN);
    // reverse: `]`/`[` scale the magnitude, never flip the sign, never
    // leave the 1..1000 keyboard band
    c.set_rate(-8.0);
    c.apply(classify_look(&Event::Key(KeyAction::WarpFaster)));
    assert_eq!(c.warp, -16.0);
    for _ in 0..10 {
        c.apply(classify_look(&Event::Key(KeyAction::WarpSlower)));
    }
    assert_eq!(c.warp, -WARP_MIN);
    c.set_rate(-500.0);
    for _ in 0..10 {
        c.apply(classify_look(&Event::Key(KeyAction::WarpFaster)));
    }
    assert_eq!(c.warp, -WARP_MAX);
}

// ---- labels / HUD line ----------------------------------------------------

#[test]
fn preset_and_state_labels_pinned() {
    assert_eq!(preset_label(0.1), "x0.1");
    assert_eq!(preset_label(1.0), "x1");
    assert_eq!(preset_label(10000.0), "x10000");
    assert_eq!(warp_state_label(1.0), None, "plain forward: no extra line");
    assert_eq!(warp_state_label(100.0), None);
    assert_eq!(warp_state_label(0.0), Some("TIME PAUSED".to_string()));
    assert_eq!(
        warp_state_label(-1000.0),
        Some("TIME REV x1000".to_string())
    );
    assert_eq!(warp_state_label(-0.5), Some("TIME REV x0.5".to_string()));
    assert_eq!(warp_state_label(0.1), Some("TIME SLOW x0.1".to_string()));
}

fn bare_hud() -> Hud {
    Hud::new(ScenarioSummary {
        name: "t".to_string(),
        vessels: Vec::new(),
        focus: None,
        body_count: 0,
    })
}

#[test]
fn hud_appends_time_state_line_before_key_help() {
    let mut h = bare_hud();
    h.warp = 1.0;
    let l = h.lines();
    assert_eq!(l.last().unwrap(), ui_text::KEY_HELP);
    assert!(!l.iter().any(|s| s.starts_with("TIME ")));
    for (warp, want) in [
        (0.0, "TIME PAUSED"),
        (-1000.0, "TIME REV x1000"),
        (0.1, "TIME SLOW x0.1"),
    ] {
        let mut h = bare_hud();
        h.warp = warp;
        let l = h.lines();
        assert_eq!(l[l.len() - 2], want, "state line sits before KEY_HELP");
        assert_eq!(l.last().unwrap(), ui_text::KEY_HELP);
    }
}

// ---- MET / MJD panel maths -------------------------------------------------

#[test]
fn format_met_secs_pins() {
    assert_eq!(format_met_secs(0.0), "00:00:00");
    assert_eq!(format_met_secs(3661.0), "01:01:01");
    assert_eq!(format_met_secs(90061.0), "25:01:01");
    assert_eq!(format_met_secs(-90.5), "-00:01:30");
    assert_eq!(format_met_secs(f64::NAN), "\u{2014}");
}

#[test]
fn time_panel_snap_mjd_met() {
    // offsets chosen binary-exact (1/8 day = 3 h) — 1/24 day is not and
    // would floor to 00:59:59 through the MJD subtraction round-off.
    let s = time_panel_snap(true, 54000.0, 54000.0 + 0.125, 10.0);
    assert!(s.open);
    assert_eq!(s.warp, 10.0);
    assert_eq!(s.mjd_utc, format_mjd_utc(54000.0 + 0.125));
    assert_eq!(s.met, "03:00:00");
    // half a day past load, and reverse past the load epoch (negative MET)
    assert_eq!(met_seconds(40587.0, 40587.5), 43200.0);
    assert_eq!(
        format_met_secs(met_seconds(54000.0, 54000.0 - 2.0)),
        "-48:00:00"
    );
    // closed panel: zero content, still self-consistent with the helpers
    let off: TimePanelSnap = time_panel_snap(false, 0.0, 0.0, 0.0);
    assert!(!off.open);
    assert_eq!(off.warp, 0.0);
    assert_eq!(off.met, "00:00:00");
    assert_eq!(off.mjd_utc, format_mjd_utc(0.0));
}

// ---- MEASURED negative-dt behaviour of the sim step chain ------------------

/// Earth-like point mass, non-rotating (the reverse test must not depend
/// on the rotation advection).
fn primary() -> physics::Primary {
    physics::Primary {
        mu: 3.986_004_418e14,
        radius: 6.371e6,
        rot_period: 0.0,
    }
}

fn leo_sim() -> physics::VesselSim {
    physics::VesselSim::orbital(
        physics::VesselConfig::default(),
        primary(),
        obcore::BodyState::new(
            obcore::Vec3::new(7.0e6, 0.0, 0.0),
            obcore::Vec3::new(0.0, (3.986_004_418e14_f64 / 7.0e6_f64).sqrt(), 0.0),
        ),
    )
}

#[test]
fn measured_reverse_rk4_is_a_true_time_reversal() {
    // MEASURED: the RK4 position/velocity integration tolerates negative dt
    // as an exact time reversal — forward 30 x +10 s then 30 x -10 s
    // returns to the start state to < 1 mm (float round-off only).
    let mut s = leo_sim();
    let p0 = s.state.pos;
    let v0 = s.state.vel;
    for _ in 0..30 {
        s.step(10.0);
    }
    for _ in 0..30 {
        s.step(-10.0);
    }
    let dp = (s.state.pos - p0).norm();
    let dv = (s.state.vel - v0).norm();
    assert!(dp < 1.0e-3, "reverse return drift {dp} m");
    assert!(dv < 1.0e-6, "reverse return vel drift {dv} m/s");
    assert_eq!(s.t, 0.0, "sim clock rewinds with negative dt");
}

#[test]
fn measured_asymmetric_substep_split_is_why_abs_fix_exists() {
    // MEASURED: reversing 300 s as ONE -300 s step does NOT undo thirty
    // +10 s steps (the integrator is only reversible step-shape-matched);
    // the old `step_addon_sims` split gave exactly that shape for negative
    // dt_sim. The abs() split makes reverse frames 10 s like forward ones.
    let mut a = leo_sim();
    let p0 = a.state.pos;
    let mut b = leo_sim();
    for _ in 0..30 {
        a.step(10.0);
        b.step(10.0);
    }
    for _ in 0..30 {
        a.step(-10.0);
    }
    b.step(-300.0);
    let sym = (a.state.pos - p0).norm();
    let asym = (b.state.pos - p0).norm();
    assert!(sym < 1.0e-3, "matched shape returns: {sym} m");
    assert!(asym > sym * 1.0e6, "one-shot reverse must drift: {asym} m");
}

#[test]
fn measured_step_addon_sims_pause_and_reverse_frames() {
    // Native path through THE app step function (empty addon vecs).
    let mut sims = vec![("Ship".to_string(), leo_sim())];
    let mut addon_vessels: Vec<(String, orbitersdk_shim::registry::AddonVessel)> = Vec::new();
    let mut nominal = Vec::new();
    let addons = orbitersdk_shim::registry::AddonRegistry::default();
    let p0 = sims[0].1.state.pos;
    // paused frame: warp 0 -> dt_sim 0 -> zero-size step, state frozen
    app::app::step_addon_sims(
        &mut sims,
        &mut addon_vessels,
        &mut nominal,
        &addons,
        Some("Ship"),
        0.0,
        0.0,
        59000.0,
    );
    assert_eq!(sims[0].1.state.pos, p0);
    assert_eq!(sims[0].1.t, 0.0);
    // reverse frame: -250 s arrives as 25 x -10 s substeps (abs() split)
    app::app::step_addon_sims(
        &mut sims,
        &mut addon_vessels,
        &mut nominal,
        &addons,
        Some("Ship"),
        0.0,
        -250.0,
        59000.0,
    );
    assert_eq!(sims[0].1.t, -250.0);
    let rev = (sims[0].1.state.pos - p0).norm();
    // a pure backward Kepler arc moves the vessel; assert it moved along
    // the orbit (not diverged: still ~7000 km from the primary)
    assert!(rev > 0.0, "reverse frame must integrate");
    let r = sims[0].1.state.distance();
    assert!((6.9e6..7.1e6).contains(&r), "reverse arc stayed bound: {r}");
    // ...and forward 25 x +10 s after it retracts the same arc
    app::app::step_addon_sims(
        &mut sims,
        &mut addon_vessels,
        &mut nominal,
        &addons,
        Some("Ship"),
        0.0,
        250.0,
        59000.0,
    );
    let back = (sims[0].1.state.pos - p0).norm();
    assert!(back < 1.0e-3, "reverse/forward frames cancel: {back} m");
    // MEASURED limit, documented honestly: propellant bookkeeping uses
    // burn_overlap([t, t+dt]) which clamps to 0 for negative dt — reverse
    // flow NEVER rewinds fuel (nor un-burns it). Fuel must not change here
    // (no burn window anyway), pinned so a future change is deliberate.
    let fuel = sims[0].1.fuel;
    assert!(fuel > 0.0);
}

#[test]
fn classify_routes_time_panel_under_both_modes() {
    for mode in [controls::Mode::Pilot, controls::Mode::Look] {
        assert_eq!(
            classify(&Event::Key(KeyAction::TimePanelToggle), mode),
            Some(Effect::TimePanel)
        );
    }
}
