// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! THE one unsafe island of the orbitersdk_shim host (same pattern as
//! `crates/plugin/src/loader.rs` — extend-the-pattern, task T62 req (e)).
//!
//! Everything dlopen/dlsym, fn-pointer transmutes to the shim entry
//! signatures, and the `extern "C"` host-function shims (which deref raw
//! C strings) live here and nowhere else. `registry` and every test reach
//! the same machinery through the safe wrappers in [`crate::registry`].
//!
//! # Unsafe inventory (each block also carries a local SAFETY comment)
//! 1. `extern` declarations of `dlopen`/`dlsym`/`dlclose`/`dlerror`.
//! 2. [`open_lib`] — dlopen call, null + dlerror mapped to [`LoaderError::Open`].
//! 3. [`sym`] — dlsym returning a raw fn pointer (null → `SymbolMissing`).
//! 4. [`init_lib`] — transmute of the resolved `orbitersdk_shim_init` symbol
//!    to its documented signature + the handshake call itself.
//! 5. [`read_classes`] — dereferencing the class table the addon returned
//!    non-null, for the lifetime of the owned library mapping.
//! 6. The `extern "C"` host shims — recovering `&mut HostState` is confined
//!    to the process-global static below; the only raw deref is
//!    `CStr::from_ptr` on the addon's NUL-terminated log line.

#![allow(unsafe_code)] // THE unsafe island of the orbitersdk_shim crate.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::Mutex;

/// ABI family id of the shim addon ABI — must match OSDK_SHIM_ABI_MAGIC in
/// `include/orbitersdk_shim_abi.h` (pinned by `tests/shim_smoke.rs`).
pub const OSDK_SHIM_ABI_MAGIC: u32 = 0x4F53_4850;
/// ABI version of the shim addon ABI — must match OSDK_SHIM_ABI_VERSION.
pub const OSDK_SHIM_ABI_VERSION: u32 = 1;

/// Mirror of `ShimHostFunctions` (repr C, field order frozen with the
/// header; a mismatch would be caught by the magic/version gate only if
/// magic/version move — the layout test in tests/shim_smoke.rs pins sizes).
#[repr(C)]
pub struct ShimHostFunctions {
    pub magic: u32,
    pub version: u32,
    pub ctx: *mut std::os::raw::c_void,
    pub log: extern "C" fn(*mut std::os::raw::c_void, *const c_char),
    pub sim_time: extern "C" fn(*mut std::os::raw::c_void) -> f64,
    pub sim_mjd: extern "C" fn(*mut std::os::raw::c_void) -> f64,
    pub fgrav_mag: extern "C" fn(*mut std::os::raw::c_void) -> f64,
    pub throttle_set: extern "C" fn(*mut std::os::raw::c_void, f64),
    pub throttle_get: extern "C" fn(*mut std::os::raw::c_void) -> f64,
    pub navmode_get: extern "C" fn(*mut std::os::raw::c_void) -> i32,
}

/// Mirror of `ShimVesselCaps`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ShimVesselCaps {
    pub empty_mass_kg: f64,
    pub size_m: f64,
    pub n_thrusters: i32,
    /// Per thruster: dir x,y,z; max thrust N; pos x,y,z.
    pub thruster: [[f64; 7]; 8],
}

/// Mirror of `OsdkClassDesc`.
#[repr(C)]
pub struct OsdkClassDesc {
    pub classname: *const c_char,
    pub create: Option<extern "C" fn() -> *mut std::os::raw::c_void>,
}

// ---------------------------------------------------------------------------
// Process-global host state slot (v0 limit: one live shim addon per process;
// the shim .so holds the matching single g_hf. Upgrade path documented in
// crate docs).
// ---------------------------------------------------------------------------

/// Host-side sim view + addon outboxes.
#[derive(Debug, Default)]
pub struct HostState {
    pub sim_time: f64,
    pub sim_mjd: f64,
    pub fgrav_mag: f64,
    pub navmode: i32,
    /// Last throttle the addon commanded (SetThrusterLevel).
    pub throttle_out: f64,
    /// Issue #31: frames pumped through addon `opcPostStep` by
    /// [`crate::registry::AddonRegistry::host_advance`] + last pumped clock.
    pub post_steps: u64,
    pub post_step_last_time: f64,
    pub post_step_last_mjd: f64,
    /// Every log/warn line the addon produced, in order.
    pub log: Vec<String>,
}

