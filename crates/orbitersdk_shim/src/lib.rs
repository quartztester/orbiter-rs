// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T62 — Orbitersdk shim (issue #24): C++ addons work by SOURCE-LEVEL
//! RECOMPILATION against the vendored headers in `include/`, not DLL
//! emulation. Because addons recompile as native `.so`, there is no
//! MSVC-ABI constraint: the vtable layout is whatever our headers say; the
//! only contract is source compatibility + this crate's own C ABI
//! (`include/orbitersdk_shim_abi.h`, magic/version-gated like
//! [`plugin_api`] — magic `0x4F534850`, version 1).
//!
//! # Architecture
//! - `include/` — vendored/compat headers (provenance: `include/LICENSE-PROVENANCE.md`).
//! - `src/shim.cpp` — VESSEL4 base + 2010-era `oapi*` free functions as
//!   thunks over the [`ShimHostFunctions`] table (compiled by build.rs as a
//!   smoke test, linked into each addon `.so` by `scripts/build_addon.sh`).
//! - [`loader`] — the ONE unsafe island of this crate (same pattern as
//!   `crates/plugin/src/loader.rs`): dlopen/dlsym + typed shim-entry calls.
//!   `lib.rs` and every test are plain safe Rust.
//! - [`registry`] — safe host facade: scan `/Addon/*.so`, register vessel
//!   classes, drive instances; the lookup that misses the built-in class
//!   tables consults [`registry::AddonRegistry::classes`].
//! - [`physics_bridge`] — addon-reported caps → [`physics::VesselConfig`].
//!
//! # Shim coverage table (v0) — implemented vs warn-once stub
//! Every stub warns once through the host log channel and returns a
//! documented default — it never silently lies. Symbols NOT listed are not
//! declared at all: 2010-era SSV code using them fails at COMPILE time here,
//! which is the honest "unimplemented" signal (the SSV symbol-coverage
//! inventory in the T62 roadmap quantifies the gap).
//!
//! | symbol                          | status      | semantics |
//! |---------------------------------|-------------|-----------|
//! | `oapiDebugString`               | implemented | host log line |
//! | `oapiUserStatusline`            | implemented | host log line (`status[N]:`) |
//! | `oapiGetSimTime`                | implemented | host sim clock [s] |
//! | `oapiGetSimMJD`                 | implemented | host sim date (MJD) |
//! | `oapiFgrav`                     | partial     | \|g\| at vessel, along -Z body axis only (no arbitrary-r field resolution) |
//! | `oapiLoadMeshGlobal`            | warn-stub   | -> NULL; mesh registry hookup is the next milestone |
//! | `oapiCreateVesselEx`            | warn-stub   | -> NULL; v0 spawns are host-side (registry-driven) |
//! | `VESSEL4::clbkSetClassCaps`     | implemented | driven by host after create |
//! | `VESSEL4::clbkPreStep`          | implemented | driven every host step |
//! | `VESSEL4::clbkPostStep`         | declared    | default no-op (host does not drive it yet) |
//! | `VESSEL4::clbkMsg`              | implemented | `MESG_DOCKSTATECHANGE` delivered |
//! | `VESSEL4::clbkTACChange`        | declared    | default no-op |
//! | `VESSEL4::SetEmptyMass`         | implemented | recorded in caps |
//! | `VESSEL4::SetSize` (1+3 arg)    | implemented | 3-arg records max |
//! | `VESSEL4::AddThruster`          | partial     | records pos/dir/maxthrust (one main group); group semantics ignored |
//! | `VESSEL4::SetThrusterDir`       | implemented | recorded |
//! | `VESSEL4::SetMesh`              | warn-stub   | ignored (mesh registry pending) |
//! | `VESSEL4::Set/GetThrusterLevel` | implemented | host throttle outbox/inbox |
//! | `VESSEL4::Get/SetNavMode`       | partial     | host-owned navmode int (0 KILLROT 1 HOLD 2 PROGRADE 3 RETROGRADE); Set logs only |
//!
//! # v0 limits (documented shortcuts)
//! - ONE host process state slot per shim `.so` load ([`loader::HostState`]
//!   is a process global): upgrade to per-ctx state when multiple live
//!   addon vessels exist.
//! - Navmode is the host [`physics::NavMode`]-adjacent int, not upstream's
//!   full NAVMODE enum.
//! - No panels/MFDs/particles/ sound: not declared (compile-fails, never
//!   lies).

#![deny(unsafe_code)]

pub mod loader;
pub mod physics_bridge;
pub mod registry;

pub use loader::{ShimHostFunctions, ShimVesselCaps, OSDK_SHIM_ABI_MAGIC, OSDK_SHIM_ABI_VERSION};
pub use registry::{AddonCaps, AddonRegistry, ModuleInfo};
