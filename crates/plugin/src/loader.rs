// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! The ONE unsafe island of the plugin host (task T23 requirement (e)).
//!
//! Everything dlopen/LoadLibraryA, symbol resolution, typed vtable calls and
//! raw-pointer plumbing to the [`HostApi`] shims lives here and nowhere
//! else in this crate. `host.rs` and all tests reach the same machinery
//! through the safe wrappers on [`Plugin`], [`Library`] and [`TickBridge`].
//!
//! # Unsafe inventory (each block also carries a local SAFETY comment)
//! 1. `extern` declarations of `dlopen`/`dlsym`/`dlclose`/`dlerror` (unix)
//!    and `LoadLibraryA`/`GetProcAddress`/`FreeLibrary`/`GetLastError`
//!    (windows) — platform ABI, no `-ldl` needed on glibc >= 2.34.
//! 2. [`Library::open`] — calls the loader, null + `dlerror` mapped to
//!    [`LoadError::Open`].
//! 3. [`Library::symbol`] — `dlsym`/`GetProcAddress` returning a raw fn
//!    pointer (null mapped to [`LoadError::SymbolMissing`]).
//! 4. [`transmute_init`] — fn-pointer cast from the resolved symbol to the
//!    documented `orbiter_plugin_init` signature.
//! 5. [`load_with`] — calling `init(magic, version)`: the handshake call;
//!    null return (plugin-side mismatch) maps to [`LoadError::AbiRejected`].
//! 6. [`load_with`] — dereferencing the non-null vtable pointer for the
//!    lifetime of the owned library mapping.
//! 7. [`Plugin::name_call`] / [`Plugin::tick`] / [`Drop for Plugin`] —
//!    calling vtable fn pointers with the invariants documented on
//!    [`Plugin`] and in `plugin_api`'s global contracts.
//! 8. [`TickBridge::host_api`] — taking a raw pointer to the bridge to pass
//!    as `HostApi.ctx` (see SAFETY there for the aliasing argument).
//! 9. The `extern "C"` shims ([`shims`]) — recover `&TickBridge` from
//!    `AbiCtx`; pure reads/`Cell` writes, panic-free by construction.

#![allow(unsafe_code)] // THE unsafe island of the `plugin` crate (see crate docs).

use crate::host::TickBridge;
use physics::VesselSim;
use plugin_api::{AbiCtx, HostApi, PluginVtable, INIT_SYMBOL};
use std::cell::Cell;
use std::ffi::{CStr, CString};
use std::fmt;

/// Why loading a plugin failed. Every path is a graceful `Err` — the loader
/// never calls a null symbol and never panics on a bad file.
#[derive(Debug)]
pub enum LoadError {
    /// The file could not be opened by the OS loader (missing file, bad
    /// ELF/PE/Mach-O, unresolved dependencies). Payload = `dlerror`/
    /// `GetLastError` text where available.
    Open(String),
    /// The library loaded but does not export `orbiter_plugin_init`
    /// (e.g. a wrong or non-plugin library).
    SymbolMissing,
    /// `orbiter_plugin_init` returned null: the plugin rejected our
    /// magic/version (or its own init failed).
    AbiRejected,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Open(s) => write!(f, "cannot open plugin library: {s}"),
            LoadError::SymbolMissing => {
                write!(f, "library has no {INIT_SYMBOL:?} symbol")
            }
            LoadError::AbiRejected => {
                write!(f, "plugin rejected ABI magic/version (init returned null)")
            }
        }
    }
}

impl std::error::Error for LoadError {}

// ---------------------------------------------------------------------------
// 1. OS loader declarations (raw platform ABI)
// ---------------------------------------------------------------------------

#[cfg(unix)]
mod raw {
    use std::ffi::c_char;
    // SAFETY group 1: dlopen family is a stable libc ABI; glibc >= 2.34
    // (ubuntu-24.04 ships 2.39) exports them directly, no -ldl.
    extern "C" {
        pub fn dlopen(filename: *const c_char, flags: std::ffi::c_int) -> *mut std::ffi::c_void;
        pub fn dlsym(handle: *mut std::ffi::c_void, symbol: *const c_char)
            -> *mut std::ffi::c_void;
        pub fn dlclose(handle: *mut std::ffi::c_void) -> std::ffi::c_int;
        pub fn dlerror() -> *mut c_char;
    }
    pub const RTLD: std::ffi::c_int = if cfg!(target_os = "macos") {
        2 | 4 // RTLD_NOW | RTLD_LOCAL (macOS values)
    } else {
        2 | 0 // RTLD_NOW | RTLD_LOCAL (glibc values)
    };
}

