// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! obcore — core math and time types for the orbiter-rs rewrite.
//!
//! Modules:
//! - [`vec3`]  — f64 3-vector
//! - [`mat3`]  — f64 3x3 matrix (row-major), Orbiter Vecmat.cpp conventions
//! - [`time`]  — Modified Julian Date system (epoch 17-Nov-1858)
//! - [`kepler`] — Keplerian orbital elements
//! - [`state`] — body state vectors (+ optional attitude quaternion)

#![forbid(unsafe_code)]

pub mod kepler;
pub mod mat3;
pub mod state;
pub mod time;
pub mod vec3;

pub use kepler::{KeplerElements, StateError};
pub use mat3::Mat3;
pub use state::{BodyState, Quat};
pub use time::Mjd;
pub use vec3::Vec3;
