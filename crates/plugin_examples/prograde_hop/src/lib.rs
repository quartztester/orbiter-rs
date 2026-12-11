// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T23 example native plugin: the `prograde_hop` rule, behind cdylib
//! exports *and* pure-Rust functions so the logic is unit-testable without
//! loading anything.
//!
//! Rule (deterministic, no host clock — "sim time" means sim MJD delta
//! since the plugin's first tick):
//! - altitude > 350 km → attitude Retrograde, throttle 0.5;
//! - else while sim time is in the first 45 s → attitude Prograde,
//!   throttle 0.5;
//! - else → cutoff (throttle 0).
//!
//! ## Plugin-side unsafe policy
//! This crate is *example plugin-author code*: unlike the host, plugins are
//! where a plugin author's bugs live. The unsafe here is only (a) calling
//! `HostApi` fn pointers and (b) one raw deref of the per-tick `*const
//! HostApi`, each with a SAFETY comment and none retaining pointers.
//!
//! Note: the plugin deliberately depends ONLY on `plugin_api` — no physics,
//! no engine internals. That is the point of the ABI: the plugin sees the
//! six HostApi numbers and two commands, nothing else.

use plugin_api::{AbiAttitudeMode, AbiCtx, HostApi, PluginVtable, ABI_MAGIC, ABI_VERSION};
use std::cell::Cell;
use std::ffi::c_char;

/// Altitude above which the burn flips retrograde [m].
pub const RETRO_ALT_M: f64 = 350_000.0;
/// Prograde window: first 45 s of sim time [s].
pub const BURN_WINDOW_S: f64 = 45.0;
/// Throttle level used in both burn phases.
pub const THROTTLE: f32 = 0.5;

/// What the rule commands this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Engine cutoff.
    Cut,
    /// Attitude Prograde, throttle [`THROTTLE`].
    Prograde,
    /// Attitude Retrograde, throttle [`THROTTLE`].
    Retrograde,
}

/// The pure rule: current altitude [m] and sim-elapsed time since the
/// plugin's first tick [s] → command. No I/O, no clock, fully deterministic.
pub fn rule(alt_m: f64, elapsed_s: f64) -> Action {
    if alt_m > RETRO_ALT_M {
        Action::Retrograde
    } else if elapsed_s < BURN_WINDOW_S {
        Action::Prograde
    } else {
        Action::Cut
    }
}

/// Plugin instance state: latch the sim MJD of the first tick so "first
/// 45 s of sim time" is measurable without a host-provided elapsed clock.
/// `Cell` only (no RefCell) so the tick path cannot panic.
#[derive(Default)]
struct State {
    t0_mjd: Cell<f64>,
    armed: Cell<bool>,
}

thread_local! {
    static STATE: State = State::default();
}

/// First-tick-latching wrapper around [`rule`]; also unit-testable.
fn rule_from_mjd(mjd: f64, alt_m: f64) -> Action {
    STATE.with(|s| {
        if !s.armed.get() {
            s.t0_mjd.set(mjd);
            s.armed.set(true);
        }
        let elapsed = (mjd - s.t0_mjd.get()) * 86400.0;
        rule(alt_m, elapsed)
    })
}

/// Reset instance state (called from `deinit`, so a reload in the same
/// process starts the 45 s window fresh).
fn reset_state() {
    STATE.with(|s| {
        s.t0_mjd.set(0.0);
        s.armed.set(false);
    });
}

// ---------------------------------------------------------------------------
// cdylib surface (#[cfg]ed exports: same logic, only the FFI shape lives here)
// ---------------------------------------------------------------------------

static NAME: &[u8] = b"prograde_hop\0";

extern "C" fn c_name() -> *const c_char {
    // Points at static data valid for the loaded lifetime (name contract).
    NAME.as_ptr() as *const c_char
}

