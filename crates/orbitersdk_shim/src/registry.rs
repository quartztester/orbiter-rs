// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Safe host facade: `/Addon/*.so` scan → class registry → vessel driving.
//!
//! Registry lookup chain for a scenario CLASSNAME: built-in config/procedural
//! meshes first (unchanged), then [`AddonRegistry::class`] — an addon-registered
//! class RESOLVES (spawnable, caps available). No addon loaded → the existing
//! warn path is untouched. When the addon IS loaded, the renderer's mesh scan
//! still has no mesh bytes for the class (mesh hookup = next milestone); the
//! seam for that is [`AddonRegistry`] consult at the `procedural_mesh_for_class`
//! fallback site, deliberately not wired yet to keep renderer dependency-free.
//!
//! In-game enable seam (next child): [`AddonRegistry::modules`] returns the
//! `ModulesState` list — one [`ModuleInfo`] per loaded `.so` with its class
//! names — readable by app without touching the loader island.

use std::path::{Path, PathBuf};

use crate::loader::{self, AddonLib, HostState, LoaderError};

/// Startup addon directory: `ORBITER_ADDON_DIR` when set, else `./Addon`
/// relative to the process cwd (the repo root when run from a checkout).
/// A missing dir is not an error — [`AddonRegistry::scan`] yields empty.
pub fn default_addon_dir() -> PathBuf {
    match std::env::var_os("ORBITER_ADDON_DIR") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from("Addon"),
    }
}

/// Startup scan used by cli + app (T63): loads `default_addon_dir()/*.so`
/// and logs the ModulesState line (files + classes) to stderr when
/// non-empty. The in-game enable UI is a later milestone; everything the
/// UI will need is on [`AddonRegistry::modules`].
pub fn startup_scan() -> AddonRegistry {
    let reg = AddonRegistry::scan(&default_addon_dir());
    if !reg.modules().is_empty() {
        let mods: Vec<String> = reg
            .modules()
            .iter()
            .map(|m| format!("{}[{}]", m.file, m.classes.join(",")))
            .collect();
        eprintln!("addons loaded: {}", mods.join(" "));
    }
    reg
}

/// What one addon `.so` contributes (ModulesState entry).
#[derive(Debug, Clone)]
pub struct ModuleInfo {
    /// File name of the `.so` (e.g. `testaddon_vessel.so`).
    pub file: String,
    /// Vessel class names it registers.
    pub classes: Vec<String>,
}

/// Vessel capabilities the addon reported from `clbkSetClassCaps`.
#[derive(Debug, Clone, Default)]
pub struct AddonCaps {
    pub empty_mass_kg: f64,
    pub size_m: f64,
    /// `(dir, max_thrust_n, pos)` per thruster group.
    pub thrusters: Vec<([f64; 3], f64, [f64; 3])>,
}

/// A live addon vessel instance. Dropping destroys the C++ object (the
/// destroy entry fn pointer is captured at spawn, so the instance is
/// self-sufficient: `AddonRegistry` may drop before its vessels).
pub struct AddonVessel {
    lib_idx: usize,
    obj: *mut std::os::raw::c_void,
    destroy: extern "C" fn(*mut std::os::raw::c_void),
    #[allow(dead_code)]
    class: String,
    // Raw pointer marker: v0 is single-threaded by contract (same rule as
    // the plugin ABI). The pointer itself is never dereferenced in safe
    // code — every call goes through the loader island.
    _marker: std::marker::PhantomData<*const ()>,
}

/// Loaded addons + class registry (safe façade over [`crate::loader`]).
pub struct AddonRegistry {
    libs: Vec<AddonLib>,
    modules: Vec<ModuleInfo>,
}

impl Default for AddonRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl AddonRegistry {
    /// Empty registry (no addons loaded).
    pub fn new() -> Self {
        AddonRegistry {
            libs: Vec::new(),
            modules: Vec::new(),
        }
    }

