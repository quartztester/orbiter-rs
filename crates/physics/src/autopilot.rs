// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T43 (Orbiter #3): the DG autopilot mode set, corrected per the anti-
//! oscillation intent of Orbiter #755 / fix PR 758.
//!
//! Upstream reference status (ref tree = 2024 open-source release, grep
//! `Src/` for `APR_`, `Autopilot`, `SetAPMode`, `clbkAPParams`: **no
//! hits**). The generic Orbiter core autopilot (`Autopilot.cpp` /
//! `APR_ATT_HOLD..APR_LEVEL_HOLD`, the code PR 758 patches) is *not*
//! shipped in the open-source tree — so per repo rule the modes below are
//! OUR corrected control laws, anchored only on what the ref tree does
//! ship:
//!
//! - nav-mode vocabulary (`KILLROT/HLEVEL/PROGRADE/RETROGRADE/NORMAL/
//!   ANTINORMAL/HOLDALT` exclusive-mode switch):
//!   `Src/Orbiter/Vessel.cpp:3700-3735` (`Vessel::SetNavMode`).
//! - the only shipped altitude-hold law is the hover-navmode law
//!   `Vessel::HoverHoldAltitude` (`Src/Orbiter/Vessel.cpp:4092-4118`),
//!   engaged at `Vessel.cpp:4052-4054`. It is a **vertical-velocity
//!   cascade**: altitude error only enters as a vspd setpoint
//!   (`vh_tgt = -dh*0.1`, line 4107), damping comes from a per-step
//!   finite-differenced acceleration (`ah = (vh - hoverhold.valt)/dt`,
//!   line 4104) and levels are integrated incrementally
//!   (`IncThrusterGroupLevel`, line 4117). Through a pitch-authority
//!   loop (altitude is a double integral of pitch) that structure is two
//!   integrators cascaded with the only damping term being a noisy
//!   derivative sample — the mechanism Orbiter #335 reports oscillating
//!   ("HOLD ALT broken") and which our law below removes: our outer loop
//!   is a PD on (altitude error, altitude rate) with gravity/curvature
//!   trim and P-term pre-saturation, the rate term entering directly as
//!   the flight-path angle, no differencing, no inner velocity loop.
//! - DG hover hold target handling (`HoverSubsys.cpp:351-353` delegates
//!   ALT hold to the vessel navmode; `:404-415` re-latches the target on
//!   mode switch) — our `toggle_ap` likewise latches the *current* value
//!   at engagement, the same no-jump rule.
//!
//! Speed hold (Orbiter #755 throttle chatter / PR 758): proportional
//! throttle law with an explicit target deadband (command frozen inside
//! it — upstream's chatter is the level dithering through the zero-error
//! point), an integrator with a hard clamp **and** a freeze while the
//! output is saturated in the error direction (anti-windup), and a
//! hysteresis so re-entry into the band cannot flip-flop the law.
//!
//! Heading hold (Orbiter #755 heading oscillation / PR 758): the bank
//! command is proportional to the (shortest-arc) heading error and the
//! attitude PD's derivative term (`ap_kd`, `vessel.rs`) supplies the rate
//! damping the upstream loop lacked. Coordinated-turn *intent* is kept as
//! the bank cue; shortcut: no lift model exists in this physics (see
//! `VesselSim::drag_accel` docs), so turning is done by steering the nose
//! with the damped attitude PD — the bank angle is the coordination cue,
//! not the lifting force. Documented divergence from upstream physics.
//!
//! LVLH (`Orbiter #433`, ISS had no LVLH hold): attitude-only frame hold,
//! body `+X` to local vertical (zenith), body `+Z` nose prograde. The
//! issue text says "body +Z to local vertical", but our body `+Z` IS the
//! nose (`vessel.rs:59-62` engine convention, Orbiter nose axis), and the
//! same sentence demands "nose prograde" — the LVLH vertical constraint
//! therefore lands on the body up axis `+X` (the `look_rot` hint axis,
//! `vessel.rs:328-347`, precedent `AttitudeMode::Surface`).

use obcore::{Quat, Vec3};

use crate::vessel::{look_rot, quat_from_rot, quat_mul, VesselSim};

