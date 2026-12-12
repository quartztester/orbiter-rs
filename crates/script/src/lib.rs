// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! script — T26 scenario Lua host (M5), API v0 + T58 v1 additions.
//!
//! [`ScriptHost`] embeds Lua 5.4 via `mlua` (the one new workspace dependency;
//! its C interpreter is compiled from *vendored* sources so Linux/Windows/
//! macOS CI legs are hermetic and pinned — no system Lua). The host owns a
//! physics simulation ([`physics::VesselSim`] per vessel on `planetary::sol()`
//! bodies) plus an MJD clock; the script drives it through one global table,
//! `obiter`. `app`/`cli` embed the same host — v0 ships `cli lua-run`.
//!
//! # `obiter` API v0
//!
//! | Lua | Rust behaviour |
//! |---|---|
//! | `obiter.get_mjd() -> number` | host clock, MJD (days) |
//! | `obiter.set_mjd(mjd)` | set host clock |
//! | `obiter.warp(secs)` | advance clock **and step every vessel** (sub-stepped ≤60 s) |
//! | `obiter.spawn(scn) -> {vessel,...}` | `scn` = path to a `.scn` file **or** inline `.scn` text; vessels built through [`physics::from_scn_text`] (bridge path), returned as handles |
//! | `obiter.log(s)` | append line to the host log (CLI prints it) |
//! | `vessel:name() -> string` | scenario vessel name |
//! | `vessel:get_state() -> {pos={x,y,z}, vel={x,y,z}, quat={x,y,z,s}, omega={x,y,z}}` | primary-centred ECI m, m/s; quat Orbiter (x,y,z,s); omega body-frame rad/s |
//! | `vessel:burn(dx,dy,dz_N, duration_s)` | queue a main-engine burn: snap attitude so the nose tracks the **inertial** force vector, thrust = ‖F‖ N for `duration_s` from now ([`physics::BurnDir::Inertial`]) |
//! | global `tick(dt)` (optional) | called after every host `step(dt)`, in order with the sim |
//!
//! # `obiter` API v1 (issue #12)
//!
//! | Lua | Rust behaviour |
//! |---|---|
//! | `obiter.vec(x,y,z) -> vec` | operator-capable vector; **plain table**, `.x .y .z` stay raw fields (v0 call sites unchanged) |
//! | `a + b`, `a - b`, `v * k`, `k * v`, `-v`, `tostring(v)` | shared-metatable operators ([`mlua::Table::set_metatable`]); results are fresh vecs; `vec * vec` errors |
//! | `obiter.task(fn)` | register a scheduled coroutine; body runs **immediately** until its first sleep |
//! | `obiter.sleep(dt)` / `obiter.sleep_until(mjd)` (task body only) | yield until the host MJD clock reaches the target; strict future target required |
//! | `obiter.camera.mode() -> string` | embedder-wired mode name, or `"headless"` (CLI has no window) |
//! | `obiter.camera.pos() -> vec` / `obiter.camera.set_pos(v)` | embedder-wired eye point, else the host-stored position (default `(0,0,0)`) |
//! | `obiter.camera.track(vessel)` / `track(nil)` | headless: records/clears the tracked vessel name; embedder reads [`ScriptHost::camera_track`] |
//! | `obiter.LUA_VERSION` / `obiter.LUA_VERSION_NUM` | `_VERSION` pass-through (`"Lua 5.4"`), numeric host constant `504` |
//! | `obiter.OBITER_VERSION` | this crate's `CARGO_PKG_VERSION` (a host fact, not an upstream claim) |
//!
//! **Read-only tables (upstream issue 391):** `obiter` and `obiter.camera`
//! are proxy tables — every member lives in a private backing table reached
//! through `__index`, so *any* assignment (`obiter.x = …`, including to an
//! existing name) lands on the proxy's raw part, misses, and is rejected by
//! `__newindex` with a `read-only` error. `getmetatable` is hidden
//! (`__metatable = false`).
//!
//! **Coroutine scheduler (upstream issue 621):** tasks are `mlua::Thread`s
//! resumed by the host — no OS threads, no wall clock. `step(dt)` advances
//! the sim + MJD, then resumes every due task (`wake_mjd <= mjd`) in
//! deterministic order: lowest `wake_mjd` first, ties broken by task
//! registration order, re-checking after every resume. A task that errors
//! surfaces as a [`ScriptError`] (`task #N: …`) from `step`. `warp` does not
//! resume tasks (upstream `oapiWarpToTime` skips script frames too); due
//! tasks run on the next `step`. Determinism bound: at most
//! [`MAX_TASK_RESUMES_PER_STEP`] resumes per step, then a hard
//! error — no livelock, no clock-driven behaviour anywhere.
//!
//! Vectors deliberately stay **tables, not userdatas**: mlua 0.12's only
//! table-metatable hook is `Table::set_metatable(Option<Table>)`
//! (mlua-0.12.3 `src/table.rs:716`; there is no `Metatable` struct /
//! `external_metatable` in this version), which attaches one shared operator
//! metatable while raw `.x/.y/.z` fields keep working for every v0 call site.
//! Quaternion tables get **no** operators in v1 (gap, see docs test).
//!
//! # Upstream name mapping
//!
//! Upstream Orbiter embeds Lua in `Src/Module/LuaScript/` (`LuaInline` runs
//! per-scenario scripts; the interpreter registers the global `oapi` table in
//! `LuaInterpreter/Interpreter.cpp`). Where we implement an equivalent we keep
//! the upstream name; new concepts keep the task spec's names:
//!
//! | `obiter` v0 | upstream | ref |
//! |---|---|---|
//! | `obiter.get_mjd` | `oapi.get_simmjd` | Interpreter.cpp |
//! | `obiter.set_mjd` | `oapi.set_simmjd` | Interpreter.cpp |
//! | `obiter.log` | `oapi.write_log` | Interpreter.cpp |
//! | `obiter.spawn` | `oapi.load_scenario` / `oapi.create_vessel` | Interpreter.cpp |
//! | `obiter.warp` | `oapiWarpToTime` (C API; no Lua export upstream) | Src/Orbiter/Orbiter.h |
//! | `vessel:get_state` | `vessel:get_globalpos` + `:get_globalvel` + `:get_quaternion` | Interpreter.cpp |
//! | `vessel:burn` | no direct equivalent (closest: `vessel:set_throttle` + rotation keys) | Interpreter.cpp |
//! | `tick(dt)` | `clbkPostStep(simt, simdt, mjd)` | LuaInline/LuaInline.cpp:116 |
//! | `obiter.camera.mode/pos/track` | `oapi.set_cameramode` / `oapi.set_camera6dofpos` / `oapi.trackviewer` | Interpreter.cpp |
//! | `obiter.task` + `coroutine` scheduler | LuaInline runs scripts as coroutines (`coroutine.resume` per `clbkPostStep`) | LuaInline.cpp |
//!
//! Real upstream `.lua` scripts (in `orbiter-ref/`) exercise the
//! MFD/plugin environment, not scenarios — `Config/MFD/Tests/MFDScriptAPI.lua`
//! uses `oapi.get_systime`/`oapi.write_log`/`oapi.dbg_out`; the DeltaGlider
//! panel scripts (`Orbitersdk/samples/Lua/DeltaGlider/Src/*.lua`) are dominated
//! by graphics calls (`oapi.set_cameramode`, `oapi.formatvalue`,
//! `oapi.get_simtime`, …). No scenario ships a `.lua` script (Scenarios/ has
//! none; `BEGIN_ENVIRONMENT` `Script <name>` keys point at
//! `Scenarios/<name>.lua` files that are not in the tree), so the mapping
//! above follows the registered interpreter API, not script usage.
//!
//! # Sandbox
//!
//! `Lua::new()` gives the full standard library, so the host **removes**
//! `os`, `io`, `load`, `loadfile`, `dofile`, `require`, `package` and `debug`
//! before running anything. Scripts keep the pure subset: base + `string` +
//! `math` + `table` + `coroutine` + `print` (`coroutine` is required by the v1
//! scheduler and is side-effect-free). No filesystem, process or dynamic-library
//! access exists beyond the `obiter` table above. (`print` goes to the
//! process stdout — the host cannot capture it; prefer `obiter.log`.)
//! `unsafe` lives only inside mlua; this crate is `forbid(unsafe_code)`.

