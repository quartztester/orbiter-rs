// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Vessel flight model: point-mass dynamics with thrust, attitude
//! ("navmode") targeting, propellant bookkeeping and ground support.
//!
//! Frame convention: vessel states live in the **primary-body centred,
//! equatorial, non-rotating frame** (ẑ = spin axis) that
//! [`crate::bridge`] places them in. Heliocentric ecliptic J2000 states
//! (from `ephem`) convert via `Rx(obliquity)` + the planet state — see
//! [`crate::bridge::heliocentric_surface_state`].
//!
//! Upstream semantics mirrored (reference tree `orbiter-ref/Src`):
//! - Nav modes KILLROT/HLEVEL/PROGRADE/RETROGRADE/NORMAL/ANTINORMAL are
//!   mutually exclusive attitude targets: `Vessel.cpp:3708-3714`
//!   (`Vessel::SetNavMode`). Here they are *snap* attitude solutions at
//!   burn time (no attitude dynamics / control loop — simplified).
//! - Landed vessels ride the rotating planet with ground velocity
//!   `v = 2π·r·cos(lat)/RotT`: `Vessel.cpp:3566-3569` (`Vessel::InitLanded`,
//!   `vground` term).
//! - Position clamp out of the ground: `Vessel.cpp:3665-3667`
//!   (`InitOrbiting`, "sanity check: make sure we are above ground" rescales
//!   `cpos` to `Size()+elev`). Upstream handles the velocity side with a
//!   spring/damper ground-contact force model (`Vessel.cpp:4427+`,
//!   `AddSurfaceForces`); [`ground_contact`] replaces that with a
//!   simplified inelastic support (see its docs).
//! - Propellant: constant-exhaust-velocity mass flow `ṁ = F / (Isp·g0)`,
//!   the Tsiolkovsky model; `g0 = 9.80665 m/s²`.

use obcore::{BodyState, Mat3, Quat, Vec3};
use planetary::Body;

/// Standard gravity [m/s²] used by the Isp definition.
pub const G0: f64 = 9.80665;

const TAU: f64 = std::f64::consts::TAU;

/// Engine / vehicle parameters (T11 minimum set).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VesselConfig {
    /// Total mass at simulation start [kg] (dry + `fuel_mass`).
    pub mass: f64,
    /// Usable propellant mass at simulation start [kg].
    pub fuel_mass: f64,
    /// Main-engine thrust [N].
    pub thrust_n: f64,
    /// Specific impulse [s]; default 300.
    pub isp_s: f64,
    /// Engine nozzle direction in the **body frame** (exhaust direction).
    /// Default `-Z` (aft), i.e. the reaction force pushes the vessel along
    /// its body `+Z` (Orbiter nose axis). Thrust accel = `R_body→inertial ·
    /// (-engine_dir) · thrust/mass`.
    pub engine_dir: Vec3,
}

impl Default for VesselConfig {
    fn default() -> Self {
        VesselConfig {
            mass: 10_000.0,
            fuel_mass: 1_000.0,
            thrust_n: 10_000.0,
            isp_s: 300.0,
            engine_dir: Vec3::new(0.0, 0.0, -1.0),
        }
    }
}

/// Flight regime of the vessel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavMode {
    /// Ground-attached: state is *kinematic* — recomputed from the surface
    /// frame each step (mirrors upstream landed vessels being pinned to the
    /// rotating planet, `Vessel.cpp:3566-3569`).
    Surface,
    /// Free flight: state is integrated (gravity + thrust + ground support).
    Orbital,
}

/// Attitude target for a burn (snap aim, no control dynamics).
/// `Radial`/`AntiRadial`/`Normal`/`AntiNormal` are the local-vertical /
/// orbit-normal directions (cf. NAVMODE_NORMAL, `Vessel.cpp:3713`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurnDir {
    /// Nose along velocity vector (`NAVMODE_PROGRADE`, `Vessel.cpp:3711`).
    Prograde,
    /// Nose against velocity vector (`NAVMODE_RETROGRADE`, `Vessel.cpp:3712`).
    Retrograde,
    /// Nose along local vertical (away from primary centre).
    Radial,
    /// Nose toward primary centre.
    AntiRadial,
    /// Nose along orbit normal (h).
    Normal,
    /// Nose against orbit normal.
    AntiNormal,
}

