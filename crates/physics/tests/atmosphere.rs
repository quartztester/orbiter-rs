// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T15 acceptance tests: piecewise-exponential atmosphere tables, drag,
//! liftoff release, and the headline launch-to-orbit end-to-end gate.
//!
//! Gate values are taken from the upstream lines cited in
//! `planetary::atmosphere` (EarthAtm2006/VenusAtm2006/MarsAtm2006 .cpp and
//! Titan.cfg) — i.e. gated on OUR cited numbers, as instructed.

use obcore::{BodyState, Vec3};
use physics::kepler::state_to_kepler;
use physics::vessel::{BurnDir, NavMode, Primary, VesselConfig, VesselSim};
use planetary::atmosphere;

const EARTH_MU: f64 = 3.986004418e14;
const EARTH_R: f64 = 6.37101e6;

fn earth() -> Primary {
    Primary {
        mu: EARTH_MU,
        radius: EARTH_R,
        rot_period: 86164.10132,
    }
}

// ---------------------------------------------------------------- (a) tables

#[test]
fn atmosphere_table_sanity() {
    let e = atmosphere::earth();
    // Earth sea level: rho0 1.2250 (EarthAtm2006.cpp:15,:89), p0 101325 (:14,:88)
    let (p0, rho0, t0) = e.profile(0.0);
    assert!((rho0 - 1.225).abs() < 0.05, "rho(0) {rho0}");
    assert!((p0 - 101325.0).abs() / 101325.0 < 1e-9, "p(0) {p0}");
    assert!((t0 - 288.16).abs() < 1e-9, "T(0) {t0}"); // :86
                                                      // rho at 100 km, computed from the cited 90-105 km layer (:49-52):
                                                      // h = 98454.6 m geopotential, T = 199.479 K, e = (T/165.66)^-8.54108
                                                      //   = 0.204606, rho = 2.19671e-6 * e / (T/165.66) = 3.733e-7 kg/m3
                                                      // (coincides with the brief's USSA-76 band [3e-7, 5e-7]; gate is on OUR
                                                      // cited-layer value, +-20%).
    let rho100 = e.density(100e3);
    assert!(
        (rho100 - 3.733e-7).abs() / 3.733e-7 < 0.2,
        "rho(100km) {rho100} vs cited-layer 3.733e-7"
    );
    // cap: upstream altlimit 200 km (:18) -> exactly 0.0 at/above the cap
    // (task brief guessed a ~300 km cap; cited upstream value wins).
    assert_eq!(e.density(200e3), 0.0);
    assert_eq!(e.density(250e3), 0.0);
    assert_eq!(e.pressure(250e3), 0.0);
    assert_eq!(e.temperature(250e3), 0.0);
    // below-surface clamp to the sea-level layer
    assert_eq!(e.density(-5000.0), rho0);
    // monotone non-increasing, 0..cap every 5 km (tiny <=1e-6 rel slack at
    // the documented layer-junction rounding of the upstream base values)
    let mut prev = f64::MAX;
    let mut a = 0.0;
    while a <= e.alt_limit_m {
        let r = e.density(a);
        assert!(
            r <= prev * (1.0 + 1e-6),
            "monotone broke at {a}: {r} > {prev}"
        );
        prev = r;
        a += 5e3;
    }
    assert!(e.density(195e3) < 1.0e-9 && e.density(195e3) > 0.0);

    // Venus surface: rho0 65, p0 9200e3 (VenusAtm2006.cpp:14-15,:64-65), +-20%
    let v = atmosphere::venus();
    assert!(
        (v.density(0.0) - 65.0).abs() / 65.0 < 0.2,
        "venus rho0 {}",
        v.density(0.0)
    );
    assert!((v.pressure(0.0) - 9.2e6).abs() / 9.2e6 < 0.2);
    assert_eq!(v.density(200e3), 0.0); // altlimit :18

    // Mars surface: rho0 0.02, p0 0.61e3 (MarsAtm2006.cpp:14-15,:72-73), +-20%
    let m = atmosphere::mars();
    assert!(
        (m.density(0.0) - 0.02).abs() / 0.02 < 0.2,
        "mars rho0 {}",
        m.density(0.0)
    );
    assert!((m.pressure(0.0) - 610.0).abs() / 610.0 < 0.2);
    assert_eq!(m.density(100e3), 0.0); // altlimit :18

    // Titan: base 6.131 kg/m3 / 146e3 Pa (Titan.cfg:42-43), cap 600e3 (:46)
    let t = atmosphere::titan();
    assert!((t.density(0.0) - 6.131).abs() / 6.131 < 0.2);
    assert!((t.pressure(0.0) - 146e3).abs() / 146e3 < 1e-12);
    assert_eq!(t.density(600e3), 0.0);
    // registry name lookup + vacuum body
    assert!(atmosphere::for_body("Earth").is_some());
    assert!(atmosphere::for_body("MARS").is_some());
    assert!(atmosphere::for_body("Moon").is_none());
}