#![forbid(unsafe_code)]

use mlua::{Function, Lua, Table, UserData, UserDataMethods, Value, Variadic};
use obcore::{BodyState, Mjd, Quat, Vec3};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// Seconds advanced per `warp` sub-step (RK4 stability bound; same ceiling
/// the CLI simulate path uses for long runs).
const WARP_SUBSTEP_S: f64 = 60.0;

/// Determinism/livelock bound for the coroutine scheduler: resumes allowed
/// inside one [`ScriptHost::step`] before a hard error. Legitimate scripts
/// resume at most `tasks` times per step (sleep targets are strict-future).
pub const MAX_TASK_RESUMES_PER_STEP: usize = 10_000;

/// Host failure: a Lua error (syntax, runtime, or bad API call) or a bad
/// spawn argument (unreadable file / unparsable `.scn` text).
#[derive(Debug)]
pub struct ScriptError(String);

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ScriptError {}

impl From<mlua::Error> for ScriptError {
    fn from(e: mlua::Error) -> Self {
        ScriptError(e.to_string())
    }
}

/// Embedder-provided camera sources (windowed app wires these; CLI never
/// does → headless defaults). Closures must be cheap and non-reentrant into
/// the Lua host.
pub struct CameraHooks {
    /// Camera mode name (`"orbit"`, `"cockpit"`, …).
    pub mode: Rc<dyn Fn() -> String>,
    /// Camera eye point, world frame.
    pub pos: Rc<dyn Fn() -> Vec3>,
}

