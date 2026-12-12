// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T44 (issue #5): collider-free docking capture decision.
//!
//! Upstream DG docking capture is a *by-product of the collision system*:
//! hull slices flagged `isDockClearZone` are excluded from collision
//! response during a "docking approach" so hulls may interpenetrate
//! (`Vessel.cpp:4797-4816` `UpdateDockClearZones`,
//! `Vessel.cpp:6287/6303/6399` skip in the convex contact loop), and the
//! capture itself fires on port proximity inside `Vessel::PreCollision`'s
//! sibling (`Vessel.cpp:7164-7210`). Shallow contacts therefore depend on
//! collider penetration depth — the bug class of Orbiter #737 (upstream PR
//! 743 adds collider debug visuals for exactly this).
//!
//! This module replaces the collider-penetration dependency with a pure
//! analytic check: capture iff (1) the two ports are within
//! `capture_radius`, (2) the partner port lies inside the own port's
//! capture cone around `dock_axis`, and (3) the closing rate along the
//! port-centre line is in `(0, max_closing_vel]`. No collider is consulted,
//! so shallow/side-slip contacts get an *explicit reject reason* instead of
//! undefined penetration behaviour.
//!
//! Upstream numbers this file takes (see the table in the T44 report):
//! - `MIN_DOCK_DIST = 0.5` m — `Vessel.cpp:68` → default `capture_radius`.
//!   Upstream tests port-to-port distance (`Vessel.cpp:7190` legacy /
//!   `7202` new mode); we keep the value and add the cone.
//! - "on approach" = relative velocity must close the port gap
//!   (`Vessel.cpp:7203` `dotp(rel, vref-gref)` sign test) → `Receding`
//!   rejection when the ports do not close.
//! - `max_closing_vel` default 2.0 m/s: **no upstream constant exists** —
//!   upstream capture has no closing-speed cap (a fast capture silently
//!   becomes a hull collision via the same collider path; the only velocity
//!   bound upstream is the legacy 0.01 m/s recede tolerance,
//!   `Vessel.cpp:7185`). 2.0 m/s is our documented correction, bounded by
//!   the legacy tolerance below (approach detection) and DG's soft-dock
//!   intent (`DeltaGlider.cpp:526` HUD_DOCKING flow); override per pair.
//! - DG hardpoint geometry: nose-cone port `ref=(0,-0.49,10.076)`,
//!   `dir=(0,0,1)`, `rot=(0,1,0)` — `DeltaGlider.cpp:1023`, port struct
//!   fields `ref/dir/rot` — `Vessel.cpp:2609-2611` (`PortSpec`, the real
//!   upstream name; the issue text's "Dockard" does not exist in the ref
//!   tree).
//! - cone half-angle default 10°: upstream models angular clearance with
//!   collider clear-zones, not an angle constant (no upstream number to
//!   cite); 10° is our documented analytic stand-in for the nose-cone
//!   funnel, part of the same divergence as (1).

use obcore::{Mat3, Vec3};

/// A docking port fixed in the vessel **body frame**, mirroring upstream
/// `PortSpec` (`Vessel.cpp:2609-2616`): `offset` = `ref`, `dir` = capture
/// axis, `rot` = port roll reference. Read-only geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hardpoint {
    /// Port origin in the body frame [m] (upstream `ref`).
    pub offset: Vec3,
    /// Capture axis in the body frame, pointing OUT of the vessel
    /// (upstream `dir`; DG nose cone: `(0,0,1)`, `DeltaGlider.cpp:1023`).
    pub dir: Vec3,
    /// Port roll reference in the body frame (upstream `rot`). Carried for
    /// the debug draw; the capture decision is roll-symmetric.
    pub rot: Vec3,
}

/// Capture-gate geometry (per port pair; v0 uses ONE shared geometry).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HardpointGeom {
    /// Max port-to-port distance for capture [m]. Upstream
    /// `MIN_DOCK_DIST = 0.5` (`Vessel.cpp:68`) — same value, now the cone
    /// base radius instead of a bare sphere test.
    pub capture_radius: f64,
    /// Capture-cone half-angle around `dock_axis` [rad]. Corrected
    /// (collider clear-zone stand-in, see module docs).
    pub cone_half_angle: f64,
    /// Max closing rate along the port-centre line for capture [m/s].
    /// Corrected (no upstream bound exists, see module docs).
    pub max_closing_vel: f64,
}

impl Default for HardpointGeom {
    fn default() -> Self {
        HardpointGeom {
            capture_radius: 0.5,
            cone_half_angle: 10f64.to_radians(),
            max_closing_vel: 2.0,
        }
    }
}

impl Hardpoint {
    /// Default generic port: vessel origin, axis = body nose +Z (matches
    /// the engine/nose convention of `VesselConfig::engine_dir`,
    /// `VesselConfig` docs). v0 assumption — upstream classes place ports
    /// per class code, only DG's is vendored (see [`hardpoints_for_class`]).
    pub fn default_port() -> Hardpoint {
        Hardpoint {
            offset: Vec3::ZERO,
            dir: Vec3::Z,
            rot: Vec3::Y,
        }
    }
}

/// Port definitions per vessel class (verified against the ref tree).
pub fn hardpoints_for_class(class: &str) -> Vec<Hardpoint> {
    if class.eq_ignore_ascii_case("DeltaGlider") || class.eq_ignore_ascii_case("DeltaGliders") {
        // DG nose-cone port, `DeltaGlider.cpp:1023` `SetDockParams`:
        // ref (0,-0.49,10.076), dir (0,0,1), rot (0,1,0).
        vec![Hardpoint {
            offset: Vec3::new(0.0, -0.49, 10.076),
            dir: Vec3::Z,
            rot: Vec3::Y,
        }]
    } else {
        vec![Hardpoint::default_port()]
    }
}

