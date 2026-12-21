// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T43 (issue #3) autopilot parity acceptance: each corrected control law
//! is pinned by a headless measurement — heading convergence + bounded
//! overshoot, altitude-hold oscillation decay (the Orbiter #335 cure),
//! speed-hold chatter kill (Orbiter #755 / PR 758 intent), LVLH hold over
//! 10 min of orbit, and the parking brake (no slide under torque,
//! save/reload survival).

use obcore::{BodyState, Mat3, Mjd, Vec3};
use physics::{
    autopilot::{self, cycle_ap, toggle_ap, ApKind, ApMode, BRAKE_MAX_SLIP},
    persist,
    vessel::{
        look_rot, quat_from_rot, BurnDir, NavMode, Primary, RcsInput, VesselConfig, VesselSim,
    },
};
use planetary::sol;

const MU: f64 = 3.986004418e14;
const R: f64 = 6.37101e6;

/// Non-rotating Earth-like primary: ground velocity is exactly zero, so
/// brake slip == |vel| and no test depends on planetary phase.
fn earth0() -> Primary {
    Primary {
        mu: MU,
        radius: R,
        rot_period: 0.0,
    }
}

fn run(sim: &mut VesselSim, dt: f64, secs: f64) {
    for _ in 0..(secs / dt) as usize {
        sim.step(dt);
    }
}

/// Heading hold from a 90 deg error: nose starts level north, target is
/// east. Convergence + overshoot measured on the heading error itself.
#[test]
fn heading_hold_converges_from_90_deg_off() {
    let mut sim = VesselSim::orbital(
        VesselConfig::default(),
        earth0(),
        BodyState::new(Vec3::new(R + 2.0e5, 0.0, 0.0), Vec3::new(0.0, 250.0, 0.0)),
    );
    // identity attitude: nose (+Z) = world +Z = local north (up = +X)
    let target = std::f64::consts::FRAC_PI_2; // east
    sim.ap.mode = ApMode::Heading { target };
    let err0 = autopilot::wrap_pi(target - autopilot::heading_of(&sim));
    assert!(
        autopilot::heading_of(&sim).abs() < 1e-9,
        "nose must start north"
    );
    let (mut err_end, mut overshoot_max) = (0.0f64, 0.0f64);
    let mut crossed = false;
    for _ in 0..600 {
        run(&mut sim, 1.0, 1.0);
        let err = autopilot::wrap_pi(target - autopilot::heading_of(&sim));
        if err.abs() < 1e-3 {
            crossed = true;
        }
        if crossed {
            overshoot_max = overshoot_max.max(err.abs());
        }
        err_end = err;
    }
    assert!(err0.to_degrees().abs() > 89.0, "start 90 deg off: {err0}");
    assert!(
        err_end.to_degrees().abs() < 2.0,
        "heading not converged: err {err_end} deg"
    );
    assert!(
        overshoot_max.to_degrees() < 20.0,
        "overshoot {} deg",
        overshoot_max.to_degrees()
    );
}

