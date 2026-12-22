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
//!   `v = 2π*r*cos(lat)/RotT`: `Vessel.cpp:3566-3569` (`Vessel::InitLanded`,
//!   `vground` term).
//! - Position clamp out of the ground: `Vessel.cpp:3665-3667`
//!   (`InitOrbiting`, "sanity check: make sure we are above ground" rescales
//!   `cpos` to `Size()+elev`). Upstream handles the velocity side with a
//!   spring/damper ground-contact force model (`Vessel.cpp:4427+`,
//!   `AddSurfaceForces`); [`ground_contact`] replaces that with a
//!   simplified inelastic support (see its docs).
//! - Propellant: constant-exhaust-velocity mass flow `ṁ = F / (Isp*g0)`,
//!   the Tsiolkovsky model; `g0 = 9.80665 m/s²`.
//! - Thruster force/moment: each thruster is a force `dir*level*maxth0` at
//!   an offset; the moment about the CoM follows upstream
//!   `Vessel::GetThrusterMoment` (`Vessel.cpp:1443-1456`, `T = crossp(F,
//!   ref)` there — we use the textbook order `τ = r x F`, the same
//!   magnitude, opposite sign convention of upstream's cross argument
//!   order; see [`VesselConfig::main_lever_arm`]).
//! - RCS six-DOF thruster groups (pitch/yaw/bank ↔ fore/aft/left/right/
//!   up/down): `Vessel::ApplyUserAttitudeControls`, `Vessel.cpp:2068-2096`;
//!   here reduced to [`RcsInput`] (6 discrete bits) plus continuous
//!   autopilot levels — a simplification of the per-group 0..1 override
//!   levels upstream applies at `Vessel.cpp:2075-2081`.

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
    /// its body `+Z` (Orbiter nose axis). Thrust accel = `R_body→inertial *
    /// (-engine_dir) * thrust/mass`.
    pub engine_dir: Vec3,
    /// Principal moments of inertia `Ix, Iy, Iz` [kg*m²] (diagonal inertia
    /// tensor, body frame). Default `mass * k²` with a radius of gyration
    /// `k = 10 m` (Shuttle-ish vehicle scale): for the default 10 t mass
    /// that is `1e6` per axis. The task brief said "mass*r³-ish"; kg*m²
    /// units demand a length **squared**, so the default keeps dimensions
    /// right with `k²` — same scale spirit, honest units.
    pub inertia_diag: Vec3,
    /// Engine mount offset from the CoM in the **body frame** [m]. The main
    /// engine torque is `lever x F_reaction` (body frame); the default
    /// `ZERO` gives pure force — exactly the T11 translational behaviour,
    /// so every pre-T14 test keeps its meaning. Cf. upstream thruster
    /// moment `Vessel.cpp:1443-1456`.
    pub main_lever_arm: Vec3,
    /// One RCS thruster's force [N]; torque per fully-open axis pair =
    /// `rcs_thrust_n * rcs_arm_m` [N*m].
    pub rcs_thrust_n: f64,
    /// RCS thruster lever arm [m] (moment about each principal axis).
    pub rcs_arm_m: f64,
    /// RCS propellant budget [kg], drained at
    /// `Σ|level| * rcs_thrust_n / (isp_s * g0)` (same Isp bookkeeping as
    /// the main engine). On empty, RCS torque is exactly zero and
    /// [`VesselSim::rcs_empty`] latches.
    pub rcs_mass_kg: f64,
    /// Autopilot proportional gain [cmd/rad] (cmd is normalised to ±1
    /// throttle per axis).
    pub ap_kp: f64,
    /// Autopilot derivative gain [cmd/(rad/s)].
    pub ap_kd: f64,
    /// Ballistic drag coefficient [-] (T15). Default 2.2: a DG-class blunt
    /// lifting body referenced to the frontal area — upstream drag is
    /// `F = cw_cs*dynp` with `cw_cs = projected cross-section x drag factor`
    /// (`Vessel.cpp:4333-4336`, factors `vd_* = cs*0.5*CW` from the mesh
    /// cross-sections, `Vessel.cpp:753-756`, `CW*` ~ O(1-4)); 2.2 is the
    /// high end of that factor range for a bluff body. Not a literal DG
    /// config number — the 2016 DG ships no scalar Cd/A, drag comes from the
    /// mesh cross-sections (documented justification).
    pub cd: f64,
    /// Ballistic reference area [m²] (T15). Default 10 m² frontal for a
    /// ~10 t vehicle (DG reference values from upstream DG/config, else
    /// justify numbers): together with `cd` gives ballistic coefficient
    /// `m/(cd*A) = 454 kg/m²` for the default 10 t mass.
    pub area_m2: f64,
}

