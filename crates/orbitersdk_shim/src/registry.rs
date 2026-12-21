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

/// Startup scan used by cli + app (T63, T64): loads
/// `default_addon_dir()/*.so` honouring the enable state in
/// [`addons_cfg_path`] (disabled files are LISTED but never dlopened) and
/// logs the ModulesState line (enabled files + classes) to stderr when
/// non-empty.
pub fn startup_scan() -> AddonRegistry {
    let disabled = load_disabled_cfg(&addons_cfg_path());
    let mut reg = AddonRegistry::scan_with(&default_addon_dir(), &disabled);
    // Issue #28: 2024-SDK bundles live in <addon_dir>/ext2024 and join the
    // same registry (self-contained shim2024 host per .so). addons.cfg
    // enable/disable is the classic ext/ list; ext2024 modules are v0
    // always-on, upgrade when the Modules dialog learns to page them.
    let ext2024 = default_addon_dir().join("ext2024");
    if ext2024.is_dir() {
        reg.merge(AddonRegistry::scan(&ext2024));
    }
    let mods: Vec<String> = reg
        .modules()
        .iter()
        .filter(|m| m.enabled)
        .map(|m| format!("{}[{}]", m.file, m.classes.join(",")))
        .collect();
    if !mods.is_empty() {
        eprintln!("addons loaded: {}", mods.join(" "));
    }
    reg
}

// ---- enable/disable persistence (T64, Config/addons.cfg) ----------------
//
// Our own INI-ish format (same shape as app's config.rs, one key per
// module file): `NAME.so=true|false` per line, `#` comments and blank
// lines skipped. A module absent from the file is ENABLED (classic
// Modules dialog: unchecked in file = on). Malformed or bad-value lines
// are skipped with a warning — unlike config.rs there is no whole-file
// corrupt state, because a half-broken enable list must never disable
// every addon.

/// Path of the enable-state file: `Config/addons.cfg` under the process
/// cwd; `ORBITER_CONFIG_DIR` replaces the `Config` directory (test seam,
/// same spirit as `ORBITER_ADDON_DIR`).
pub fn addons_cfg_path() -> PathBuf {
    let dir = match std::env::var_os("ORBITER_CONFIG_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from("Config"),
    };
    dir.join("addons.cfg")
}

/// Parse addons.cfg text -> list of DISABLED module file names. See the
/// module comment for the format and the lenient-line policy.
pub fn parse_disabled_cfg(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |why: &str| {
            eprintln!("warning: addons.cfg line {}: {why} — skipped", i + 1);
        };
        let Some((k, v)) = line.split_once('=') else {
            bad("expected NAME.so=true|false");
            continue;
        };
        let (k, v) = (k.trim(), v.trim().to_ascii_lowercase());
        if k.is_empty() {
            bad("empty module file name");
            continue;
        }
        match v.as_str() {
            "true" => (),
            "false" => out.push(k.to_string()),
            _ => bad("value must be true|false"),
        }
    }
    out
}

/// Read + parse the cfg file (missing file = nobody disabled).
pub fn load_disabled_cfg(path: &Path) -> Vec<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_disabled_cfg(&text),
        Err(_) => Vec::new(),
    }
}

/// Write the full enable state (`NAME.so=true|false` rows) to `path`,
/// creating the parent directory. Round-trips through [`parse_disabled_cfg`].
pub fn write_cfg_rows(path: &Path, rows: &[(String, bool)]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut s = String::from("# orbiter-rs addon enable state — NAME.so=true|false\n");
    for (file, enabled) in rows {
        s.push_str(&format!("{file}={enabled}\n"));
    }
    std::fs::write(path, s).map_err(|e| format!("{}: {e}", path.display()))
}

/// What one addon `.so` contributes (ModulesState entry).
#[derive(Debug, Clone)]
pub struct ModuleInfo {
    /// File name of the `.so` (e.g. `testaddon_vessel.so`).
    pub file: String,
    /// Vessel class names it registers (EMPTY for a module listed but
    /// disabled at scan time — classes are discovered by dlopen, so they
    /// stay unknown until the module is enabled and loaded).
    pub classes: Vec<String>,
    /// Enable state (Config/addons.cfg; unlisted = enabled). Disabled
    /// modules resolve NO class and spawn NOTHING.
    pub enabled: bool,
}