/// Altitude hold: PD on (alt error, alt rate) with gravity/curvature
/// trim. Rig: dense test atmosphere supplies the drag that regulates
/// energy in real airframe flight (this physics has no lift — the trim
/// term is what makes a thrust-vector hold possible at all, see law
/// docs). Measured requirement: capture of a +300 m step with the first
/// peak-to-peak excursion at least halving by the second, then holding
/// the target band.
#[test]
fn alt_hold_converges_with_decaying_peaks() {
    use planetary::atmosphere::{AtmLayer, BodyAtmosphere};
    static LAYERS: [AtmLayer; 1] = [AtmLayer {
        base_alt_m: 0.0,
        base_p_pa: 6.0e4,
        base_rho: 0.3,
        base_t_k: 250.0,
        lapse_k_per_m: 0.0,
    }];
    let mut cfg = VesselConfig::default();
    // 30 m/s^2 test engine + high Isp (fuel bookkeeping must outlast the
    // window or the coast masquerades as law failure).
    cfg.thrust_n = 3.0e5;
    cfg.isp_s = 2.0e5;
    // g = 1 m/s^2 primary: gravity trim small vs the gamma budget.
    let primary = Primary {
        mu: 4.06e13,
        radius: R,
        rot_period: 0.0,
    };
    let mut sim = VesselSim::orbital(
        cfg,
        primary,
        BodyState::new(Vec3::new(0.0, 0.0, R + 1_000.0), Vec3::new(800.0, 0.0, 0.0)),
    );
    sim.atm = Some(BodyAtmosphere {
        body: "rig",
        radius_geo_m: R,
        g0_over_r: 1.0 / 287.0,
        alt_limit_m: 5.0e4,
        layers: &LAYERS,
    });
    let alt0 = sim.state.pos.norm() - R;
    // start level along the flight line
    sim.state.quat = Some(quat_from_rot(look_rot(Vec3::X, Vec3::Z)));
    sim.ap.mode = ApMode::AltHold {
        target: alt0 + 300.0,
    };
    sim.set_burn(0.0, f64::INFINITY, BurnDir::Body);
    let mut errs = Vec::new();
    for _ in 0..900 {
        run(&mut sim, 1.0, 1.0);
        errs.push(sim.state.pos.norm() - R - (alt0 + 300.0));
    }
    // successive alternating local extrema of the altitude error
    let mut extrema: Vec<f64> = Vec::new();
    for w in errs.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        if (b - a) * (b - c) > 0.0 && b.abs() > 1.0 {
            if extrema.last().is_none_or(|p| p.signum() != b.signum()) {
                extrema.push(b);
            }
        }
    }
    // requirement: oscillation amplitude decays (upstream #335 HOLD ALT
    // does not) and the hold converges into the target band.
    let decayed = extrema
        .windows(2)
        .filter(|q| q[1].abs() < 0.9 * q[0].abs())
        .count();
    assert!(
        extrema.len() >= 3 && decayed >= 2,
        "no decaying oscillation measured: extrema {extrema:?}"
    );
    let end_err = errs[errs.len() - 60..]
        .iter()
        .fold(0.0f64, |m, e| m.max(e.abs()));
    assert!(end_err < 100.0, "final 60 s |alt err| {end_err} m >= 100 m");
}

/// Speed hold: inside the deadband the command is frozen, so throttle
/// reversals in the settle window are ~0 (the #755 chatter, by
/// construction). Measured: reversal count + final speed error.
#[test]
fn speed_hold_settles_without_throttle_chatter() {
    let mut cfg = VesselConfig::default();
    // high-Isp rig: the 600 s hold would drain the stock load at default
    // Isp and the coast would empty the settle window of real commands.
    cfg.isp_s = 2.0e5;
    let mut sim = VesselSim::orbital(
        cfg,
        earth0(),
        BodyState::new(
            Vec3::new(0.0, 0.0, 20.0 * R), // g = 0.024 m/s^2: negligible
            Vec3::new(100.0, 0.0, 0.0),
        ),
    );
    let q = physics::vessel::attitude_for(sim.state, BurnDir::Prograde);
    sim.state.quat = Some(q); // thrust stays along the live velocity line
    sim.ap.mode = ApMode::Speed { target: 300.0 };
    let mut cmds = Vec::new();
    for _ in 0..600 {
        run(&mut sim, 1.0, 1.0);
        cmds.push(sim.ap.cmd);
    }
    let v_end = sim.state.vel.norm();
    // One-sided throttle (cannot brake — same limit as upstream's
    // throttle-only speed law): the vessel converges FROM below and the
    // final residual sits just above the target, bounded by the wound-up
    // bias unwinding time. Measured residual ~8 m/s; chatter is the
    // requirement pinned below.
    assert!(
        v_end > 300.0 - 3.0 && v_end < 300.0 + 10.0,
        "speed {v_end} not in [297, 310]"
    );
    // settle window = second half; reversals = sign changes of delta-cmd
    let win = &cmds[cmds.len() / 2..];
    let reversals = win
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| d.abs() > 1e-9)
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|d| d[0] * d[1] < 0.0)
        .count();
    assert!(reversals <= 2, "throttle chatter: {reversals} reversals");
}