static HOST: Mutex<HostState> = Mutex::new(HostState {
    sim_time: 0.0,
    sim_mjd: 0.0,
    fgrav_mag: 0.0,
    navmode: 0,
    throttle_out: 0.0,
    post_steps: 0,
    post_step_last_time: 0.0,
    post_step_last_mjd: 0.0,
    log: Vec::new(),
});

/// Run `f` against the global host state (poison-tolerant: a panicking
/// addon poisons the lock; we take the inner value and carry on).
pub fn with_host<R>(f: impl FnOnce(&mut HostState) -> R) -> R {
    let mut guard = HOST.lock().unwrap_or_else(|p| p.into_inner());
    f(&mut guard)
}

extern "C" fn shim_log(_ctx: *mut std::os::raw::c_void, line: *const c_char) {
    if line.is_null() {
        return;
    }
    // SAFETY group 6: the shim contract passes a NUL-terminated line valid
    // for the duration of the call (same contract as plugin_api name()).
    let s = unsafe { CStr::from_ptr(line) }
        .to_string_lossy()
        .into_owned();
    with_host(|h| h.log.push(s.clone()));
    // Debug aid: ORBITER_SHIM_LOG_STDERR=1 mirrors lines live, so addon
    // abort()-on-exception messages (SSV pattern: log FATAL then abort())
    // are visible before the process dies.
    if std::env::var_os("ORBITER_SHIM_LOG_STDERR").is_some() {
        eprintln!("[shim-log] {s}");
    }
}

extern "C" fn shim_sim_time(_ctx: *mut std::os::raw::c_void) -> f64 {
    with_host(|h| h.sim_time)
}

extern "C" fn shim_sim_mjd(_ctx: *mut std::os::raw::c_void) -> f64 {
    with_host(|h| h.sim_mjd)
}

extern "C" fn shim_fgrav_mag(_ctx: *mut std::os::raw::c_void) -> f64 {
    with_host(|h| h.fgrav_mag)
}

extern "C" fn shim_throttle_set(_ctx: *mut std::os::raw::c_void, level: f64) {
    with_host(|h| h.throttle_out = level);
}

extern "C" fn shim_throttle_get(_ctx: *mut std::os::raw::c_void) -> f64 {
    with_host(|h| h.throttle_out)
}

extern "C" fn shim_navmode_get(_ctx: *mut std::os::raw::c_void) -> i32 {
    with_host(|h| h.navmode)
}

/// The table handed to `orbitersdk_shim_init`. `ctx` is null by design: the
/// shims above use the process-global slot (v0 limit).
pub fn host_functions() -> ShimHostFunctions {
    ShimHostFunctions {
        magic: OSDK_SHIM_ABI_MAGIC,
        version: OSDK_SHIM_ABI_VERSION,
        ctx: std::ptr::null_mut(),
        log: shim_log,
        sim_time: shim_sim_time,
        sim_mjd: shim_sim_mjd,
        fgrav_mag: shim_fgrav_mag,
        throttle_set: shim_throttle_set,
        throttle_get: shim_throttle_get,
        navmode_get: shim_navmode_get,
    }
}

// ---------------------------------------------------------------------------
// Library + entry points
// ---------------------------------------------------------------------------

/// Why loading a shim addon failed.
#[derive(Debug)]
pub enum LoaderError {
    /// dlopen failed (missing file, bad ELF, unresolved symbols).
    Open(String),
    /// A required entry point is absent (not a shim addon).
    SymbolMissing(&'static str),
    /// `orbitersdk_shim_init` rejected our magic/version.
    AbiRejected,
}

impl std::fmt::Display for LoaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoaderError::Open(s) => write!(f, "cannot open addon library: {s}"),
            LoaderError::SymbolMissing(s) => write!(f, "addon library lacks symbol {s:?}"),
            LoaderError::AbiRejected => write!(f, "addon rejected shim magic/version"),
        }
    }
}

impl std::error::Error for LoaderError {}

