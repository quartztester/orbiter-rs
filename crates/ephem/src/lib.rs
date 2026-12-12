// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! `ephem`: self-contained ephemeris crate (deps: obcore math + planetary
//! registry only).
//!
//! * [`vsop87`] — data-driven truncated VSOP87B series with embedded real
//!   coefficients for Mercury..Neptune (from the Orbiter reference tree's
//!   `Src/Celbody/Vsop87/Data/Vsop87B_*.dat`).
//! * [`bodies`] — [`bodies::Ephemeris`]: name-keyed heliocentric position
//!   (metres, ecliptic J2000) and sidereal rotation angle, wired to
//!   `planetary::sol()` radii/mu.
//! * [`ground`] — sphere-approximation geodetic -> ECEF -> equatorial ECI.

pub mod bodies;
pub mod ground;
pub mod luna;
#[rustfmt::skip]
mod luna_data;
pub mod spk;
#[rustfmt::skip]
mod vsop87_data;
pub mod vsop87;
pub mod vsop87e;

pub use bodies::Ephemeris;
pub use vsop87::Term;
