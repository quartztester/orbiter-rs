// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T19 — AGC external TCP bridge.
//!
//! NASSP protocol discovery + a std-only server that lets an external tool
//! (the "external Rust AGC" of PLAN.md M5, or scripted test clients) drive a
//! [`physics::VesselSim`] over TCP. See [`protocol`] for the wire format,
//! its provenance from NASSP `src_sys/dsky.cpp` (DSKYOut), and the documented
//! subset/extension split.

pub mod protocol;
pub mod server;
pub mod yaagc;

pub use protocol::{decode, decode_nassp, encode, encode_nassp, Command, Msg, ProtoError, Value};
pub use server::{apogee_radius, perigee_radius, AgcServer, ServerOptions, SessionEnd};
pub use yaagc::{AgcYaagcLink, DskyDisplay, DEFAULT_DSKY_ADDR};