#[cfg(windows)]
mod raw {
    use std::ffi::c_char;
    // SAFETY group 1: kernel32 loader API, default-linked on Windows;
    // `extern "system"` matches WINAPI stdcall (32-bit) / x64 convention.
    extern "system" {
        pub fn LoadLibraryA(filename: *const c_char) -> *mut std::ffi::c_void;
        pub fn GetProcAddress(
            module: *mut std::ffi::c_void,
            symbol: *const c_char,
        ) -> *mut std::ffi::c_void;
        pub fn FreeLibrary(module: *mut std::ffi::c_void) -> i32;
        pub fn GetLastError() -> u32;
    }
}

fn last_loader_error() -> String {
    #[cfg(unix)]
    {
        // SAFETY group 2b: dlerror returns either null or a NUL-terminated
        // static string owned by libc; reading it immediately is safe.
        let p = unsafe { raw::dlerror() };
        if p.is_null() {
            "unknown loader error".to_string()
        } else {
            // SAFETY: non-null NUL-terminated string per dlerror contract.
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        }
    }
    #[cfg(windows)]
    {
        // SAFETY group 2b: GetLastError is always callable, returns a u32.
        format!(
            "LoadLibrary/GetProcAddress failed (Win32 error {})",
            unsafe { raw::GetLastError() }
        )
    }
}

/// An opened plugin library. `Drop` releases the mapping (dlclose /
/// FreeLibrary). Opaque pointer invariant: non-null after successful
/// [`Library::open`], valid until the `Drop`.
pub struct Library {
    handle: *mut std::ffi::c_void,
}

impl Library {
    fn open(path: &CStr) -> Result<Self, LoadError> {
        #[cfg(unix)]
        // SAFETY group 2: dlopen with a valid NUL-terminated path; a null
        // return means failure, diagnosed via dlerror immediately after.
        let handle = unsafe { raw::dlopen(path.as_ptr(), raw::RTLD) };
        #[cfg(windows)]
        // SAFETY group 2: LoadLibraryA with a valid NUL-terminated path;
        // null return = failure (GetLastError read via last_loader_error).
        let handle = unsafe { raw::LoadLibraryA(path.as_ptr()) };
        if handle.is_null() {
            return Err(LoadError::Open(last_loader_error()));
        }
        Ok(Library { handle })
    }

    /// Raw symbol lookup; null mapped to a graceful error.
    fn symbol(&self, name: &CStr) -> Result<*mut std::ffi::c_void, LoadError> {
        #[cfg(unix)]
        // SAFETY group 3: dlsym on our own live handle; null = not found.
        let p = unsafe { raw::dlsym(self.handle, name.as_ptr()) };
        #[cfg(windows)]
        // SAFETY group 3: GetProcAddress on our own live module handle.
        let p = unsafe { raw::GetProcAddress(self.handle, name.as_ptr()) };
        if p.is_null() {
            return Err(LoadError::SymbolMissing);
        }
        Ok(p)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY group 2c: our non-null handle, no live references remain
        // (Plugin borrows this mapping and is dropped first — field order).
        {
            unsafe { raw::dlclose(self.handle) };
        }
        #[cfg(windows)]
        // SAFETY group 2c: as above for FreeLibrary.
        {
            unsafe { raw::FreeLibrary(self.handle) };
        }
    }
}

/// The resolved `orbiter_plugin_init` entry point.
type InitFn = unsafe extern "C" fn(abi_magic: u32, abi_version: u32) -> *const PluginVtable;

/// Cast a raw dlsym/GetProcAddress pointer to the documented init signature.
///
/// SAFETY group 4: the caller resolved it under `INIT_SYMBOL` of a library
/// we are loading *as a plugin*; `plugin_api` freezes that symbol's
/// signature, so the fn-pointer cast is exactly the handshake contract. A
/// hostile library breaking it is the documented trust-boundary failure
/// (see README) — the magic/version gate catches the accidental case.
fn transmute_init(p: *mut std::ffi::c_void) -> InitFn {
    unsafe { std::mem::transmute::<*mut std::ffi::c_void, InitFn>(p) }
}