/// Bank command gain [rad bank / rad heading error].
pub const BANK_KP: f64 = 0.25;
/// Bank command limit [rad] (~34°, coordinated-turn cue clamp).
pub const BANK_MAX: f64 = 0.6;
/// Altitude-hold P gain [rad pitch / m altitude error].
pub const ALT_KP: f64 = 2.0e-4;
/// Altitude-hold D gain [rad pitch / (m/s)] — damping via altitude rate
/// (flight-path angle), replacing upstream's differenced-acceleration
/// path (see module docs, ref Vessel.cpp:4104). Lightly damped by design
/// (the P-pre-saturation and curvature trim, not heavy D, carry the
/// #335 anti-oscillation duty); tuned on the closed loop so the capture
/// is underdamped-but-decaying with no limit cycle at 1 s control steps.
pub const ALT_KD: f64 = 3.0e-4;
/// Altitude-hold flight-path-angle command limit [rad].
pub const GAMMA_MAX: f64 = 0.35;
/// Altitude-hold P-term pre-saturation [rad] (see `attitude_target`).
pub const ALT_P_MAX: f64 = 0.1;
/// Speed-hold proportional gain [throttle / (m/s)].
pub const SPD_KP: f64 = 0.02;
/// Speed-hold integral gain [throttle / (m/s·s)].
pub const SPD_KI: f64 = 3.0e-4;
/// Speed-hold deadband [m/s]: inside it the command and integrator are
/// frozen (PR 758 chatter cure).
pub const SPD_BAND: f64 = 1.0;
/// Speed-hold deadband exit [m/s] (hysteresis: enter at BAND, leave only
/// beyond this — a band with no hysteresis re-triggers chatter).
pub const SPD_BAND_EXIT: f64 = 3.0;
/// Speed-hold integrator clamp [throttle]. Corrected from the initial
/// 1.0: a bias clamp at full authority lets a wound-up integrator hold
/// throttle open long past the target (runaway overshoot) — the bias only
/// needs to cover the steady-state loss (drag/gravity), so 0.25.
pub const SPD_IMAX: f64 = 0.25;
/// Parking-brake static clamp [m/s]: slip beyond this releases the brake
/// (ideal static-friction limit, cf. the T15 Coulomb model in
/// `VesselSim`'s `ground_contact`, `vessel.rs:380-409`).
pub const BRAKE_MAX_SLIP: f64 = 0.5;

/// Which autopilot a toggle key selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApKind {
    Att,
    Heading,
    Alt,
    Speed,
    Lvlh,
}

/// Active autopilot mode. Single-select like upstream's exclusive
/// nav-modes (`Vessel::SetNavMode`, ref `Vessel.cpp:3706-3725`); `Off`
/// returns control to manual RCS / manual throttle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ApMode {
    /// Manual (no AP).
    Off,
    /// Hold the attitude latched at engagement (the classic ATT HOLD).
    AttHold { q: Quat },
    /// Hold a local compass heading [rad, clockwise from local north].
    Heading { target: f64 },
    /// Hold altitude above the primary surface [m] with a pitch PD.
    AltHold { target: f64 },
    /// Hold the primary-frame speed [m/s] with the throttled main engine.
    Speed { target: f64 },
    /// LVLH frame: body +X to local vertical, nose prograde (ISS hold).
    Lvlh,
}

/// Autopilot state machine; the attitude laws feed the existing damped
/// attitude PD (`VesselSim::autopilot_levels`, `ap_kp`/`ap_kd`), only the
/// speed law carries integrator state.
#[derive(Clone, Copy, Debug)]
pub struct Autopilot {
    pub mode: ApMode,
    /// Current speed-hold throttle command 0..1 (also `VesselSim::throttle`
    /// while engaged; exposed for HUD/chatter assertions).
    pub cmd: f64,
    /// Speed-hold integrator state (clamped to ±`SPD_IMAX`).
    pub integ: f64,
    /// Deadband latch (hysteresis state).
    pub in_band: bool,
}

impl Default for Autopilot {
    fn default() -> Self {
        Autopilot {
            mode: ApMode::Off,
            cmd: 0.0,
            integ: 0.0,
            in_band: false,
        }
    }
}

