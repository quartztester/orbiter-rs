// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Addon caps → [`physics::VesselConfig`], so a scenario vessel whose class
//! resolves through [`crate::registry::AddonRegistry`] flies with the mass
//! and thrust the addon itself reported from `clbkSetClassCaps`.
//!
//! Mapping (v0, documented):
//! - `config.mass` = addon empty mass + 500 kg host-side fuel budget (the
//!   shim has no propellant API yet — fuel bookkeeping stays host-owned).
//! - `config.thrust_n` = max thrust of thruster group 0 (main); additional
//!   groups ignored in v0.
//! - `config.engine_dir` = group-0 exhaust direction (body frame), as the
//!   addon declared it.

use obcore::Vec3;
use physics::VesselConfig;

use crate::registry::AddonCaps;

/// Fuel budget (kg) the host grants an addon vessel in v0 (no shim
/// propellant API). shortcut: constant — upgrade when AddPropellantTank is
/// implemented in the shim.
pub const ADDON_FUEL_KG: f64 = 500.0;

/// Translate addon-reported caps into a physics config. `None` when the
/// addon reported no usable mass or no thruster (a vessel that cannot
/// thrust or has zero mass is not spawnable — loud caller, silent shim).
pub fn vessel_config(caps: &AddonCaps) -> Option<VesselConfig> {
    if caps.empty_mass_kg <= 0.0 || caps.thrusters.is_empty() {
        return None;
    }
    let (dir, max_thrust, pos) = caps.thrusters[0];
    let mut cfg = VesselConfig::default();
    cfg.mass = caps.empty_mass_kg + ADDON_FUEL_KG;
    cfg.fuel_mass = ADDON_FUEL_KG;
    cfg.thrust_n = max_thrust;
    cfg.engine_dir = Vec3::new(dir[0], dir[1], dir[2]);
    cfg.main_lever_arm = Vec3::new(pos[0], pos[1], pos[2]);
    Some(cfg)
}