#[cfg(unix)]
mod raw {
    use std::ffi::c_char;
    // SAFETY group 1: dlopen family is a stable libc ABI (glibc >= 2.34,
    // no -ldl), identical to the plugin crate's island.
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
    // SAFETY group 1w: kernel32 loader API, default-linked on Windows;
    // `extern "system"` matches WINAPI stdcall (32-bit) / x64 convention.
    // Same island as crates/plugin/src/loader.rs.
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

/// Platform symbol lookup (dlsym / GetProcAddress) on a live handle.
fn sym_raw(handle: *mut std::os::raw::c_void, name: *const c_char) -> *mut std::os::raw::c_void {
    #[cfg(unix)]
    // SAFETY group 3 (repeat): own handle; null = not found.
    let p = unsafe { raw::dlsym(handle, name) };
    #[cfg(windows)]
    // SAFETY group 3w: GetProcAddress on our own live module handle.
    let p = unsafe { raw::GetProcAddress(handle, name) };
    p
}

/// The MFD host v0 drive (shim2024.cpp, issue #28). All calls go into the
/// addon's own copy of the shim host (each ext2024 `.so` is self-contained).
#[derive(Clone, Copy)]
pub struct MfdExports {
    pub count: extern "C" fn() -> u32,
    pub name: extern "C" fn(u32, *mut c_char, i32) -> i32,
    pub open: extern "C" fn(u32, u32, u32) -> i32,
    pub redraw: extern "C" fn(u32) -> i32,
    pub op_count: extern "C" fn() -> i32,
    pub op: extern "C" fn(i32) -> i32,
    pub close: extern "C" fn(u32) -> i32,
    /// OPTIONAL (#28 follow-up): text payload of a recorded text op
    /// (`orbitersdk_addon_mfd_op_text`); `None` on an older host object.
    pub op_text: Option<extern "C" fn(i32, *mut c_char, i32) -> i32>,
    /// OPTIONAL (#28 follow-up): drive the host's 2024 focus world
    /// (`orbitersdk_addon_mfd_set_focus`) so addons like TransX run their
    /// real orbital math against a known vessel state.
    pub set_focus: Option<extern "C" fn(*const f64, *const f64, f64)>,
    /// OPTIONAL (#30): buffered MFD key (`orbitersdk_addon_mfd_key` ->
    /// `MFD::ConsumeKeyBuffered`); `None` on an older host object.
    pub key: Option<extern "C" fn(u32, u32) -> i32>,
    /// OPTIONAL (#30): run `MFD::WriteStatus` over a scenario file
    /// (`orbitersdk_addon_mfd_write_status`).
    pub write_status: Option<extern "C" fn(u32, *const c_char) -> i32>,
    /// OPTIONAL (#30): run `MFD::ReadStatus` over a scenario file
    /// (`orbitersdk_addon_mfd_read_status`).
    pub read_status: Option<extern "C" fn(u32, *const c_char) -> i32>,
    /// OPTIONAL (#31): probe the propagated body world
    /// (`orbitersdk_addon_body_relpos`): relative position a-b.
    pub body_relpos: Option<extern "C" fn(*const c_char, *const c_char, *mut f64) -> i32>,
}

/// A loaded shim addon library: mapping + resolved entry points.
pub struct AddonLib {
    handle: *mut std::os::raw::c_void,
    classes: Vec<(String, Option<extern "C" fn() -> *mut std::os::raw::c_void>)>,
    pub set_caps: extern "C" fn(*mut std::os::raw::c_void),
    pub pre_step: extern "C" fn(*mut std::os::raw::c_void, f64, f64),
    pub msg: extern "C" fn(*mut std::os::raw::c_void, i32, *const c_char) -> i32,
    pub navmode: extern "C" fn(*mut std::os::raw::c_void, i32) -> i32,
    /// T77 OPTIONAL classic SetState drive (`orbitersdk_addon_set_state`):
    /// `None` on an older `.so` — the vessel just never gets clbkSetStateEx.
    pub set_state:
        Option<extern "C" fn(*mut std::os::raw::c_void, f64, *const f64, *const f64, i32)>,
    /// T78 OPTIONAL scenario-load drive (`orbitersdk_addon_load_state` ->
    /// clbkLoadStateEx over a shim line queue): `None` on an older `.so`.
    pub load_state: Option<extern "C" fn(*mut std::os::raw::c_void, *const c_char) -> i32>,
    /// A1 (AUDIT_TODOS) OPTIONAL save-state drive
    /// (`orbitersdk_addon_save_state` -> clbkSaveState over a shim capture
    /// stream). Protocol: `(obj, null, 0)` drives the capture and returns
    /// the byte count; `(obj, buf, len)` with `len > count` copies +
    /// NUL-terminates and returns the count. `None` on an older `.so`.
    pub save_state: Option<extern "C" fn(*mut std::os::raw::c_void, *mut c_char, i32) -> i32>,
    /// T78 OPTIONAL classic frame close (`orbitersdk_addon_post_step` ->
    /// clbkPostStep; SSV's firstStep mass wiring lives there).
    pub post_step: Option<extern "C" fn(*mut std::os::raw::c_void, f64, f64, f64)>,
    /// T78 OPTIONAL classic spawn tail (`orbitersdk_addon_post_creation` ->
    /// clbkPostCreation; runs after the scenario Read like classic
    /// Vessel::ModulePostCreation).
    pub post_creation: Option<extern "C" fn(*mut std::os::raw::c_void)>,
    /// Issue #31 OPTIONAL plugin DLLCLBK `opcPostStep(simt, simdt, mjd)`:
    /// present on 2024 MFD bundles (TransX) — pumped by
    /// [`crate::registry::AddonRegistry::host_advance`] like the real host
    /// pumps it every frame. `None` = bundle exports no opcPostStep.
    pub opc_post_step: Option<extern "C" fn(f64, f64, f64)>,
    pub caps: extern "C" fn(*mut std::os::raw::c_void, *mut ShimVesselCaps),
    pub destroy: extern "C" fn(*mut std::os::raw::c_void),
    /// T66 OPTIONAL mesh readback (see abi header): `None` on an older
    /// `.so` without the exports — everything else unaffected.
    /// Issue #28 OPTIONAL MFD host exports (`orbitersdk_addon_mfd_*`):
    /// `None` = not an MFD addon. Presence of `count` marks the module as
    /// an MFD provider in the registry scan (the classic `clbkMFDFunc`
    /// slot is a VESSEL callback — real 2024 MFD plugins register through
    /// `oapiRegisterMFDMode`, which our shim2024 host records and exposes
    /// through these exports instead).
    pub mfd: Option<MfdExports>,
    pub mesh_count: Option<extern "C" fn(*mut std::os::raw::c_void) -> i32>,
    pub mesh_name: Option<extern "C" fn(*mut std::os::raw::c_void, i32, *mut c_char, i32) -> i32>,
}

fn last_dlerror(fallback: &str) -> String {
    #[cfg(unix)]
    {
        // SAFETY group 2b: dlerror returns null or a static NUL string.
        let p = unsafe { raw::dlerror() };
        if p.is_null() {
            fallback.to_string()
        } else {
            // SAFETY: non-null NUL-terminated per dlerror contract.
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        }
    }
    #[cfg(windows)]
    {
        // SAFETY group 2bw: GetLastError is always callable, returns a u32.
        let _ = fallback;
        format!("LoadLibrary failed (Win32 error {})", unsafe {
            raw::GetLastError()
        })
    }
}

fn open_lib(path: &CStr) -> Result<*mut std::os::raw::c_void, LoaderError> {
    #[cfg(unix)]
    // SAFETY group 2: valid NUL-terminated path; null return diagnosed via
    // dlerror immediately after.
    let h = unsafe { raw::dlopen(path.as_ptr(), raw::RTLD) };
    #[cfg(windows)]
    // SAFETY group 2w: LoadLibraryA with a valid NUL-terminated path.
    let h = unsafe { raw::LoadLibraryA(path.as_ptr()) };
    if h.is_null() {
        return Err(LoaderError::Open(last_dlerror("dlopen failed")));
    }
    Ok(h)
}

/// Load a shim addon `.so`: open, handshake, resolve entries, read classes.
pub fn load_addon(path: &std::path::Path) -> Result<AddonLib, LoaderError> {
    let cpath = CString::new(path.as_os_str().to_string_lossy().as_ref())
        .map_err(|_| LoaderError::Open("path contains a NUL byte".into()))?;
    let handle = open_lib(&cpath)?;

    // Handshake: install the host function table.
    let init_sym = CString::new("orbitersdk_shim_init").unwrap();
    // SAFETY group 4a: live handle; symbol presence checked by dlsym.
    let init_p = sym_raw(handle, init_sym.as_ptr());
    if init_p.is_null() {
        return Err(LoaderError::SymbolMissing("orbitersdk_shim_init"));
    }
    // SAFETY group 4b: fn-pointer cast to the frozen signature documented
    // in include/orbitersdk_shim_abi.h — the shim magic/version gate catches
    // any accidental drift.
    let init: unsafe extern "C" fn(*const ShimHostFunctions) -> i32 =
        unsafe { std::mem::transmute(init_p) };
    let hf = host_functions();
    // SAFETY group 4c: handshake call; `hf` outlives the call (stack local,
    // the shim COPIES the table — shim.cpp stores `g_hf = *hf`).
    if unsafe { init(&hf) } != 1 {
        return Err(LoaderError::AbiRejected);
    }

    // Class table.
    let classes_sym = CString::new("orbitersdk_addon_classes").unwrap();
    // SAFETY group 3 (repeat): own handle.
    let cls_p = sym_raw(handle, classes_sym.as_ptr());
    if cls_p.is_null() {
        return Err(LoaderError::SymbolMissing("orbitersdk_addon_classes"));
    }
    // SAFETY group 4d: cast to the frozen classes signature.
    let classes_fn: unsafe extern "C" fn(*mut u32) -> *const OsdkClassDesc =
        unsafe { std::mem::transmute(cls_p) };
    let mut count: u32 = 0;
    // SAFETY group 5: call + read the static class table the addon owns;
    // names are NUL-terminated statics, valid for the mapping lifetime.
    let classes = unsafe {
        let table = classes_fn(&mut count);
        if table.is_null() {
            return Err(LoaderError::SymbolMissing("orbitersdk_addon_classes(null)"));
        }
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let d = &*table.add(i);
            let name = if d.classname.is_null() {
                String::new()
            } else {
                CStr::from_ptr(d.classname).to_string_lossy().into_owned()
            };
            out.push((name, d.create));
        }
        out
    };