/// A scheduled task: the coroutine plus its wake-up MJD and registration
/// sequence (tie-break for deterministic resume order).
struct Task {
    thread: mlua::Thread,
    wake_mjd: f64,
    seq: u64,
}

/// Everything the script can mutate: clock, vessels, captured log lines,
/// tasks, camera echo state.
/// Shared (Rc) between the Rust host and the registered `obiter` closures;
/// never borrowed across a Lua call, so re-entry from `tick` is safe.
#[derive(Default)]
struct SimState {
    mjd: Mjd,
    vessels: Vec<(String, physics::VesselSim)>,
    log: Vec<String>,
    tasks: Vec<Task>,
    next_task_seq: u64,
    cam_pos: Vec3,
    cam_track: Option<String>,
    cam_hooks: Option<CameraHooks>,
}

fn vec3_to_lua(lua: &Lua, v: Vec3, mt: &Table) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("x", v.x)?;
    t.set("y", v.y)?;
    t.set("z", v.z)?;
    // Shared operator metatable; `.x .y .z` remain raw fields, so every v0
    // field access path is byte-for-byte unchanged (mlua table.rs:716).
    t.set_metatable(Some(mt.clone()))?;
    Ok(t)
}

/// Opaque handle into [`SimState::vessels`] exposed to Lua.
struct VesselHandle {
    idx: usize,
    state: Rc<RefCell<SimState>>,
    vec_mt: Table,
}

impl VesselHandle {
    fn name(&self) -> String {
        self.state.borrow().vessels[self.idx].0.clone()
    }
}

