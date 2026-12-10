// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! planetary — Orbiter planetary configuration and the built-in Sol registry.
//!
//! Modules:
//! - [`bodycfg`] — legacy `Body.cfg` parser (`BEGIN_BODY <name>` / `END_BODY`)
//! - [`atm`]     — passthrough parser for celestial-body `*.atm.cfg` files
//! - [`atmosphere`] — piecewise-exponential "2006 Edition" static
//!   atmospheres (Earth/Venus/Mars/Titan) for the physics drag model
//! - [`sol`]     — built-in Sol system (Sun + planets + major moons) and
//!   circular-orbit helpers on top of `obcore::KeplerElements`
//!
//! Format of record: the Orbiter 2016 legacy `Body.cfg` distributed with that
//! release. The upstream master snapshot in `orbiter-ref/` has no Body.cfg
//! (bodies moved to `Src/Celbody/*/Config/*.cfg`), so
//! `tests/fixtures/body_sample.cfg` reproduces the legacy syntax with values
//! transcribed from the master per-body cfg files (source lines cited there
//! and in [`sol`]). shortcut: when a real upstream 2016 Body.cfg lands in
//! tests/fixtures/ it becomes the golden fixture.

#![forbid(unsafe_code)]

pub mod atm;
pub mod atmosphere;
pub mod bodycfg;
pub mod error;
pub mod sol;

pub use atm::{AtmEntry, AtmValue, ParsedAtm};
pub use atmosphere::{for_body as atmosphere_for_body, AtmLayer, BodyAtmosphere};
pub use bodycfg::{parse_file as parse_body_file, parse_str as parse_body_str, BodyDef};
pub use error::BodyError;
pub use sol::{circular_orbit_period, sol, Body, PlanetarySystem};
