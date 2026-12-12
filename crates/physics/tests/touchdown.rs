// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T61 (issue #15) touchdown-gear integration acceptance: a vessel that
//! DECLARES gear settles on its spring compression (analytic static
//! deflection match), holds tilt from asymmetric legs, rests without
//! jitter, dissipates energy monotonically, and lifts off without the
//! clamp's thrust threshold — while the existing no-gear suites (T56
//! dg_launch rest gate etc.) exercise the untouched clamp path.

use obcore::{BodyState, Vec3};
use physics::{
    touchdown::TDPoint,
    vessel::{BurnDir, VesselConfig, VesselSim},
    Primary,
};

// Non-rotating Earth-class primary: keeps the analytic deflection exact
// (corotation is unit-tested in the touchdown module).
const MU: f64 = 3.986004418e14;
const R: f64 = 6.371e6;
const DT: f64 = 0.02; // contact stability limit, see `gear_accel` docs

fn primary() -> Primary {
    Primary {
        mu: MU,
        radius: R,
        rot_period: 0.0,
    }
}

/// Four symmetric gear feet, 3 m half-span, 2 m below the origin;
/// upstream stock magnitudes k = 1e6 N/m, d = 1e5 N·s/m
/// (`Vessel.cpp:405-406`).
fn square_gear() -> Vec<TDPoint> {
    let mut v = Vec::new();
    for (x, y) in [(3.0, 3.0), (3.0, -3.0), (-3.0, 3.0), (-3.0, -3.0)] {
        v.push(TDPoint {
            pos: Vec3::new(x, y, -2.0),
            stiffness: 1e6,
            damping: 1e5,
        });
    }
    v
}

fn gear_vessel() -> VesselSim {
    let cfg = VesselConfig {
        fuel_mass: 0.0,
        thrust_n: 0.0,
        ..Default::default()
    };
    let mut s = VesselSim::orbital(
        cfg,
        primary(),
        // origin +Z pole, gear tips exactly on the surface (r0 - 2 = R)
        BodyState::new(Vec3::new(0.0, 0.0, R + 2.0), Vec3::ZERO),
    );
    s.touchdown_points = square_gear();
    s
}

/// Mean penetration depth of the four feet at the current state.
fn mean_depth(sim: &VesselSim) -> f64 {
    let att = sim.att().to_mat3();
    sim.touchdown_points
        .iter()
        .map(|p| R - (sim.state.pos + att * p.pos).norm())
        .sum::<f64>()
        / sim.touchdown_points.len() as f64
}

#[test]
fn settles_at_analytic_static_deflection() {
    // Static equilibrium: k_total * delta = m * g  =>
    // delta = m g / (4 k) with g = mu / R^2.
    let mut sim = gear_vessel();
    let m = sim.config.mass;
    let g = MU / (R * R);
    let delta = m * g / (4.0 * 1e6);
    for _ in 0..(60.0 / DT) as usize {
        sim.step(DT);
    }
    let depth = mean_depth(&sim);
    assert!(
        (depth - delta).abs() < 1e-6,
        "static deflection {depth} vs analytic {delta}"
    );
    assert!(
        sim.state.vel.norm() < 1e-5,
        "not at rest: v = {:?}",
        sim.state.vel
    );
    assert!(sim.omega.norm() < 1e-9, "residual spin {:?}", sim.omega);
}

#[test]
fn rest_drift_over_60s_is_below_epsilon() {
    // NO-jitter gate: after settling, the radius and attitude must not
    // measurably move over a further 60 s (spring-damper at critical-ish
    // damping, no bounce growth).
    let mut sim = gear_vessel();
    for _ in 0..(60.0 / DT) as usize {
        sim.step(DT);
    }
    let r0 = sim.state.pos.norm();
    let q0 = sim.att();
    for _ in 0..(60.0 / DT) as usize {
        sim.step(DT);
    }
    let dr = (sim.state.pos.norm() - r0).abs();
    let dq = (q0.to_mat3() - sim.att().to_mat3())
        .m
        .into_iter()
        .flatten()
        .fold(0.0f64, |a, x| a.max(x.abs()));
    assert!(dr < 1e-6, "60 s rest drift {dr} m");
    assert!(dq < 1e-9, "60 s attitude drift {dq}");
    assert!(sim.state.vel.norm() < 1e-6, "v = {:?}", sim.state.vel);
}

