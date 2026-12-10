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
//!
//! Units throughout: ECI metres, metres/second, seconds, `mu` in m^3/s^2.

#![forbid(unsafe_code)]

pub mod bridge;
pub mod clock;
pub mod kepler;
pub mod newton;
pub mod vessel;

pub use bridge::initial_states;
pub use clock::SimTime;
pub use vessel::{BurnDir, NavMode, Primary, VesselConfig, VesselSim};