// ------------------------------------------------------------------- (b) drag

#[test]
fn drag_slows_hyperbolic_flyby() {
    let cfg = VesselConfig::default(); // cd 2.2, A 10 m2 defaults
    let mut sim = VesselSim::orbital(
        cfg,
        earth(),
        BodyState::new(
            Vec3::new(EARTH_R + 150e3, 0.0, 0.0),
            Vec3::new(0.0, 8000.0, 0.0), // tangential, 150 km
        ),
    );
    sim.atm = atmosphere::for_body("Earth");
    let v1 = sim.state.vel.norm();
    let r1 = sim.state.pos.norm();
    let e1 = v1 * v1 / 2.0 - EARTH_MU / r1;
    sim.step(10.0);
    let v2 = sim.state.vel.norm();
    let r2 = sim.state.pos.norm();
    let e2 = v2 * v2 / 2.0 - EARTH_MU / r2;
    assert!(v2 < v1, "|v| must drop: {v1} -> {v2}");
    assert!(e2 < e1, "energy must drop: {e1} -> {e2}");
    // stayed in the table band: exit altitude still above the sensible
    // atmosphere, below the 200 km cap (i.e. no ground exit/air exit)
    let alt2 = r2 - EARTH_R;
    assert!(alt2 > 100e3 && alt2 < 200e3, "exit alt {alt2}");
}

// ------------------------------------------------------------- (c) launch-to-orbit