/// Central-body parameters needed by the point-mass model.
#[derive(Clone, Copy, Debug)]
pub struct Primary {
    pub mu: f64,
    pub radius: f64,
    /// Sidereal rotation period [s] (signed; 0 = non-rotating).
    pub rot_period: f64,
}

impl Primary {
    /// From a `planetary` registry entry.
    pub fn from_body(b: &Body) -> Self {
        Primary {
            mu: b.mu,
            radius: b.radius,
            rot_period: b.rot_period,
        }
    }
}

/// Quaternion (obcore convention, vector part + scalar `s`) reproducing a
/// rotation matrix. Shepperd's trace method, all four branches.
pub fn quat_from_rot(m: Mat3) -> Quat {
    let a = m.m;
    let tr = a[0][0] + a[1][1] + a[2][2];
    let (x, y, z, s) = if tr > 0.0 {
        let s = (1.0 + tr).sqrt() * 0.5;
        let q = 0.25 / s;
        (
            (a[2][1] - a[1][2]) * q,
            (a[0][2] - a[2][0]) * q,
            (a[1][0] - a[0][1]) * q,
            s,
        )
    } else if a[0][0] > a[1][1] && a[0][0] > a[2][2] {
        let x = (1.0 + a[0][0] - a[1][1] - a[2][2]).sqrt() * 0.5;
        let q = 0.25 / x;
        (
            x,
            (a[1][0] + a[0][1]) * q,
            (a[0][2] + a[2][0]) * q,
            (a[2][1] - a[1][2]) * q,
        )
    } else if a[1][1] > a[2][2] {
        let y = (1.0 + a[1][1] - a[0][0] - a[2][2]).sqrt() * 0.5;
        let q = 0.25 / y;
        (
            (a[1][0] + a[0][1]) * q,
            y,
            (a[2][1] + a[1][2]) * q,
            (a[0][2] - a[2][0]) * q,
        )
    } else {
        let z = (1.0 + a[2][2] - a[0][0] - a[1][1]).sqrt() * 0.5;
        let q = 0.25 / z;
        (
            (a[0][2] + a[2][0]) * q,
            (a[2][1] + a[1][2]) * q,
            z,
            (a[1][0] - a[0][1]) * q,
        )
    };
    Quat::new(x, y, z, s).normalized()
}

/// Right-handed body→inertial rotation matrix with body **+Z along `fwd`**
/// (Orbiter nose axis) and body **+X as close to `hint` as possible**.
/// Roll convention documented here: prograde/retrograde use hint = h, so
/// +X ≈ orbit-normal side; radial burns use hint = v.
pub fn look_rot(fwd: Vec3, hint: Vec3) -> Mat3 {
    let z = fwd.normalized();
    let mut x = hint - z * hint.dot(z);
    if x.length_sqr() < 1e-24 {
        // hint parallel to fwd: pick any perpendicular axis (smallest |comp|)
        let (ax, ay, az) = (z.x.abs(), z.y.abs(), z.z.abs());
        let base = if ax <= ay && ax <= az {
            Vec3::X
        } else if ay <= az {
            Vec3::Y
        } else {
            Vec3::Z
        };
        x = base - z * z.dot(base);
    }
    let x = x.normalized();
    let y = z.cross(x);
    // row i, col j = body axis j's component i (columns are body axes)
    Mat3::new([x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z])
}

