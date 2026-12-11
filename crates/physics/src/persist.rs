// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Scenario persistence (T14): [`VesselSim`] → `.scn` text and back.
//!
//! The writer is hand-rolled (`format!`, no new deps) and emits exactly the
//! grammar the `scn` crate parses (see `scn::parse_str`):
//! - orbiting vessels: modern `BEGIN_VESSEL` block with
//!   `STATUS { BASE <body> BASE_STATE { Pos / Vel } }` — the form
//!   [`crate::bridge`] reads verbatim as the primary-body ECI state
//!   (`bridge` module docs; upstream saves the same block, Orbiter
//!   `Vessel::SaveState` writes `BASE_STATE` pos/vel).
//! - landed vessels: legacy one-liner `STATUS Landed <body>` plus
//!   `ALT <m>` and `POS <lng> <lat>` in degrees — the surface grammar
//!   [`crate::bridge`] resolves through `ephem` rotation angles.
//! - numbers: state vectors at `{:.17e}` (exact f64 round-trip), so a
//!   save→parse cycle reproduces orbiting states bit-exactly; lat/lon are
//!   written at `{:.10}` degrees.
//!
//! [`from_scn_text`] reuses the existing scenario→bridge path
//! ([`crate::bridge::initial_states`]); `VesselConfig` (not an scn
//! concept) is supplied by the caller and applied to every vessel.
//! Docked vessels round-trip: [`to_scn_text`] writes the upstream
//! `DOCKINFO` record for each side of a pair, and [`from_scn_text`]
//! re-applies the rigid link through [`crate::bridge::dock_links`].
//!
//! shortcut: attitude (quat) and RCS state are not part of the scn grammar
//! we emit — parsed vessels start at rest attitude like upstream legacy
//! restores without an ATTITUDE block.

use crate::{bridge, vessel::VesselSim};
use obcore::{BodyState, Mjd};
use planetary::PlanetarySystem;
use scn::{Scenario, ScnError, Vessel};

/// One vessel for [`to_scn_text`]: `(name, frame-body name, sim)`.
pub type ScnVessel<'a> = (&'a str, &'a str, &'a VesselSim);

/// Serialise vessels into a `.scn` text (UTF-8, `\n` line endings).
/// `focus` names the focused vessel when given.
pub fn to_scn_text(vessels: &[ScnVessel<'_>], mjd: Mjd, focus: Option<&str>) -> String {
    let mut out = String::new();
    out.push_str("BEGIN_DESC\nSaved by orbiter-rs physics::persist (T14)\nEND_DESC\n");
    out.push_str("BEGIN_ENVIRONMENT\n  System Sol\n");
    out.push_str(&format!("  Date MJD {:.12}\n", mjd.0));
    out.push_str("END_ENVIRONMENT\n");
    if let Some(f) = focus {
        out.push_str(&format!("BEGIN_FOCUS\n  Ship {f}\nEND_FOCUS\n"));
    }
    // T31: upstream writes each mated vessel's own dock list, so both sides
    // of a pair get a DOCKINFO record (ref Src/Orbiter/Vessel.cpp:8382-8387,
    // WriteStatus: `  DOCKINFO i:j,Name`). v0 models one port pair and the
    // link lives only on the child, so precompute the reciprocal record
    // keyed by the partner's (already scenario-resolved, exact) name.
    let reciprocal: Vec<(String, String)> = vessels
        .iter()
        .filter_map(|(name, _, sim)| {
            sim.dock.as_ref().map(|d| {
                (
                    d.partner.clone(),
                    format!("  DOCKINFO {}:{},{}\n", d.partner_port, d.own_port, name),
                )
            })
        })
        .collect();
    for (name, body, sim) in vessels {
        out.push_str(&format!("BEGIN_VESSEL {name}\n"));
        match (sim.nav, sim.anchor) {
            (crate::vessel::NavMode::Surface, Some((lat, lon, alt, _))) => {
                // legacy surface grammar: POS is "lng lat" in degrees
                // (bridge::pos_latlon), ALT in metres.
                out.push_str(&format!("  STATUS Landed {body}\n"));
                out.push_str(&format!("  ALT {:.10}\n", alt));
                out.push_str(&format!(
                    "  POS {:.10} {:.10}\n",
                    lon.to_degrees(),
                    lat.to_degrees()
                ));
            }
            _ => {
                out.push_str("  STATUS\n  {\n");
                out.push_str(&format!("    BASE {body}\n"));
                out.push_str("    BASE_STATE\n    {\n");
                out.push_str(&format!(
                    "      Pos {:.17e} {:.17e} {:.17e}\n",
                    sim.state.pos.x, sim.state.pos.y, sim.state.pos.z
                ));
                out.push_str(&format!(
                    "      Vel {:.17e} {:.17e} {:.17e}\n",
                    sim.state.vel.x, sim.state.vel.y, sim.state.vel.z
                ));
                out.push_str("    }\n  }\n");
            }
        }
        // Docked vessels get the upstream record `own:partner,Name`
        // (ref Src/Orbiter/Vessel.cpp:8384); undocked ones get none.
        if let Some(d) = &sim.dock {
            out.push_str(&format!(
                "  DOCKINFO {}:{},{}\n",
                d.own_port, d.partner_port, d.partner
            ));
        }
        if let Some((_, line)) = reciprocal.iter().find(|(p, _)| p == name) {
            out.push_str(line);
        }
        out.push_str("END_VESSEL\n");
    }
    out
}

impl VesselSim {
    /// Single-vessel scn file (focus = this vessel). `body` names the
    /// frame body for the emitted STATUS line/block.
    pub fn to_scn_text(&self, name: &str, body: &str, mjd: Mjd) -> String {
        to_scn_text(&[(name, body, self)], mjd, Some(name))
    }
}

/// Frame-body name for an scn vessel: `STATUS <kind> <body>` second word,
/// else the `BASE` field inside a `STATUS { … }` block.
fn vessel_body_name(v: &Vessel) -> Option<String> {
    let st = v.status.as_ref()?;
    if let Some(t) = st.text.as_deref() {
        if let Some(word) = t.split_whitespace().nth(1) {
            return Some(word.to_string());
        }
    }
    st.fields
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("BASE"))
        .map(|(_, val)| val.trim().to_string())
}