    // Driving entries (resolved by name, transmuted to the frozen sigs).
    macro_rules! entry {
        ($n:literal, $t:ty) => {{
            let name = CString::new($n).unwrap();
            // SAFETY group 3 (repeat): own handle + group 4: cast to $t,
            // the abi header freezes the signature.
            let p = sym_raw(handle, name.as_ptr());
            if p.is_null() {
                return Err(LoaderError::SymbolMissing($n));
            }
            unsafe { std::mem::transmute::<*mut std::os::raw::c_void, $t>(p) }
        }};
    }
    Ok(AddonLib {
        handle,
        classes,
        set_caps: entry!(
            "orbitersdk_addon_set_caps",
            extern "C" fn(*mut std::os::raw::c_void)
        ),
        pre_step: entry!(
            "orbitersdk_addon_pre_step",
            extern "C" fn(*mut std::os::raw::c_void, f64, f64)
        ),
        msg: entry!(
            "orbitersdk_addon_msg",
            extern "C" fn(*mut std::os::raw::c_void, i32, *const c_char) -> i32
        ),
        navmode: entry!(
            "orbitersdk_addon_navmode",
            extern "C" fn(*mut std::os::raw::c_void, i32) -> i32
        ),
        // OPTIONAL (T77): null symbol = vessel never gets clbkSetStateEx.
        set_state: {
            let name = CString::new("orbitersdk_addon_set_state").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null())
                // SAFETY group 4 repeat: abi header freezes the signature.
                .then(|| unsafe {
                    std::mem::transmute::<
                        *mut std::os::raw::c_void,
                        extern "C" fn(*mut std::os::raw::c_void, f64, *const f64, *const f64, i32),
                    >(p)
                })
        },
        // OPTIONAL (T78): null symbol = no scenario-load drive.
        load_state: {
            let name = CString::new("orbitersdk_addon_load_state").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null())
                // SAFETY group 4 repeat: abi comment freezes the signature.
                .then(|| unsafe {
                    std::mem::transmute::<
                        *mut std::os::raw::c_void,
                        extern "C" fn(*mut std::os::raw::c_void, *const c_char) -> i32,
                    >(p)
                })
        },
        // OPTIONAL (A1): null symbol = no clbkSaveState capture drive.
        save_state: {
            let name = CString::new("orbitersdk_addon_save_state").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null())
                // SAFETY group 4 repeat: abi comment freezes the signature.
                .then(|| unsafe {
                    std::mem::transmute::<
                        *mut std::os::raw::c_void,
                        extern "C" fn(*mut std::os::raw::c_void, *mut c_char, i32) -> i32,
                    >(p)
                })
        },
        post_step: {
            let name = CString::new("orbitersdk_addon_post_step").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null())
                // SAFETY group 4 repeat: abi comment freezes the signature.
                .then(|| unsafe {
                    std::mem::transmute::<
                        *mut std::os::raw::c_void,
                        extern "C" fn(*mut std::os::raw::c_void, f64, f64, f64),
                    >(p)
                })
        },
        post_creation: {
            let name = CString::new("orbitersdk_addon_post_creation").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null())
                // SAFETY group 4 repeat: abi comment freezes the signature.
                .then(|| unsafe {
                    std::mem::transmute::<
                        *mut std::os::raw::c_void,
                        extern "C" fn(*mut std::os::raw::c_void),
                    >(p)
                })
        },
        // OPTIONAL (#31): plugin DLLCLBK opcPostStep (2024 bundles export it
        // as a plain C symbol; classic bundles do not).
        opc_post_step: {
            let name = CString::new("opcPostStep").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null())
                // SAFETY group 4 repeat: DLLCLBK signature (simt, simdt, mjd).
                .then(|| unsafe {
                    std::mem::transmute::<*mut std::os::raw::c_void, extern "C" fn(f64, f64, f64)>(
                        p,
                    )
                })
        },
        caps: entry!(
            "orbitersdk_addon_caps",
            extern "C" fn(*mut std::os::raw::c_void, *mut ShimVesselCaps)
        ),
        destroy: entry!(
            "orbitersdk_addon_destroy",
            extern "C" fn(*mut std::os::raw::c_void)
        ),
        // OPTIONAL (T66): null symbol = feature absent, NOT a load failure.
        mesh_count: {
            let name = CString::new("orbitersdk_addon_mesh_count").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null())
                // SAFETY group 4 repeat: abi header freezes the signature.
                .then(|| unsafe {
                    std::mem::transmute::<
                        *mut std::os::raw::c_void,
                        extern "C" fn(*mut std::os::raw::c_void) -> i32,
                    >(p)
                })
        },
        mesh_name: {
            let name = CString::new("orbitersdk_addon_mesh_name").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null())
                // SAFETY group 4 repeat: abi header freezes the signature.
                .then(|| unsafe {
                    std::mem::transmute::<
                        *mut std::os::raw::c_void,
                        extern "C" fn(*mut std::os::raw::c_void, i32, *mut c_char, i32) -> i32,
                    >(p)
                })
        },
        // OPTIONAL (#28): MFD host exports. Presence of the count symbol
        // marks the addon as an MFD provider; the rest are resolved with it.
        mfd: {
            let name = CString::new("orbitersdk_addon_mfd_count").unwrap();
            let p = sym_raw(handle, name.as_ptr());
            (!p.is_null()).then(|| {
                let opt = |n: &str| -> *mut std::os::raw::c_void {
                    let c = CString::new(n).unwrap();
                    sym_raw(handle, c.as_ptr())
                };
                macro_rules! xf {
                    ($p:expr, $t:ty) => {
                        unsafe { std::mem::transmute::<*mut std::os::raw::c_void, $t>($p) }
                    };
                }
                MfdExports {
                    // SAFETY group 4 (#28): abi signatures frozen in shim2024.cpp.
                    count: xf!(p, extern "C" fn() -> u32),
                    name: xf!(
                        opt("orbitersdk_addon_mfd_name"),
                        extern "C" fn(u32, *mut c_char, i32) -> i32
                    ),
                    open: xf!(
                        opt("orbitersdk_addon_mfd_open"),
                        extern "C" fn(u32, u32, u32) -> i32
                    ),
                    redraw: xf!(
                        opt("orbitersdk_addon_mfd_redraw"),
                        extern "C" fn(u32) -> i32
                    ),
                    op_count: xf!(opt("orbitersdk_addon_mfd_op_count"), extern "C" fn() -> i32),
                    op: xf!(opt("orbitersdk_addon_mfd_op"), extern "C" fn(i32) -> i32),
                    close: xf!(opt("orbitersdk_addon_mfd_close"), extern "C" fn(u32) -> i32),
                    op_text: (!opt("orbitersdk_addon_mfd_op_text").is_null()).then(|| {
                        // SAFETY group 4 (#28): abi signature frozen in shim2024.cpp.
                        xf!(
                            opt("orbitersdk_addon_mfd_op_text"),
                            extern "C" fn(i32, *mut c_char, i32) -> i32
                        )
                    }),
                    set_focus: (!opt("orbitersdk_addon_mfd_set_focus").is_null()).then(|| {
                        // SAFETY group 4 (#28): abi signature frozen in shim2024.cpp.
                        xf!(
                            opt("orbitersdk_addon_mfd_set_focus"),
                            extern "C" fn(*const f64, *const f64, f64)
                        )
                    }),
                    key: (!opt("orbitersdk_addon_mfd_key").is_null()).then(|| {
                        // SAFETY group 4 (#30): abi signature frozen in shim2024.cpp.
                        xf!(
                            opt("orbitersdk_addon_mfd_key"),
                            extern "C" fn(u32, u32) -> i32
                        )
                    }),
                    write_status: (!opt("orbitersdk_addon_mfd_write_status").is_null()).then(
                        || {
                            // SAFETY group 4 (#30): abi signature frozen in shim2024.cpp.
                            xf!(
                                opt("orbitersdk_addon_mfd_write_status"),
                                extern "C" fn(u32, *const c_char) -> i32
                            )
                        },
                    ),
                    read_status: (!opt("orbitersdk_addon_mfd_read_status").is_null()).then(|| {
                        // SAFETY group 4 (#30): abi signature frozen in shim2024.cpp.
                        xf!(
                            opt("orbitersdk_addon_mfd_read_status"),
                            extern "C" fn(u32, *const c_char) -> i32
                        )
                    }),
                    body_relpos: (!opt("orbitersdk_addon_body_relpos").is_null()).then(|| {
                        // SAFETY group 4 (#31): abi signature frozen in shim2024.cpp.
                        xf!(
                            opt("orbitersdk_addon_body_relpos"),
                            extern "C" fn(*const c_char, *const c_char, *mut f64) -> i32
                        )
                    }),
                }
            })
        },
    })
}

