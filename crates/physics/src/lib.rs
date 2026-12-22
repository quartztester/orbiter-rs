// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! physics — Keplerian + Newtonian orbit propagators for orbiter-rs.
//!
//! Mirrors Orbiter's two translational propagation modes
//! (`Orbiter.cpp` `TimeStep` → vessel `TimeStepEC` loop):
//! - [`newton`] — point-mass Newtonian n-body-accelerated-by-celestial-bodies
//!   integration with fixed-step RK4 (`Orbiter` equivalent: numerical
//!   integration of `oapi->gc` gravity, see `IntegrateGravity`-style loops).
//! - [`kepler`] — closed-form two-body propagation of [`obcore::KeplerElements`]
//!   (Orbiter keeps vessels in Kepler state until perturbed).
//!
//! The Kepler↔Newtonian switch is exposed as plain functions:
//! [`kepler::propagate`] (elements → state), [`kepler::state_to_kepler`]
//! (state → elements), [`newton::step`] (state → state).
//!
//! Other modules:
//! - [`clock`]  — [`clock::SimTime`] simulation clock on top of [`obcore::Mjd`]
//! - [`bridge`] — [`bridge::initial_states`]: `scn::Scenario` +
//!   `planetary::sol()` (+ `ephem` surface frames) → initial
//!   [`obcore::BodyState`] per vessel.
//! - [`vessel`] — T11 flight model: thrusters + Isp fuel, navmode attitude
//!   targeting, ground contact/support, surface-attached (landed) frames.
//!   T14 adds rigid-body attitude (Euler + quaternion), RCS thruster model
//!   with propellant, and a headless attitude autopilot.
//! - [`orbital`] — T25 classical elements from a focus-vessel state vector
//!   (HUD/MFD orbit readout): [`orbital::kepler_elements`].
//! - [`persist`] — T14 scenario save/load: [`persist::to_scn_text`] writes
//!   a `.scn` the `scn` crate parses back; [`persist::from_scn_text`]
//!   rebuilds vessels through the bridge path.
//!
//! Units throughout: ECI metres, metres/second, seconds, `mu` in m^3/s^2.

#![forbid(unsafe_code)]

pub mod autopilot;
pub mod bridge;
pub mod clock;
pub mod dockcap;
pub mod kepler;
pub mod newton;
pub mod orbital;
pub mod persist;
pub mod prof;
pub mod touchdown;
pub mod vessel;

pub use autopilot::{cycle_ap, toggle_ap, ApKind, ApMode, Autopilot};
pub use bridge::initial_states;
pub use clock::SimTime;
pub use dockcap::{
    capture_check, hardpoints_for_class, DockDecision, Hardpoint, HardpointGeom, RejectReason,
    WorldHardpoint,
};
pub use orbital::{kepler_elements, OrbitalElements};
pub use persist::{from_scn_text, to_scn_text};
pub use vessel::{
    scan_dock_capture, AttitudeMode, BurnDir, DockEvent, DockLink, NavMode, Primary, RcsInput,
    VesselConfig, VesselSim, UNDOCK_LOCKOUT_S,
};
