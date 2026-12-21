// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! LIVEQA-1 DIRECTION gates: Pilot keys must rotate the vessel the way the
//! key is NAMED. Pre-fix, `controls::classify` latched `PitchUp`/`RollLeft`
//! at +1 while the level IS the signed body torque (`physics::rcs_torque`
//! applies it verbatim) in the (left, up, forward) body frame, where +X is
//! nose-DOWN and +Z is bank-RIGHT: Up drove the nose -89° into the runway
//! and Z banked right. These tests assert the SIGN of the resulting motion
//! (never a thruster-sizing magnitude), so they fail on the pre-fix signs.
//!
//! In-process on purpose: the exact shipped actuation chain
//! `classify -> Controls::apply -> latch_rcs_axis -> RcsInput::from_levels
//! -> step` runs here on the real dg_launch.scn seed (no GPU, no xvfb).
//! The live key ROUTING is already covered by tests/playability.rs; the
//! windowed Up-held capture lives in the LIVEQA-1 fix report.

use app::controls::{Command, Controls, Event, KeyAction, Mode};
use obcore::{Mat3, Vec3};

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .to_path_buf()
}

/// dg_launch.scn booted through the app's own seed (no engine-spec pass:
/// these gates are RCS-only, throttle stays 0).
fn booted_dg() -> (
    scn::Scenario,
    ephem::Ephemeris,
    obcore::Mjd,
    Vec<(String, physics::VesselSim)>,
) {
    let scenario =
        scn::parse_file(&repo_root().join("scenarios/dg_launch.scn")).expect("dg_launch parses");
    let eph = ephem::Ephemeris::new();
    let mjd = scenario.environment.date.expect("scenario date");
    let sims = app::app::seed_sims(&scenario, &eph, &mjd);
    (scenario, eph, mjd, sims)
}

/// Hold one Pilot key through the exact shipped fold (the 3-line
/// draw_frame conversion, same replication tests/controls.rs pins):
/// classify -> apply -> latch_rcs_axis -> RcsInput::from_levels.
/// shortcut: mirrors app.rs's private per-frame fold; upgrade by exposing
/// that fold as a function if a third caller ever needs it.
fn held_key(key: KeyAction) -> physics::RcsInput {
    let mut c = Controls::default();
    let mut latch = [0.0f64; 3];
    match c.apply(app::controls::classify(&Event::Key(key), Mode::Pilot)) {
        Command::PadAxis { axis, level } => app::app::latch_rcs_axis(&mut latch, axis, level),
        other => panic!("expected PadAxis command for {key:?}, got {other:?}"),
    }
    physics::RcsInput::from_levels(obcore::Vec3::new(latch[1], latch[2], latch[0]))
}

/// (nose·up, bodyUp·left0) — signed attitude readings vs the world frame:
/// the first is + for nose-up, the second + for bank-left. `left0` is the
/// pad-heading left vector frozen at seed (up0 × nose0), so both readings
/// are invariant to which way the pad points.
fn attitude_readout(s: &physics::VesselSim, left0: Vec3) -> (f64, f64) {
    let up = s.state.pos.normalized();
    let m = s.att().to_mat3();
    ((m * Vec3::Z).dot(up), (m * Vec3::Y).dot(left0))
}

/// World left at seed: up × nose (ENU: on a north heading this is west).
fn seed_left(s: &physics::VesselSim) -> Vec3 {
    let up = s.state.pos.normalized();
    let m = s.att().to_mat3();
    up.cross(m * Vec3::Z)
}

