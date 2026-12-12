// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T44 (issue #5): collider-free docking capture gate — pure, headless.
//! Upstream capture rides the collider/clear-zone path (Orbiter #737 bug
//! class; upstream PR 743 adds collider debug visuals); ours is the
//! analytic cone+range+closing check in `physics::dockcap`.

use obcore::{BodyState, Quat, Vec3};
use physics::dockcap::{
    capture_check, hardpoints_for_class, DockDecision, HardpointGeom, RejectReason, WorldHardpoint,
};
use physics::vessel::UNDOCK_LOCKOUT_S;
use physics::{Primary, VesselSim};

const MU_EARTH: f64 = 3.986004418e14;

fn earth() -> Primary {
    Primary {
        mu: MU_EARTH,
        radius: 6.371e6,
        rot_period: 86164.1,
    }
}

/// Own port at the origin with capture axis +Z; `partner` placed at
/// `pdir * 0.3` (inside the 0.5 m capture radius, `MIN_DOCK_DIST`,
/// Vessel.cpp:68) facing back along -Z.
fn pair(at: Vec3, rel_vel: Vec3) -> DockDecision {
    let own = WorldHardpoint {
        pos: Vec3::ZERO,
        dir: Vec3::Z,
        rot: Vec3::Y,
    };
    let partner = WorldHardpoint {
        pos: at,
        dir: -Vec3::Z,
        rot: Vec3::Y,
    };
    capture_check(&own, &partner, rel_vel, &HardpointGeom::default())
}

/// Straight-on 1 m/s closing inside the cone -> Capture (own vessel moves
/// toward the partner port along the shared axis).
#[test]
fn capture_straight_on_1_m_s() {
    assert_eq!(
        pair(Vec3::Z * 0.3, Vec3::Z * 1.0),
        DockDecision::Capture,
        "1 m/s closing on-axis inside the 0.5 m range captures"
    );
}

/// 12 m/s closing -> Reject(HighClosingVel). Upstream has NO capture speed
/// cap (fast contact falls through to hull collision — the bug class);
/// our corrected bound is 2.0 m/s (dockcap module docs), so 12 m/s is far
/// above it.
#[test]
fn reject_high_closing_velocity() {
    assert_eq!(
        pair(Vec3::Z * 0.3, Vec3::Z * 12.0),
        DockDecision::Reject(RejectReason::HighClosingVel),
        "12 m/s closing exceeds the 2.0 m/s soft-capture bound"
    );
}

/// 25 deg off-axis (cone half-angle 10 deg) -> Reject(Misaligned).
#[test]
fn reject_25_deg_off_axis() {
    let t = 25f64.to_radians();
    let at = Vec3::new(t.sin(), 0.0, t.cos()) * 0.3;
    assert_eq!(
        pair(at, Vec3::Z * 1.0),
        DockDecision::Reject(RejectReason::Misaligned),
        "25 deg outside the 10 deg capture cone is an explicit rejection"
    );
}

/// Tangential side-slip inside range + cone: closing rate exactly 0 ->
/// no capture. Upstream behaviour: `dot(rel, gap) >= 0` only latches
/// `dock[j]->pending` (`Vessel.cpp:7203-7204`) and Dock() fires once the
/// gap actually closes; a pure side-slip never docks. Ours returns the
/// explicit reason.
#[test]
fn tangential_side_slip_never_captures() {
    assert_eq!(
        pair(Vec3::Z * 0.3, Vec3::X * 1.0),
        DockDecision::Reject(RejectReason::Receding),
        "zero closing rate inside the cone docks nothing (upstream pending-only)"
    );
    // and receding is rejected from any in-cone position
    assert_eq!(
        pair(Vec3::Z * 0.3, Vec3::Z * -1.0),
        DockDecision::Reject(RejectReason::Receding)
    );
}

/// Out of range -> OutOfRange (upstream `d < MIN_DOCK_DIST` gate,
/// Vessel.cpp:7190/7202).
#[test]
fn reject_out_of_range() {
    assert_eq!(
        pair(Vec3::Z * 0.6, Vec3::Z * -0.5),
        DockDecision::Reject(RejectReason::OutOfRange)
    );
}

/// Pure function = deterministic: same inputs, same decision, twice.
#[test]
fn pure_and_deterministic() {
    for _ in 0..2 {
        assert_eq!(pair(Vec3::Z * 0.3, Vec3::Z * 1.0), DockDecision::Capture);
    }
}