/// Attitude quaternion pointing the nose (+Z) along the `dir` reference
/// direction evaluated from the current orbital state.
pub fn attitude_for(state: BodyState, dir: BurnDir) -> Quat {
    let (r, v) = (state.pos, state.vel);
    let h = r.cross(v);
    let (fwd, hint) = match dir {
        BurnDir::Prograde => (v, h),
        BurnDir::Retrograde => (-v, h),
        BurnDir::Radial => (r, v),
        BurnDir::AntiRadial => (-r, v),
        BurnDir::Normal => (h, v),
        BurnDir::AntiNormal => (-h, v),
    };
    quat_from_rot(look_rot(fwd, hint))
}

/// Simplified ground support applied after each integration step.
///
/// Position: if `|r| < radius`, rescale radially out to `radius` — same
/// operation as upstream `InitOrbiting` (`Vessel.cpp:3665-3667`,
/// `if (rad < cbody->Size()+elev) cpos *= scale;`).
/// Velocity: upstream uses a spring/damper contact force
/// (`Vessel.cpp:4427+ AddSurfaceForces`); **simplified here** to an inelastic
/// support: the radial velocity component is cancelled, the tangential
/// component is retained. Optional Coulomb-style friction
/// (`friction_mu > 0`) reduces tangential speed by `mu·g·dt` per contact
/// step; **off by default** (`friction_mu = 0`).
/// Returns the corrected state.
pub fn ground_contact(
    state: BodyState,
    radius: f64,
    dt: f64,
    friction_mu: f64,
    mu: f64,
) -> BodyState {
    let r = state.pos.norm();
    // 1e-15 rel tolerance: re-anchors states left ulps above the sphere by
    // the previous clamp, so a resting vessel is exactly at rest.
    if r >= radius * (1.0 + 1e-15) || r == 0.0 {
        return state;
    }
    let r_hat = state.pos * (1.0 / r);
    let pos = r_hat * radius;
    let mut vel = state.vel - r_hat * state.vel.dot(r_hat); // zero radial
    if friction_mu > 0.0 {
        let vt = vel.norm();
        if vt > 0.0 {
            let g = mu / (radius * radius);
            let dv = (friction_mu * g * dt).min(vt);
            vel = vel * (1.0 - dv / vt);
        }
    }
    BodyState {
        pos,
        vel,
        quat: state.quat,
    }
}

/// A flying vessel: config + current mass/fuel + state + burn plan.
///
/// shortcut: single primary gravity source (third-body perturbations,
/// atmosphere and lift come later); fuel is consumed at the step-start mass
/// (Euler) while position/velocity use RK4 — fine because the fuel term is
/// smooth and tiny per step.
#[derive(Clone, Debug)]
pub struct VesselSim {
    pub config: VesselConfig,
    pub primary: Primary,
    pub state: BodyState,
    pub nav: NavMode,
    /// Elapsed sim time [s] since construction.
    pub t: f64,
    /// Planned burn `(t0, t1, attitude)` in sim seconds.
    pub burn: Option<(f64, f64, BurnDir)>,
    /// Current propellant mass [kg].
    pub fuel: f64,
    /// Ground-contact Coulomb friction coefficient (0 = off, default).
    pub friction_mu: f64,
    /// Surface anchor for `NavMode::Surface`:
    /// `(lat [rad], lon [rad], alt [m], rotation angle at t=0 [rad])`.
    pub anchor: Option<(f64, f64, f64, f64)>,
}

impl VesselSim {
    /// Free-flying vessel in the primary-centred equatorial frame.
    pub fn orbital(config: VesselConfig, primary: Primary, state: BodyState) -> Self {
        VesselSim {
            fuel: config.fuel_mass,
            config,
            primary,
            state,
            nav: NavMode::Orbital,
            t: 0.0,
            burn: None,
            friction_mu: 0.0,
            anchor: None,
        }
    }