/// Wrap to (−π, π].
pub fn wrap_pi(a: f64) -> f64 {
    (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

/// Local east/north/up frame at the vessel position (spin-axis based
/// north; pole-degenerate fallback to any horizontal axis).
fn enu(sim: &VesselSim) -> (Vec3, Vec3, Vec3) {
    let up = sim.state.pos.normalized();
    let mut n = Vec3::Z - up * up.z;
    if n.length_sqr() < 1e-18 {
        n = Vec3::X - up * up.x;
    }
    let north = n.normalized();
    // ENU must be right-handed: east = north x up. `up x north` is WEST —
    // the mirrored east made heading_of/Heading-hold a mirrored compass
    // (target east nosed the vessel west); every in-repo test measured
    // heading through the same flipped basis, so none caught it.
    let east = north.cross(up);
    (east, north, up)
}

/// Current nose heading [rad clockwise from local north] (horizontal
/// projection of the body +Z axis).
pub fn heading_of(sim: &VesselSim) -> f64 {
    let (east, north, up) = enu(sim);
    let nose = sim.att().to_mat3() * Vec3::Z;
    let h = nose - up * nose.dot(up);
    h.dot(east).atan2(h.dot(north))
}

/// Autopilot attitude target for the current mode (attitude-law modes
/// only; `None` for Off/Speed — Speed leaves attitude where the user left
/// it). Recomputed every control substep from the live state.
pub fn attitude_target(sim: &VesselSim) -> Option<Quat> {
    let q = match sim.ap.mode {
        ApMode::AttHold { q } => q,
        ApMode::Heading { target } => {
            let (east, north, up) = enu(sim);
            // Shortest-arc error → banked, coordinated-turn-intent nose
            // target toward the heading line (PR 758 damping is the
            // attitude PD's kd acting on this slowly-moving target).
            let err = wrap_pi(target - heading_of(sim));
            let bank = (BANK_KP * err).clamp(-BANK_MAX, BANK_MAX);
            let dir = north * target.cos() + east * target.sin();
            let level = quat_from_rot(look_rot(dir, up));
            // Roll about the world nose axis; +angle rolls the body top
            // (+X) toward body-left (+Y = nose x up), so bank *right*
            // (toward a target right of the nose) is negative.
            quat_mul(Quat::from_axis_angle(dir, -bank).normalized(), level)
        }
        ApMode::AltHold { target } => {
            let r = sim.state.pos.norm();
            let up = sim.state.pos * (1.0 / r);
            let alt = r - sim.primary.radius;
            let rdot = sim.state.vel.dot(up);
            // Gravity-trim + trajectory-curvature feedforward, then PD on
            // (altitude error, altitude rate); the rate term is direct
            // measurement, no differencing (the #335 oscillation path,
            // see module docs). The trim is OUR necessary addition: with
            // thrust-vector altitude control (no lift model) the steady
            // vertical balance of the level path is
            // `a*sin(gamma) = g - vh^2/r`, so a bias-free PD has NO
            // equilibrium and the vessel sinks through (or, past orbital
            // speed, climbs through) the target — upstream avoids this
            // only by its hover-group velocity cascade (ref
            // `Vessel.cpp:4092-4118`), the very law #335 reports broken.
            let g = sim.primary.mu / (r * r);
            let vh = (sim.state.vel - up * rdot).norm();
            // engine AVAILABILITY (not the live throttle): during coast
            // frames of a bang-bang throttle the trim must stay continuous.
            let a_t = sim.config.thrust_n.max(0.0) / sim.mass();
            let trim = ((g - vh * vh / r) / a_t.max(f64::MIN_POSITIVE))
                .clamp(-GAMMA_MAX.sin(), GAMMA_MAX.sin())
                .asin();
            // P-term pre-saturation (part of the #335 cure): a saturated
            // outer loop feeds the loop its full authority for minutes —
            // that is the large-phase oscillation; capping it bounds the
            // demanded climb rate (~100 m/s at the default gains) and
            // keeps the law inside its linear regime.
            let p_term = (ALT_KP * (target - alt)).clamp(-ALT_P_MAX, ALT_P_MAX);
            let gamma = (trim + p_term - ALT_KD * rdot).clamp(-GAMMA_MAX, GAMMA_MAX);
            let mut horiz = sim.state.vel - up * rdot;
            if horiz.length_sqr() < 1e-12 {
                let nose = sim.att().to_mat3() * Vec3::Z;
                horiz = nose - up * nose.dot(up);
            }
            let horiz = horiz.normalized();
            let dir = horiz * gamma.cos() + up * gamma.sin();
            quat_from_rot(look_rot(dir, up))
        }
        ApMode::Lvlh => {
            // LVLH frame: body +X to local vertical, nose (+Z) prograde.
            let up = sim.state.pos.normalized();
            let mut fwd = sim.state.vel;
            if fwd.length_sqr() < 1e-12 {
                return None;
            }
            // Remove any pitch: nose travels the local horizontal.
            fwd = (fwd - up * fwd.dot(up)).normalized();
            quat_from_rot(look_rot(fwd, up))
        }
        ApMode::Off | ApMode::Speed { .. } => return None,
    };
    Some(q)
}

impl Autopilot {
    /// The kind of the active mode (`None` = Off).
    pub fn kind(&self) -> Option<ApKind> {
        match self.mode {
            ApMode::Off => None,
            ApMode::AttHold { .. } => Some(ApKind::Att),
            ApMode::Heading { .. } => Some(ApKind::Heading),
            ApMode::AltHold { .. } => Some(ApKind::Alt),
            ApMode::Speed { .. } => Some(ApKind::Speed),
            ApMode::Lvlh => Some(ApKind::Lvlh),
        }
    }

    /// True while the AP needs the attitude PD (everything but Speed).
    pub fn drives_attitude(&self) -> bool {
        !matches!(self.mode, ApMode::Off | ApMode::Speed { .. })
    }

    /// One speed-hold law step: returns the new throttle command 0..1
    /// while in `Speed` mode, `None` otherwise. Deadband freeze +
    /// integrator clamp + saturation freeze = PR 758 anti-chatter intent
    /// (see module docs).
    pub fn speed_step(&mut self, v: f64, dt: f64) -> Option<f64> {
        let ApMode::Speed { target } = self.mode else {
            return None;
        };
        let err = target - v;
        // Deadband with hysteresis: inside, command AND integrator frozen
        // — no reversals, i.e. no throttle chatter by construction.
        self.in_band = if self.in_band {
            err.abs() <= SPD_BAND_EXIT
        } else {
            err.abs() <= SPD_BAND
        };
        if self.in_band {
            return Some(self.cmd);
        }
        // Anti-windup: integrate, then undo if the output sits saturated
        // in the error direction (clamped integrator + freeze).
        let mut integ = (self.integ + SPD_KI * err * dt).clamp(-SPD_IMAX, SPD_IMAX);
        let cmd = SPD_KP * err + integ;
        if (cmd > 1.0 && err > 0.0) || (cmd < 0.0 && err < 0.0) {
            integ = self.integ;
        }
        self.integ = integ;
        self.cmd = (SPD_KP * err + integ).clamp(0.0, 1.0);
        Some(self.cmd)
    }

    /// HUD label `"<MODE> tgt <val>"` (`None` = Off; painted as
    /// `AP <label>` by the app HUD).
    pub fn hud_label(&self) -> Option<String> {
        const RAD_TO_DEG: f64 = 180.0 / std::f64::consts::PI;
        match self.mode {
            ApMode::Off => None,
            ApMode::AttHold { .. } => Some("ATT HOLD".to_string()),
            ApMode::Heading { target } => {
                let d = (target * RAD_TO_DEG).rem_euclid(360.0);
                Some(format!("HEADING tgt {d:.0}\u{00b0}"))
            }
            ApMode::AltHold { target } => Some(format!("ALT HOLD tgt {target:.0} m")),
            ApMode::Speed { target } => Some(format!("SPEED tgt {target:.0} m/s")),
            ApMode::Lvlh => Some("LVLH".to_string()),
        }
    }
}

/// Engage/disengage one AP: latches the **current** value of the held
/// quantity as the target at engagement (no-jump rule, mirroring the DG
/// hover-hold re-latch on mode switch, ref `HoverSubsys.cpp:404-415`);
/// engaging the already-active mode disengages (upstream's exclusive
/// nav-mode semantics, `Vessel::SetNavMode`, `Vessel.cpp:3706-3725`).
pub fn toggle_ap(sim: &mut VesselSim, kind: ApKind) {
    if sim.ap.kind() == Some(kind) {
        sim.ap = Autopilot::default();
        return;
    }
    sim.ap.integ = 0.0;
    sim.ap.in_band = false;
    sim.ap.mode = match kind {
        ApKind::Att => ApMode::AttHold { q: sim.att() },
        ApKind::Heading => ApMode::Heading {
            target: heading_of(sim),
        },
        ApKind::Alt => ApMode::AltHold {
            target: sim.state.pos.norm() - sim.primary.radius,
        },
        ApKind::Speed => ApMode::Speed {
            target: sim.state.vel.norm(),
        },
        ApKind::Lvlh => ApMode::Lvlh,
    };
}

/// Cycle order for the single AP key (`N`): classic-DG zone order with
/// LVLH last (issue #3 mode set).
pub const AP_CYCLE: [ApKind; 5] = [
    ApKind::Att,
    ApKind::Heading,
    ApKind::Alt,
    ApKind::Speed,
    ApKind::Lvlh,
];

/// Advance the AP one step around [`AP_CYCLE`] from the active mode
/// (`Off -> Att -> ... -> Lvlh -> Off`).
pub fn cycle_ap(sim: &mut VesselSim) {
    match sim.ap.kind() {
        None => toggle_ap(sim, AP_CYCLE[0]),
        Some(k) => {
            let i = AP_CYCLE.iter().position(|c| *c == k).unwrap_or(0);
            // Lvlh is last: the next press disengages (wrap to Off)
            if i + 1 == AP_CYCLE.len() {
                sim.ap = Autopilot::default();
            } else {
                toggle_ap(sim, AP_CYCLE[i + 1]);
            }
        }
    }
}