/// Hold `key` on the seeded DG for `secs` (throttle 0, pure RCS) and return
/// the deltas of [`attitude_readout`]. Brake released = the live app's
/// throttle-press brake release (the ground clamp otherwise zeroes
/// `step_rotation` torque and no direction could be observed at all).
fn hold(key: KeyAction, secs: usize) -> (f64, f64) {
    let (_scn, _eph, mjd, mut sims) = booted_dg();
    let addons = orbitersdk_shim::registry::AddonRegistry::default();
    let mut nominal: Vec<(String, f64)> = sims
        .iter()
        .map(|(n, s)| (n.clone(), s.config.thrust_n))
        .collect();
    {
        let (_, sim) = sims
            .iter_mut()
            .find(|(n, _)| n == "DG1")
            .expect("DG1 seeded");
        sim.parking_brake = false;
    }
    let seed = &sims.iter().find(|(n, _)| n == "DG1").unwrap().1;
    let left0 = seed_left(seed);
    let (p0, r0) = attitude_readout(seed, left0);
    let rcs = held_key(key);
    assert_ne!(rcs.0, 0, "{key:?} must latch a nonzero RCS bit");
    for _ in 0..secs {
        sims.iter_mut()
            .find(|(n, _)| n == "DG1")
            .unwrap()
            .1
            .rcs_input = rcs;
        app::app::step_addon_sims(
            &mut sims,
            &mut Vec::new(),
            &mut nominal,
            &addons,
            Some("DG1"),
            0.0,
            1.0,
            mjd.0,
        );
    }
    let sim = &sims.iter().find(|(n, _)| n == "DG1").unwrap().1;
    assert!(!sim.rcs_empty, "RCS must not be empty mid-hold");
    let (p1, r1) = attitude_readout(sim, left0);
    (p1 - p0, r1 - r0)
}

/// Up pitches the nose UP: nose·local-up strictly increases (pre-fix:
/// -89° into the ground, gate fails with a negative delta).
#[test]
fn liveqa1_holding_up_pitches_nose_up() {
    let (dp, dr) = hold(KeyAction::PitchUp, 12);
    println!("Up held 12 s: d(nose·up) = {dp:+.5}, d(bank) = {dr:+.5}");
    assert!(
        dp.abs() > 1e-3,
        "Up must measurably rotate the vessel ({dp})"
    );
    assert!(dp > 0.0, "Up must pitch the nose UP, got d(nose·up)={dp}");
    assert!(dr.abs() < dp.abs(), "pure pitch must not out-bank itself");
}

/// Down opposes: nose·local-up strictly decreases.
#[test]
fn liveqa1_holding_down_pitches_nose_down() {
    let (dp, _dr) = hold(KeyAction::PitchDown, 12);
    println!("Down held 12 s: d(nose·up) = {dp:+.5}");
    assert!(
        dp.abs() > 1e-3,
        "Down must measurably rotate the vessel ({dp})"
    );
    assert!(
        dp < 0.0,
        "Down must pitch the nose DOWN, got d(nose·up)={dp}"
    );
}

/// Z banks LEFT: body-local-up gains a component along the vessel's left
/// axis (+X body) — the up-axis tilt sign, heading-invariant (pre-fix:
/// +0.273 east tilt on a north heading = bank right, gate fails).
#[test]
fn liveqa1_holding_z_banks_left() {
    let (dp, dr) = hold(KeyAction::RollLeft, 12);
    println!("Z held 12 s: d(bank-left tilt) = {dr:+.5}, d(pitch) = {dp:+.5}");
    assert!(dr.abs() > 1e-3, "Z must measurably bank the vessel ({dr})");
    assert!(dr > 0.0, "Z (RollLeft) must bank LEFT, got tilt {dr}");
    assert!(dp.abs() < dr.abs(), "pure roll must not out-pitch itself");
}

/// V banks RIGHT: the opposing sign of the same tilt.
#[test]
fn liveqa1_holding_v_banks_right() {
    let (_dp, dr) = hold(KeyAction::RollRight, 12);
    println!("V held 12 s: d(bank-left tilt) = {dr:+.5}");
    assert!(dr.abs() > 1e-3, "V must measurably bank the vessel ({dr})");
    assert!(dr < 0.0, "V (RollRight) must bank RIGHT, got tilt {dr}");
}