/// A [`Hardpoint`] evaluated into the inertial (primary-centred) frame.
#[derive(Clone, Copy, Debug)]
pub struct WorldHardpoint {
    /// Port origin, world [m].
    pub pos: Vec3,
    /// Capture axis, world (unit).
    pub dir: Vec3,
    /// Port roll reference, world (unit).
    pub rot: Vec3,
}

impl WorldHardpoint {
    /// `rot_body` = body→world rotation (`Quat::to_mat3()`); `pos` = body
    /// origin world position.
    pub fn from_body(rot_body: Mat3, pos: Vec3, hp: &Hardpoint) -> WorldHardpoint {
        WorldHardpoint {
            pos: pos + rot_body * hp.offset,
            dir: (rot_body * hp.dir).normalized(),
            rot: (rot_body * hp.rot).normalized(),
        }
    }
}

/// Why a capture did not happen (HUD one-shot + tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    /// Ports farther apart than `capture_radius` (upstream: same gate,
    /// `Vessel.cpp:7190/7202` `d < MIN_DOCK_DIST`).
    OutOfRange,
    /// Partner port outside the own capture cone — the side-slip case the
    /// upstream collider path misbehaves on (Orbiter #737); here it is an
    /// explicit, testable rejection.
    Misaligned,
    /// Ports are not closing along the centre line (upstream "on approach"
    /// tolerance, `Vessel.cpp:7203`; a *tangential* contact inside the
    /// cone lands here: upstream sets `pending` and captures only once the
    /// gap closes — we never capture on dwell, see [`capture_check`]).
    Receding,
    /// Closing rate above `max_closing_vel` — replaces upstream's silent
    /// fall-through into hull collision response (collider bug class).
    HighClosingVel,
}

/// Result of the analytic capture gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockDecision {
    /// All gates passed — caller may join the pair (app: existing
    /// `VesselSim::dock_to` path, no second rigidity mechanism).
    Capture,
    /// Gate failed, with the first failed gate's reason (order: range,
    /// cone, closing direction, speed — cheap to expensive).
    Reject(RejectReason),
}

/// Pure, deterministic capture decision for one port pair.
///
/// - `own` / `partner`: the two ports in the SAME inertial frame
///   ([`WorldHardpoint::from_body`]).
/// - `rel_vel`: `v_own - v_partner` (upstream `s0->vel - v->GVel()`,
///   `Vessel.cpp:7203`).
/// - `geom`: capture gate (shared, v0).
///
/// Tangential side-slip (closing rate exactly 0) returns
/// `Reject(Receding)`: upstream latches `dock[j]->pending` on
/// `dot(rel, gap) >= 0` and calls `Dock()` only on a later frame once the
/// gap closes (`Vessel.cpp:7203-7208`); with zero closing rate nothing
/// docks — we return the explicit reason instead of a hidden latch.
pub fn capture_check(
    own: &WorldHardpoint,
    partner: &WorldHardpoint,
    rel_vel: Vec3,
    geom: &HardpointGeom,
) -> DockDecision {
    let gap = partner.pos - own.pos;
    let dist = gap.length();
    if dist > geom.capture_radius {
        return DockDecision::Reject(RejectReason::OutOfRange);
    }
    // Centre-line direction own→partner port. Coincident ports (dist ~ 0,
    // the actually-aligned terminal case) take the partner axis as the
    // reference direction (an aligned partner axis points back at us).
    let line = if dist > 1e-9 {
        gap * (1.0 / dist)
    } else {
        partner.dir
    };
    // Side-slip / off-axis: angle between the own capture axis and the
    // centre line. cos comparison avoids an acos.
    if own.dir.dot(line) < geom.cone_half_angle.cos() {
        return DockDecision::Reject(RejectReason::Misaligned);
    }
    // Closing rate: positive when the ports close the gap — upstream's
    // "on approach" sign test, `dotp(s0->vel - v->GVel(), vref-gref)`
    // (`Vessel.cpp:7203`). Upstream *latches* `pending` on the approach
    // sign and calls `Dock()` only once the sign flips on a later frame
    // (`Vessel.cpp:7203-7208`); we capture directly while closing
    // (documented v0 divergence — the latch adds a frame of nondeterminism
    // and is part of the #737 misbehaviour surface).
    let closing = rel_vel.dot(line);
    if closing <= 0.0 {
        return DockDecision::Reject(RejectReason::Receding);
    }
    if closing > geom.max_closing_vel {
        return DockDecision::Reject(RejectReason::HighClosingVel);
    }
    DockDecision::Capture
}

/// Port-frame basis (columns = port X/Y/Z expressed in the given frame):
/// Z = capture axis, X = roll reference orthogonalised, Y = Z×X. Same
/// construction upstream applies to `PortSpec dir/rot` when it orients a
/// mated pair (`Vessel::Dock` mode 3 port snap, `Vessel.cpp:2806-2812`).
pub fn port_basis(dir: Vec3, rot: Vec3) -> Mat3 {
    let z = dir.normalized();
    let mut x = rot.normalized() - z * rot.normalized().dot(z);
    if x.length_sqr() < 1e-12 {
        // roll ref parallel to axis: take any perpendicular (smallest
        // component, same rule as look_rot)
        let (ax, ay, az) = (z.x.abs(), z.y.abs(), z.z.abs());
        let base = if ax <= ay && ax <= az {
            Vec3::X
        } else if ay <= az {
            Vec3::Y
        } else {
            Vec3::Z
        };
        x = z.cross(base);
    }
    let x = x.normalized();
    let y = z.cross(x);
    // Mat3::new takes ROWS; columns are x, y, z.
    Mat3::new([x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z])
}