    /// Vessel attached to the surface at `(lat, lon, alt)` [rad, rad, m];
    /// `rot0` is the body rotation angle at `t = 0` (from
    /// `ephem::Ephemeris::rotation_angle`). State reproduces upstream
    /// InitLanded: `pos = Rz(rot)·ECEF`, `vel = ω ẑ × pos`
    /// (`Vessel.cpp:3566-3569`).
    pub fn landed(
        config: VesselConfig,
        primary: Primary,
        lat: f64,
        lon: f64,
        alt: f64,
        rot0: f64,
    ) -> Self {
        let mut s = Self::orbital(config, primary, BodyState::default());
        s.nav = NavMode::Surface;
        s.anchor = Some((lat, lon, alt, rot0));
        s.advect_surface();
        s
    }

    /// Current total mass [kg] (dry + remaining propellant).
    pub fn mass(&self) -> f64 {
        self.config.mass - self.config.fuel_mass + self.fuel
    }

    /// Total Δv spent so far, from the Tsiolkovsky relation
    /// `Δv = Isp·g0·ln(m0/m)` (exhaust velocity × mass-ratio log).
    pub fn delta_v_used(&self) -> f64 {
        let m = self.mass().max(f64::MIN_POSITIVE);
        (self.config.isp_s * G0 * (self.config.mass / m).ln()).max(0.0)
    }

    /// Schedule `(t0, t1)` burn with `dir` attitude (sim seconds).
    pub fn set_burn(&mut self, t0: f64, t1: f64, dir: BurnDir) {
        self.burn = Some((t0, t1, dir));
    }

    /// Burn overlap `[t, t+dt] ∩ [t0, t1]` [s]; 0 if not burning/fuel out.
    fn burn_overlap(&self, t: f64, dt: f64) -> f64 {
        match self.burn {
            Some((t0, t1, _)) if self.fuel > 0.0 && self.config.thrust_n > 0.0 => {
                (t1.min(t + dt) - t0.max(t)).max(0.0)
            }
            _ => 0.0,
        }
    }

    /// Thrust acceleration [m/s²] at time `t` for (possibly intermediate)
    /// state `s`; zero outside the burn window or on fuel exhaustion.
    pub fn thrust_accel(&self, t: f64, s: BodyState) -> Vec3 {
        let burning = matches!(self.burn, Some((t0, t1, _)) if t >= t0 && t < t1);
        if !burning || self.fuel <= 0.0 || self.config.thrust_n <= 0.0 {
            return Vec3::ZERO;
        }
        let dir = match self.burn {
            Some((_, _, d)) => d,
            None => return Vec3::ZERO,
        };
        // snap attitude to the burn reference at the current state (no
        // control dynamics — simplified vs upstream control loops)
        let rot = attitude_for(s, dir).to_mat3();
        rot * (-self.config.engine_dir.normalized()) * (self.config.thrust_n / self.mass())
    }

    fn accel(&self, t: f64, s: BodyState) -> Vec3 {
        // primary at the origin of its own centred frame (exact; frame
        // acceleration from other bodies neglected — see struct shortcut)
        let d = -s.pos;
        let r = d.length_sqr().sqrt();
        let g = d * (self.primary.mu / (r * r * r));
        g + self.thrust_accel(t, s)
    }

    /// Recompute the surface-attached state at the current `t`.
    fn advect_surface(&mut self) {
        let Some((lat, lon, alt, rot0)) = self.anchor else {
            return;
        };
        let omega = if self.primary.rot_period != 0.0 {
            TAU / self.primary.rot_period
        } else {
            0.0
        };
        let rot = rot0 + omega * self.t;
        let r = self.primary.radius + alt;
        let (sl, cl) = (lat.sin(), lat.cos());
        let ecef = Vec3::new(r * cl * lon.cos(), r * cl * lon.sin(), r * sl);
        let pos = Mat3::rotation_z(rot) * ecef;
        // v = ω ẑ × r  (matches Vessel.cpp:3566 vground at lat: |v|=ω r cos lat)
        let vel = Vec3::new(-omega * pos.y, omega * pos.x, 0.0);
        self.state = BodyState {
            pos,
            vel,
            quat: self.state.quat,
        };
    }