extern "C" fn c_tick(_ctx: AbiCtx, host: *const HostApi, _dt_s: f64) {
    // SAFETY: `host` is the host's per-tick API, valid for exactly this
    // call (plugin_api no-retention contract); we dereference it only to
    // copy the fn pointers + ctx and call them before returning. All host
    // fns are panic-free shims, so no unwind crosses the FFI frame; our own
    // code below is arithmetic + Cell access (no panics by construction).
    unsafe {
        let h = &*host;
        let mjd = (h.sim_time_mjd)(h.ctx);
        let alt = (h.altitude)(h.ctx);
        match rule_from_mjd(mjd, alt) {
            Action::Cut => (h.set_throttle)(h.ctx, 0.0),
            Action::Prograde => {
                (h.set_attitude)(h.ctx, AbiAttitudeMode::Prograde);
                (h.set_throttle)(h.ctx, THROTTLE);
            }
            Action::Retrograde => {
                (h.set_attitude)(h.ctx, AbiAttitudeMode::Retrograde);
                (h.set_throttle)(h.ctx, THROTTLE);
            }
        }
    }
}

extern "C" fn c_deinit(_ctx: AbiCtx) {
    // Releases instance state; the vtable is static and NOT freed (contract).
    reset_state();
}

/// Static vtable; `AbiCtx::NIL` — instance state lives in the thread_local.
/// `PluginVtable` is `Sync` (opaque handle wrapper), so a `static` is legal.
static VTABLE: PluginVtable = PluginVtable {
    ctx: AbiCtx::NIL,
    name: c_name,
    tick: c_tick,
    deinit: c_deinit,
};

/// The ABI handshake entry point (see `plugin_api` crate docs). Returns
/// null — gracefully — on any magic/version mismatch.
#[no_mangle]
pub extern "C" fn orbiter_plugin_init(abi_magic: u32, abi_version: u32) -> *const PluginVtable {
    if abi_magic != ABI_MAGIC || abi_version != ABI_VERSION {
        return std::ptr::null();
    }
    &VTABLE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_phases() {
        assert_eq!(rule(300_000.0, 0.0), Action::Prograde);
        assert_eq!(rule(349_999.0, 44.999), Action::Prograde);
        // altitude branch wins inside the window too (checked first)
        assert_eq!(rule(350_001.0, 10.0), Action::Retrograde);
        // equal-to is NOT >: exactly 350 km stays in the else branch
        assert_eq!(rule(350_000.0, 50.0), Action::Cut);
        assert_eq!(rule(300_000.0, 45.0), Action::Cut);
        assert_eq!(rule(300_000.0, 1e9), Action::Cut);
    }

    #[test]
    fn mjd_window_latches_first_tick_and_deinit_resets() {
        reset_state();
        let t0 = 60000.0;
        // first tick arms the window at the sim MJD it first sees
        assert_eq!(rule_from_mjd(t0, 300_000.0), Action::Prograde);
        // 10 s after first tick, low: still prograde
        assert_eq!(
            rule_from_mjd(t0 + 10.0 / 86400.0, 300_000.0),
            Action::Prograde
        );
        // 46 s after first tick, low: cut (window measured from first tick,
        // NOT from process start)
        assert_eq!(rule_from_mjd(t0 + 46.0 / 86400.0, 300_000.0), Action::Cut);
        reset_state();
        // after deinit the window restarts: same late absolute time is 0 s in
        assert_eq!(
            rule_from_mjd(t0 + 100.0 / 86400.0, 300_000.0),
            Action::Prograde
        );
    }

    #[test]
    fn init_gate() {
        assert!(!orbiter_plugin_init(ABI_MAGIC, ABI_VERSION).is_null());
        assert!(orbiter_plugin_init(0xDEAD_BEEF, ABI_VERSION).is_null());
        assert!(orbiter_plugin_init(ABI_MAGIC, ABI_VERSION + 1).is_null());
        // SAFETY: right magic/version returned non-null: static vtable per
        // contract; we only read fn pointers (no calls, no retention).
        let vt = unsafe { &*orbiter_plugin_init(ABI_MAGIC, ABI_VERSION) };
        assert_eq!(vt.ctx, AbiCtx::NIL);
        // SAFETY: static name pointer per contract.
        let name = unsafe { std::ffi::CStr::from_ptr((vt.name)()) };
        assert_eq!(name.to_str().unwrap(), "prograde_hop");
    }
}