/// A loaded, handshake-approved plugin.
///
/// # Invariants (documented, non-null discipline)
/// - `vtable` is non-null: [`load_with`] rejects a null init return.
/// - `vtable` points into the library mapping owned by `lib`, so it stays
///   valid for the whole `Plugin` lifetime (the plugin returns `&'static`
///   data per the `PluginVtable` contract).
/// - `Drop` calls `deinit` exactly once before the mapping is released
///   (field drop order: `Plugin::drop` runs, then `lib` unmaps).
pub struct Plugin {
    /// Owned mapping: Drop releases it AFTER `Plugin::drop` ran deinit
    /// (field order = the unload invariant).
    _lib: Library,
    vtable: *const PluginVtable,
    name: String,
}

impl Plugin {
    /// The plugin's NUL-terminated name (read once at load time, so the
    /// `String` cannot dangle after unload).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Load + handshake with the real ABI constants. See [`load_with`].
    pub fn load(path: &std::path::Path) -> Result<Self, LoadError> {
        load_with(path, plugin_api::ABI_MAGIC, plugin_api::ABI_VERSION)
    }

    /// Run one control tick (see [`plugin_api::PluginVtable::tick`]).
    /// Safe wrapper: the raw-pointer and fn-pointer unsafety is confined
    /// here with the invariants above.
    pub fn tick(&self, host: &HostApi, dt_s: f64) {
        // SAFETY group 7a: vtable non-null + mapping alive (invariants
        // above); `host` is a live reference for the whole call and the
        // plugin may not retain it (plugin_api global contract); plugin
        // side is required panic-free across the FFI frame.
        unsafe {
            ((*self.vtable).tick)((*self.vtable).ctx, host, dt_s);
        }
    }

    fn name_call(vtable: &PluginVtable) -> String {
        // Calling a live `extern "C" fn` field is safe Rust; the pointer
        // itself was validated non-null in `load_with`. The returned
        // pointer must be NUL-terminated and valid while the library is
        // loaded (PluginVtable::name contract), so we copy immediately.
        let p = (vtable.name)();
        if p.is_null() {
            return "<unnamed>".to_string();
        }
        // SAFETY: non-null NUL-terminated per the name contract.
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

/// Name-only Debug: the raw handles are noise and the library may be gone.
impl fmt::Debug for Plugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plugin").field("name", &self.name).finish()
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        // SAFETY group 7c: deinit is called exactly once, before `lib`
        // drops (field order guarantees our drop runs first), while the
        // mapping is still alive; plugin contract: release ctx state only,
        // never the static vtable itself.
        unsafe {
            ((*self.vtable).deinit)((*self.vtable).ctx);
        }
    }
}

/// Load a plugin and run the ABI handshake, with an *explicit* magic/version
/// (public so tests can drive the mismatch path without a second fixture
/// plugin; production callers use [`Plugin::load`]).
pub fn load_with(
    path: &std::path::Path,
    abi_magic: u32,
    abi_version: u32,
) -> Result<Plugin, LoadError> {
    let cpath = CString::new(path.as_os_str().to_string_lossy().as_ref())
        .map_err(|_| LoadError::Open("path contains a NUL byte".to_string()))?;
    let lib = Library::open(&cpath)?;
    // INIT_SYMBOL is a literal ending in exactly one NUL (asserted in
    // plugin_api tests), so from_bytes_with_nul cannot fail here.
    let cname = CStr::from_bytes_with_nul(INIT_SYMBOL).map_err(|_| LoadError::SymbolMissing)?;
    let sym = lib.symbol(cname)?;
    let init = transmute_init(sym);
    // SAFETY group 5: the handshake call, invariants argued at
    // `transmute_init`; a null return is the plugin's documented mismatch.
    let vt = unsafe { init(abi_magic, abi_version) };
    if vt.is_null() {
        return Err(LoadError::AbiRejected);
    }
    // SAFETY group 6: non-null return per the handshake means it points at
    // a valid `PluginVtable` in the plugin's static data, which lives as
    // long as `lib` keeps the mapping — and `Plugin` owns `lib`.
    let vtable = unsafe { &*vt };
    let name = Plugin::name_call(vtable);
    Ok(Plugin {
        _lib: lib,
        vtable: vt,
        name,
    })
}