    /// Advance one step of `dt` seconds.
    pub fn step(&mut self, dt: f64) {
        match self.nav {
            NavMode::Surface => {
                self.t += dt;
                self.advect_surface();
            }
            NavMode::Orbital => {
                // fixed-step RK4 over pos/vel with time-dependent accel
                let h = dt * 0.5;
                let s = self.state;
                let k1p = s.vel;
                let k1v = self.accel(self.t, s);
                let s2 = BodyState {
                    pos: s.pos + k1p * h,
                    vel: s.vel + k1v * h,
                    quat: s.quat,
                };
                let k2p = s2.vel;
                let k2v = self.accel(self.t + h, s2);
                let s3 = BodyState {
                    pos: s.pos + k2p * h,
                    vel: s.vel + k2v * h,
                    quat: s.quat,
                };
                let k3p = s3.vel;
                let k3v = self.accel(self.t + h, s3);
                let s4 = BodyState {
                    pos: s.pos + k3p * dt,
                    vel: s.vel + k3v * dt,
                    quat: s.quat,
                };
                let k4p = s4.vel;
                let k4v = self.accel(self.t + dt, s4);
                let s6 = dt / 6.0;
                self.state = BodyState {
                    pos: s.pos + (k1p + (k2p + k3p) * 2.0 + k4p) * s6,
                    vel: s.vel + (k1v + (k2v + k3v) * 2.0 + k4v) * s6,
                    quat: s.quat,
                };
                // propellant bookkeeping: mdot = F / (Isp g0) over the part
                // of the step inside the burn window (Tsiolkovsky constant
                // exhaust velocity)
                let burn_dt = self.burn_overlap(self.t, dt);
                if burn_dt > 0.0 {
                    let mdot = self.config.thrust_n / (self.config.isp_s * G0);
                    self.fuel = (self.fuel - mdot * burn_dt).max(0.0);
                }
                // ground support (inelastic clamp + optional friction)
                self.state = ground_contact(
                    self.state,
                    self.primary.radius,
                    dt,
                    self.friction_mu,
                    self.primary.mu,
                );
                self.t += dt;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn earth() -> Primary {
        Primary {
            mu: 3.986004418e14,
            radius: 6.37101e6,
            rot_period: 86164.10132,
        }
    }

    #[test]
    fn quat_from_rot_roundtrips() {
        for axis in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(0.3, -0.8, 0.5)] {
            for ang in [0.0, 0.3, 1.7, std::f64::consts::PI, -2.4] {
                let m = Mat3::rotation_about_axis(axis, ang);
                let q = quat_from_rot(m);
                let back = q.to_mat3();
                for v in [Vec3::X, Vec3::Y, Vec3::Z] {
                    assert!(
                        ((back * v) - (m * v)).norm() < 1e-12,
                        "axis {axis:?} a {ang}"
                    );
                }
            }
        }
    }

    #[test]
    fn look_rot_is_right_handed_and_aims_nose() {
        let m = look_rot(Vec3::new(1.0, 2.0, -1.0), Vec3::new(0.0, 0.0, 1.0));
        assert!((m.det() - 1.0).abs() < 1e-12);
        let fwd = Vec3::new(1.0, 2.0, -1.0).normalized();
        assert!(((m * Vec3::Z) - fwd).norm() < 1e-12);
        // degenerate hint (parallel) still yields a valid rotation
        let m2 = look_rot(Vec3::Z, Vec3::Z);
        assert!((m2.det() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn prograde_attitude_points_nose_along_vel() {
        let s = BodyState::new(Vec3::new(7.0e6, 0.0, 0.0), Vec3::new(0.0, 7546.0, 0.0));
        let m = attitude_for(s, BurnDir::Prograde).to_mat3();
        assert!(((m * Vec3::Z) - Vec3::Y).norm() < 1e-9);
        let m = attitude_for(s, BurnDir::Retrograde).to_mat3();
        assert!(((m * Vec3::Z) + Vec3::Y).norm() < 1e-9);
        let m = attitude_for(s, BurnDir::Radial).to_mat3();
        assert!(((m * Vec3::Z) - Vec3::X).norm() < 1e-9);
    }

    #[test]
    fn ground_contact_clamps_without_bounce_or_sink() {
        let re = 6.37101e6;
        // sank 10 m with inward radial + 100 m/s tangential velocity
        let s = BodyState::new(Vec3::new(re - 10.0, 0.0, 0.0), Vec3::new(-40.0, 100.0, 0.0));
        let out = ground_contact(s, re, 1.0, 0.0, 3.986004418e14);
        assert!((out.pos.norm() - re).abs() < 1e-6, "clamped to radius");
        assert!(out.vel.x.abs() < 1e-9, "radial velocity cancelled");
        assert!(
            (out.vel.y - 100.0).abs() < 1e-9,
            "tangential retained (friction off)"
        );
        // above ground = untouched
        let high = BodyState::new(Vec3::new(re + 100.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0));
        assert_eq!(ground_contact(high, re, 1.0, 0.5, 1.0).pos, high.pos);
        // friction bleeds tangential speed
        let out = ground_contact(s, re, 1.0, 0.5, 3.986004418e14);
        assert!(
            out.vel.y < 100.0 - 4.0 && out.vel.y > 100.0 - 6.0,
            "mu g dt ≈ 4.87 m/s"
        );
    }

    #[test]
    fn tsiolkovsky_mass_flow_matches_dv() {
        let cfg = VesselConfig {
            mass: 10_000.0,
            fuel_mass: 1_000.0,
            thrust_n: 10_000.0,
            isp_s: 300.0,
            ..Default::default()
        };
        let mut sim = VesselSim::orbital(
            cfg,
            earth(),
            BodyState::new(Vec3::new(7.0e6, 0.0, 0.0), Vec3::ZERO),
        );
        sim.set_burn(0.0, 100.0, BurnDir::Prograde);
        // 100 s at 10 kN -> mdot = 10000/(300*9.80665) = 3.396 kg/s -> 339.6 kg
        for _ in 0..100 {
            sim.step(1.0);
        }
        let mdot = 10_000.0 / (300.0 * G0);
        assert!(
            (sim.fuel - (1_000.0 - 100.0 * mdot)).abs() < 1e-6,
            "fuel {}",
            sim.fuel
        );
        let dv_expected = 300.0 * G0 * (10_000.0 / sim.mass()).ln();
        assert!((sim.delta_v_used() - dv_expected).abs() < 1e-9);
        // far above the ground and unbound checks irrelevant: fuel exhaustion
        let mut sim2 = sim;
        sim2.fuel = 0.0;
        assert_eq!(
            sim2.thrust_accel(0.0, sim2.state),
            Vec3::ZERO,
            "no thrust on empty"
        );
    }

    #[test]
    fn landed_surface_state_matches_ground_velocity() {
        // equator, rot0 = 0: pos = (Re,0,0), |v| = 2π Re / sidereal day ≈ 465
        let cfg = VesselConfig::default();
        let sim = VesselSim::landed(cfg, earth(), 0.0, 0.0, 0.0, 0.0);
        assert!((sim.state.pos.norm() - 6.37101e6).abs() < 1e-6);
        let v_eq = std::f64::consts::TAU * 6.37101e6 / 86164.10132;
        assert!(
            (sim.state.vel.norm() - v_eq).abs() < 1e-6,
            "|v| {}",
            sim.state.vel.norm()
        );
        // one sidereal day later: radius and ground speed unchanged
        let mut sim = sim;
        for _ in 0..200 {
            sim.step(86164.10132 / 200.0);
        }
        assert!((sim.state.pos.norm() - 6.37101e6).abs() < 1e-6);
        assert!((sim.state.vel.norm() - v_eq).abs() < 1e-6);
    }
}
