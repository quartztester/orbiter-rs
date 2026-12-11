// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T23 — M4 native plugin ABI (dependency-free, std only).
//!
//! This crate defines the *only* contract between the engine host
//! (`crates/plugin`) and in-process native plugins (`.so`/`.dll`/`.dylib`).
//! It contains no logic: just `#[repr(C)]` data layouts, function-pointer
//! signatures, and the rules each side must honour. Both sides compile
//! against these exact types, which is the entire point — a layout or
//! signature drift becomes a compile error on both sides *and* is caught at
//! load time by the magic/version gate.
//!
//! # Handshake (two-sided vtable)
//! 1. The host `dlopen`s/`LoadLibraryA`s the plugin and resolves the single
//!    exported symbol [`INIT_SYMBOL`] (`orbiter_plugin_init`).
//! 2. The host calls it with [`ABI_MAGIC`] and [`ABI_VERSION`].
//! 3. The plugin returns `null` if **either** value differs from its own
//!    constants; otherwise it returns a pointer to a `static`
//!    [`PluginVtable`]. The host rejects null with a graceful error — it
//!    never calls a null or mismatched vtable.
//! 4. The host then owns the contract: it calls `tick` once per physics step
//!    (or at any cadence it chooses) and `deinit` exactly once before
//!    unloading. `name` may be called any time while the library is loaded.
//!
//! # Versioning rule
//! Any change to a struct layout, field order, function-pointer signature or
//! enum representation MUST bump [`ABI_VERSION`] by exactly 1 and update
//! nothing else in the same release that also changes meaning silently.
//! Adding optional capability fns is allowed only as a *trailing* `Option`
//! (`Option<extern "C" fn ...>`, null = absent) field plus a version bump.
//! [`ABI_MAGIC`] identifies the ABI family itself (orbiter-rs plugin ABI v1);
//! a second, incompatible ABI would get a new magic, not a new version.
//!
//! # Global SAFETY contracts (both sides)
//! - **No pointer retention**: every raw pointer received (`HostApi.ctx`,
//!   `PluginVtable.ctx`, the `*const HostApi` argument) may be *used* only
//!   for the duration of the call it arrived in. Neither side may store one
//!   past the call and dereference it later.
//! - **Panic-free required**: a Rust panic unwinding across an
//!   `extern "C"` frame is UB (aborts on current platforms, but the ABI
//!   does not allow it). Plugin code must not panic; the host's callback
//!   shims are pure field reads/Cell writes that cannot panic.
//! - **Single-threaded**: one `tick` call at a time on one thread; the host
//!   never calls `tick` reentrantly or concurrently.
//! - **The vtable is static**: the pointer returned by init must stay valid
//!   for the whole loaded lifetime (a `static` in the plugin is the intended
//!   pattern); `deinit` must not free it.

use std::ffi::c_void;

/// ABI family identifier ("ORBI" little-endian). A different magic means a
/// different, incompatible ABI — never a version difference.
pub const ABI_MAGIC: u32 = 0x4942_524F;
/// Layout/signature version of this ABI. Bump on *any* incompatible change
/// (see "Versioning rule" in the crate docs).
pub const ABI_VERSION: u32 = 1;
/// The one symbol the host resolves after loading the plugin library.
pub const INIT_SYMBOL: &[u8] = b"orbiter_plugin_init\0";

/// Opaque context handle handed across the boundary: the plugin's own state
/// pointer (in [`PluginVtable::ctx`]) and the host's per-tick callback state
/// (in [`HostApi::ctx`]).
///
/// # Safety of the `Send`/`Sync` impls below
/// The handle itself is just a pointer-sized value; these impls say the
/// *handle* may move between threads. What the pointee guarantees is defined
/// by the handshake contract (single-threaded ticks, no retention past the
/// call), not by the pointer type.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbiCtx(pub *mut c_void);

#[allow(unsafe_code)] // SAFETY: see doc above — handle-only Send/Sync.
unsafe impl Send for AbiCtx {}
#[allow(unsafe_code)] // SAFETY: see doc above — handle-only Send/Sync.
unsafe impl Sync for AbiCtx {}

impl AbiCtx {
    /// The null handle (plugins without per-instance state use this).
    pub const NIL: AbiCtx = AbiCtx(std::ptr::null_mut());
}

