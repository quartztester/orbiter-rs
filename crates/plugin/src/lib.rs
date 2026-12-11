// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T23 — M4 native plugin host.
//!
//! Loads in-process native plugins over the [`plugin_api`] vtable ABI and
//! binds the per-tick [`plugin_api::HostApi`] callbacks to a
//! [`physics::VesselSim`]. Commands (`set_throttle`, `set_attitude`)
//! accumulate during a `tick` and are applied at the step boundary, then the
//! sim advances — the same command-application pattern as the AGC TCP/UDP
//! bridge (`agc::server`), minus the socket.
//!
//! ## Unsafe policy (task requirement (e))
//! `#![deny(unsafe_code)]` at this crate root: the *only* `unsafe` in this
//! crate lives in [`loader`] (one `#![allow(unsafe_code)]` module). Every
//! unsafe block there carries a SAFETY comment. [`host`] and every test are
//! plain safe Rust — if someone adds `unsafe` elsewhere the crate fails to
//! compile, which is the assertion.
//!
//! See `README.md` for when to use this in-process ABI vs the AGC TCP/UDP
//! bridge (trust-boundary discussion).

#![deny(unsafe_code)]

pub mod host;
pub mod loader;

pub use host::PluginHost;
pub use loader::{load, load_with, LoadError, Plugin};
pub use plugin_api::{AbiAttitudeMode, ABI_MAGIC, ABI_VERSION};