impl AddonLib {
    /// Class names exported by this addon.
    pub fn class_names(&self) -> Vec<String> {
        self.classes.iter().map(|(n, _)| n.clone()).collect()
    }

    /// Instantiate class `class` (returns the raw vessel pointer, or None
    /// if unknown / the create fn absent).
    pub fn create(&self, class: &str) -> Option<*mut std::os::raw::c_void> {
        self.classes
            .iter()
            .find(|(n, _)| n == class)
            .and_then(|(_, c)| *c)
            // Safe call: `extern "C" fn` items are callable in safe code;
            // it returns a heap VESSEL4* owned by us until `destroy`.
            .map(|f| f())
    }

    /// Number of classes.
    pub fn class_count(&self) -> usize {
        self.classes.len()
    }

    /// MFD mode names registered through the shim2024 MFD host (#28).
    pub fn mfd_mode_names(&self) -> Vec<String> {
        let Some(m) = &self.mfd else {
            return Vec::new();
        };
        let n = (m.count)();
        (0..n)
            .map(|i| {
                let mut buf = vec![0i8; 128];
                if (m.name)(i, buf.as_mut_ptr(), buf.len() as i32) == 1 {
                    unsafe { CStr::from_ptr(buf.as_ptr()) }
                        .to_string_lossy()
                        .into_owned()
                } else {
                    String::new()
                }
            })
            .collect()
    }

    /// Drive the addon's `ExitModule(HINSTANCE)` if present (#28 clean-exit
    /// proof). Returns false when the addon exports no ExitModule.
    pub fn call_exit_module(&self) -> bool {
        let name = CString::new("ExitModule").unwrap();
        // SAFETY group 3 (repeat): own handle.
        let p = sym_raw(self.handle, name.as_ptr());
        if p.is_null() {
            return false;
        }
        // SAFETY group 4 (#28): DLLCLBK void ExitModule(HINSTANCE) is
        // extern "C" void(*)(void*) by the SDK contract; NULL instance is
        // what the classic host passes on module unload.
        let f: extern "C" fn(*mut std::os::raw::c_void) = unsafe { std::mem::transmute(p) };
        f(std::ptr::null_mut());
        true
    }
}

impl Drop for AddonLib {
    fn drop(&mut self) {
        // SAFETY group 2c: our non-null handle; live vessel pointers are a
        // documented misuse (registry drops instances first).
        #[cfg(unix)]
        unsafe {
            raw::dlclose(self.handle)
        };
        #[cfg(windows)]
        unsafe {
            raw::FreeLibrary(self.handle)
        };
    }
}
