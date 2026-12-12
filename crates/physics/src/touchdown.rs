// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T61 (issue #15): touchdown-point ground contact — per-hardpoint
//! normal spring/damper replacing the single-point radial clamp for
//! vessels that DECLARE gear.
//!
//! Upstream truth (verified in the 2024 open-source tree; the issue's
//! "prototype PR 470" framing is wrong — the per-point penetration
//! spring/damper model SHIPPED):
//! - Per-point contact vertices `{pos, stiffness, damping, mu, mu_lng}`:
//!   `TOUCHDOWNVTX` copies into `touchdown_vtx`,
//!   `Vessel::SetTouchdownPoints`, `Vessel.cpp:1169-1186`; defaults
//!   `stiffness = 1e6`, `damping = 1e5`, `Vessel.cpp:400-411`.
//! - Penetration depth per point: `tdy[i] = rad - elev - Size()`
//!   (`Vessel.cpp:4412-4420`) — radial distance of the transformed point
//!   minus terrain elevation minus body radius.
//! - Force law (`Vessel::AddSurfaceForces`, `Vessel.cpp:4344`):
//!   normal spring `fn = -tdy * stiffness` (`:4539`) plus normal damper
//!   `fn -= gv_n * damping` (`:4564`), `gv_n` = ground-relative velocity
//!   of the contact point projected on the horizon normal; forces
//!   accumulate to net F and torque `M += crossp(F_i, pos_i)` (`:4522`).
//!   Evaluated at the PRE-STEP vessel state (`:4369-4377`, "based on
//!   pre-step vessel position") — we match that: evaluating the damper on
//!   a post-RK4 velocity that still carries the step's gravity increment
//!   biases the static deflection by `damping*g*dt/stiffness` per point.
//! - Static deflection reference: upstream's own equilibrium solve
//!   `compression = dycg + sinth*x + sinph*z` (`:1222-1235`) and the
//!   landed tilt re-solve at `:3516-3526`.
//!
//! Our v0 scope (deliberately smaller than upstream, see also the
//! `TOUCHDOWN` scn record docs in the `scn` crate):
//! - Spherical ground only: no terrain elevation (`elev = 0` in
//!   `tdy[i] = rad - elev - R`), matching the T11 clamp's sphere.
//! - Normal spring + damper only. Upstream's tangential `mu*maxpress`
//!   friction (`:4540-4557`), wheel-brake friction blend, the per-point
//!   `maxpress` crush cap (0.1 m travel), the total-force velocity-
//!   reversal limiter (`:4593+`) and gear crush/collapse are NOT modelled
//!   — the issue asks for the penetration model that "enables" those
//!   later; enum-free, no dead variants.
//! - Unilateral normal force `fn >= 0` (a gear can push, not pull).
//!   Upstream has no per-point clamp; documented deviation — with the
//!   velocity-reversal limiter absent upstream's own clamp behaviour at
//!   low speed relies on it, ours needs none for rest.
//! - Vessels WITHOUT declared points keep the T11 clamp path untouched
//!   (zero regression; the caller only reaches this module when the
//!   hardpoint list is non-empty).

use obcore::{Mat3, Vec3};

/// One declared touchdown point (gear foot) in the **vessel frame**, with
/// normal spring stiffness [N/m] and damping [N·s/m]. Field semantics are
/// upstream `TOUCHDOWNVTX` (`Vessel.cpp:1183-1184`); stock magnitudes
/// `stiffness = 1e6`, `damping = 1e5` from `Vessel.cpp:405-406` — for a
/// 10 t vessel on four points that is per-point damping ratio ≈ 1
/// (critically damped), which is why upstream's defaults settle without
/// bounce growth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TDPoint {
    /// Contact point, vessel frame [m].
    pub pos: Vec3,
    /// Normal spring stiffness [N/m].
    pub stiffness: f64,
    /// Normal damping [N·s/m].
    pub damping: f64,
}