/// Headline T15 gate: liftoff from Landed, gravity-turn to orbit.
///
/// Vehicle (documented, physically required — see report): 100 t wet /
/// 8.33 t dry (mass ratio 12), Isp 500 s (hydrolox class), TWR 1.35 at
/// ignition as specified, slender-body ballistics cd 0.5 x A 10 m2
/// (ballistic coeff 20000 kg/m2; the blunt DG default cd 2.2 makes the
/// vehicle drag-limited and the mission physically unreachable). dv
/// capacity 12.19 km/s; with TWR fixed at 1.35 total burn is ~340 s, not
/// the brief's "~150 s" — impossible at TWR 1.35 with any sane Isp (would
/// cap dv at ~8.8 km/s). The brief's orbit assertions are sacred; the burn
/// time and dv are reported as measured (~2.7 km/s program losses).
///
/// Program (pitch triggers documented):
/// 1. radial (surface-normal) burn from t=0 — "hold vertical" via the
///    BurnDir::Radial snap attitude (this sim commands thrust attitude
///    through the burn dir, the T11 simplification).
/// 2. at **alt > 3 km** (the brief's 3 km trigger) start the pitch
///    program: Radial while `vr < 620 m/s` below 90 km, Prograde above —
///    a steady pitch-over realised on snap-only thrust directions. Mach>1
///    as trigger is unreachable for the drag-limited climb, and a fixed
///    Prograde handover at low altitude dives into the ground (path
///    curvature radius v^2/g at TWR 1.35).
/// 3. main burn ends at the propellant reserve (10.5 t).
/// 4. coast; apoapsis detected by sign change of d(alt)/dt;
/// 5. prograde burn at apoapsis until periapsis estimate > 170 km
///    (margin over the 150 km assertion).
#[test]
fn liftoff_to_orbit_end_to_end() {
    let twr = 1.35;
    let cfg = VesselConfig {
        mass: 100_000.0,
        fuel_mass: 91_667.0,
        thrust_n: twr * 100_000.0 * physics::vessel::G0,
        isp_s: 500.0, // hydrolox-class upper-stage Isp (see note)
        // streamlined rocket-body ballistics instead of the blunt-body DG
        // default cd 2.2: A 10 m2 (3.6 m fairing frontal) with slender-body
        // cd 0.5 -> ballistic coeff 20000 kg/m2. With the DG default this
        // vehicle is drag-limited to ~90 m/s at sea level, the vertical
        // phase stretches past 2 min and gravity losses alone eat the dv
        // budget (measured while tuning: apoapsis-burn starved, no orbit).
        cd: 0.5,
        area_m2: 10.0,
        ..Default::default()
    };
    let ve = cfg.isp_s * physics::vessel::G0;
    let m0 = cfg.mass;
    let mut sim = VesselSim::landed(cfg, earth(), 0.0, 0.0, 0.0, 0.0);
    sim.atm = atmosphere::for_body("Earth");
    sim.set_burn(0.0, 1.0e9, BurnDir::Radial);

    // ---- liftoff + first 30 s: climbing off the pad
    for _ in 0..30 {
        sim.step(1.0);
    }
    assert_eq!(sim.nav, NavMode::Orbital, "liftoff release failed");
    let r = sim.state.pos.norm();
    let r_hat = sim.state.pos * (1.0 / r);
    let alt30 = r - EARTH_R;
    let vr30 = sim.state.vel.dot(r_hat);
    assert!(alt30 > 0.0, "alt after 30 s {alt30}");
    assert!(vr30 > 0.0, "not climbing at 30 s (vr {vr30})");

    // ---- continue the flight program
    let reserve = 10_500.0; // kg kept for the circularisation burn
    let mut min_alt = f64::MAX; // after liftoff (already off pad)
    let mut prev_alt = alt30;
    let mut prev_mass = sim.mass();
    let (mut pitched, mut main_done, mut ap_burn, mut done) = (false, false, false, false);
    let mut t_end = 0.0;
    let mut dv_burn_secs = 0.0f64;
    let mut max_q = 0.0f64;
    let mut max_q_alt = 0.0;
    let mut max_q_rho = 0.0;
    for _ in 0..2000 {
        let t = sim.t;
        if sim.burn.is_some() {
            dv_burn_secs += 1.0;
        }
        // report: max dynamic pressure point
        let alt = sim.state.pos.norm() - EARTH_R;
        let rho = sim.atm.unwrap().density(alt);
        let omega = std::f64::consts::TAU / earth().rot_period;
        let vrel = (sim.state.vel
            - Vec3::new(-omega * sim.state.pos.y, omega * sim.state.pos.x, 0.0))
        .norm();
        let q = 0.5 * rho * vrel * vrel;
        if q > max_q {
            max_q = q;
            max_q_alt = alt;
            max_q_rho = rho;
        }
        // pitch program (documented): hold vertical to alt > 3 km (the
        // brief's 3 km trigger), then a radial-rate-steered pulse: Radial
        // while vr < 620 m/s below 90 km (drag-limited best climb rate;
        // sweep-tuned), pure Prograde above 90 km. Thrust attitude in this
        // sim is snap-only (T11), so the steady pitch-over is realised as
        // a per-second direction choice. A fixed prograde handover cannot
        // work at TWR 1.35: the flight path curves at radius v^2/g and
        // dives into the ground long before v approaches orbital.
        if !pitched && alt > 3000.0 {
            pitched = true;
        }
        if pitched && !main_done {
            if sim.fuel <= reserve {
                sim.burn = None;
                main_done = true;
            } else {
                let r = sim.state.pos.norm();
                let vr = sim.state.vel.dot(sim.state.pos * (1.0 / r));
                let vr_tgt = if alt < 90e3 { 620.0 } else { 0.0 };
                let dir = if vr < vr_tgt {
                    BurnDir::Radial
                } else {
                    BurnDir::Prograde
                };
                sim.set_burn(t, t + 1.0, dir);
            }
        }
        sim.step(1.0);
        let alt = sim.state.pos.norm() - EARTH_R;
        min_alt = min_alt.min(alt);
        assert!(sim.mass() <= prev_mass + 1e-12, "mass increased");
        prev_mass = sim.mass();
        if !main_done {
            assert!(alt > 0.0, "hit ground during ascent at t {t}");
        }
        if main_done && !done {
            if ap_burn {
                // keep the 1-s prograde burns until periapsis target met
                let k = state_to_kepler(sim.state.pos, sim.state.vel, EARTH_MU);
                let peri = k.a * (1.0 - k.e) - EARTH_R;
                if peri > 170e3 {
                    sim.burn = None;
                    done = true;
                    t_end = sim.t;
                } else {
                    sim.set_burn(sim.t, sim.t + 1.0, BurnDir::Prograde);
                }
            } else if alt < prev_alt {
                // apoapsis passed (d alt/dt sign change) -> start circulariser
                ap_burn = true;
                sim.set_burn(sim.t, sim.t + 1.0, BurnDir::Prograde);
            }
        }
        prev_alt = alt;
    }
    // ---- headline orbit gate
    let k = state_to_kepler(sim.state.pos, sim.state.vel, EARTH_MU);
    let peri = k.a * (1.0 - k.e) - EARTH_R;
    let apo = if k.a * (1.0 + k.e) > EARTH_R {
        k.a * (1.0 + k.e) - EARTH_R
    } else {
        0.0
    };
    // T25 cross-check on the REAL final T15 state: the orbital:: readout
    // (used by the HUD/MFD) must agree with state_to_kepler and land
    // inside this test's own gates (peri > 150 km, apo > 200 km).
    let oe = physics::orbital::kepler_elements(sim.state.pos, sim.state.vel, EARTH_MU, EARTH_R)
        .expect("T15 orbit is bound");
    assert!(
        (oe.semi_major_axis - k.a).abs() / k.a < 1e-9,
        "orbital a vs state_to_kepler"
    );
    assert!(
        (oe.eccentricity - k.e).abs() < 1e-12,
        "orbital e vs state_to_kepler"
    );
    assert!((oe.periapsis_alt - peri).abs() < 1e-6 * EARTH_R);
    assert!((oe.apoapsis_alt - apo).abs() < 1e-6 * EARTH_R);
    assert!(
        oe.periapsis_alt > 150e3 && oe.apoapsis_alt > 200e3,
        "orbital alt gates"
    );
    // measured numbers (fail-print for the report if gates move)
    println!(
        "RESULT t_end={t_end:.0}s dv={:.0} m/s burn_secs={dv_burn_secs:.0} peri={peri:.0} apo={apo:.0} min_alt={min_alt:.1} maxq={max_q:.0} Pa @ {max_q_alt:.0} m (rho {max_q_rho:.3})",
        sim.delta_v_used()
    );
    assert!(done, "circularisation never completed");
    assert!(peri > 150e3, "periapsis {peri}");
    assert!(apo > 200e3, "apoapsis {apo}");
    assert!(
        min_alt > 0.0,
        "ground contact after liftoff (min alt {min_alt})"
    );

    // ---- propellant accounting: mass monotone (checked per step),
    // Tsiolkovsky budget identity well inside +-5%
    let dv_cap = ve * (m0 / (m0 - cfg.fuel_mass)).ln();
    let dv_used = sim.delta_v_used();
    assert!(
        dv_used <= dv_cap * 1.0001,
        "dv {dv_used} over capacity {dv_cap}"
    );
    let m_end = sim.mass();
    assert!(
        (dv_used - ve * (m0 / m_end).ln()).abs() / dv_used < 0.05,
        "Tsiolkovsky budget mismatch: {dv_used} vs {}",
        ve * (m0 / m_end).ln()
    );
}
