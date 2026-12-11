// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! script — T26 scenario Lua host v0 (M5).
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
//! `math` + `table` + `print`. No filesystem, process or dynamic-library
//! access exists beyond the `obiter` table above. (`print` goes to the
//! process stdout — the host cannot capture it; prefer `obiter.log`.)
//! `unsafe` lives only inside mlua; this crate is `forbid(unsafe_code)`.

#![forbid(unsafe_code)]

use mlua::{Lua, Table, UserData, UserDataMethods, Value};
use obcore::{BodyState, Mjd, Quat, Vec3};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// Seconds advanced per `warp` sub-step (RK4 stability bound; same ceiling
/// the CLI simulate path uses for long runs).
const WARP_SUBSTEP_S: f64 = 60.0;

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

/// Everything the script can mutate: clock, vessels, captured log lines.
/// Shared (Rc) between the Rust host and the registered `obiter` closures;
/// never borrowed across a Lua call, so re-entry from `tick` is safe.
#[derive(Default)]
struct SimState {
    mjd: Mjd,
    vessels: Vec<(String, physics::VesselSim)>,
    log: Vec<String>,
}

fn vec3_to_lua(lua: &Lua, v: Vec3) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("x", v.x)?;
    t.set("y", v.y)?;
    t.set("z", v.z)?;
    Ok(t)
}

/// Opaque handle into [`SimState::vessels`] exposed to Lua.
struct VesselHandle {
    idx: usize,
    state: Rc<RefCell<SimState>>,
}

impl UserData for VesselHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("name", |_lua, this, ()| {
            let st = this.state.borrow();
            Ok(st.vessels[this.idx].0.clone())
        });
        methods.add_method("get_state", |lua, this, ()| {
            let st = this.state.borrow();
            let v = &st.vessels[this.idx].1;
            let t = lua.create_table()?;
            t.set("pos", vec3_to_lua(lua, v.state.pos)?)?;
            t.set("vel", vec3_to_lua(lua, v.state.vel)?)?;
            let q = v.state.quat.unwrap_or(Quat::IDENTITY);
            let qt = lua.create_table()?;
            qt.set("x", q.v.x)?;
            qt.set("y", q.v.y)?;
            qt.set("z", q.v.z)?;
            qt.set("s", q.s)?;
            t.set("quat", qt)?;
            t.set("omega", vec3_to_lua(lua, v.omega)?)?;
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
    /// Fresh interpreter (sandbox applied, `obiter` registered) with an empty
    /// sim at MJD 51544.5 (J2000) and the built-in Sol registry.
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
            let api = lua.create_table().expect("fresh Lua: create table");
            let s = Rc::clone(&state);
            api.set(
                "get_mjd",
                lua.create_function(move |_l, (): ()| Ok(s.borrow().mjd.0))
                    .expect("fn"),
            )
            .expect("set");
            let s = Rc::clone(&state);
            api.set(
                "set_mjd",
                lua.create_function(move |_l, mjd: f64| {
                    s.borrow_mut().mjd = Mjd::new(mjd);
                    Ok(())
                })
                .expect("fn"),
            )
            .expect("set");
            let s = Rc::clone(&state);
            api.set(
                "log",
                lua.create_function(move |_l, line: String| {
                    s.borrow_mut().log.push(line);
                    Ok(())
                })
                .expect("fn"),
            )
            .expect("set");
            let s = Rc::clone(&state);
            api.set(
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
            api.set(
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
                            })?,
                        )?;
                    }
                    Ok(out)
                })
                .expect("fn"),
            )
            .expect("set");
            lua.globals().set("obiter", api).expect("set globals");
        }
        Self { lua, state }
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

    /// One frame: step every vessel `dt` [s], advance MJD, then call the
    /// script's `tick(dt)` if it defines one (upstream `clbkPostStep`).
    pub fn step(&self, dt: f64) -> Result<(), ScriptError> {
        {
            let mut st = self.state.borrow_mut();
            for (_, v) in &mut st.vessels {
                v.step(dt);
            }
            st.mjd = Mjd::new(st.mjd.0 + dt / 86400.0);
        }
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