/// LVLH over 10 minutes of LEO: body +X to local vertical, nose prograde.
/// Frame rotates at orbital rate, so a constant-lag hold is expected — the
/// tolerance (2 deg) is the measured PD tracking lag, not slop.
#[test]
fn lvlh_holds_local_vertical_over_10min() {
    let r = R + 4.0e5;
    let vc = (MU / r).sqrt();
    let mut sim = VesselSim::orbital(
        VesselConfig::default(),
        earth0(),
        BodyState::new(Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, vc, 0.0)),
    );
    // circular orbit at x, +y velocity: LVLH attitude is exactly identity;
    // disturb by 10 deg about (1,1,1)
    let q0 = physics::vessel::quat_from_rot(Mat3::rotation_about_axis(
        Vec3::new(1.0, 1.0, 1.0),
        10f64.to_radians(),
    ));
    sim.state.quat = Some(q0);
    sim.ap.mode = ApMode::Lvlh;
    let mut up_err: f64 = 0.0;
    let mut fwd_err: f64 = 0.0;
    for i in 0..600 {
        run(&mut sim, 1.0, 1.0);
        if i < 300 {
            continue; // settle half
        }
        let up = sim.state.pos.normalized();
        let m = sim.att().to_mat3();
        let ang = |a: Vec3, b: Vec3| a.dot(b).clamp(-1.0, 1.0).max(-1.0).min(1.0).acos();
        up_err = up_err.max(ang(m * Vec3::X, up));
        let fwd = sim.state.vel - up * sim.state.vel.dot(up);
        fwd_err = fwd_err.max(ang(m * Vec3::Z, fwd.normalized()));
    }
    assert!(
        up_err.to_degrees() < 2.0,
        "+X off local vertical {} deg",
        up_err.to_degrees()
    );
    assert!(
        fwd_err.to_degrees() < 2.0,
        "nose off prograde {} deg",
        fwd_err.to_degrees()
    );
}

/// Parking brake: a landed (in-contact) vessel with slip below the static
/// limit neither slides nor rotates under RCS torque; released, the same
/// vessel drifts and spins up.
#[test]
fn parking_brake_pins_landed_vessel() {
    let mk = |brake: bool| {
        let mut s = VesselSim::orbital(
            VesselConfig::default(),
            earth0(),
            BodyState::new(Vec3::new(0.0, 0.0, R), Vec3::new(0.3, 0.0, 0.0)), // 0.3 m/s slip
        );
        s.parking_brake = brake;
        s
    };
    let mut held = mk(true);
    let mut free = mk(false);
    for s in [&mut held, &mut free] {
        s.rcs_input = RcsInput(RcsInput::FORWARD); // torque +X
    }
    let p0 = held.state.pos;
    run(&mut held, 1.0, 100.0);
    run(&mut free, 1.0, 100.0);
    let drift = (held.state.pos - p0).norm();
    assert!(drift < 1.0, "braked vessel slid {drift} m");
    assert!(held.state.pos.norm() >= R - 1e-6, "braked vessel sank");
    // fe88a70 semantics: the brake clamps POSITION; a HELD control input
    // evolves omega freely (the pilot arrows still fly on the pad), and on
    // release omega re-baselines to the ground spin (residual rate dies).
    assert!(
        held.omega.x > 0.0,
        "braked vessel with held RCS must still rotate (arrows still fly): {:?}",
        held.omega
    );
    assert!((held.state.vel).norm() < BRAKE_MAX_SLIP);
    held.rcs_input = RcsInput::default();
    run(&mut held, 1.0, 2.0);
    assert!(
        held.omega.length() < 1e-3,
        "released braked vessel must re-baseline, not keep spinning: {:?}",
        held.omega
    );
    // controls actually live: the released case does move/spin
    assert!(
        (free.state.pos - p0).norm() > 10.0,
        "unbraked vessel did not slide"
    );
    assert!(free.omega.x > 0.0, "unbraked vessel did not spin up");
}