    /// Scan `dir` for `*.so` and load each as a shim addon. A file that is
    /// not a shim addon (open/handshake failure) is SKIPPED with a stderr
    /// warning — a foreign `.so` never aborts the scan.
    pub fn scan(dir: &Path) -> Self {
        let mut reg = Self::new();
        let mut entries: Vec<PathBuf> = match std::fs::read_dir(dir) {
            Ok(rd) => rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "so"))
                .collect(),
            Err(_) => return reg,
        };
        entries.sort(); // deterministic load order
        for path in entries {
            match loader::load_addon(&path) {
                Ok(lib) => {
                    let classes = lib.class_names();
                    reg.modules.push(ModuleInfo {
                        file: path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        classes,
                    });
                    reg.libs.push(lib);
                }
                Err(e) => eprintln!("warning: addon {}: {e} — skipped", path.display()),
            }
        }
        reg
    }

    /// The ModulesState list: loaded `.so` names + classes (in-game enable
    /// reads exactly this).
    pub fn modules(&self) -> &[ModuleInfo] {
        &self.modules
    }

    /// All registered class names across all modules.
    pub fn classes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.modules
            .iter()
            .flat_map(|m| m.classes.iter().map(move |c| (m.file.as_str(), c.as_str())))
    }

    /// Registry-miss consult: `Some((module_file, class))` if any loaded
    /// addon registers `class` (case-insensitive, upstream CLASSNAME rule).
    pub fn class(&self, class: &str) -> Option<&str> {
        self.modules.iter().find_map(|m| {
            m.classes
                .iter()
                .find(|c| c.eq_ignore_ascii_case(class))
                .map(|_| m.file.as_str())
        })
    }

    /// Load exactly one addon (tests; skips the directory scan).
    pub fn load_file(&mut self, path: &Path) -> Result<(), LoaderError> {
        let lib = loader::load_addon(path)?;
        let classes = lib.class_names();
        self.modules.push(ModuleInfo {
            file: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            classes,
        });
        self.libs.push(lib);
        Ok(())
    }

    /// Instantiate `class`, run `clbkSetClassCaps`, return the live vessel.
    pub fn spawn(&self, class: &str, sim_mjd: f64) -> Option<AddonVessel> {
        let idx = self.libs.iter().position(|lib| {
            lib.class_names()
                .iter()
                .any(|c| c.eq_ignore_ascii_case(class))
        })?;
        let lib = &self.libs[idx];
        // loader island owns all unsafety; this returns None if create fn
        // missing. We pass through a raw pointer we only hand back to it.
        let obj = lib.create(class)?;
        let cfg = std::ptr::null_mut();
        // SAFETY-free bridge: calling the extern "C" entry is safe Rust
        // (function pointers were validated at load); the C++ object's
        // lifetime is governed by the `AddonVessel`/Drop contract.
        (lib.set_caps)(cfg_or(obj, cfg));
        // Host clock for this vessel's world:
        loader::with_host(|h| {
            h.sim_mjd = sim_mjd;
            h.throttle_out = 0.0;
        });
        Some(AddonVessel {
            lib_idx: idx,
            obj,
            destroy: lib.destroy,
            class: class.to_string(),
            _marker: std::marker::PhantomData,
        })
    }

    /// Read back the caps the vessel recorded during clbkSetClassCaps.
    pub fn caps(&self, v: &AddonVessel) -> AddonCaps {
        let lib = &self.libs[v.lib_idx];
        let raw = raw_caps(lib, v.obj);
        let mut out = AddonCaps {
            empty_mass_kg: raw.empty_mass_kg,
            size_m: raw.size_m,
            thrusters: Vec::new(),
        };
        let n = raw.n_thrusters.clamp(0, 8) as usize;
        for t in &raw.thruster[..n] {
            out.thrusters
                .push(([t[0], t[1], t[2]], t[3], [t[4], t[5], t[6]]));
        }
        out
    }

    /// One host step for the vessel: publish the host clock/navmode, run
    /// `clbkPreStep`, return the throttle the addon commanded.
    pub fn pre_step(&self, v: &AddonVessel, sim_time: f64, dt: f64, navmode: i32) -> f64 {
        loader::with_host(|h| {
            h.sim_time = sim_time;
            h.navmode = navmode;
        });
        (self.libs[v.lib_idx].pre_step)(v.obj, sim_time, dt);
        loader::with_host(|h| h.throttle_out)
    }

    /// Deliver a message (e.g. `MESG_DOCKSTATECHANGE` = 0x0002); returns the
    /// addon's handler value.
    pub fn msg(&self, v: &AddonVessel, msg: i32, param: &str) -> i32 {
        use std::ffi::CString;
        let c = CString::new(param).unwrap_or_default();
        (self.libs[v.lib_idx].msg)(v.obj, msg, c.as_ptr())
    }

    /// Read/force the host navmode the vessel sees (negative = read only).
    pub fn navmode(&self, v: &AddonVessel, set: i32) -> i32 {
        (self.libs[v.lib_idx].navmode)(v.obj, set)
    }

    /// Host log lines produced so far (debug strings, caps notes, stub
    /// warnings). Cleared on return.
    pub fn take_log(&self) -> Vec<String> {
        loader::with_host(host_log_take)
    }
}

fn host_log_take(h: &mut HostState) -> Vec<String> {
    std::mem::take(&mut h.log)
}

/// cfg indirection so `spawn` stays safe (the entry fn takes the pointer).
fn cfg_or(
    obj: *mut std::os::raw::c_void,
    _cfg: *mut std::os::raw::c_void,
) -> *mut std::os::raw::c_void {
    obj
}

/// Caps readback bridge (loader-island entry; extern fn call is safe Rust).
fn raw_caps(lib: &AddonLib, obj: *mut std::os::raw::c_void) -> loader::ShimVesselCaps {
    let mut raw = loader::ShimVesselCaps::default();
    (lib.caps)(obj, &mut raw);
    raw
}

impl Drop for AddonVessel {
    fn drop(&mut self) {
        // Destroy entry captured at spawn: extern fn call is safe Rust,
        // no library borrow needed (see struct docs).
        (self.destroy)(self.obj);
    }
}