impl UserData for VesselHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("name", |_lua, this, ()| Ok(this.name()));
        methods.add_method("get_state", |lua, this, ()| {
            let st = this.state.borrow();
            let v = &st.vessels[this.idx].1;
            let t = lua.create_table()?;
            t.set("pos", vec3_to_lua(lua, v.state.pos, &this.vec_mt)?)?;
            t.set("vel", vec3_to_lua(lua, v.state.vel, &this.vec_mt)?)?;
            let q = v.state.quat.unwrap_or(Quat::IDENTITY);
            let qt = lua.create_table()?;
            qt.set("x", q.v.x)?;
            qt.set("y", q.v.y)?;
            qt.set("z", q.v.z)?;
            qt.set("s", q.s)?;
            t.set("quat", qt)?;
            t.set("omega", vec3_to_lua(lua, v.omega, &this.vec_mt)?)?;
            Ok(t)
        });
        // burn(dx, dy, dz [N inertial], duration [s]): thrust = |F| with a
        // fixed-inertial attitude snap (BurnDir::Inertial), window = now..now+dur.
        methods.add_method(
            "burn",
            |_lua, this, (dx, dy, dz, dur): (f64, f64, f64, f64)| {
                let f = Vec3::new(dx, dy, dz);
                let thrust = f.length_sqr().sqrt();
                if !(thrust > 0.0) || !(dur > 0.0) {
                    return Err(mlua::Error::external(ScriptError(
                        "burn: need |F| > 0 N and duration > 0 s".into(),
                    )));
                }
                let mut st = this.state.borrow_mut();
                let v = &mut st.vessels[this.idx].1;
                v.config.thrust_n = thrust;
                let t0 = v.t;
                v.set_burn(t0, t0 + dur, physics::BurnDir::Inertial(f * (1.0 / thrust)));
                Ok(())
            },
        );
    }
}

/// Host-side Lua preamble: fills the shared vec metatable with operators and
/// defines `obiter.sleep`/`obiter.sleep_until`. A Rust callback cannot yield
/// the calling coroutine, so the Rust side only *validates* and returns the
/// wake MJD; the Lua wrapper performs the base-library `coroutine.yield`.
/// Receives one config table `{mt, sleep_target, sleep_until_target, api}`.
const HOST_PREAMBLE: &str = r#"
local cfg = ...
local mt, api = cfg.mt, cfg.api
local yield = coroutine.yield
mt.__add = function(a, b) return api.vec(a.x + b.x, a.y + b.y, a.z + b.z) end
mt.__sub = function(a, b) return api.vec(a.x - b.x, a.y - b.y, a.z - b.z) end
mt.__unm = function(a) return api.vec(-a.x, -a.y, -a.z) end
mt.__mul = function(a, b)
  local v, s = a, b
  if type(a) == "number" then v, s = b, a end
  if type(v) ~= "table" or type(s) ~= "number" then
    error("vec: * supports vec*scalar or scalar*vec only", 2)
  end
  return api.vec(v.x * s, v.y * s, v.z * s)
end
mt.__tostring = function(v)
  return string.format("vec(%g, %g, %g)", v.x, v.y, v.z)
end
api.sleep = function(dt) return yield(cfg.sleep_target(dt)) end
api.sleep_until = function(mjd) return yield(cfg.sleep_until_target(mjd)) end
"#;

/// Scenario-Lua host: owns the Lua interpreter + the physics sim it drives.
pub struct ScriptHost {
    lua: Lua,
    state: Rc<RefCell<SimState>>,
}