impl Default for VesselConfig {
    fn default() -> Self {
        let mass = 10_000.0;
        VesselConfig {
            mass,
            fuel_mass: 1_000.0,
            thrust_n: 10_000.0,
            isp_s: 300.0,
            engine_dir: Vec3::new(0.0, 0.0, -1.0),
            inertia_diag: Vec3::new(mass * 100.0, mass * 100.0, mass * 100.0),
            main_lever_arm: Vec3::ZERO,
            rcs_thrust_n: 4_000.0,
            rcs_arm_m: 10.0,
            rcs_mass_kg: 1_000.0,
            ap_kp: 2.0,
            ap_kd: 8.0,
            cd: 2.2,
            area_m2: 10.0,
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// T43: nose along the **current body +Z** — thrust follows the live
    /// attitude instead of snapping to an orbit-frame reference (used by
    /// the SPEED-hold law, which steers with the attitude PD and must not
    /// have its thrust vector yanked elsewhere; cf. `thrust_accel`).
    Body,
    /// T26: nose along a fixed **inertial (primary-centred) direction** —
    /// the direction the scenario-Lua `vessel:burn(dx,dy,dz,dt)` force
    /// vector points. Attitude is state-independent (unlike the six
    /// orbit-frame variants), so thrust stays exactly along `Vec3` for the
    /// whole burn window.
    Inertial(Vec3),
}

/// Six discrete RCS attitude keys, mirroring the upstream translational
/// RCS group members (`THGROUP_ATT_FORWARD/BACK/RIGHT/LEFT/DOWN/UP`,
/// `Vessel::ApplyUserAttitudeControls`, `Vessel.cpp:2068-2096`) reduced to
/// *torque* commands: each set bit fires one full-thrust thruster pair
/// giving `rcs_thrust_n * rcs_arm_m` of torque about the named body axis
/// (+X pitch, +Y yaw, +Z roll, right-hand rule). This is a deliberate
/// simplification of the upstream per-group 0..1 level model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RcsInput(pub u8);

impl RcsInput {
    pub const FORWARD: u8 = 1 << 0; // torque +X
    pub const BACK: u8 = 1 << 1; // torque -X
    pub const RIGHT: u8 = 1 << 2; // torque +Y
    pub const LEFT: u8 = 1 << 3; // torque -Y
    pub const UP: u8 = 1 << 4; // torque +Z
    pub const DOWN: u8 = 1 << 5; // torque -Z

    /// Net torque-axis selection as a signed per-axis vector
    /// (components in {-1, 0, +1}); opposing bits cancel.
    pub fn levels(self) -> Vec3 {
        let bit = |b: u8| if self.0 & b != 0 { 1.0 } else { 0.0 };
        Vec3::new(
            bit(Self::FORWARD) - bit(Self::BACK),
            bit(Self::RIGHT) - bit(Self::LEFT),
            bit(Self::UP) - bit(Self::DOWN),
        )
    }

    /// Quantise continuous autopilot levels [-1, 1]³ back to the 6-bit
    /// key form (any nonzero level counts as the key held).
    pub fn from_levels(l: Vec3) -> RcsInput {
        let mut b = 0u8;
        if l.x > 0.0 {
            b |= Self::FORWARD;
        } else if l.x < 0.0 {
            b |= Self::BACK;
        }
        if l.y > 0.0 {
            b |= Self::RIGHT;
        } else if l.y < 0.0 {
            b |= Self::LEFT;
        }
        if l.z > 0.0 {
            b |= Self::UP;
        } else if l.z < 0.0 {
            b |= Self::DOWN;
        }
        RcsInput(b)
    }
}

/// Headless attitude autopilot target. The PD controller in
/// [`VesselSim`] converts the target into RCS levels every step; upstream
/// this loop is manual key input into the RCS thruster groups
/// (`Vessel.cpp:2068-2096`) — a simplification, no reaction-jet scheduling
/// or thruster-firing deadbands beyond level clipping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AttitudeMode {
    /// Hold a fixed body→inertial attitude.
    Hold(Quat),
    /// Nose (+Z) along velocity (snap reference recomputed each step).
    Prograde,
    /// Nose against velocity.
    Retrograde,
    /// Nose along radius vector (local vertical up).
    Radial,
    /// Surface frame: body +Z along `normal`, body +X toward `up`
    /// (inertial directions; `look_rot(normal, up)` target).
    Surface { normal: Vec3, up: Vec3 },
}

/// Hamilton product `(vector, scalar)`.
pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    Quat::new(
        a.s * b.v.x + a.v.x * b.s + a.v.y * b.v.z - a.v.z * b.v.y,
        a.s * b.v.y - a.v.x * b.v.z + a.v.y * b.s + a.v.z * b.v.x,
        a.s * b.v.z + a.v.x * b.v.y - a.v.y * b.v.x + a.v.z * b.s,
        a.s * b.s - a.v.dot(b.v),
    )
}

/// Conjugate (= inverse for unit quats).
pub fn quat_conj(q: Quat) -> Quat {
    Quat::new(-q.v.x, -q.v.y, -q.v.z, q.s)
}

/// Rigid dock attachment captured from the two vessels' *initial* states
/// (T30 v0). Mirrors upstream docking: `PlanetarySystem::DockVessels`
/// (`Psys.cpp:444-461`) builds a `SuperVessel` — one rigid `RigidBody` for
/// the whole mated complex — and every step each component vessel's state is
/// *derived* from the complex state by
/// `SuperVessel::ComponentStateVectors` (`SuperVessel.cpp:942-948`):
/// `pos_c = pos + R*(rpos_c - cg)`, `vel_c = vel + R*(offset x omega)`
/// (upstream's cross argument order; we use the equivalent textbook
/// rigid-body form `omega x offset` with the standard ω sign),
/// `Q_c = Q * rq_c`, `omega_c = tmul(rrot, omega)`.
///
/// v0 simplification: exactly one parent/child pair (no CoG/mass merge, no
/// multi-vessel complex, no `cg` term — the child rides a fixed offset from
/// the *partner's own* origin), and `omega_d = omega_p` (inertial angular
/// rate is shared; upstream's body-frame form `R_off^T·omega_p` coincides
/// with it for `q_off = identity`, the case every v0 scenario has since the
/// bridge does not yet parse `AROT`).
///
/// Math enforced every step (subscript p = partner, all in the primary-body
/// centred inertial frame; `R_p = quat_p.to_mat3()`, body→inertial):
/// ```text
/// r_dock = r_p + R_p * d_off
/// v_dock = v_p + R_p * (omega_p x d_off)
/// quat_d = normalise(quat_p * q_off)
/// omega_d = omega_p            (v0, see above)
/// ```
/// captured at dock time from the INITIAL states:
/// `d_off = R_p0^T * (r_d0 - r_p0)`, `q_off = conj(quat_p0) * quat_d0`.
#[derive(Clone, Debug, PartialEq)]
pub struct DockLink {
    /// Partner vessel name (diagnostics; the coupling itself is by
    /// reference in [`VesselSim::apply_dock`]).
    pub partner: String,
    /// Own docking port index, verbatim scn text (T31; only used to
    /// re-emit the `DOCKINFO` record on save, never by the physics).
    pub own_port: String,
    /// Partner's docking port index, verbatim scn text (T31, as above).
    pub partner_port: String,
    /// Child origin offset in the **partner body frame** [m].
    pub d_off: Vec3,
    /// Constant attitude offset, `quat_d = quat_p * q_off`.
    pub q_off: Quat,
}

/// T44 (issue #5): post-undock recapture lockout [s]. Upstream only runs
/// the docking scan while `td.SimT1 > undock_t+1.0`
/// (`Vessel.cpp:7164`; `undock_t` initialised to -1000, `Vessel.cpp:304`).
pub const UNDOCK_LOCKOUT_S: f64 = 1.0;

/// Outcome of one frame's capture scan (app: HUD one-shot + save note).
#[derive(Clone, Debug, PartialEq)]
pub enum DockEvent {
    /// `child` captured onto `parent` — the scan already snapped the
    /// alignment and entered the existing T30 `dock_to` rigid link.
    Captured { child: String, parent: String },
    /// The focus/port partner pair failed a gate this frame (HUD one-shot
    /// reason line; the pure gate is [`crate::dockcap::capture_check`]).
    Rejected {
        child: String,
        parent: String,
        reason: crate::dockcap::RejectReason,
    },
}