/// Convenience: [`load_with`] with the real ABI constants.
pub fn load(path: &std::path::Path) -> Result<Plugin, LoadError> {
    Plugin::load(path)
}

// ---------------------------------------------------------------------------
// HostApi plumbing: the safe face of TickBridge, the unsafe shims beneath it
// ---------------------------------------------------------------------------

impl<'a> TickBridge<'a> {
    /// Per-tick host view: reads go to the sim snapshot, throttle/attitude
    /// commands land in `Cell`s that `host.rs` drains at the step boundary.
    /// Safe constructor (no raw pointers escape until [`Self::host_api`]).
    pub fn new(sim: &'a VesselSim, start_mjd: f64) -> Self {
        TickBridge {
            sim,
            throttle: Cell::new(None),
            attitude: Cell::new(None),
            start_mjd,
        }
    }

    /// Drain the throttle command the plugin issued this tick (if any).
    pub fn take_throttle(&self) -> Option<f32> {
        self.throttle.take()
    }

    /// Drain the attitude command the plugin issued this tick (if any).
    pub fn take_attitude(&self) -> Option<plugin_api::AbiAttitudeMode> {
        self.attitude.take()
    }

    /// Build the `HostApi` handed to the plugin for one tick. All fn fields
    /// are the panic-free [`shims`] reading the `Cell`-backed bridge.
    pub fn host_api(&self) -> HostApi {
        let ctx = AbiCtx(self as *const TickBridge as *mut std::ffi::c_void);
        // SAFETY group 8: `host_api(&self)` produces a pointer to `self`
        // (shared, so we only ever hand out read-only views; the Cell
        // writes below are the sole interior-mutability, which is exactly
        // what Cell is for — no &mut alias is ever formed). The bridge
        // outlives the tick: `host.rs` keeps it alive across `plugin.tick`
        // and drains the Cells afterwards. No retention past the call is
        // allowed by the plugin_api contract, closing the lifetime loop.
        HostApi {
            ctx,
            set_throttle: shims::set_throttle,
            set_attitude: shims::set_attitude,
            altitude: shims::altitude,
            velocity: shims::velocity,
            mass: shims::mass,
            sim_time_mjd: shims::sim_time_mjd,
        }
    }
}

/// `extern "C"` bodies backing the per-tick `HostApi`. Every one is a pure
/// read or `Cell` write of the bridged sim/command state — no allocation,
/// no panics, no pointer retention (task: panic-free required).
mod shims {
    use super::TickBridge;
    use plugin_api::{AbiAttitudeMode, AbiCtx};

    /// The only raw deref in the shims.
    ///
    /// SAFETY group 9: `ctx` was produced by `TickBridge::host_api` from a
    /// live `&TickBridge` and is passed back to us inside the same tick,
    /// where the bridge is still borrowed (host.rs keeps it alive across
    /// the whole `tick` call). Reconstructing a `&` from it is therefore
    /// valid; we never form an `&mut` and never store it.
    #[inline]
    fn bridge<'b>(ctx: AbiCtx) -> &'b TickBridge<'b> {
        unsafe { &*(ctx.0 as *const TickBridge<'b>) }
    }

    pub extern "C" fn set_throttle(ctx: AbiCtx, level: f32) {
        // Cell::set cannot panic (no borrow discipline on Cell).
        bridge(ctx).throttle.set(Some(level));
    }

    pub extern "C" fn set_attitude(ctx: AbiCtx, mode: AbiAttitudeMode) {
        bridge(ctx).attitude.set(Some(mode));
    }

    pub extern "C" fn altitude(ctx: AbiCtx) -> f64 {
        let b = bridge(ctx);
        b.sim.state.pos.norm() - b.sim.primary.radius
    }

    pub extern "C" fn velocity(ctx: AbiCtx) -> f64 {
        bridge(ctx).sim.state.vel.norm()
    }

    pub extern "C" fn mass(ctx: AbiCtx) -> f64 {
        bridge(ctx).sim.mass()
    }

    pub extern "C" fn sim_time_mjd(ctx: AbiCtx) -> f64 {
        let b = bridge(ctx);
        b.start_mjd + b.sim.t / 86400.0
    }
}
