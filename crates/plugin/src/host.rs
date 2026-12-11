// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Safe host wrapper: binds the per-tick [`plugin_api::HostApi`] callbacks to
//! a [`physics::VesselSim`] and applies plugin commands at step boundaries.
//!
//! Zero `unsafe` is possible here because every raw pointer (the bridge
//! `ctx`, the vtable calls) is confined to [`crate::loader`]; this module
//! only moves plain data across the step boundary.
//!
//! Command application mirrors `agc::server::apply` (the TCP/UDP bridge):
//! throttle scales `config.thrust_n` from the nominal (so the Tsiolkovsky
//! `ṁ = F/(Isp·g0)` bookkeeping follows identically), `0` closes the burn
//! window, a nonzero throttle with no open window opens one pointing along
//! the current attitude target — with one deliberate improvement: changing
//! the *attitude* also re-points an already-open burn window, so a
//! prograde→retrograde flip actually flips the thrust direction.

use crate::Plugin;
use physics::{AttitudeMode, BurnDir, VesselSim};
use plugin_api::AbiAttitudeMode;
use std::cell::Cell;

/// Per-tick host view shared between the `extern "C"` shims (in
/// [`crate::loader`]) and [`PluginHost::step`]. The sim reference is
/// read-only; the two `Cell`s are the command out-box — writes from the
/// shims during a tick, drained by `step` at the boundary. Fields are
/// `pub(crate)` solely so `loader`'s shims can reach them; they are the
/// crate-internal half of the FFI contract, not public API.
pub(crate) struct TickBridge<'a> {
    pub(crate) sim: &'a VesselSim,
    pub(crate) throttle: Cell<Option<f32>>,
    pub(crate) attitude: Cell<Option<AbiAttitudeMode>>,
    pub(crate) start_mjd: f64,
}

/// Drives one [`Plugin`] against one [`VesselSim`].
///
/// Tick cadence: [`step`](Self::step) calls the plugin's `tick` **before**
/// each physics step; the commands it issued are applied, then `sim.step(dt)`
/// runs — commands take effect at the step boundary, never mid-step.
pub struct PluginHost {
    plugin: Plugin,
    start_mjd: f64,
    /// `config.thrust_n` the throttle fraction scales from (captured at
    /// construction, like the agc bridge's `nominal_thrust`).
    nominal_thrust: f64,
}

impl PluginHost {
    /// Bind a loaded plugin. `start_mjd` anchors `sim_time_mjd()`;
    /// `sim.config.thrust_n` at this moment is the nominal 1.0 throttle.
    pub fn new(plugin: Plugin, sim: &VesselSim, start_mjd: f64) -> Self {
        PluginHost {
            plugin,
            start_mjd,
            nominal_thrust: sim.config.thrust_n,
        }
    }

    /// The loaded plugin's name.
    pub fn plugin_name(&self) -> &str {
        self.plugin.name()
    }

    /// One plugin tick + one physics step of `dt` seconds.
    pub fn step(&mut self, sim: &mut VesselSim, dt: f64) {
        let bridge = TickBridge::new(&*sim, self.start_mjd);
        let api = bridge.host_api();
        self.plugin.tick(&api, dt);
        // Drain before touching `sim` mutably (ends the bridge borrow).
        let attitude = bridge.take_attitude();
        let throttle = bridge.take_throttle();
        drop(bridge);
        // Apply at the step boundary; attitude first so a throttle command
        // in the same tick opens/points its burn window the new direction.
        if let Some(mode) = attitude {
            apply_attitude(sim, mode);
        }
        if let Some(level) = throttle {
            apply_throttle(sim, level, self.nominal_thrust);
        }
        sim.step(dt);
    }

    /// Unload the plugin (Drop: deinit + dlclose) and hand back nothing —
    /// explicit for readability at call sites that want the ordering clear.
    pub fn unload(self) {
        drop(self);
    }
}

/// Throttle command, agc/server.rs semantics: scale thrust from nominal,
/// `0` = cutoff (close the burn window), nonzero opens an open-ended window
/// in the current attitude direction if none is open.
fn apply_throttle(sim: &mut VesselSim, level: f32, nominal_thrust: f64) {
    let l = level.clamp(0.0, 1.0) as f64;
    sim.config.thrust_n = l * nominal_thrust;
    if l == 0.0 {
        sim.burn = None;
    } else if sim.burn.is_none() {
        sim.burn = Some((sim.t, f64::INFINITY, burn_dir(sim)));
    }
}

/// Attitude command: map to the physics autopilot target and re-point any
/// open burn window (see module docs for the deliberate delta vs agc).
fn apply_attitude(sim: &mut VesselSim, mode: AbiAttitudeMode) {
    sim.attitude = Some(match mode {
        AbiAttitudeMode::Prograde => AttitudeMode::Prograde,
        AbiAttitudeMode::Retrograde => AttitudeMode::Retrograde,
        // Hold is the one variant carrying state: the current attitude,
        // sampled at command time.
        AbiAttitudeMode::Hold => AttitudeMode::Hold(sim.att()),
        AbiAttitudeMode::Manual => {
            sim.attitude = None; // manual RCS: burn window untouched
            return;
        }
    });
    if let Some((t0, t1, _)) = sim.burn {
        sim.burn = Some((t0, t1, burn_dir(sim)));
    }
}

/// Burn direction for the current attitude target (same mapping as
/// `agc::server::BurnDirOf`: Hold/Manual keep whatever the burn was; at
/// open time the fallback is Prograde).
fn burn_dir(sim: &VesselSim) -> BurnDir {
    match sim.attitude {
        Some(AttitudeMode::Retrograde) => BurnDir::Retrograde,
        Some(AttitudeMode::Radial) => BurnDir::Radial,
        _ => BurnDir::Prograde,
    }
}