/// One frame of the T44 live capture scan, focus-anchored like the
/// upstream per-vessel scan (`Vessel.cpp:7164-7210` checks one vessel
/// against one scanned partner per frame; here: the focus vessel against
/// every other undocked sim, first Capture wins).
///
/// The focus vessel is the CAPTURING (child) side: on `Capture` its state
/// is snapped onto the partner port ([`VesselSim::snap_align_to`]) and the
/// pair enters the existing [`VesselSim::dock_to`] rigid coupling — no
/// second rigidity mechanism. Ports are index 0 on both sides (v0, one
/// port per vessel). Returns the last decision that changed state
/// (`Some`), or `None` when nothing happened this frame.
pub fn scan_dock_capture(sims: &mut [(String, VesselSim)], focus: usize) -> Option<DockEvent> {
    use crate::dockcap::{capture_check, HardpointGeom, WorldHardpoint};
    let focus_hp = |s: &VesselSim| {
        let hp = s.hardpoints.first()?;
        Some(WorldHardpoint::from_body(
            s.att().to_mat3(),
            s.state.pos,
            hp,
        ))
    };
    let (name_f, fs) = sims.get(focus)?;
    if fs.is_docked() || fs.t < fs.undock_t + UNDOCK_LOCKOUT_S {
        return None;
    }
    let (own, rel_vel, name_f) = (focus_hp(fs)?, fs.state.vel, name_f.clone());
    let geom = HardpointGeom::default();
    let mut event = None;
    // Index loop: the Capture arm mutates `sims`, so no iterator may be
    // alive across it.
    for j in 0..sims.len() {
        if j == focus || sims[j].1.is_docked() || sims[j].1.hardpoints.is_empty() {
            continue;
        }
        let name_p = sims[j].0.clone();
        let ps = &sims[j].1;
        let Some(partner) = focus_hp(ps) else {
            continue;
        };
        let rel = rel_vel - ps.state.vel;
        use crate::dockcap::DockDecision;
        match capture_check(&own, &partner, rel, &geom) {
            DockDecision::Capture => {
                // Borrow dance: the partner state is copied, then the
                // focus sim snaps + docks (focus is the child, docks to
                // the scanned partner — upstream `Dock(v, j, k)` from the
                // scanning vessel, Vessel.cpp:7207).
                let parent = sims[j].1.clone();
                let c = &mut sims[focus].1;
                c.snap_align_to(&parent, 0, 0);
                c.dock_to(&parent, &name_p, "0", "0");
                return Some(DockEvent::Captured {
                    child: name_f.clone(),
                    parent: name_p,
                });
            }
            DockDecision::Reject(r) => {
                event = Some(DockEvent::Rejected {
                    child: name_f.clone(),
                    parent: name_p,
                    reason: r,
                });
            }
        }
    }
    event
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
/// rotation matrix. Delegates to [`Quat::from_mat3`] (single Shepperd
/// implementation, T32).
pub fn quat_from_rot(m: Mat3) -> Quat {
    Quat::from_mat3(m)
}

/// Right-handed body→inertial rotation matrix with body **+Z along `fwd`**
/// (Orbiter nose axis) and body **+X as close to `hint` as possible**.
/// Roll convention documented here: prograde/retrograde use hint = h, so
/// +X ~ orbit-normal side; radial burns use hint = v.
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
        // fixed inertial aim; hint = ecliptic pole (look_rot handles the
        // degenerate d parallel-to-hint case)
        BurnDir::Inertial(d) => (d, Vec3::Z),
        // T43: live-attitude passthrough (see BurnDir::Body docs)
        BurnDir::Body => return state.quat.unwrap_or_default(),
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
/// (`friction_mu > 0`) reduces tangential speed by `mu*g*dt` per contact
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
/// Attitude state (T14): `state.quat` is the body→inertial attitude
/// (`None` = identity until the first attitude write) and `omega` the body
/// -frame angular rate [rad/s]. Rotational dynamics integrate the Euler
/// equations for a diagonal inertia tensor,
/// `α = I⁻¹(τ_engines + τ_rcs)`, with the kinematic equation
/// `q̇ = ½ q ⊗ ω_q` (ω in the **body** frame — with an inertial-frame ω the
/// product order flips to `½ ω_q ⊗ q`). Forward-Euler on ω plus quaternion
/// plus renormalisation every step: this is *not* symplectic/energy
/// preserving (a symplectic Lie-group/Runge-Kutta-Nyström scheme would be,
/// cf. Goldstein *Classical Mechanics* Ch. 5 for the equations);
/// acceptable here because RCS control is dissipative, the secular energy
/// drift of renormalised Euler is O(dt²) per step, and every consumer
/// re-normalises. shortcut: off-diagonal inertia products and gravity-
/// gradient torque are not modelled.
///
/// shortcut: single primary gravity source (third-body perturbations and
/// aerodynamic lift come later; drag for bodies with a
/// [`planetary::BodyAtmosphere`] in [`VesselSim::atm`] is modelled — see
/// [`VesselSim::drag_accel`]); fuel is consumed at the step-start mass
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
    /// Current main-engine propellant mass [kg].
    pub fuel: f64,
    /// Ground-contact Coulomb friction coefficient (0 = off, default).
    pub friction_mu: f64,
    /// Surface anchor for `NavMode::Surface`:
    /// `(lat [rad], lon [rad], alt [m], rotation angle at t=0 [rad])`.
    pub anchor: Option<(f64, f64, f64, f64)>,
    /// Body-frame angular rate [rad/s] (T14).
    pub omega: Vec3,
    /// Manual RCS key state; ignored while `attitude` is `Some`.
    pub rcs_input: RcsInput,
    /// Attitude autopilot target (None = manual RCS only).
    pub attitude: Option<AttitudeMode>,
    /// Remaining RCS propellant [kg].
    pub rcs_fuel: f64,
    /// Latches `true` once RCS propellant is exhausted (RCS torque then
    /// exactly zero, mirroring upstream empty-tank thrusters,
    /// `Vessel::GetThrusterForce` returning zero force, `Vessel.cpp:1430-
    /// 1440`).
    pub rcs_empty: bool,
    /// Primary body's piecewise static atmosphere (T15), looked up per body
    /// via [`planetary::atmosphere::for_body`] on the primary's registry
    /// name. `None` (default) = vacuum: every pre-T15 scenario is unchanged.
    pub atm: Option<planetary::BodyAtmosphere>,
    /// Rigid dock attachment (T30 v0): `Some` = this vessel's state is
    /// derived from the partner every step and its own thrust/attitude
    /// controls are ignored (v0 limit, logged not panicked).
    pub dock: Option<DockLink>,
    /// One-shot latch for the docked-controls-ignored stderr notice
    /// (re-armed by `dock`); step() runs many substeps per frame.
    pub warned_docked: bool,
    /// T44 (issue #5): this vessel's docking ports (body frame). Default:
    /// one origin port on nose +Z; classes with a documented upstream port
    /// (DG) get it from [`crate::dockcap::hardpoints_for_class`].
    pub hardpoints: Vec<crate::dockcap::Hardpoint>,
    /// T44: sim time of the last `undock()` [s]. Mirrors upstream's
    /// 1-second post-undock recapture lockout
    /// (`td.SimT1 > undock_t+1.0`, `Vessel.cpp:7164`): capture scans skip
    /// the pair until `t > undock_t + UNDOCK_LOCKOUT_S`.
    pub undock_t: f64,
    /// T43 autopilot (issue #3 parity): DG AP mode set with corrected
    /// anti-oscillation laws — see [`crate::autopilot`].
    pub ap: crate::autopilot::Autopilot,
    /// T43 parking brake: while `true` and in ground contact (Orbital
    /// mode), a static-friction clamp pins the vessel to the co-rotating
    /// ground and prevents roll (`step_rotation` torque is zeroed at the
    /// clamp). Landed vessels start with it ON (Orbiter #508 semantics).
    pub parking_brake: bool,
    /// T43 main-engine throttle multiplier 0..1: `thrust_accel` scales
    /// `config.thrust_n` by it (default 1.0 = unchanged pre-T43
    /// behaviour). The SPEED-hold law drives it; the app/agc keep their
    /// existing `config.thrust_n` scaling, which composes multiplicatively.
    pub throttle: f64,
    /// T61 (issue #15) touchdown gear: declared contact points (vessel
    /// frame). NON-EMPTY REPLACES the T11 ground clamp in Orbital mode
    /// with a per-point normal spring/damper (`crate::touchdown`) —
    /// penetration depth `R - |p_point|` drives `F = k·depth − d·vₙ`
    /// applied at the point, giving net force + torque (upstream
    /// `Vessel::AddSurfaceForces`, `Vessel.cpp:4539/4564/4522`; see module
    /// docs for the v0 scope). EMPTY (the default, every existing
    /// scenario and test, incl. the T56 dg_launch rest gate) keeps the
    /// clamp path byte-identical. shortcut: normal-only forces (no gear
    /// friction/crush yet); `NavMode::Surface` vessels keep riding the
    /// surface regardless of gear; parking brake still keys on origin
    /// radius, so brake + gear on one vessel is unmodelled.
    pub touchdown_points: Vec<crate::touchdown::TDPoint>,
}