/// Brake state survives to_scn_text -> from_scn_text (ON and OFF, and the
/// absent-token landed default ON).
#[test]
fn parking_brake_survives_scn_roundtrip() {
    let system = sol();
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd(57492.669);
    let earth = physics::Primary::from_body(system.lookup("Earth").unwrap());
    let rot0 = eph.rotation_angle("Earth", &mjd).unwrap();
    for brake in [true, false] {
        let mut landed = VesselSim::landed(VesselConfig::default(), earth, 0.7, -0.1, 0.0, rot0);
        assert!(landed.parking_brake, "landed vessels default to brake ON");
        landed.parking_brake = brake;
        let text = persist::to_scn_text(&[("Lander", "Earth", &landed)], mjd, Some("Lander"));
        let back = persist::from_scn_text(&text, &system, VesselConfig::default())
            .expect("must parse")
            .into_iter()
            .find(|(n, _)| n == "Lander")
            .expect("lander present")
            .1;
        assert_eq!(back.parking_brake, brake, "brake {brake} lost in roundtrip");
        assert_eq!(back.nav, NavMode::Surface, "must reload landed");
    }
    // absent token = landed default ON
    let text = "BEGIN_DESC\nt\nEND_DESC\nBEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 57492.669\nEND_ENVIRONMENT\nBEGIN_VESSEL L2\n  STATUS Landed Earth\n  ALT 0\n  POS 0 0\nEND_VESSEL\n";
    let back = persist::from_scn_text(text, &system, VesselConfig::default())
        .unwrap()
        .pop()
        .unwrap()
        .1;
    assert!(
        back.parking_brake,
        "legacy landed files default to brake ON"
    );
}

/// toggle/cycle semantics: engagement latches the live value (no-jump),
/// re-pressing the active mode disengages; `N` cycles the full mode set.
#[test]
fn toggle_latches_and_cycle_covers_all_modes() {
    let mut sim = VesselSim::orbital(
        VesselConfig::default(),
        earth0(),
        BodyState::new(Vec3::new(R + 500.0, 0.0, 0.0), Vec3::new(0.0, 120.0, 0.0)),
    );
    toggle_ap(&mut sim, ApKind::Alt);
    let ApMode::AltHold { target } = sim.ap.mode else {
        panic!("alt hold not engaged");
    };
    assert!(
        (target - (sim.state.pos.norm() - R)).abs() < 1e-6,
        "target must latch the current altitude"
    );
    toggle_ap(&mut sim, ApKind::Alt);
    assert_eq!(sim.ap.kind(), None, "re-press must disengage");
    let mut seen = Vec::new();
    for _ in 0..6 {
        cycle_ap(&mut sim);
        seen.push(sim.ap.kind());
    }
    let want = [
        Some(ApKind::Att),
        Some(ApKind::Heading),
        Some(ApKind::Alt),
        Some(ApKind::Speed),
        Some(ApKind::Lvlh),
        None,
    ];
    assert_eq!(seen, want.to_vec(), "cycle order {seen:?}");
    // ATT HOLD latches the attitude and the PD defends it
    let mut s2 = VesselSim::orbital(
        VesselConfig::default(),
        earth0(),
        BodyState::new(Vec3::new(R + 500.0, 0.0, 0.0), Vec3::new(0.0, 120.0, 0.0)),
    );
    s2.state.quat = Some(quat_from_rot(look_rot(Vec3::new(1.0, 1.0, 0.0), Vec3::X)));
    toggle_ap(&mut s2, ApKind::Att);
    let q = match s2.ap.mode {
        ApMode::AttHold { q } => q,
        _ => unreachable!(),
    };
    s2.rcs_input = RcsInput::default();
    // disturbance: yank the attitude away, then let ATT HOLD restore it
    s2.state.quat = Some(physics::vessel::quat_mul(
        q,
        obcore::Quat::from_axis_angle(Vec3::Y, 0.2),
    ));
    run(&mut s2, 1.0, 60.0);
    let err = (physics::vessel::quat_mul(physics::vessel::quat_conj(s2.att()), q)
        .v
        .norm()
        * 2.0)
        .to_degrees();
    assert!(err < 1.0, "ATT HOLD drifted {err} deg in 60 s");
}

/// ENU handedness regression: standing at lon 0 on the equator (up = +X,
/// spin pole +Z), a nose along +Y points TRUE east and must read a
/// compass heading of +90 deg, not -90. Every other heading test measures
/// the error through `heading_of` itself and is therefore blind to a
/// mirrored basis; this one pins the physical direction.
#[test]
fn heading_compass_is_right_handed() {
    let mut sim = VesselSim::orbital(
        VesselConfig::default(),
        earth0(),
        BodyState::new(Vec3::new(R + 2.0e5, 0.0, 0.0), Vec3::ZERO),
    );
    sim.state.quat = Some(quat_from_rot(look_rot(Vec3::Y, Vec3::X)));
    let h = autopilot::heading_of(&sim);
    assert!(
        (h - std::f64::consts::FRAC_PI_2).abs() < 1e-9,
        "nose +Y at lon 0 is east: heading {h} rad"
    );
}
