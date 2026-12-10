// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! ScenarioBridge: turn a parsed scenario into initial vessel states.
//!
//! Supported vessel forms:
//! - modern `STATUS { BASE_STATE { Pos / Vel } }`: taken verbatim as the ECI
//!   state. shortcut: BASE_STATE is base-relative upstream; treated as
//!   primary-body ECI until base-frame offsets exist.
//! - legacy one-line `STATUS Landed <body>` (optionally `ALT <m>`): placed at
//!   rest on the +X axis at `radius + ALT` of the named body.
//!   shortcut: surface vessels unsupported beyond this static point — no body
//!   rotation, no surface frame, position is arbitrary in longitude; upgrade
//!   when surface frames land.
//! - legacy `STATUS Orbit <body> <altitude>`: circular prograde equatorial
//!   orbit at `radius + altitude` (same static-body shortcut as [`crate::newton`]).
//!
//! Vessels with none of the above are skipped.

use obcore::{BodyState, Vec3};
use planetary::PlanetarySystem;
use scn::{Scenario, Vessel};

/// Initial `(name, state)` for every vessel in `scenario` that yields a
/// point-mass state under `system` (typically `planetary::sol()`).
pub fn initial_states(scenario: &Scenario, system: &PlanetarySystem) -> Vec<(String, BodyState)> {
    scenario
        .vessels
        .iter()
        .filter_map(|v| vessel_state(v, system))
        .collect()
}

fn vessel_state(v: &Vessel, system: &PlanetarySystem) -> Option<(String, BodyState)> {
    let status = v.status.as_ref()?;
    if let Some(bs) = status.base_state {
        if let (Some(pos), Some(vel)) = (bs.pos, bs.vel) {
            return Some((v.name.clone(), BodyState::new(pos, vel)));
        }
    }
    let mut words = status.text.as_deref()?.split_whitespace();
    let (kind, body_name) = (words.next()?, words.next()?);
    let body = system.lookup(body_name)?;
    match kind.to_ascii_lowercase().as_str() {
        "landed" => {
            let alt = extra_f64(v, "alt").unwrap_or(0.0);
            Some((
                v.name.clone(),
                BodyState::new(Vec3::new(body.radius + alt, 0.0, 0.0), Vec3::ZERO),
            ))
        }
        "orbit" => {
            let alt: f64 = words.next()?.parse().ok()?;
            let r = body.radius + alt;
            let v_circ = (body.mu / r).sqrt();
            Some((v.name.clone(), BodyState::new(Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, v_circ, 0.0))))
        }
        _ => None,
    }
}

/// Case-insensitive numeric lookup in vessel `unknown` keys (legacy block
/// keys such as `ALT` end up there).
fn extra_f64(v: &Vessel, key: &str) -> Option<f64> {
    v.unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, val)| val.trim().parse().ok())
}