/// Penetration depth of a world-frame point into a spherical body:
/// `R - |p|`, positive inside (upstream `tdy[i]`, `Vessel.cpp:4420` with
/// terrain `elev` taken as 0 — v0 sphere, documented).
pub fn penetration(point_world: Vec3, body_radius: f64) -> f64 {
    body_radius - point_world.norm()
}

/// Net gear contact force (inertial) and torque (inertial, about the
/// vessel origin) for one vessel state.
#[derive(Clone, Copy, Debug, Default)]
pub struct GearContact {
    /// Summed normal forces, inertial frame [N].
    pub force: Vec3,
    /// Summed `lever x F`, inertial frame [N·m].
    pub torque: Vec3,
}

/// Per-point normal spring-damper summed to net force + torque.
///
/// - `att`: body→world rotation; `omega`: body-frame angular rate
///   [`rad/s`] (T14 convention).
/// - `planet_omega`: primary rotation rate [`rad/s`] about world `+Z` —
///   the damper sees ground-relative velocity at the COROTATING contact
///   point (same corotation convention as `VesselSim::airvel`, matching
///   upstream `surfp.groundvel_ship` in the `gv` construction,
///   `Vessel.cpp:4535`).
///
/// Force per penetrating point, upstream order:
/// `fn = depth*k` (`:4539`), `fn -= vn*d` (`:4564`), unilateral clamp
/// `fn = max(fn, 0)` (our documented deviation), applied along the local
/// radial normal `r̂ = p/|p|` at the point.
pub fn gear_forces(
    points: &[TDPoint],
    att: Mat3,
    pos: Vec3,
    vel: Vec3,
    omega: Vec3,
    body_radius: f64,
    planet_omega: f64,
) -> GearContact {
    let mut out = GearContact::default();
    if points.is_empty() {
        return out;
    }
    let omega_world = att * omega;
    for p in points {
        let lever = att * p.pos;
        let pw = pos + lever;
        let r = pw.norm();
        if r == 0.0 {
            continue;
        }
        let depth = penetration(pw, body_radius);
        if depth <= 0.0 {
            continue;
        }
        let n = pw * (1.0 / r);
        // ground velocity of the contact point (corotation about +Z)
        let v_ground = Vec3::new(-planet_omega * pw.y, planet_omega * pw.x, 0.0);
        let v_pt = vel + omega_world.cross(lever);
        let vn = (v_pt - v_ground).dot(n);
        let fn_norm = (depth * p.stiffness - vn * p.damping).max(0.0);
        let f = n * fn_norm;
        out.force = out.force + f;
        out.torque = out.torque + lever.cross(f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f64, y: f64, z: f64, k: f64, d: f64) -> TDPoint {
        TDPoint {
            pos: Vec3::new(x, y, z),
            stiffness: k,
            damping: d,
        }
    }

    const R: f64 = 6.371e6;

    #[test]
    fn penetration_depth_math() {
        // point on the surface: depth 0; 2 m below: depth 2; above: negative
        assert!((penetration(Vec3::new(0.0, 0.0, R), R)).abs() < 1e-9);
        assert!((penetration(Vec3::new(0.0, 0.0, R - 2.0), R) - 2.0).abs() < 1e-9);
        assert!(penetration(Vec3::new(0.0, 0.0, R + 5.0), R) < 0.0);
    }

    #[test]
    fn spring_force_sign_and_magnitude_outward() {
        // single point at the vessel origin, origin 0.01 m inside the
        // sphere, identity attitude, static: pure spring, outward (+Z).
        let c = gear_forces(
            &[pt(0.0, 0.0, 0.0, 1e6, 0.0)],
            Mat3::identity(),
            Vec3::new(0.0, 0.0, R - 0.01),
            Vec3::ZERO,
            Vec3::ZERO,
            R,
            0.0,
        );
        assert!(c.force.z > 0.0, "outward");
        // ulp(R) ~ 1e-9 m limits the depth subtraction; compare relative
        assert!(((c.force.z - 1e4) / 1e4).abs() < 1e-6, "k*depth = 1e6*0.01");
        assert!(c.torque.length_sqr() < 1e-12, "zero lever => zero torque");
    }

    #[test]
    fn damper_opposes_normal_velocity_both_ways() {
        // descending (v = -1 n̂): damper ADDS to the spring force
        let down = gear_forces(
            &[pt(0.0, 0.0, 0.0, 1e6, 1e5)],
            Mat3::identity(),
            Vec3::new(0.0, 0.0, R - 0.01),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::ZERO,
            R,
            0.0,
        );
        // ascending fast (v = +0.5 n̂): damper subtracts; unilateral clamp
        // keeps the net force at >= 0 (gear pushes, never pulls).
        let up = gear_forces(
            &[pt(0.0, 0.0, 0.0, 1e6, 1e5)],
            Mat3::identity(),
            Vec3::new(0.0, 0.0, R - 0.01),
            Vec3::new(0.0, 0.0, 0.5),
            Vec3::ZERO,
            R,
            0.0,
        );
        let up_slow = gear_forces(
            &[pt(0.0, 0.0, 0.0, 1e6, 1e5)],
            Mat3::identity(),
            Vec3::new(0.0, 0.0, R - 0.01),
            Vec3::new(0.0, 0.0, 0.05),
            Vec3::ZERO,
            R,
            0.0,
        );
        assert!(down.force.z > 1e4, "descending: spring + damper");
        assert!(((down.force.z - 1.1e5) / 1.1e5).abs() < 1e-6);
        assert!(
            up_slow.force.z < 1e4 && up_slow.force.z > 0.0,
            "rising: damper unloads"
        );
        assert_eq!(up.force.z, 0.0, "unilateral clamp at zero");
    }

    #[test]
    fn no_contact_above_surface_is_force_free() {
        let c = gear_forces(
            &[pt(0.0, 0.0, -2.0, 1e6, 1e5)],
            Mat3::identity(),
            Vec3::new(0.0, 0.0, R + 10.0),
            Vec3::new(0.0, 0.0, -50.0),
            Vec3::ZERO,
            R,
            0.0,
        );
        assert_eq!(c.force, Vec3::ZERO);
        assert_eq!(c.torque, Vec3::ZERO);
    }

    #[test]
    fn asymmetric_penetration_gives_restoring_torque() {
        // two points along body +X/-X, attitude tilted so the +X point is
        // deeper: forces differ -> torque must oppose the tilt (roll about
        // X? points on Z axis at x=±: differential lift rolls about Y).
        let pts = [pt(3.0, 0.0, -2.0, 1e6, 0.0), pt(-3.0, 0.0, -2.0, 1e6, 0.0)];
        // small roll about +Y by angle a: +X side goes down (deeper).
        let a = 1e-3_f64;
        let att = Mat3::rotation_y(a);
        let c = gear_forces(
            &pts,
            att,
            Vec3::new(0.0, 0.0, R - 0.01),
            Vec3::ZERO,
            Vec3::ZERO,
            R,
            0.0,
        );
        // +X point deeper -> larger +force; torque y-component of
        // cross((3,..,..), F z-hat) = -3*F... net torque must be NEGATIVE
        // y (restoring against the positive-y tilt).
        assert!(c.torque.y < 0.0, "restoring torque, got {:?}", c.torque);
    }

    #[test]
    fn corotating_ground_damper_uses_ground_relative_velocity() {
        // Vessel at +X on the equator sitting exactly on the ground and
        // co-rotating: point velocity equals ground velocity -> the
        // damper must see zero, only the spring acts.
        let wp = 1e-4; // rad/s
        let r = R - 0.01;
        let c = gear_forces(
            &[pt(0.0, 0.0, 0.0, 1e6, 1e5)],
            Mat3::identity(),
            Vec3::new(r, 0.0, 0.0),
            Vec3::new(0.0, wp * r, 0.0),
            Vec3::ZERO,
            R,
            wp,
        );
        assert!((c.force.y).abs() < 1e-9, "no tangential force modelled");
        // ulp(R) ~ 1e-9 m limits the depth subtraction; compare relative
        assert!(
            ((c.force.x - 1e4) / 1e4).abs() < 1e-6,
            "spring only, got {:?}",
            c.force.x
        );
    }
}