/// Rebuild simulatable vessels from `.scn` text: parse with `scn`, take
/// initial states through [`crate::bridge::initial_states`] (the same path
/// the CLI simulate command uses), attach `config` and the frame primary.
/// Landed vessels get their surface anchor back (lat/lon/alt + the body
/// rotation at the scenario date) and the bridge state verbatim.
/// Vessels the bridge cannot place are skipped.
pub fn from_scn_text(
    text: &str,
    system: &PlanetarySystem,
    config: crate::vessel::VesselConfig,
) -> Result<Vec<(String, VesselSim)>, ScnError> {
    let sc: Scenario = scn::parse_str(text)?;
    let mjd = sc.environment.date.unwrap_or_else(|| Mjd::new(0.0));
    let states = bridge::initial_states(&sc, system, &mjd);
    let eph = ephem::Ephemeris {
        system: system.clone(),
    };
    let mut out = Vec::new();
    for (name, state) in states {
        let built = || -> Option<VesselSim> {
            let v = sc.vessels.iter().find(|v| v.name == name)?;
            let body_name = vessel_body_name(v)?;
            let body = eph.body(&body_name)?;
            let primary = crate::vessel::Primary::from_body(body);
            let landed = v
                .status
                .as_ref()
                .and_then(|s| s.text.clone())
                .map(|t| {
                    t.split_whitespace()
                        .next()
                        .unwrap_or("")
                        .eq_ignore_ascii_case("Landed")
                })
                .unwrap_or(false);
            Some(if landed {
                let (lat, lon, alt) = bridge::landed_surface_params(v);
                let rot0 = eph.rotation_angle(&body_name, &mjd).unwrap_or(0.0);
                let mut s = VesselSim::landed(
                    config,
                    primary,
                    lat.to_radians(),
                    lon.to_radians(),
                    alt,
                    rot0,
                );
                // verbatim bridge state (its own geodetic helper) so a
                // save→load→save cycle is a fixed point
                s.state = BodyState {
                    pos: state.pos,
                    vel: state.vel,
                    quat: Some(obcore::Quat::IDENTITY),
                };
                s
            } else {
                VesselSim::orbital(
                    config,
                    primary,
                    BodyState {
                        pos: state.pos,
                        vel: state.vel,
                        quat: Some(obcore::Quat::IDENTITY),
                    },
                )
            })
        };
        if let Some(sim) = built() {
            out.push((name, sim));
        }
    }
    // T31: DOCKINFO records restore the rigid link, same capture as the
    // CLI apply loop (bridge::dock_links -> dock_to). A pair with one side
    // unbuildable stays free-flight (like the CLI's fallback).
    for pair in bridge::dock_links(&sc) {
        let pos = |n: &str| out.iter().position(|(v, _)| v == n);
        let (Some(ci), Some(pi)) = (pos(&pair.vessel), pos(&pair.partner)) else {
            continue;
        };
        let partner = out[pi].1.clone();
        out[ci]
            .1
            .dock_to(&partner, &pair.partner, &pair.own_port, &pair.partner_port);
    }
    Ok(out)
}