impl VesselSim {
    /// Free-flying vessel in the primary-centred equatorial frame.
    pub fn orbital(config: VesselConfig, primary: Primary, state: BodyState) -> Self {
        VesselSim {
            fuel: config.fuel_mass,
            rcs_fuel: config.rcs_mass_kg,
            config,
            primary,
            state: BodyState {
                quat: Some(state.quat.unwrap_or_default()),
                ..state
            },
            nav: NavMode::Orbital,
            t: 0.0,
            burn: None,
            friction_mu: 0.0,
            anchor: None,
            omega: Vec3::ZERO,
            rcs_input: RcsInput::default(),
            attitude: None,
            rcs_empty: false,
            atm: None,
            dock: None,
            warned_docked: false,
            hardpoints: crate::dockcap::hardpoints_for_class(""),
            undock_t: f64::MIN,
            ap: crate::autopilot::Autopilot::default(),
            parking_brake: false,
            throttle: 1.0,
            touchdown_points: Vec::new(),
        }
    }

    /// Vessel attached to the surface at `(lat, lon, alt)` [rad, rad, m];
    /// `rot0` is the body rotation angle at `t = 0` (from
    /// `ephem::Ephemeris::rotation_angle`). State reproduces upstream
    /// InitLanded: `pos = Rz(rot)*ECEF`, `vel = ω ẑ x pos`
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
        // T43 (Orbiter #508): a landed vessel sits on its parking brake.
        s.parking_brake = true;
        s.advect_surface();
        s
    }

    /// Current total mass [kg] (dry + remaining propellant).
    pub fn mass(&self) -> f64 {
        self.config.mass - self.config.fuel_mass + self.fuel
    }

    /// Total Δv spent so far, from the Tsiolkovsky relation
    /// `Δv = Isp*g0*ln(m0/m)` (exhaust velocity x mass-ratio log).
    pub fn delta_v_used(&self) -> f64 {
        let m = self.mass().max(f64::MIN_POSITIVE);
        (self.config.isp_s * G0 * (self.config.mass / m).ln()).max(0.0)
    }

    /// Schedule `(t0, t1)` burn with `dir` attitude (sim seconds).
    pub fn set_burn(&mut self, t0: f64, t1: f64, dir: BurnDir) {
        self.burn = Some((t0, t1, dir));
    }

    /// Enter the Docked state on `partner`, capturing the rigid attachment
    /// from the two vessels' **current (= initial) states**:
    /// `d_off = R_p^T (r_self - r_p)`, `q_off = conj(q_p) * q_self`
    /// (see [`DockLink`]; mirrors upstream building the `SuperVessel` from
    /// the mated ports, `Psys.cpp:444-461`). Call at t=0 only.
    pub fn dock_to(
        &mut self,
        partner: &VesselSim,
        partner_name: &str,
        own_port: &str,
        partner_port: &str,
    ) {
        let (rp, rs) = (partner.state, self.state);
        let d_off = partner.att().to_mat3().tmul(rs.pos - rp.pos);
        let q_off = quat_mul(quat_conj(partner.att()), self.att()).normalized();
        self.warned_docked = false;
        self.dock = Some(DockLink {
            partner: partner_name.to_string(),
            own_port: own_port.to_string(),
            partner_port: partner_port.to_string(),
            d_off,
            q_off,
        });
        self.apply_dock(partner);
    }

    /// Break the dock link: `docked` becomes false and the state last
    /// derived from the partner becomes this vessel's free state (it is
    /// left untouched, so the next `step` integrates it from there).
    /// Arms the T44 recapture lockout (upstream `undock_t`, the
    /// `td.SimT1 > undock_t+1.0` guard in the docking scan,
    /// `Vessel.cpp:7164`).
    pub fn undock(&mut self) {
        self.dock = None;
        self.undock_t = self.t;
    }

    /// T44 capture alignment: snap this vessel onto the partner's port
    /// `pi` with its own port `oi` — port frames coincident, capture axes
    /// anti-parallel, velocity matched. Mirrors upstream `Vessel::Dock`
    /// mode 1/2 ("drag vessel to target position", `Vessel.cpp:2814-2831`)
    /// and mode 3's port snap (`Vessel.cpp:2806-2812`). Call immediately
    /// before [`VesselSim::dock_to`] so the T30 rigid link captures the
    /// aligned geometry (port offsets then carry the mated offset, exactly
    /// as upstream's SuperVessel does).
    pub fn snap_align_to(&mut self, partner: &VesselSim, oi: usize, pi: usize) {
        let (Some(hp_o), Some(hp_p)) = (
            self.hardpoints.get(oi).copied(),
            partner.hardpoints.get(pi).copied(),
        ) else {
            return;
        };
        let rp = partner.state;
        let rp_mat = partner.att().to_mat3();
        // mate frame in the world: partner port basis, capture axis
        // flipped (the mated own-port axis points INTO the partner port).
        let p_basis = crate::dockcap::port_basis(hp_p.dir, hp_p.rot);
        // proper rotation flipping the port Z (det = +1, X held)
        let flip = Mat3::new([1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]);
        let target_world = rp_mat * p_basis * flip;
        let own_basis = crate::dockcap::port_basis(hp_o.dir, hp_o.rot);
        // own body→world: R = target_world * own_port→own_body
        let r_new = target_world * own_basis.transpose();
        let partner_port_world = rp.pos + rp_mat * hp_p.offset;
        self.state.pos = partner_port_world - r_new * hp_o.offset;
        self.state.quat = Some(quat_from_rot(r_new).normalized());
        // co-velocity at the shared port (upstream RPlace to the target
        // velocity, Vessel.cpp:2823)
        self.state.vel = rp.vel;
        self.omega = partner.omega;
    }

    /// True while rigidly docked to a partner.
    pub fn is_docked(&self) -> bool {
        self.dock.is_some()
    }

    /// Re-derive this vessel's state from the (already stepped) partner per
    /// the [`DockLink`] kinematics; a no-op when not docked. The caller owns
    /// the pair: step the partner, then call this on the child (see the
    /// `simulate` dock-pair branch in the CLI).
    pub fn apply_dock(&mut self, partner: &VesselSim) {
        let Some(link) = &self.dock else {
            return;
        };
        let rp = partner.state;
        let r_mat = partner.att().to_mat3();
        let pos = rp.pos + r_mat * link.d_off;
        let vel = rp.vel + r_mat * partner.omega.cross(link.d_off);
        let quat = quat_mul(partner.att(), link.q_off).normalized();
        self.state = BodyState::with_attitude(pos, vel, quat);
        // v0: share the partner's angular rate (see DockLink docs for the
        // upstream body-frame transform this stands in for).
        self.omega = partner.omega;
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
        rot * (-self.config.engine_dir.normalized())
            * (self.config.thrust_n * self.throttle / self.mass())
    }

    fn accel(&self, t: f64, s: BodyState) -> Vec3 {
        // primary at the origin of its own centred frame (exact; frame
        // acceleration from other bodies neglected — see struct shortcut)
        let d = -s.pos;
        let r = d.length_sqr().sqrt();
        let g = d * (self.primary.mu / (r * r * r));
        g + self.thrust_accel(t, s) + self.drag_accel(s) + self.gear_accel(s)
    }

    /// T61 (issue #15): gear contact acceleration for the RK4 stages —
    /// zero unless the vessel DECLARES touchdown points (clamp-path
    /// vessels byte-identical). Being inside the ODE is the point: the
    /// spring/damper then integrates stage-consistently and the static
    /// deflection lands on the analytic `m·g/Σk` with no `d·g·dt/k`
    /// application bias (see the `step` seam comment).
    /// shortcut: stock stiffness/mass ratios need dt ≲ 0.05 s for the
    /// explicit RK4 contact stability (ω₀·dt < 2.8); scenarios declaring
    /// gear must be stepped at fine dt — sub-stepping comes when real
    /// gear specs exist.
    fn gear_accel(&self, s: BodyState) -> Vec3 {
        if self.touchdown_points.is_empty() {
            return Vec3::ZERO;
        }
        let wp = if self.primary.rot_period != 0.0 {
            TAU / self.primary.rot_period
        } else {
            0.0
        };
        crate::touchdown::gear_forces(
            &self.touchdown_points,
            s.quat.unwrap_or_default().to_mat3(),
            s.pos,
            s.vel,
            self.omega,
            self.primary.radius,
            wp,
        )
        .force
            * (1.0 / self.mass())
    }

    /// Aerodynamic drag acceleration (T15, no-op without [`VesselSim::atm`]
    /// or above the atmosphere cut-off, where density is exactly 0):
    ///
    /// `a = −0.5 * ρ(h) * |v_rel| * v_rel * cd * A / m`
    ///
    /// mirroring upstream `Vessel::UpdateAerodynamicForces_OLD`
    /// (`Vessel.cpp:4286-4340`): `F = −v̂_air * cw_cs * dynp` with
    /// `dynp = 0.5*ρ*v_air²` (`Vesselbase.cpp:96`); our `cw_cs` collapses to
    /// the single ballistic `cd*A`.
    ///
    /// `v_rel = v − ω ẑ x r` is the air-relative velocity: the atmosphere
    /// corotates rigidly with the body out to the cap altitude. shortcut:
    /// same rigid-corotation velocity as the T11 ground helper
    /// [`VesselSim::advect_surface`] (`vel = ω ẑ x pos`, upstream
    /// `Vessel.cpp:3566-3569` `vground`) evaluated at the *current radius*
    /// instead of the surface — cf. upstream `airvel_glob = groundvel_glob −
    /// windvel_glob` (`Vesselbase.cpp:70`) with wind ≡ 0. Real upper
    /// atmospheres do not rigidly corotate; upgrade when a wind/thermal model
    /// exists.
    fn drag_accel(&self, s: BodyState) -> Vec3 {
        let Some(atm) = self.atm else {
            return Vec3::ZERO;
        };
        let r = s.pos.norm();
        let rho = atm.density(r - self.primary.radius);
        if rho <= 0.0 || r == 0.0 {
            return Vec3::ZERO; // vacuum or above the density cut-off
        }
        let omega = if self.primary.rot_period != 0.0 {
            TAU / self.primary.rot_period
        } else {
            0.0
        };
        // atmosphere corotation at the current radius (see shortcut above)
        let v_air = s.vel - Vec3::new(-omega * s.pos.y, omega * s.pos.x, 0.0);
        let vs = v_air.norm();
        if vs == 0.0 {
            return Vec3::ZERO;
        }
        let k = 0.5 * rho * self.config.cd * self.config.area_m2 / self.mass();
        v_air * (-k * vs)
    }

    /// Liftoff condition (T15): main-engine thrust acceleration along the
    /// surface normal exceeds local gravity, i.e. the quasi-static contact
    /// normal force `N = m*(g − a_thrust*r̂)` would go ≤ 0 (standard
    /// normal-force-zero condition; centripetal term of a vehicle at rest
    /// with the ground is neglected — documented simplification). Evaluated
    /// with the snap burn attitude, so `BurnDir::Radial` gives exactly
    /// `T/m > g`.
    fn thrust_exceeds_weight(&self, t: f64) -> bool {
        if self.fuel <= 0.0 || self.config.thrust_n <= 0.0 || self.burn.is_none() {
            return false;
        }
        let r = self.state.pos.norm();
        if r == 0.0 {
            return false;
        }
        let r_hat = self.state.pos * (1.0 / r);
        let a_r = self.thrust_accel(t, self.state).dot(r_hat);
        a_r > self.primary.mu / (r * r)
    }

    /// Current body→inertial attitude (`None` state = identity).
    pub fn att(&self) -> Quat {
        self.state.quat.unwrap_or_default()
    }

    /// Autopilot target attitude for the current state, or None. T43: the
    /// [`crate::autopilot`] mode set takes precedence over the legacy
    /// `attitude` field (P/R/H keys keep writing `attitude` unchanged).
    fn attitude_target(&self) -> Option<Quat> {
        if let Some(q) = crate::autopilot::attitude_target(self) {
            return Some(q);
        }
        let target = match self.attitude? {
            AttitudeMode::Hold(q) => q,
            AttitudeMode::Prograde => attitude_for(self.state, BurnDir::Prograde),
            AttitudeMode::Retrograde => attitude_for(self.state, BurnDir::Retrograde),
            AttitudeMode::Radial => attitude_for(self.state, BurnDir::Radial),
            AttitudeMode::Surface { normal, up } => quat_from_rot(look_rot(normal, up)),
        };
        Some(target)
    }

    /// PD attitude command normalised to per-axis RCS levels in [-1, 1]³:
    /// `level_i = clamp(kp*err_i − kd*ω_i)`, `err` the body-frame rotation
    /// vector of `q* ⊗ q_target` (minimal rotation). Zero without a target.
    fn autopilot_levels(&self) -> Vec3 {
        let Some(target) = self.attitude_target() else {
            return Vec3::ZERO;
        };
        let mut qe = quat_mul(quat_conj(self.att()), target);
        if qe.s < 0.0 {
            // minimal-angle branch: -q rotates the same, keep s >= 0
            qe = Quat::new(-qe.v.x, -qe.v.y, -qe.v.z, -qe.s);
        }
        let err = qe.v * 2.0; // small-angle rotation vector
        let cmd = err * self.config.ap_kp - self.omega * self.config.ap_kd;
        Vec3::new(
            cmd.x.clamp(-1.0, 1.0),
            cmd.y.clamp(-1.0, 1.0),
            cmd.z.clamp(-1.0, 1.0),
        )
    }

    /// RCS torque [N*m, body frame] at levels `l` — exactly zero when the
    /// RCS budget is empty (upstream empty-tank thrusters produce zero
    /// force, `Vessel.cpp:1430-1440`).
    pub fn rcs_torque(&self, l: Vec3) -> Vec3 {
        if self.rcs_fuel <= 0.0 {
            return Vec3::ZERO;
        }
        let t = self.config.rcs_thrust_n * self.config.rcs_arm_m;
        Vec3::new(l.x * t, l.y * t, l.z * t)
    }

    /// Main-engine reaction torque about the CoM, body frame:
    /// `main_lever_arm x (−engine_dir * thrust)` while burning (upstream
    /// thruster moment, `Vessel.cpp:1443-1456`); zero for the default
    /// zero lever arm.
    pub fn engine_torque(&self, t: f64) -> Vec3 {
        let arm = self.config.main_lever_arm;
        if arm.length_sqr() == 0.0 {
            return Vec3::ZERO;
        }
        let burning = matches!(self.burn, Some((t0, t1, _)) if t >= t0 && t < t1);
        if !burning || self.fuel <= 0.0 || self.config.thrust_n <= 0.0 {
            return Vec3::ZERO;
        }
        let f_body = -self.config.engine_dir.normalized() * (self.config.thrust_n * self.throttle);
        arm.cross(f_body)
    }

    /// Rotational half of one step at `dt`: Euler equations for the
    /// diagonal inertia tensor, `I ω̇ = τ − ω x (I ω)`, then
    /// `q ← normalise(q + ½*dt*q ⊗ ω_q)` (body-frame ω; see struct docs
    /// for the symplectic caveat). The PD control loop is re-evaluated in
    /// sub-steps of at most 1 s so coarse `step(dt)` (e.g. dt=30 s) keeps
    /// the discrete loop stable. Consumes/drains RCS propellant, latches
    /// `rcs_empty` and updates `rcs_input` to the effective keys.
    fn step_rotation(&mut self, dt_total: f64) {
        // shortcut: fixed 1 s control sub-steps; adaptive (rate-based)
        // step sizing comes only if a real thruster model needs it.
        let n = (dt_total / 1.0).ceil().max(1.0) as usize;
        let dt = dt_total / n as f64;
        for _ in 0..n {
            self.rotation_substep(dt);
        }
    }

    fn rotation_substep(&mut self, dt: f64) {
        let mut levels = if self.attitude.is_some() || self.ap.drives_attitude() {
            self.autopilot_levels()
        } else {
            self.rcs_input.levels()
        };
        if self.rcs_fuel <= 0.0 {
            if levels.length_sqr() > 0.0 {
                self.rcs_empty = true;
            }
            levels = Vec3::ZERO;
        }
        self.rcs_input = RcsInput::from_levels(levels);
        let tau = self.engine_torque(self.t) + self.rcs_torque(levels);
        let i = self.config.inertia_diag;
        let iinv = Vec3::new(1.0 / i.x, 1.0 / i.y, 1.0 / i.z);
        let alpha = (tau - self.omega.cross(i * self.omega)) * iinv;
        self.omega = self.omega + alpha * dt;
        let wq = Quat::new(self.omega.x, self.omega.y, self.omega.z, 0.0);
        let q = self.att();
        let qd = quat_mul(q, wq);
        let h = 0.5 * dt;
        self.state.quat = Some(
            Quat::new(
                q.v.x + qd.v.x * h,
                q.v.y + qd.v.y * h,
                q.v.z + qd.v.z * h,
                q.s + qd.s * h,
            )
            .normalized(),
        );
        // RCS propellant bookkeeping: mdot = Σ|level| * F / (Isp*g0)
        let flow = (levels.x.abs() + levels.y.abs() + levels.z.abs()) * self.config.rcs_thrust_n
            / (self.config.isp_s * G0);
        if flow > 0.0 {
            self.rcs_fuel = (self.rcs_fuel - flow * dt).max(0.0);
            if self.rcs_fuel == 0.0 {
                self.rcs_empty = true;
            }
        }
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
        // v = ω ẑ x r  (matches Vessel.cpp:3566 vground at lat: |v|=ω r cos lat)
        let vel = Vec3::new(-omega * pos.y, omega * pos.x, 0.0);
        self.state = BodyState {
            pos,
            vel,
            quat: self.state.quat,
        };
    }

    /// Advance one step of `dt` seconds.
    pub fn step(&mut self, dt: f64) {
        let _ps = crate::prof::begin(4);
        match self.nav {
            NavMode::Surface => {
                let t0 = self.t;
                self.t += dt;
                {
                    let _pa = crate::prof::begin(5);
                    self.advect_surface();
                }
                // Liftoff release (T15): if the main engine would drive the
                // quasi-static contact normal force N = m*(g − a_r) to ≤ 0,
                // the ground clamp releases and the vessel continues free
                // from the (still exact) surface state.
                if self.thrust_exceeds_weight(t0) {
                    self.nav = NavMode::Orbital;
                }
            }
            NavMode::Orbital => {
                // Docked (T30 v0): kinematic child — state is derived from
                // the partner by the pair owner via [`VesselSim::apply_dock`]
                // after the partner steps; own integration is skipped.
                if self.dock.is_some() {
                    if self.burn_overlap(self.t, dt) > 0.0
                        || self.rcs_input.0 != 0
                        || self.attitude.is_some()
                        || self.ap.kind().is_some()
                    {
                        // F4 (arch audit): step() runs up to dt_sim/10
                        // substeps per frame, so an ungated eprintln
                        // flooded hundreds of stderr lines per frame.
                        if !self.warned_docked {
                            eprintln!(
                                "debug: docked vessel controls ignored (T30 v0: state is partner-derived)"
                            );
                            self.warned_docked = true;
                        }
                    }
                    self.t += dt;
                    return;
                }
                // T43 SPEED hold: the throttle law owns the main engine
                // while engaged (thrust along the live body axis, open-
                // ended burn window; manual burn plans are overridden).
                if let Some(cmd) = self.ap.speed_step(self.state.vel.norm(), dt) {
                    self.throttle = cmd;
                    self.burn = if cmd > 0.0 {
                        Some((self.t, f64::INFINITY, BurnDir::Body))
                    } else {
                        None
                    };
                }
                // T61 (issue #15): gear contact TRANSLATION is integrated
                // as part of the ODE inside `accel` (RK4, stage-consistent
                // — a post-step force application feeds the step's
                // gravity-induced velocity through the damper and biases
                // the static deflection by d·g·dt/k per point). Rotation
                // is stepped separately, so its torque is applied once
                // per step from the PRE-STEP state (upstream evaluates
                // contact at the pre-step state too, Vessel.cpp:
                // 4369-4377). `None` = no declared gear: everything below
                // runs exactly as before.
                let gear_torque = if self.touchdown_points.is_empty() {
                    None
                } else {
                    let _pg = crate::prof::begin(7);
                    let wp = if self.primary.rot_period != 0.0 {
                        TAU / self.primary.rot_period
                    } else {
                        0.0
                    };
                    Some(
                        crate::touchdown::gear_forces(
                            &self.touchdown_points,
                            self.att().to_mat3(),
                            self.state.pos,
                            self.state.vel,
                            self.omega,
                            self.primary.radius,
                            wp,
                        )
                        .torque,
                    )
                };
                // fixed-step RK4 over pos/vel with time-dependent accel
                let _pk = crate::prof::begin(8);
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
                drop(_pk);
                // propellant bookkeeping: mdot = F / (Isp g0) over the part
                // of the step inside the burn window (Tsiolkovsky constant
                // exhaust velocity)
                let burn_dt = self.burn_overlap(self.t, dt);
                if burn_dt > 0.0 {
                    let mdot = self.config.thrust_n / (self.config.isp_s * G0);
                    self.fuel = (self.fuel - mdot * burn_dt).max(0.0);
                }
                // ground support (inelastic clamp + optional friction),
                // released while the thrust-along-normal > weight condition
                // holds (liftoff, T15): with N ≤ 0 the contact is
                // unilaterally inactive, so the clamp must not cancel the
                // outward normal velocity. While in contact the clamp keeps
                // enforcing no-penetration + zero normal velocity (tangential
                // retained) exactly as T11.
                if let Some(tau_w) = gear_torque {
                    // T61: gear torque impulse (body-frame I, matching
                    // `rotation_substep`); translation went through the
                    // RK4 accel stages. No `thrust_exceeds_weight` gate
                    // is needed with gear: the force is unilateral and
                    // vanishes on contact loss, so liftoff falls out of
                    // the physics (that threshold only patched the
                    // clamp's unphysical rigidity).
                    let tb = self.att().to_mat3().transpose() * tau_w;
                    let i = self.config.inertia_diag;
                    self.omega = self.omega + Vec3::new(tb.x / i.x, tb.y / i.y, tb.z / i.z) * dt;
                } else if !self.thrust_exceeds_weight(self.t) {
                    let _pc = crate::prof::begin(9);
                    self.state = ground_contact(
                        self.state,
                        self.primary.radius,
                        dt,
                        self.friction_mu,
                        self.primary.mu,
                    );
                }
                // T43 parking brake (Orbiter #508): while engaged and in
                // ground contact, an ideal static-friction clamp pins the
                // vessel to the co-rotating ground — slip up to
                // BRAKE_MAX_SLIP is annihilated (velocity set exactly to
                // the ground velocity) and rotation is frozen (omega zero,
                // rotation step skipped): a landed vessel under RCS torque
                // neither slides nor tumbles. Beyond the slip limit, or
                // while thrust exceeds weight (liftoff), the brake holds
                // nothing — same unilateral-contact logic as the clamp.
                // shortcut: upstream models wheel brakes as a transient
                // per-frame deceleration in its landing-gear physics (no
                // persistent static clamp, no scn token — grep of the ref
                // tree `Src/ Config/ Scenarios/` for PARKING/BRAKE hits
                // only the DG *airbrake*, AerodynSubsys.cpp:332); this is
                // our corrected, stateful equivalent.
                let _pb = crate::prof::begin(10);
                let brake_hold = self.parking_brake && {
                    let r = self.state.pos.norm();
                    let contact = r <= self.primary.radius * (1.0 + 1e-9)
                        && !self.thrust_exceeds_weight(self.t);
                    let omega = if self.primary.rot_period != 0.0 {
                        TAU / self.primary.rot_period
                    } else {
                        0.0
                    };
                    let v_ground =
                        Vec3::new(-omega * self.state.pos.y, omega * self.state.pos.x, 0.0);
                    contact
                        && (self.state.vel - v_ground).norm() <= crate::autopilot::BRAKE_MAX_SLIP
                };
                if brake_hold {
                    let omega = if self.primary.rot_period != 0.0 {
                        TAU / self.primary.rot_period
                    } else {
                        0.0
                    };
                    self.state.vel =
                        Vec3::new(-omega * self.state.pos.y, omega * self.state.pos.x, 0.0);
                    // Attitude: the pinned hull rides the CO-ROTATING
                    // ground, so with no control input omega is re-baselined
                    // to the ground spin expressed in body frame (R^T ω ẑ =
                    // z-column of the body->inertial matrix) — the kinematic
                    // integrator then carries the quat with the ground,
                    // killing the heading creep of a frozen-in-ECI quat.
                    // While a control input is HELD, omega evolves freely
                    // (pilot arrows/autopilot behave as in flight); on
                    // release the next frame re-baselines and any residual
                    // body rate dies (no ground tumble).
                    let r = self.att().to_mat3();
                    let spin = Vec3::new(r.m[0][2], r.m[1][2], r.m[2][2]) * omega;
                    let levels = if self.attitude.is_some() || self.ap.drives_attitude() {
                        self.autopilot_levels()
                    } else {
                        self.rcs_input.levels()
                    };
                    let holding = self.rcs_fuel > 0.0 && levels.length_sqr() > 0.0;
                    if !holding {
                        self.omega = spin;
                    }
                }
                drop(_pb);
                // rotational dynamics (T14), torques evaluated at step-start t.
                // Runs under brake_hold too — the omega re-baseline above is
                // what pins attitude, not skipping the step.
                {
                    let _pr = crate::prof::begin(6);
                    self.step_rotation(dt);
                }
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
            "mu g dt ~ 4.87 m/s"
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
    fn quat_mul_matches_matrix_product() {
        let a = Quat::from_axis_angle(Vec3::X, 0.7);
        let b = Quat::from_axis_angle(Vec3::new(0.2, -0.9, 0.4).normalized(), -1.1);
        let m = quat_mul(a, b).to_mat3();
        let e = a.to_mat3().mat_mul(b.to_mat3());
        for v in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(1.0, -2.0, 0.5)] {
            assert!(((m * v) - (e * v)).norm() < 1e-12);
        }
        assert!(((quat_mul(quat_conj(a), a).to_mat3() * Vec3::X) - Vec3::X).norm() < 1e-12);
    }

    #[test]
    fn manual_rcs_torque_spins_omega_quat_and_burns_fuel() {
        let mut sim = VesselSim::orbital(
            VesselConfig::default(),
            earth(),
            BodyState::new(Vec3::new(7.0e6, 0.0, 0.0), Vec3::new(0.0, 7546.0, 0.0)),
        );
        sim.rcs_input = RcsInput(RcsInput::UP);
        for _ in 0..10 {
            sim.step(0.1);
        }
        // I_z = 1e6 (default), tau = 4000 N * 10 m -> alpha = 0.04 rad/s^2
        let alpha = 4_000.0 * 10.0 / 1.0e6;
        assert!(
            (sim.omega.z - alpha * 1.0).abs() < 1e-12,
            "omega {:?}",
            sim.omega
        );
        assert_eq!(sim.omega.x, 0.0);
        assert_eq!(sim.omega.y, 0.0);
        let q = sim.state.quat.expect("attitude written");
        assert!((q.norm() - 1.0).abs() < 1e-12);
        // integrated yaw ~ trapezoid 0.5*alpha*t^2 (Euler is slightly high)
        let yaw = 2.0 * q.v.z.atan2(q.s);
        let ideal = 0.5 * alpha * 1.0;
        assert!(
            yaw > ideal && yaw - ideal < 0.15 * ideal,
            "yaw {yaw} vs {ideal}"
        );
        // fuel: mdot = 1 level * 4000/(300 g0) for 1 s
        let mdot = 4_000.0 / (300.0 * G0);
        assert!((sim.rcs_fuel - (1_000.0 - mdot)).abs() < 1e-6);
        // RCS torque is pure couple: no translational effect already
        // asserted by the untouched T11 translational tests (lever 0, zero RCS force).
    }

    #[test]
    fn rcs_empty_gives_exactly_zero_torque_and_latches_flag() {
        let cfg = VesselConfig {
            rcs_mass_kg: 1.0,
            ..Default::default()
        };
        let mut sim = VesselSim::orbital(
            cfg,
            earth(),
            BodyState::new(Vec3::new(7.0e6, 0.0, 0.0), Vec3::new(0.0, 7546.0, 0.0)),
        );
        sim.rcs_input = RcsInput(RcsInput::UP);
        let mut empty_at = None;
        for i in 0..400 {
            sim.step(1.0);
            if sim.rcs_empty && empty_at.is_none() {
                empty_at = Some(i);
            }
        }
        assert!(empty_at.is_some(), "flag never latched");
        assert_eq!(sim.rcs_fuel, 0.0);
        assert_eq!(sim.rcs_torque(Vec3::new(1.0, 1.0, 1.0)), Vec3::ZERO);
        let w = sim.omega;
        sim.step(1.0);
        assert_eq!(sim.omega, w, "omega changed with empty tank");
    }

    #[test]
    fn landed_surface_state_matches_ground_velocity() {
        // equator, rot0 = 0: pos = (Re,0,0), |v| = 2π Re / sidereal day ~ 465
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