/// Yaw sanity (QA verified A/D correct pre-fix — this guards against a
/// future over-flip): A yaws the nose toward the vessel's left axis.
#[test]
fn liveqa1_holding_a_yaws_left() {
    let (_scn, _eph, mjd, mut sims) = booted_dg();
    let addons = orbitersdk_shim::registry::AddonRegistry::default();
    let mut nominal: Vec<(String, f64)> = sims
        .iter()
        .map(|(n, s)| (n.clone(), s.config.thrust_n))
        .collect();
    {
        let (_, sim) = sims.iter_mut().find(|(n, _)| n == "DG1").unwrap();
        sim.parking_brake = false;
    }
    let left0 = seed_left(&sims.iter().find(|(n, _)| n == "DG1").unwrap().1);
    let read = |s: &physics::VesselSim| (s.att().to_mat3() * Vec3::Z).dot(left0);
    let y0 = read(&sims.iter().find(|(n, _)| n == "DG1").unwrap().1);
    let rcs = held_key(KeyAction::YawLeft);
    for _ in 0..12 {
        sims.iter_mut()
            .find(|(n, _)| n == "DG1")
            .unwrap()
            .1
            .rcs_input = rcs;
        app::app::step_addon_sims(
            &mut sims,
            &mut Vec::new(),
            &mut nominal,
            &addons,
            Some("DG1"),
            0.0,
            1.0,
            mjd.0,
        );
    }
    let y1 = read(&sims.iter().find(|(n, _)| n == "DG1").unwrap().1);
    println!("A held 12 s: d(nose·left) = {:+.5}", y1 - y0);
    assert!(
        y1 - y0 > 1e-3,
        "A (YawLeft) must turn the nose left, got d(nose·left)={}",
        y1 - y0
    );
}

/// Autopilot double-flip guard (LIVEQA-1 checklist): the PD path
/// (`autopilot_levels`) commands body torque directly and must NOT ride the
/// keyboard table's sign — a Hold target 10° nose-up must actually raise
/// the nose AFTER the input-table flip. Passes pre-fix too by design: its
/// job is to prove the flip did not propagate into physics.
#[test]
fn liveqa1_autopilot_hold_nose_up_is_not_double_flipped() {
    let (_scn, _eph, mjd, mut sims) = booted_dg();
    let addons = orbitersdk_shim::registry::AddonRegistry::default();
    let mut nominal: Vec<(String, f64)> = sims
        .iter()
        .map(|(n, s)| (n.clone(), s.config.thrust_n))
        .collect();
    {
        let (_, sim) = sims.iter_mut().find(|(n, _)| n == "DG1").unwrap();
        sim.parking_brake = false;
        // House nose-up convention (dg_launch_flight.rs): rotate_x(-pitch).
        let target = sim.att().to_mat3() * Mat3::rotation_x(-10f64.to_radians());
        sim.attitude = Some(physics::vessel::AttitudeMode::Hold(
            physics::vessel::quat_from_rot(target),
        ));
    }
    let p0 = attitude_readout(
        &sims.iter().find(|(n, _)| n == "DG1").unwrap().1,
        seed_left(&sims.iter().find(|(n, _)| n == "DG1").unwrap().1),
    )
    .0;
    for _ in 0..60 {
        app::app::step_addon_sims(
            &mut sims,
            &mut Vec::new(),
            &mut nominal,
            &addons,
            Some("DG1"),
            0.0,
            1.0,
            mjd.0,
        );
    }
    let p1 = attitude_readout(
        &sims.iter().find(|(n, _)| n == "DG1").unwrap().1,
        seed_left(&sims.iter().find(|(n, _)| n == "DG1").unwrap().1),
    )
    .0;
    println!("AP Hold +10°: nose·up {p0:+.4} -> {p1:+.4}");
    assert!(
        p1 - p0 > 1e-3,
        "AP Hold target must raise the nose toward +10°, got d={}",
        p1 - p0
    );
    let target_sin = 10f64.to_radians().sin();
    assert!(
        p1 > 0.5 * target_sin,
        "AP must converge toward the target nose-up angle (nose·up {p1}, half-target {})",
        0.5 * target_sin
    );
}