impl Default for ScriptHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptHost {
    /// Fresh interpreter (sandbox applied, `obiter` registered, camera
    /// headless) with an empty sim at MJD 51544.5 (J2000) and the built-in
    /// Sol registry.
    pub fn new() -> Self {
        let lua = Lua::new();
        let state = Rc::new(RefCell::new(SimState {
            mjd: Mjd::new(51544.5),
            ..Default::default()
        }));
        {
            // Sandbox: strip every side-effecting global (see module docs).
            for g in [
                "os", "io", "load", "loadfile", "dofile", "require", "package", "debug",
            ] {
                let _ = lua.globals().set(g, Value::Nil);
            }
            // `inner` holds every real member; the public `obiter` becomes a
            // frozen proxy over it at the end (read-only via __newindex).
            let inner = lua.create_table().expect("fresh Lua: create table");

            // Shared vec metatable: empty here; operators installed by the
            // preamble. `obiter.vec` captures the handle, so creation order
            // is vec-mt -> registrations -> preamble.
            let vec_mt = lua.create_table().expect("vec mt");

            let s = Rc::clone(&state);
            inner
                .set(
                    "get_mjd",
                    lua.create_function(move |_l, (): ()| Ok(s.borrow().mjd.0))
                        .expect("fn"),
                )
                .expect("set");
            let s = Rc::clone(&state);
            inner
                .set(
                    "set_mjd",
                    lua.create_function(move |_l, mjd: f64| {
                        s.borrow_mut().mjd = Mjd::new(mjd);
                        Ok(())
                    })
                    .expect("fn"),
                )
                .expect("set");
            let s = Rc::clone(&state);
            inner
                .set(
                    "log",
                    lua.create_function(move |_l, line: String| {
                        s.borrow_mut().log.push(line);
                        Ok(())
                    })
                    .expect("fn"),
                )
                .expect("set");
            let s = Rc::clone(&state);
            inner
                .set(
                    "warp",
                    lua.create_function(move |_l, secs: f64| {
                        if !(secs.is_finite() && secs >= 0.0) {
                            return Err(mlua::Error::external(ScriptError(
                                "warp: need finite seconds >= 0".into(),
                            )));
                        }
                        let mut st = s.borrow_mut();
                        let mut left = secs;
                        while left > 0.0 {
                            let h = left.min(WARP_SUBSTEP_S);
                            for (_, v) in &mut st.vessels {
                                v.step(h);
                            }
                            left -= h;
                        }
                        // single clock update: exact for whole days (an
                        // accumulation per sub-step drifted ~3e-9 MJD over 1 day)
                        st.mjd = Mjd::new(st.mjd.0 + secs / 86400.0);
                        Ok(())
                    })
                    .expect("fn"),
                )
                .expect("set");
            let s = Rc::clone(&state);
            let handle_mt = vec_mt.clone();
            inner
                .set(
                    "spawn",
                    lua.create_function(move |l, arg: String| {
                        // path if it names an existing file, else inline scn text
                        let text = match std::fs::read_to_string(Path::new(&arg)) {
                            Ok(t) => t,
                            Err(_) => arg.clone(),
                        };
                        let built =
                            physics::from_scn_text(&text, &planetary::sol(), Default::default())
                                .map_err(|e| {
                                    mlua::Error::external(ScriptError(format!("spawn: {e}")))
                                })?;
                        if built.is_empty() {
                            return Err(mlua::Error::external(ScriptError(
                                "spawn: scenario yielded no vessels".into(),
                            )));
                        }
                        let mut st = s.borrow_mut();
                        let out = l.create_table()?;
                        for (name, sim) in built {
                            let idx = st.vessels.len();
                            st.vessels.push((name, sim));
                            out.set(
                                idx + 1,
                                l.create_userdata(VesselHandle {
                                    idx,
                                    state: Rc::clone(&s),
                                    vec_mt: handle_mt.clone(),
                                })?,
                            )?;
                        }
                        Ok(out)
                    })
                    .expect("fn"),
                )
                .expect("set");

            // --- v1: vec constructor (operators attached by the preamble) ---
            let mt_for_vec = vec_mt.clone();
            inner
                .set(
                    "vec",
                    lua.create_function(move |l, (x, y, z): (f64, f64, f64)| {
                        vec3_to_lua(l, Vec3::new(x, y, z), &mt_for_vec)
                    })
                    .expect("fn"),
                )
                .expect("set");

            // --- v1: coroutine scheduler ------------------------------------
            // sleep targets are validated Rust-side; the Lua wrapper yields.
            let s = Rc::clone(&state);
            let sleep_target = lua
                .create_function(move |_l, dt: f64| -> mlua::Result<f64> {
                    if !(dt.is_finite() && dt > 0.0) {
                        return Err(mlua::Error::external(ScriptError(
                            "sleep: need finite dt > 0 s".into(),
                        )));
                    }
                    Ok(s.borrow().mjd.0 + dt / 86400.0)
                })
                .expect("fn");
            let s = Rc::clone(&state);
            let sleep_until_target = lua
                .create_function(move |_l, mjd: f64| -> mlua::Result<f64> {
                    if !(mjd.is_finite() && mjd > s.borrow().mjd.0) {
                        return Err(mlua::Error::external(ScriptError(
                            "sleep_until: need finite MJD > current MJD".into(),
                        )));
                    }
                    Ok(mjd)
                })
                .expect("fn");
            let s = Rc::clone(&state);
            inner
                .set(
                    "task",
                    lua.create_function(move |l, f: Function| -> mlua::Result<()> {
                        let th = l.create_thread(f)?;
                        // eager first run: body executes until its first yield
                        let yielded = th.resume::<Value>(()).map_err(|e| {
                            mlua::Error::external(ScriptError(format!("task: {e}")))
                        })?;
                        if th.status() != mlua::thread::ThreadStatus::Finished {
                            let wake = yielded.as_number().ok_or_else(|| {
                                mlua::Error::external(ScriptError(
                                    "task: body must yield obiter.sleep(dt) or obiter.sleep_until(mjd)"
                                        .into(),
                                ))
                            })?;
                            let mut st = s.borrow_mut();
                            let seq = st.next_task_seq;
                            st.next_task_seq += 1;
                            st.tasks.push(Task {
                                thread: th,
                                wake_mjd: wake,
                                seq,
                            });
                        }
                        Ok(())
                    })
                    .expect("fn"),
                )
                .expect("set");

            // --- v1: camera (optional embedder wiring; headless default) ----
            let cam_impl = lua.create_table().expect("cam impl");
            let s = Rc::clone(&state);
            cam_impl
                .set(
                    "mode",
                    lua.create_function(move |_l, (): ()| {
                        let st = s.borrow();
                        Ok(match &st.cam_hooks {
                            Some(h) => (h.mode)(),
                            None => "headless".to_string(),
                        })
                    })
                    .expect("fn"),
                )
                .expect("set");
            let s = Rc::clone(&state);
            let mt_for_cam = vec_mt.clone();
            cam_impl
                .set(
                    "pos",
                    lua.create_function(move |l, (): ()| {
                        let st = s.borrow();
                        let p = match &st.cam_hooks {
                            Some(h) => (h.pos)(),
                            None => st.cam_pos,
                        };
                        vec3_to_lua(l, p, &mt_for_cam)
                    })
                    .expect("fn"),
                )
                .expect("set");
            let s = Rc::clone(&state);
            cam_impl
                .set(
                    "set_pos",
                    lua.create_function(move |_l, t: Table| -> mlua::Result<()> {
                        let (x, y, z) =
                            (t.get::<f64>("x")?, t.get::<f64>("y")?, t.get::<f64>("z")?);
                        if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                            return Err(mlua::Error::external(ScriptError(
                                "camera.set_pos: finite x/y/z required".into(),
                            )));
                        }
                        s.borrow_mut().cam_pos = Vec3::new(x, y, z);
                        Ok(())
                    })
                    .expect("fn"),
                )
                .expect("set");
            let s = Rc::clone(&state);
            cam_impl
                .set(
                    "track",
                    lua.create_function(move |_l, args: Variadic<Value>| -> mlua::Result<()> {
                        let arg = args.first().cloned().unwrap_or(Value::Nil);
                        let name = match &arg {
                            Value::Nil => None,
                            Value::UserData(ud) => {
                                let h = ud.borrow::<VesselHandle>().map_err(|_| {
                                    mlua::Error::external(ScriptError(
                                        "camera.track: vessel handle or nil expected".into(),
                                    ))
                                })?;
                                Some(h.name())
                            }
                            _ => {
                                return Err(mlua::Error::external(ScriptError(
                                    "camera.track: vessel handle or nil expected".into(),
                                )))
                            }
                        };
                        s.borrow_mut().cam_track = name;
                        Ok(())
                    })
                    .expect("fn"),
                )
                .expect("set");
            let cam_public = lua.create_table().expect("cam public");
            inner.set("camera", cam_public.clone()).expect("set");

            // --- v1: version constants ---------------------------------------
            let lua_version: String = lua.globals().get("_VERSION").expect("_VERSION");
            inner.set("LUA_VERSION", lua_version).expect("set");
            inner.set("LUA_VERSION_NUM", 504).expect("set");
            inner
                .set("OBITER_VERSION", env!("CARGO_PKG_VERSION"))
                .expect("set");

            // --- preamble: vec operators + sleep/sleep_until wrappers --------
            let cfg = lua.create_table().expect("preamble cfg");
            cfg.set("mt", vec_mt).expect("set");
            cfg.set("sleep_target", sleep_target).expect("set");
            cfg.set("sleep_until_target", sleep_until_target)
                .expect("set");
            cfg.set("api", inner.clone()).expect("set");
            lua.load(HOST_PREAMBLE)
                .set_name("obiter:host_preamble")
                .call::<()>((cfg,))
                .expect("host preamble must run");

            // --- freeze: public obiter/camera are proxies with no raw members,
            // so *every* assignment hits __newindex and is rejected ----------
            let ro = lua
                .create_function(|_l, _: Variadic<Value>| -> mlua::Result<()> {
                    Err(mlua::Error::runtime("obiter: this table is read-only"))
                })
                .expect("fn");
            let freeze = |lua: &Lua, public: &Table, backing: &Table| -> mlua::Result<()> {
                let mt = lua.create_table()?;
                mt.set("__index", backing)?;
                mt.set("__newindex", &ro)?;
                mt.set("__metatable", false)?;
                public.set_metatable(Some(mt))
            };
            let public = lua.create_table().expect("obiter public");
            freeze(&lua, &public, &inner).expect("freeze obiter");
            freeze(&lua, &cam_public, &cam_impl).expect("freeze camera");
            lua.globals().set("obiter", public).expect("set globals");
        }
        Self { lua, state }
    }

    /// Windowed embedders (app/renderer) call this to back
    /// `obiter.camera.mode/pos` with the live camera; the CLI never does,
    /// leaving the documented headless defaults (`"headless"`, host-stored
    /// position). Must be called before scripts run to affect them.
    pub fn set_camera_hooks(&self, hooks: CameraHooks) {
        self.state.borrow_mut().cam_hooks = Some(hooks);
    }

    /// Effective camera mode name (embedder hook, else `"headless"`).
    pub fn camera_mode(&self) -> String {
        let st = self.state.borrow();
        match &st.cam_hooks {
            Some(h) => (h.mode)(),
            None => "headless".to_string(),
        }
    }

    /// Camera position the script last wrote via `obiter.camera.set_pos`
    /// (headless echo; default origin). The embedder reads it to drive its
    /// own camera; hook-provided positions do not flow through it.
    pub fn camera_pos(&self) -> Vec3 {
        self.state.borrow().cam_pos
    }

    /// Vessel name last passed to `obiter.camera.track` (`None` = cleared).
    pub fn camera_track(&self) -> Option<String> {
        self.state.borrow().cam_track.clone()
    }

    /// Resume every due task. Deterministic: lowest `wake_mjd` first, ties by
    /// registration sequence, re-selected after each resume. Pure MJD-clock
    /// driven — no wall-clock, no OS threads. Errors from a task body surface
    /// as `task #N: …`; the per-step resume budget bounds pathological
    /// non-advancing bodies.
    fn pump_tasks(&self) -> Result<(), ScriptError> {
        // 1e-9 MJD (~86 µs) slack: a wake target and the stepped clock reach
        // the same instant by different fp addition paths; exact `<=` could
        // drop a wake to the next step on a 1-ulp rounding difference.
        // Deterministic: the comparison is still a pure function of MJD.
        const WAKE_EPS_MJD: f64 = 1e-9;
        let mut budget = MAX_TASK_RESUMES_PER_STEP;
        loop {
            let due = {
                let st = self.state.borrow();
                let mjd = st.mjd.0 + WAKE_EPS_MJD;
                let mut best: Option<usize> = None;
                for (i, t) in st.tasks.iter().enumerate() {
                    if t.wake_mjd > mjd {
                        continue;
                    }
                    match best {
                        None => best = Some(i),
                        Some(b) => {
                            let bt = &st.tasks[b];
                            if (t.wake_mjd, t.seq) < (bt.wake_mjd, bt.seq) {
                                best = Some(i);
                            }
                        }
                    }
                }
                best
            };
            let Some(i) = due else { return Ok(()) };
            if budget == 0 {
                return Err(ScriptError(format!(
                    "task scheduler: exceeded {MAX_TASK_RESUMES_PER_STEP} resumes in one step (a task is not advancing the clock)"
                )));
            }
            budget -= 1;
            let task = self.state.borrow_mut().tasks.remove(i);
            match task.thread.resume::<Value>(()) {
                Ok(v) => {
                    if task.thread.status() != mlua::thread::ThreadStatus::Finished {
                        let wake = v.as_number().ok_or_else(|| {
                            ScriptError(format!(
                                "task #{}: body must yield obiter.sleep(dt) or obiter.sleep_until(mjd)",
                                task.seq
                            ))
                        })?;
                        self.state.borrow_mut().tasks.push(Task {
                            thread: task.thread,
                            wake_mjd: wake,
                            seq: task.seq,
                        });
                    }
                }
                Err(e) => return Err(ScriptError(format!("task #{}: {e}", task.seq))),
            }
        }
    }

    /// Load and run the script chunk ("setup" phase of upstream
    /// `clbkSimulationStart`). Any Lua error here is reported, not panicked.
    pub fn load_script(&self, name: &str, source: &str) -> Result<(), ScriptError> {
        self.lua
            .load(source)
            .set_name(name)
            .exec()
            .map_err(|e| ScriptError(format!("{name}: {e}")))
    }

    /// One frame: step every vessel `dt` [s], advance MJD, resume due
    /// coroutine tasks (deterministic order, see [`ScriptHost::pump_tasks`]),
    /// then call the script's `tick(dt)` if it defines one (upstream
    /// `clbkPostStep`).
    pub fn step(&self, dt: f64) -> Result<(), ScriptError> {
        {
            let mut st = self.state.borrow_mut();
            for (_, v) in &mut st.vessels {
                v.step(dt);
            }
            st.mjd = Mjd::new(st.mjd.0 + dt / 86400.0);
        }
        self.pump_tasks()?;
        if let Some(f) = match self.lua.globals().get("tick") {
            Ok(Value::Function(f)) => Some(f),
            Ok(Value::Nil) | Err(_) => None,
            Ok(_) => {
                return Err(ScriptError("`tick` global is not a function".into()));
            }
        } {
            f.call::<()>(dt)?;
        }
        Ok(())
    }

    /// `ticks` frames of `dt` seconds.
    pub fn run(&self, ticks: usize, dt: f64) -> Result<(), ScriptError> {
        for _ in 0..ticks {
            self.step(dt)?;
        }
        Ok(())
    }

    /// Host clock.
    pub fn mjd(&self) -> Mjd {
        self.state.borrow().mjd
    }

    /// Lines captured via `obiter.log`, in call order.
    pub fn log_lines(&self) -> Vec<String> {
        self.state.borrow().log.clone()
    }

    /// `(name, state)` of every live vessel — the host-side view (CLI report,
    /// app embed later).
    pub fn vessel_states(&self) -> Vec<(String, BodyState)> {
        let st = self.state.borrow();
        st.vessels
            .iter()
            .map(|(name, v)| (name.clone(), v.state))
            .collect()
    }
}