/// Vessel capabilities the addon reported from `clbkSetClassCaps`.
#[derive(Debug, Clone, Default)]
pub struct AddonCaps {
    /// Registered class name this vessel instance was spawned under —
    /// the physics bridge needs it for per-class fallback specs.
    pub class: String,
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
    /// A1 (AUDIT_TODOS): clbkSaveState capture entry captured at spawn
    /// (same self-sufficiency as `destroy`); `None` = `.so` predates the
    /// OPTIONAL `orbitersdk_addon_save_state` export.
    save_state:
        Option<extern "C" fn(*mut std::os::raw::c_void, *mut std::os::raw::c_char, i32) -> i32>,
    #[allow(dead_code)]
    class: String,
    // Raw pointer marker: v0 is single-threaded by contract (same rule as
    // the plugin ABI). The pointer itself is never dereferenced in safe
    // code — every call goes through the loader island.
    _marker: std::marker::PhantomData<*const ()>,
}

/// Loaded addons + class registry (safe façade over [`crate::loader`]).
pub struct AddonRegistry {
    /// (module file name, live lib) — only ENABLED-and-
    /// loaded modules have an entry; AddonVessel.lib_idx indexes this.
    libs: Vec<(String, AddonLib)>,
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
        Self::scan_with(dir, &[])
    }

    /// Scan honouring a disabled-file list (T64): a disabled `.so` still
    /// gets a ModulesState row (`enabled = false`, empty classes — its
    /// classes are only discoverable via dlopen) but is NEVER dlopened, so
    /// resolving or spawning its classes is impossible until enabled.
    pub fn scan_with(dir: &Path, disabled: &[String]) -> Self {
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
            let file = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if disabled.iter().any(|d| d == &file) {
                reg.modules.push(ModuleInfo {
                    file,
                    classes: Vec::new(),
                    enabled: false,
                });
                continue;
            }
            match loader::load_addon(&path) {
                Ok(lib) => {
                    let classes = lib.class_names();
                    reg.modules.push(ModuleInfo {
                        file: file.clone(),
                        classes,
                        enabled: true,
                    });
                    reg.libs.push((file, lib));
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

    /// Append another registry's modules/libs (#28: ext2024 joins the game
    /// scan; both sides loaded through the same handshake/loader path).
    pub fn merge(&mut self, other: AddonRegistry) {
        self.modules.extend(other.modules);
        self.libs.extend(other.libs);
    }

    /// MFD providers among the loaded modules (#28): one
    /// `(module file, mode names)` row per addon exporting the shim2024
    /// MFD host (`orbitersdk_addon_mfd_count`).
    pub fn mfd_modules(&self) -> Vec<(&str, Vec<String>)> {
        self.libs
            .iter()
            .filter(|(_, lib)| lib.mfd.is_some())
            .map(|(file, lib)| (file.as_str(), lib.mfd_mode_names()))
            .collect()
    }

    /// The MFD drive exports of a loaded module (#28), for open/redraw/close.
    pub fn lib_mfd(&self, file: &str) -> Option<&crate::loader::MfdExports> {
        self.libs
            .iter()
            .find(|(f, _)| f == file)
            .and_then(|(_, lib)| lib.mfd.as_ref())
    }

    /// Issue #31: advance the host clock by `dt` seconds and pump every
    /// loaded addon's plugin-DLLCLBK `opcPostStep(simt, simdt, mjd)` (where
    /// exported), exactly like the real host pumps it at each frame end.
    /// Built-in body positions propagate off the same clock (shim2024
    /// Kepler solve), so long-horizon consumers see the moved geometry.
    /// Returns how many addons were pumped; the count + last pumped clock
    /// land in `HostState` (post_steps / post_step_last_time / _mjd).
    pub fn host_advance(&self, dt: f64) -> u32 {
        let (t, mjd) = loader::with_host(|h| {
            h.sim_time += dt;
            h.sim_mjd += dt / 86400.0;
            (h.sim_time, h.sim_mjd)
        });
        let mut pumped = 0u32;
        for (_, lib) in &self.libs {
            if let Some(f) = lib.opc_post_step {
                // extern "C" fn item: callable in safe code (DLLCLBK
                // opcPostStep, frozen 2024 signature, host clock args).
                f(t, dt, mjd);
                pumped += 1;
            }
        }
        loader::with_host(|h| {
            h.post_steps += u64::from(pumped);
            h.post_step_last_time = t;
            h.post_step_last_mjd = mjd;
        });
        pumped
    }

    /// Call the named module's `ExitModule` (#28 clean-exit proof).
    pub fn lib_exit_module(&self, file: &str) -> bool {
        self.libs
            .iter()
            .find(|(f, _)| f == file)
            .is_some_and(|(_, lib)| lib.call_exit_module())
    }

    /// All registered class names across ENABLED modules.
    pub fn classes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.modules
            .iter()
            .filter(|m| m.enabled)
            .flat_map(|m| m.classes.iter().map(move |c| (m.file.as_str(), c.as_str())))
    }

    /// Registry-miss consult (THE resolution choke point, T64):
    /// `Some(module_file)` if any ENABLED addon registers `class`
    /// (case-insensitive, upstream CLASSNAME rule). Disabled modules are
    /// invisible here — cli `info`/`simulate` and every caller route
    /// through this single gate.
    pub fn class(&self, class: &str) -> Option<&str> {
        self.modules.iter().find_map(|m| {
            m.enabled.then(|| ())?;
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
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.modules.push(ModuleInfo {
            file: file.clone(),
            classes,
            enabled: true,
        });
        self.libs.push((file, lib));
        Ok(())
    }

    /// Current enable state of a listed module (unknown file = enabled,
    /// the unlisted-in-cfg default).
    pub fn is_enabled(&self, file: &str) -> bool {
        self.modules
            .iter()
            .find(|m| m.file == file)
            .is_none_or(|m| m.enabled)
    }

    /// T64 live toggle. ENABLE dlopens `file` (from `dir`) at that moment
    /// and fills its class list. DISABLE only drops it from resolution —
    /// an already-mapped C++ addon is never dlclose'd (static state makes
    /// hot-unload unsafe), so the lib stays resident until restart; the
    /// Modules dialog states this. Unknown file = Err.
    pub fn set_enabled(&mut self, dir: &Path, file: &str, enabled: bool) -> Result<(), String> {
        let idx = self
            .modules
            .iter()
            .position(|m| m.file == file)
            .ok_or_else(|| format!("unknown module {file}"))?;
        if self.modules[idx].enabled == enabled {
            return Ok(());
        }
        if enabled {
            if !self.libs.iter().any(|(f, _)| f == file) {
                let lib =
                    loader::load_addon(&dir.join(file)).map_err(|e| format!("{file}: {e}"))?;
                self.modules[idx].classes = lib.class_names();
                self.libs.push((file.to_string(), lib));
            }
        }
        self.modules[idx].enabled = enabled;
        Ok(())
    }

    /// Persist the full enable state to `path` (see [`write_cfg_rows`]).
    pub fn write_cfg(&self, path: &Path) -> Result<(), String> {
        write_cfg_rows(
            path,
            &self
                .modules
                .iter()
                .map(|m| (m.file.clone(), m.enabled))
                .collect::<Vec<_>>(),
        )
    }

    /// Instantiate `class`, run `clbkSetClassCaps`, return the live vessel.
    /// The spawn choke point (T64): shares [`Self::class`], so a disabled
    /// module's classes are refused here too.
    pub fn spawn(&self, class: &str, sim_mjd: f64) -> Option<AddonVessel> {
        let (idx, lib, obj) = self.create_class(class)?;
        let cfg = std::ptr::null_mut();
        // SAFETY-free bridge: calling the extern "C" entry is safe Rust
        // (function pointers were validated at load); the C++ object's
        // lifetime is governed by the `AddonVessel`/Drop contract.
        (lib.set_caps)(cfg_or(obj, cfg));
        // T78: classic scenario-load order (2024 Vessel.cpp: create ->
        // SetClassCaps -> Read(scn) { LoadStateEx(stream) -> SetStateEx(vs) }).
        // The scenario VESSEL block arrives through host seam
        // ORBITER_VESSEL_STATE (file path; same test-seam spirit as
        // ORBITER_VESSEL_CFG). Both drives are OPTIONAL exports: an `.so`
        // without orbitersdk_addon_load_state, or no seam/unreadable file,
        // keeps the exact pre-T78 spawn path (HR1/Luna3 byte-identical).
        if let (Some(load), Some(path)) = (lib.load_state, std::env::var_os("ORBITER_VESSEL_STATE"))
        {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(block) = std::ffi::CString::new(text) {
                    load(obj, block.as_ptr());
                    // Classic Read() ends with SetStateEx(vs): fresh-vessel
                    // status, pos/vel NULL (scenario RPOS/RVEL lines parsed
                    // host-side in a later step).
                    if let Some(setst) = lib.set_state {
                        setst(obj, sim_mjd, std::ptr::null(), std::ptr::null(), 0);
                    }
                    // Classic spawn tail (Vessel::ModulePostCreation,
                    // Orbiter.cpp:1293 / Psys.cpp:89): clbkPostCreation runs
                    // once AFTER the scenario Read — SSV resolves subsystem
                    // cross-references there (RealizeAll, Atlantis.cpp:1198).
                    if let Some(pc) = lib.post_creation {
                        pc(obj);
                    }
                }
            }
        }
        // T77: the classic host delivers the spawn state through
        // clbkSetStateEx AFTER clbkLoadStateEx(scenario block) — and SSV
        // hard-requires that step: its subsystems (pPayloadBay et al.) are
        // created only for a scenario MISSION= line (Atlantis.cpp:1048), so
        // a SetStateEx drive WITHOUT the scenario load above SIGSEGVs in
        // DefineAttachments (measured, gdb). `AddonRegistry::set_state`
        // remains for explicit drives; never call it before load_state.
        // Host clock for this vessel's world:
        loader::with_host(|h| {
            h.sim_mjd = sim_mjd;
            h.throttle_out = 0.0;
        });
        Some(AddonVessel {
            lib_idx: idx,
            obj,
            destroy: lib.destroy,
            save_state: lib.save_state,
            class: class.to_string(),
            _marker: std::marker::PhantomData,
        })
    }

    /// Shared spawn front-half (T80): resolve class -> lib index, create the
    /// C++ object. All unsafety stays in the loader island; `obj` is only
    /// ever handed back to entries read from the same `lib`.
    fn create_class(
        &self,
        class: &str,
    ) -> Option<(usize, &crate::loader::AddonLib, *mut std::os::raw::c_void)> {
        let file = self.class(class)?;
        let idx = self.libs.iter().position(|(f, _)| f == file)?;
        let lib = &self.libs[idx].1;
        let obj = lib.create(class)?;
        Some((idx, lib, obj))
    }

    /// T80 (issue #24): spawn with the scenario VESSEL block supplied IN
    /// MEMORY (game hosts keep the parsed scenario in RAM — no temp file).
    /// Same classic order as [`Self::spawn`] (create -> SetClassCaps ->
    /// LoadStateEx(block) -> SetStateEx -> PostCreation), but the stream is
    /// the `block` argument instead of the `ORBITER_VESSEL_STATE` file seam,
    /// so [`Self::spawn`]'s env-seam path (cli/tests) stays byte-identical.
    /// A block containing a NUL byte (corrupt text) spawns without the
    /// scenario load, like a host reading a truncated stream.
    pub fn spawn_from_block(&self, class: &str, sim_mjd: f64, block: &str) -> Option<AddonVessel> {
        let (idx, lib, obj) = self.create_class(class)?;
        (lib.set_caps)(obj);
        if let (Ok(block), Some(load)) = (std::ffi::CString::new(block), lib.load_state) {
            load(obj, block.as_ptr());
            if let Some(setst) = lib.set_state {
                setst(obj, sim_mjd, std::ptr::null(), std::ptr::null(), 0);
            }
            if let Some(pc) = lib.post_creation {
                pc(obj);
            }
        }
        loader::with_host(|h| {
            h.sim_mjd = sim_mjd;
            h.throttle_out = 0.0;
        });
        Some(AddonVessel {
            lib_idx: idx,
            obj,
            destroy: lib.destroy,
            save_state: lib.save_state,
            class: class.to_string(),
            _marker: std::marker::PhantomData,
        })
    }

    /// T77: deliver a state change through the classic SetState path
    /// (`orbitersdk_addon_set_state` -> clbkSetStateEx). Returns false if
    /// the `.so` predates the OPTIONAL export. WARNING (measured, T77):
    /// SSV-class addons require clbkLoadStateEx with a real MISSION= line
    /// FIRST — subsystems are created only there (Atlantis.cpp:1048) and
    /// clbkSetStateEx without them crashes in DefineAttachments. Hosts must
    /// ground the scenario stream before driving this.
    pub fn set_state(
        &self,
        v: &AddonVessel,
        mjd: f64,
        pos: [f64; 3],
        vel: [f64; 3],
        status: i32,
    ) -> bool {
        match self.libs[v.lib_idx].1.set_state {
            Some(f) => {
                f(v.obj, mjd, pos.as_ptr(), vel.as_ptr(), status);
                true
            }
            None => false,
        }
    }

    /// Read back the caps the vessel recorded during clbkSetClassCaps.
    pub fn caps(&self, v: &AddonVessel) -> AddonCaps {
        let lib = &self.libs[v.lib_idx].1;
        let raw = raw_caps(lib, v.obj);
        let mut out = AddonCaps {
            class: v.class.clone(),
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

    /// T66: mesh keys this vessel instance asked for (AddMesh/SetMesh/
    /// InsertMesh during clbkSetClassCaps), read through the OPTIONAL
    /// shim exports. Empty = readback unavailable (older `.so`).
    pub fn mesh_names(&self, v: &AddonVessel) -> Vec<String> {
        raw_mesh_names(&self.libs[v.lib_idx].1, v.obj)
    }

    /// One host step for the vessel: publish the host clock/navmode, run
    /// `clbkPreStep`, return the throttle the addon commanded.
    /// `sim_mjd` is the GLOBAL sim calendar (app `scene.mjd`): `sim_time`
    /// is per-vessel seconds since bridge-seed, so the shim's own clock
    /// froze at spawn and every DLL `sim_mjd()` read saw the load date.
    pub fn pre_step(
        &self,
        v: &AddonVessel,
        sim_time: f64,
        dt: f64,
        navmode: i32,
        sim_mjd: f64,
    ) -> f64 {
        loader::with_host(|h| {
            h.sim_time = sim_time;
            h.sim_mjd = sim_mjd;
            h.navmode = navmode;
        });
        (self.libs[v.lib_idx].1.pre_step)(v.obj, sim_time, dt);
        loader::with_host(|h| h.throttle_out)
    }

    /// Classic frame close: `clbkPostStep` when the `.so` exports the
    /// OPTIONAL drive (T78 — SSV's firstStep mass wiring runs there).
    /// Absent export = silent no-op, matching classic absent-callbacks.
    pub fn post_step(&self, v: &AddonVessel, sim_time: f64, dt: f64) {
        if let Some(f) = self.libs[v.lib_idx].1.post_step {
            // ast (astronomical sim time) mirrors sim_time in the shim host.
            f(v.obj, sim_time, dt, sim_time);
        }
    }

    /// Deliver a message (e.g. `MESG_DOCKSTATECHANGE` = 0x0002); returns the
    /// addon's handler value.
    pub fn msg(&self, v: &AddonVessel, msg: i32, param: &str) -> i32 {
        use std::ffi::CString;
        let c = CString::new(param).unwrap_or_default();
        (self.libs[v.lib_idx].1.msg)(v.obj, msg, c.as_ptr())
    }

    /// Read/force the host navmode the vessel sees (negative = read only).
    pub fn navmode(&self, v: &AddonVessel, set: i32) -> i32 {
        (self.libs[v.lib_idx].1.navmode)(v.obj, set)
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

/// T66: mesh keys the vessel recorded via AddMesh/SetMesh/InsertMesh,
/// read through the OPTIONAL exports (empty when the `.so` predates them).
fn raw_mesh_names(lib: &AddonLib, obj: *mut std::os::raw::c_void) -> Vec<String> {
    let (Some(count), Some(name)) = (lib.mesh_count, lib.mesh_name) else {
        return Vec::new();
    };
    let n = count(obj).max(0) as usize;
    let mut out = Vec::with_capacity(n.min(64));
    for i in 0..n.min(64) {
        let mut buf = [0i8; 128];
        if name(obj, i as i32, buf.as_mut_ptr(), buf.len() as i32) == 1 {
            // Copy bytes up to the NUL (fn contract: NUL-terminated on 1)
            // — no unsafe CStr here, this crate denies unsafe (lib.rs).
            let bytes: Vec<u8> = buf.iter().map(|c| *c as u8).collect();
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            out.push(String::from_utf8_lossy(&bytes[..end]).into_owned());
        }
    }
    out
}

impl AddonVessel {
    /// A1 (AUDIT_TODOS): serialise this vessel's DLL-owned state through
    /// the shim's clbkSaveState capture (see loader docs for the
    /// probe->read protocol). `None` = the `.so` predates the OPTIONAL
    /// export, the capture contains a NUL, or it is not valid UTF-8.
    pub fn save_state(&self) -> Option<String> {
        let f = self.save_state?;
        let n = (f)(self.obj, std::ptr::null_mut(), 0).max(0) as usize;
        let mut buf = vec![0u8; n + 1];
        if (f)(self.obj, buf.as_mut_ptr().cast(), buf.len() as i32) != n as i32 {
            return None;
        }
        String::from_utf8(buf[..n].to_vec()).ok()
    }
}

impl Drop for AddonVessel {
    fn drop(&mut self) {
        // Destroy entry captured at spawn: extern fn call is safe Rust,
        // no library borrow needed (see struct docs).
        (self.destroy)(self.obj);
    }
}
