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
//!
//! SSV fallback (issue: "T doesn't move me" on windows-ssv-edge): when the
//! caps come back unusable — zero mass and/or zero/absent thrusters, which
//! SSV produces on builds whose cfg reader stubs the engine parameters to
//! zero — `SSV_*` classes fall back to the real constants below (each cited
//! to the upstream SSV source), never to a zero nominal that would latch
//! the throttle dead. A generic `SSV_*` class with no table entry takes its
//! empty mass from `Mass =` in `Config/Vessels/<class>.cfg` when present
//! (SSV ships e.g. `SSV_DemoSat.cfg: Mass = 2174`), thrust as the
//! last-resort `VesselConfig` default — flying on honest phantoms beats a
//! dead zero latch.

use obcore::Vec3;
use physics::VesselConfig;

use crate::registry::AddonCaps;

/// Fuel budget (kg) the host grants an addon vessel in v0 (no shim
/// propellant API). shortcut: constant — upgrade when AddPropellantTank is
/// implemented in the shim.
pub const ADDON_FUEL_KG: f64 = 500.0;

/// Per-class fallback spec for SSV vessels whose caps read unusable.
/// Sources are the upstream SSV tree (`/root/workspace/SSV`, GPL, cited per
/// field below; LBM2KG = 0.45359237).
struct SsvSpec {
    /// Empty (dry) mass [kg] used when caps carry none.
    empty_kg: f64,
    /// Main-engine nominal thrust [N] (0 = class has no engine).
    thrust_n: f64,
    /// Main-engine specific impulse [s].
    isp_s: f64,
    /// Main propellant load [kg].
    fuel_kg: f64,
    /// One RCS/ACS thruster force [N].
    rcs_thrust_n: f64,
    /// RCS lever arm [m].
    rcs_arm_m: f64,
}

/// SSV `SSV_OV` (orbiter): OMS pods are the point-mass main engine (the
/// SSME/SRB ascent stack is ET-docked hardware this sim does not model).
const SSV_OV: SsvSpec = SsvSpec {
    // ORBITER_EMPTY_MASS_OV104 = 77564.3 - 3*6924 lb (Atlantis, OV-104):
    // SSV OV/ParameterValues.h:93.
    empty_kg: 68_142.3,
    // OMS_THRUST 26 700 N per pod x 2 pods: OV/ParameterValues.h:114.
    thrust_n: 53_400.0,
    // OMS_ISP0 = 316 * g0: OV/ParameterValues.h:129.
    isp_s: 316.0,
    // ORBITER_MAX_OMS_PROPELLANT_MASS 12 593.5 lb per pod x 2: :105.
    fuel_kg: 11_424.6,
    // RCS_THRUST 7 740 N per pod thruster: OV/ParameterValues.h:121.
    rcs_thrust_n: 7_740.0,
    // Aft RCS z-offset +-15.5 m (CreateThruster z=15.5/-15.5):
    // OV/Atlantis.cpp:3020-3022.
    rcs_arm_m: 15.5,
};

/// SSV Centaur G/G' stage: single RL10A-3-3A vacuum engine + ACS.
const fn centaur(empty_kg: f64, fuel_kg: f64) -> SsvSpec {
    SsvSpec {
        empty_kg,
        // RL10A33B_THRUST_VAC 66 723.32 N, two nozzles (thRL10[0..1]):
        // Centaur/Centaur.cpp:106, :233-234.
        thrust_n: 133_446.6,
        // RL10A33B_ISP_VAC = 436 * g0: Centaur/Centaur.cpp:107.
        isp_s: 436.0,
        fuel_kg,
        // ACS_THRUST_VAC 26.64 N: Centaur/Centaur.cpp:108.
        rcs_thrust_n: 26.64,
        // ACS mount |z| 2.9863 m (ACS_P1_POS_G): Centaur/Centaur.cpp:58.
        rcs_arm_m: 2.9863,
    }
}

/// G' empty/propellant: GPRIME_EMPTY_MASS / GPRIME_RL10_PROPELLANT_MASS,
/// Centaur/Centaur.cpp:101-102.
const SSV_CENTAURGPRIME: SsvSpec = centaur(2_948.35, 20_411.66);
/// G empty/propellant: G_EMPTY_MASS / G_RL10_PROPELLANT_MASS,
/// Centaur/Centaur.cpp:98-99.
const SSV_CENTAURG: SsvSpec = centaur(3_243.185, 14_560.32);

/// Table for the SSV classes with real numbers; `None` for every other
/// class (no entry, or a class with no engine by design — SSV_ET is a
/// hydrogen/oxygen tank: mass constants exist at ET/ET.cpp:79-82 but it
/// ships no thruster, so a Some with thrust 0 would only re-create the
/// zero-latch the caps path is being fixed for; it stays on the host
/// default, i.e. unflyable, honestly reported).
fn ssv_class_spec(class: &str) -> Option<&'static SsvSpec> {
    Some(match class.to_ascii_lowercase().as_str() {
        "ssv_ov" => &SSV_OV,
        "ssv_centaurgprime" => &SSV_CENTAURGPRIME,
        "ssv_centaurg" => &SSV_CENTAURG,
        _ => return None,
    })
}