/// DG port geometry comes from upstream (DeltaGlider.cpp:1023).
#[test]
fn dg_hardpoint_from_upstream() {
    let hp = hardpoints_for_class("DeltaGlider");
    assert_eq!(hp.len(), 1);
    assert_eq!(hp[0].offset, Vec3::new(0.0, -0.49, 10.076));
    assert_eq!(hp[0].dir, Vec3::Z);
    assert!(!hardpoints_for_class("ShuttleA").is_empty());
}

/// Integration contract: the scan snaps the capturing vessel onto the
/// partner port (ports coincident, axes anti-parallel), enters the
/// existing dock_to link, and the link holds after a step.
fn sim(pos: Vec3, vel: Vec3, att: Quat) -> VesselSim {
    VesselSim::orbital(
        physics::VesselConfig::default(),
        earth(),
        BodyState::with_attitude(pos, vel, att),
    )
}

/// 180 deg about X: the child's +Z port axis then points -Z, i.e. at the
/// parent docked ahead on the parent's own port axis.
fn flipped() -> Quat {
    Quat::from_axis_angle(Vec3::X, std::f64::consts::PI)
}

#[test]
fn scan_capture_snaps_and_docks_via_dock_to() {
    use physics::vessel::scan_dock_capture;
    use physics::DockEvent;
    let orbit = Vec3::new(0.0, 7500.0, 0.0);
    let parent = sim(Vec3::new(7.0e6, 0.0, 0.0), orbit, Quat::default());
    // child 0.3 m AHEAD along the parent's +Z port axis, nose port facing
    // back at the parent, closing at 1 m/s
    let child = sim(parent.state.pos + Vec3::Z * 0.3, orbit - Vec3::Z, flipped());
    let mut sims = vec![("P".to_string(), parent), ("C".to_string(), child)];
    let ev = scan_dock_capture(&mut sims, 1);
    assert_eq!(
        ev,
        Some(DockEvent::Captured {
            child: "C".into(),
            parent: "P".into()
        })
    );
    assert!(sims[1].1.is_docked(), "capture uses the dock_to link");
    // port coincidence: child origin sits at the parent origin (ports at
    // both origins, default class) => d_off ~ 0
    assert!(
        sims[1].1.dock.as_ref().unwrap().d_off.norm() < 1e-9,
        "snapped mated offset is the port geometry, got {:?}",
        sims[1].1.dock.as_ref().unwrap().d_off
    );
    // rigidity holds through the documented coupling loop
    for _ in 0..3 {
        sims[0].1.step(1.0);
        let (p, c) = sims.split_at_mut(1);
        c[0].1.apply_dock(&p[0].1);
        let off = sims[1].1.state.pos - sims[0].1.state.pos;
        assert!(off.norm() < 1e-9, "mated pair stays coincident: {off:?}");
    }
}

/// Undock arms the upstream 1 s recapture lockout
/// (`td.SimT1 > undock_t+1.0`, Vessel.cpp:7164): the same in-pose pair
/// cannot re-capture inside the window, and can after it.
#[test]
fn undock_lockout_blocks_recapture() {
    use physics::vessel::scan_dock_capture;
    use physics::DockEvent;
    let orbit = Vec3::new(0.0, 7500.0, 0.0);
    let parent = sim(Vec3::new(7.0e6, 0.0, 0.0), orbit, Quat::default());
    let mut child = sim(parent.state.pos + Vec3::Z * 0.3, orbit - Vec3::Z, flipped());
    child.dock_to(&parent, "P", "0", "0");
    child.undock();
    assert_eq!(child.undock_t, 0.0);
    let mut sims = vec![("P".to_string(), parent), ("C".to_string(), child)];
    // t = 0.5 < undock_t + 1: locked out even though the gate would pass
    sims[1].1.t = 0.5;
    assert_eq!(scan_dock_capture(&mut sims, 1), None);
    // past the window with a closing approach: recaptures
    sims[1].1.t = UNDOCK_LOCKOUT_S + 0.1;
    sims[1].1.state.vel = orbit - Vec3::Z; // 1 m/s closing (post-undock drift)
    let ev = scan_dock_capture(&mut sims, 1);
    assert!(matches!(ev, Some(DockEvent::Captured { .. })));
}
