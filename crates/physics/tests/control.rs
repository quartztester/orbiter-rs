// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T14 flight-control acceptance tests: RCS 90° slew, prograde
//! autopilot on an eccentric orbit, RCS propellant exhaustion.

use obcore::{BodyState, Quat, Vec3};
use physics::vessel::{AttitudeMode, RcsInput, VesselConfig, VesselSim};

const MU: f64 = 3.986004418e14;
const R: f64 = 6.37101e6;

fn earth() -> physics::Primary {
    physics::Primary {
        mu: MU,
        radius: R,
        rot_period: 86164.10132,
    }
}

/// Full attitude angle between two quats [rad].
fn angle_between(a: Quat, b: Quat) -> f64 {
    let d = (a.v.dot(b.v) + a.s * b.s).abs().min(1.0);
    2.0 * d.acos()
}

fn circular_leo() -> BodyState {
    let r = R + 700e3;
    BodyState::new(Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, (MU / r).sqrt(), 0.0))
}

// --- (a) 90 deg yaw slew from rest, RCS only ---------------------------------

#[test]
fn rcs_90deg_yaw_slew_converges_under_1deg_in_120s() {
    let mut sim = VesselSim::orbital(VesselConfig::default(), earth(), circular_leo());
    let target = Quat::from_axis_angle(Vec3::Y, std::f64::consts::FRAC_PI_2);
    sim.attitude = Some(AttitudeMode::Hold(target));

    let dt = 1.0;
    let mut settle_t = None;
    let mut peak_omega = 0.0f64;
    let mut peak_energy = 0.0f64;
    for i in 0..300 {
        sim.step(dt);
        let err = angle_between(sim.att(), target);
        peak_omega = peak_omega.max(sim.omega.norm());
        let inertia = sim.config.inertia_diag;
        let e = 0.5
            * (inertia.x * sim.omega.x * sim.omega.x
                + inertia.y * sim.omega.y * sim.omega.y
                + inertia.z * sim.omega.z * sim.omega.z);
        peak_energy = peak_energy.max(e);
        if settle_t.is_none() && err.to_degrees() < 1.0 {
            settle_t = Some((i as f64 + 1.0) * dt);
        }
    }
    let t = settle_t.expect("never settled inside 1 deg in 300 s");
    println!("settle time {t} s, peak |omega| {peak_omega} rad/s");
    assert!(t < 120.0, "settled at {t} s, want < 120 s");
    let final_err = angle_between(sim.att(), target);
    assert!(final_err.to_degrees() < 1.0, "final error {final_err} rad");
    assert!(
        sim.omega.norm() < 0.01 * peak_omega,
        "|omega| not damped: {} vs peak {}",
        sim.omega.norm(),
        peak_omega
    );
    // Energy bounded well under the time-optimal bang peak (alpha=0.04
    // rad/s^2 over the half-slew would give ~0.25 rad/s -> E ~ 3e4*... ;
    // PD must not exceed I*peak_omega^2/2 obviously, assert a sane cap).
    assert!(peak_omega < 0.35, "peak |omega| {peak_omega} too hot");
    assert!(peak_energy < 0.5 * 1.0e6 * 0.35f64 * 0.35);
    // attitude quaternion stayed unit
    assert!((sim.att().norm() - 1.0).abs() < 1e-12);
    // RCS fuel was actually spent (the slew fired thrusters)
    assert!(sim.rcs_fuel < sim.config.rcs_mass_kg);
    assert!(!sim.rcs_empty);
}

// --- (b) prograde autopilot on an e=0.3 eccentric orbit ----------------------

#[test]
fn prograde_autopilot_holds_nose_under_1deg_on_e03_orbit() {
    // perigee 700 km, e = 0.3 -> a = rp/(1-e)
    let e = 0.3;
    let rp = R + 700e3;
    let a = rp / (1.0 - e);
    let vp = ((MU / a) * (1.0 + e) / (1.0 - e)).sqrt();
    let start = BodyState::with_attitude(
        Vec3::new(rp, 0.0, 0.0),
        Vec3::new(0.0, vp, 0.0),
        physics::vessel::attitude_for(
            BodyState::new(Vec3::new(rp, 0.0, 0.0), Vec3::new(0.0, vp, 0.0)),
            physics::BurnDir::Prograde,
        ),
    );
    let cfg = VesselConfig {
        rcs_mass_kg: 20_000.0,
        ..Default::default()
    };
    let mut sim = VesselSim::orbital(cfg, earth(), start);
    sim.attitude = Some(AttitudeMode::Prograde);

    let period = 2.0 * std::f64::consts::PI * (a * a * a / MU).sqrt();
    let dt = 1.0;
    let steps = (2.0 * period / dt) as usize + 2;
    let samples: Vec<f64> = (1..=6).map(|k| period * k as f64 / 4.0).collect();
    let mut max_angle = 0.0f64;
    let mut sampled = Vec::new();
    for _ in 0..steps {
        sim.step(dt);
        let vhat = sim.state.vel.normalized();
        let nose = sim.att().to_mat3() * Vec3::Z;
        let ang = (nose.dot(vhat).clamp(-1.0, 1.0)).acos();
        max_angle = max_angle.max(ang);
        if let Some(k) = samples
            .iter()
            .position(|s| (sim.t - s).abs() < 0.5 * dt && !sampled.contains(s))
        {
            sampled.push(samples[k]);
            println!(
                "nose-vel angle at t={:.0}s: {:.4} deg",
                samples[k],
                ang.to_degrees()
            );
        }
    }
    assert_eq!(sampled.len(), 6, "missed sample points");
    println!(
        "max nose-vel angle over 2 periods: {:.4} deg",
        max_angle.to_degrees()
    );
    assert!(
        max_angle.to_degrees() < 1.0,
        "nose-velocity angle {} deg > 1 deg",
        max_angle.to_degrees()
    );
    assert!(!sim.rcs_empty, "fuel budget too small for this test");
}

// --- (d) RCS propellant exhaustion -------------------------------------------

#[test]
fn rcs_fuel_exhaustion_zeroes_torque_and_sets_flag() {
    let cfg = VesselConfig {
        rcs_mass_kg: 10.0,
        ..Default::default()
    };
    let mut sim = VesselSim::orbital(cfg, earth(), circular_leo());
    sim.rcs_input = RcsInput(RcsInput::RIGHT);
    let mut empty_step = None;
    for i in 0..100 {
        let before = sim.rcs_empty;
        sim.step(1.0);
        if !before && sim.rcs_empty {
            empty_step = Some(i);
        }
    }
    let k = empty_step.expect("rcs_empty never latched");
    // mdot = 4000/(300*9.80665) = 1.359 kg/s -> empty after ~8 steps
    assert!(k >= 6 && k <= 10, "emptied at step {k}");
    assert_eq!(sim.rcs_fuel, 0.0);
    // torque exactly zero from here on, omega frozen, flag latched
    let tau = sim.rcs_torque(Vec3::new(1.0, -1.0, 1.0));
    assert_eq!(tau, Vec3::ZERO);
    let w = sim.omega;
    sim.step(1.0);
    assert_eq!(sim.omega, w);
    assert!(sim.rcs_empty);
}