/// Empty mass declared in the class cfg (`Mass = <kg>`, SSV convention in
/// `Config/Vessels/<class>.cfg`, e.g. SSV_DemoSat.cfg:5). Classic search:
/// plain `Config/Vessels` first, then the bundled SSV tree. A malformed
/// value is treated as absent.
fn class_cfg_mass_kg(class: &str) -> Option<f64> {
    for dir in ["Config/Vessels", "SSV/Config/Vessels"] {
        let path = std::path::Path::new(dir).join(format!("{class}.cfg"));
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line
                .strip_prefix("Mass")
                .or_else(|| line.strip_prefix("mass"))
            {
                if let Some(v) = rest
                    .split(';')
                    .next()?
                    .split_once('=')
                    .and_then(|(_, v)| v.trim().parse::<f64>().ok())
                {
                    if v > 0.0 {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

/// Translate addon-reported caps into a physics config. `None` when the
/// addon reported no usable mass or no thruster (a vessel that cannot
/// thrust or has zero mass is not spawnable — loud caller, silent shim)
/// AND no SSV fallback applies. Usable caps always win verbatim — the
/// fallback only fills what the addon failed to report.
pub fn vessel_config(caps: &AddonCaps) -> Option<VesselConfig> {
    let main_thrust = caps.thrusters.first().map(|t| t.1).unwrap_or(0.0);
    let usable = caps.empty_mass_kg > 0.0 && !caps.thrusters.is_empty() && main_thrust > 0.0;
    let spec = ssv_class_spec(&caps.class);
    let generic_ssv = caps.class.to_ascii_lowercase().starts_with("ssv_");
    if !usable && spec.is_none() && !generic_ssv {
        if caps.empty_mass_kg <= 0.0 || caps.thrusters.is_empty() {
            return None;
        }
        // Pre-SSV-fallback contract: usable mass + thrusters (even a
        // zero-max group, upstream ships those) map through unchanged.
        let (dir, max_thrust, pos) = caps.thrusters[0];
        let mut cfg = VesselConfig::default();
        cfg.mass = caps.empty_mass_kg + ADDON_FUEL_KG;
        cfg.fuel_mass = ADDON_FUEL_KG;
        cfg.thrust_n = max_thrust;
        cfg.engine_dir = Vec3::new(dir[0], dir[1], dir[2]);
        cfg.main_lever_arm = Vec3::new(pos[0], pos[1], pos[2]);
        return Some(cfg);
    }
    let mut cfg = VesselConfig::default();
    if usable {
        let (dir, max_thrust, pos) = caps.thrusters[0];
        cfg.mass = caps.empty_mass_kg + ADDON_FUEL_KG;
        cfg.fuel_mass = ADDON_FUEL_KG;
        cfg.thrust_n = max_thrust;
        // R2-A1b: SSV defines group-0 (SSME) at z=-12.5 aft with dir
        // (0,0,+1) — the Orbiter DefThruster grammar, where `dir` is the
        // APPLIED-THRUST vector (upstream DeltaGlider ships the same).
        // VesselConfig::engine_dir is the EXHAUST direction (force =
        // -dir), so an SSV caps-verbatim adoption runs every main burn
        // retrograde. Negate on adoption for SSV-family classes only —
        // non-SSV addons (testaddon fixtures) already speak exhaust.
        let flip = spec.is_some() || generic_ssv;
        cfg.engine_dir = if flip {
            Vec3::new(-dir[0], -dir[1], -dir[2])
        } else {
            Vec3::new(dir[0], dir[1], dir[2])
        };
        cfg.main_lever_arm = Vec3::new(pos[0], pos[1], pos[2]);
    }
    if let Some(spec) = spec {
        // caps mass wins when present (live UpdateMassAndCoG value).
        if caps.empty_mass_kg <= 0.0 {
            let empty = class_cfg_mass_kg(&caps.class).unwrap_or(spec.empty_kg);
            cfg.mass = empty + spec.fuel_kg;
            cfg.fuel_mass = spec.fuel_kg;
        }
        if cfg.thrust_n <= 0.0 {
            cfg.thrust_n = spec.thrust_n;
            cfg.isp_s = spec.isp_s;
        }
        // RCS numbers only from the table: the caps readback carries no
        // thruster-group detail, and the default 4 kN @ 10 m is a DG-sized
        // phantom on an 85 t orbiter / 2.9 t stage.
        cfg.rcs_thrust_n = spec.rcs_thrust_n;
        cfg.rcs_arm_m = spec.rcs_arm_m;
    } else if generic_ssv {
        // Generic SSV_*: cfg Mass= where shipped, else default mass; thrust
        // stays the default 10 kN phantom (last resort, never zero).
        if caps.empty_mass_kg > 0.0 {
            cfg.mass = caps.empty_mass_kg + ADDON_FUEL_KG;
            cfg.thrust_n = cfg.thrust_n.max(physics::VesselConfig::default().thrust_n);
        } else if let Some(empty) = class_cfg_mass_kg(&caps.class) {
            cfg.mass = empty + cfg.fuel_mass;
        }
    }
    if cfg.mass <= 0.0 || cfg.thrust_n <= 0.0 {
        return None;
    }
    Some(cfg)
}