#[test]
fn energy_dissipates_monotonically_during_settle() {
    // E = 1/2 m v^2 - mu m / r + sum 1/2 k depth^2 must fall from the
    // drop state and never climb back (damper is net dissipative; RK4
    // resolution error is the only allowed wiggle).
    let mut sim = gear_vessel();
    sim.state.vel = Vec3::new(0.0, 0.0, -1.0); // 1 m/s sink
    let m = sim.config.mass;
    let energy = |sim: &VesselSim| -> f64 {
        let r = sim.state.pos.norm();
        let att = sim.att().to_mat3();
        let spring: f64 = sim
            .touchdown_points
            .iter()
            .map(|p| {
                let d = (R - (sim.state.pos + att * p.pos).norm()).max(0.0);
                0.5 * p.stiffness * d * d
            })
            .sum();
        0.5 * m * sim.state.vel.length_sqr() - MU * m / r + spring
    };
    let e0 = energy(&sim);
    let mut prev = e0;
    let mut worst_rise = 0.0f64;
    for _ in 0..(90.0 / DT) as usize {
        sim.step(DT);
        let e = energy(&sim);
        worst_rise = worst_rise.max(e - prev);
        prev = e;
    }
    let e1 = energy(&sim);
    // initial 5 kJ kinetic + gravitational sag must have been dissipated
    assert!(e1 < e0 - 4000.0, "energy {e0} -> {e1}: not dissipating");
    // no bounce growth: per-step recovery is RK4-class only
    assert!(worst_rise < 1.0, "energy grew {worst_rise} J in one step");
}

#[test]
fn asymmetric_legs_settle_tilted_symmetric_legs_stay_level() {
    // Equilibrium tilt of two feet at x = +/-3 m with leg lengths 2 m and
    // 4 m: tips rest on the (spherical) ground at equal radius only when
    // the body pitches so their z-lever projections match ->
    // 3 sin a - 2 cos a = -3 sin a - 4 cos a  =>  tan a = -1/3.
    let mk = |z2: f64| -> VesselSim {
        let cfg = VesselConfig {
            fuel_mass: 0.0,
            thrust_n: 0.0,
            ..Default::default()
        };
        let mut s = VesselSim::orbital(
            cfg,
            primary(),
            // longest leg exactly touching at t=0 (no initial kick)
            BodyState::new(Vec3::new(0.0, 0.0, R - z2), Vec3::ZERO),
        );
        s.touchdown_points = vec![
            TDPoint {
                pos: Vec3::new(3.0, 0.0, -2.0),
                stiffness: 1e6,
                damping: 1e5,
            },
            TDPoint {
                pos: Vec3::new(-3.0, 0.0, z2),
                stiffness: 1e6,
                damping: 1e5,
            },
        ];
        s
    };
    let mut asym = mk(-4.0);
    let mut sym = mk(-2.0);
    for _ in 0..(60.0 / DT) as usize {
        asym.step(DT);
        sym.step(DT);
    }
    let tilt = |s: &VesselSim| {
        // rotation angle about Y of the body x-axis off world x
        let xw = s.att().to_mat3() * Vec3::X;
        xw.z.atan2(xw.x)
    };
    let a = tilt(&asym);
    let analytic = -(1.0f64 / 3.0).atan(); // -0.32175 rad
    assert!(
        (a - analytic).abs() < 0.02,
        "asymmetric tilt {a} rad vs geometric -atan(1/3)"
    );
    assert!(asym.omega.norm() < 1e-6, "asym not at rest");
    // symmetric legs: torque model must NOT tilt a level vessel
    assert!(
        tilt(&sym).abs() < 1e-6,
        "symmetric legs tilted: {}",
        tilt(&sym)
    );
}

#[test]
fn gear_vessel_lifts_off_without_the_clamp_threshold() {
    // The clamp needed `thrust > weight` (T15) to stop cancelling normal
    // velocity. Gear needs no such hack: a thrust just above weight
    // unloads the springs and the vessel flies.
    let mut sim = gear_vessel();
    sim.config.thrust_n = 1.05e5; // > m g = 9.82e4 N
    sim.config.isp_s = 1.0e5; // tiny mass flow, 60 s burn budget
    sim.fuel = 100.0;
    sim.set_burn(0.0, 60.0, BurnDir::Body); // body +Z = radial at the pole
    for _ in 0..(60.0 / DT) as usize {
        sim.step(DT);
    }
    let alt = sim.state.pos.norm() - R - 2.0;
    assert!(
        alt > 100.0,
        "did not climb: alt {alt} m, v {:?}",
        sim.state.vel
    );
    assert!(mean_depth(&sim) < 0.0, "still penetrating at t=60 s");
}