/// Attitude command vocabulary of [`HostApi::set_attitude`]. `#[repr(C)]`
/// with an explicit discriminant per variant: reordering or inserting a
/// variant is an ABI break (bump [`ABI_VERSION`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbiAttitudeMode {
    /// Nose along the velocity vector.
    Prograde = 0,
    /// Nose against the velocity vector.
    Retrograde = 1,
    /// Hold the current attitude.
    Hold = 2,
    /// Release the autopilot (manual RCS).
    Manual = 3,
}

/// The host's capabilities, handed to the plugin on **every** `tick` as a
/// `*const HostApi`. Valid only for the duration of that `tick` call —
/// plugins must not retain it or its `ctx`. All fns are non-null.
///
/// Each fn's `ctx` argument is exactly [`HostApi::ctx`]; it points at
/// host-internal per-tick state that outlives the call. The fns are
/// panic-free and must not be called after `tick` returns (no retention).
#[repr(C)]
pub struct HostApi {
    /// Opaque host state passed back to every fn below.
    pub ctx: AbiCtx,
    /// Set main-engine throttle, `level` clamped to `[0, 1]` by the host.
    /// `0` also closes the burn window (cutoff). Takes effect at the current
    /// step boundary, after `tick` returns.
    pub set_throttle: extern "C" fn(ctx: AbiCtx, level: f32),
    /// Aim the vessel; also re-points an open burn window. Takes effect at
    /// the current step boundary, after `tick` returns.
    pub set_attitude: extern "C" fn(ctx: AbiCtx, mode: AbiAttitudeMode),
    /// Current altitude above the primary's surface [m].
    pub altitude: extern "C" fn(ctx: AbiCtx) -> f64,
    /// Current speed (inertial frame) [m/s].
    pub velocity: extern "C" fn(ctx: AbiCtx) -> f64,
    /// Current total mass (dry + remaining main propellant) [kg].
    pub mass: extern "C" fn(ctx: AbiCtx) -> f64,
    /// Current simulation clock as Modified Julian Date [d]
    /// (`start_mjd + t / 86400`).
    pub sim_time_mjd: extern "C" fn(ctx: AbiCtx) -> f64,
}

/// What a plugin returns from [`INIT_SYMBOL`]. Field order is frozen ABI
/// (v1); `deinit` is not optional (null-free design: use a no-op fn).
#[repr(C)]
pub struct PluginVtable {
    /// Plugin-owned state handle passed back verbatim as the first argument
    /// of `tick` and `deinit`. Stateless plugins use [`AbiCtx::NIL`].
    pub ctx: AbiCtx,
    /// NUL-terminated ASCII plugin name. The returned pointer must stay
    /// valid while the library is loaded (a `static` str literal is the
    /// intended source). Called by the host after init, outside any tick.
    pub name: extern "C" fn() -> *const std::ffi::c_char,
    /// One control tick: `dt_s` seconds of sim time are about to elapse.
    /// `host` is valid only for this call. Must not panic, block, or retain
    /// pointers.
    pub tick: extern "C" fn(ctx: AbiCtx, host: *const HostApi, dt_s: f64),
    /// Teardown: called exactly once, before the host unloads the library.
    /// Must release what `ctx` owns (if anything) and must not free the
    /// vtable itself (the vtable lives in the plugin's static data).
    pub deinit: extern "C" fn(ctx: AbiCtx),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, size_of};

    #[test]
    fn repr_c_layout_is_stable() {
        // Pin the wire layout of the vtable: ctx ptr + three fn ptrs.
        assert_eq!(size_of::<AbiCtx>(), size_of::<*mut c_void>());
        assert_eq!(size_of::<PluginVtable>(), 4 * size_of::<*mut c_void>());
        assert_eq!(align_of::<PluginVtable>(), align_of::<*mut c_void>());
        // HostApi: ctx + six fn ptrs.
        assert_eq!(size_of::<HostApi>(), 7 * size_of::<*mut c_void>());
        assert_eq!(
            size_of::<AbiAttitudeMode>(),
            size_of::<u32>(),
            "enum must stay u32-sized"
        );
        assert_eq!(AbiAttitudeMode::Prograde as u32, 0);
        assert_eq!(AbiAttitudeMode::Manual as u32, 3);
        assert_eq!(ABI_MAGIC, u32::from_le_bytes(*b"ORBI"));
        assert_eq!(INIT_SYMBOL, b"orbiter_plugin_init\0");
    }
}
