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
//! Attitude round-trips through the upstream `AROT`/`VROT` records
//! (degrees): writer mirrors `Vessel::WriteDefault` (orbiter-ref
//! `Src/Orbiter/Vessel.cpp:8331-8352` — `AROT` written unconditionally in
//! both the landed and freeflight arms, `VROT` only in freeflight and only
//! while `|omega|^2 > 1e-8 rad^2/s^2`); reader mirrors
//! `Vesselstatus.cpp:92-97,316-321` (degrees → radians, absent = identity
//! attitude and zero rate, as upstream's zero-initialised `VESSELSTATUS`).
//! Euler↔quat conversions are upstream's exact formulas (`Util.h:51-56` /
//! `Vecmat.cpp:96-105`), applied to our body→inertial quat — see
//! [`obcore::Quat::to_euler_arot`]. For landed vessels upstream's AROT are
//! the euler angles of the *horizon-local* `land_rot`; we store them on the
//! vessel quat verbatim and read them back unconditionally (LIVEQA-3: no
//! upstream `arot.x <= 4.0` flag check — our landed saves carry the true
//! attitude there, see [`landed_quat`]).
//! shortcut: RCS fuel state is not part of the grammar we emit.

use crate::{bridge, vessel::VesselSim};
use obcore::{BodyState, Mjd, Quat, Vec3};
use planetary::PlanetarySystem;
use scn::{Scenario, ScnError, Vessel};

/// `STATUS Landed <body>` vessel (persist restore + app seeding share this
/// detection so both arms agree on which hulls get the pad attitude).
pub fn vessel_is_landed(v: &Vessel) -> bool {
    v.status
        .as_ref()
        .and_then(|s| s.text.clone())
        .map(|t| {
            t.split_whitespace()
                .next()
                .unwrap_or("")
                .eq_ignore_ascii_case("Landed")
        })
        .unwrap_or(false)
}

/// Landed vessel body→inertial attitude (T56 rules, Vesselstatus.cpp:180-190):
/// a pad `HEADING` (`surf_hdg`) selects local-vertical + compass heading —
/// resolved through the ATTACHED chain (R3-A1: an anchored hull like
/// Discovery→MLP-3→LC-39B carries neither POS nor HEADING of its own and
/// used to seed at identity, lying the stack in the ecliptic); else the
/// vessel's `AROT` euler triple; else identity (genuinely absent).
/// LIVEQA-3: upstream's `arot.x <= 4.0` "extended info" gate
/// (`Vesselstatus.cpp:587-590`, parked default `arot.x = 10`) is NOT applied
/// — our own landed saves write the true attitude as AROT (a pad at heading
/// 090 has euler x = 90°) and carry no HEADING, so the gate resurrected every
/// F9-landed reload at identity. Shared by scn restore below and
/// `app::seed_sims` so a seeded hull sits on the pad in the pose the
/// restore path would give it.
pub fn landed_quat(
    eph: &ephem::Ephemeris,
    body: &str,
    scenario: &Scenario,
    v: &Vessel,
    mjd: &Mjd,
) -> Quat {
    let (lat, lon) = bridge::landed_pos_in(scenario, v);
    match bridge::landed_heading_in(scenario, v)
        .and_then(|hd| bridge::landed_surface_rot(eph, body, lat, lon, hd, mjd))
    {
        Some(rot) => crate::vessel::quat_from_rot(rot),
        None => match v.arot {
            Some(d) => obcore::Quat::from_euler_arot(obcore::Vec3::new(
                d[0].to_radians(),
                d[1].to_radians(),
                d[2].to_radians(),
            )),
            _ => Quat::IDENTITY,
        },
    }
}

/// One vessel for [`to_scn_text`]: `(name, frame-body name, sim)`.
pub type ScnVessel<'a> = (&'a str, &'a str, &'a VesselSim);

/// Serialise vessels into a `.scn` text (UTF-8, `\n` line endings).
/// `focus` names the focused vessel when given.
///
/// Issue #4 null-focus guard (single root for the app F9 save and the CLI
/// `--save-out`): a `focus` that does not name one of the serialised
/// vessels is dropped and the FOCUS block omitted. Upstream Orbiter 14
/// crashes loading such a file (its fix PR 761 refuses the save with a
/// message); OUR decision is to save normally WITHOUT the focus field, so
/// every written scenario reloads cleanly.
pub fn to_scn_text(vessels: &[ScnVessel<'_>], mjd: Mjd, focus: Option<&str>) -> String {
    to_scn_text_addon(vessels, mjd, focus, &[], &[])
}

/// [`to_scn_text`] plus per-vessel addon state: `addon_state` entries
/// `(vessel name, payload)` are emitted inside the vessel block as a
/// versioned one-line `ADDON_STATE` record (payload from
/// [`encode_addon_block`]) — the A1 (AUDIT_TODOS) save path for DLL-owned
/// state captured through the shim's clbkSaveState drive. The `scn`
/// parser's unknown-key tolerance (PARKING_BRAKE precedent) keeps the
/// file grammar-legal; the app feeds the payload back on reload.
/// `classes` entries `(vessel name, class)` emit the upstream
/// `CLASSNAME` record — without it a saved vessel reloads with
/// class = name and loses class-owned behavior (addon class lookup,
/// engine-spec table).
pub fn to_scn_text_addon(
    vessels: &[ScnVessel<'_>],
    mjd: Mjd,
    focus: Option<&str>,
    addon_state: &[(&str, &str)],
    classes: &[(&str, &str)],
) -> String {
    let focus = focus.filter(|f| vessels.iter().any(|(n, _, _)| n == f));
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
        if let Some((_, class)) = classes.iter().find(|(n, _)| n == name) {
            out.push_str(&format!("  CLASSNAME {class}\n"));
        }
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
                // AROT written unconditionally, like upstream's landed arm
                // (Vessel.cpp:8338-8340); no VROT landed (VROT's slot
                // doubles as ALT there, Vesselstatus.cpp:322).
                push_arot(&mut out, sim);
                // T43 parking brake. No upstream scn token exists: grep of
                // the ref tree Src/, Config/, Scenarios/ for PARKING/BRAKE
                // finds only the DG *airbrake* record
                // (`AerodynSubsys.cpp:332 SaveState(scn, "AIRBRAKE")`), a
                // different subsystem — so we serialise inside OUR landed
                // block as our own record; the `scn` parser tolerates
                // unknown vessel keys verbatim (`Vessel::unknown`,
                // scn parser.rs:584), so the file stays upstream-grammar
                // legal.
                out.push_str(&format!(
                    "  PARKING_BRAKE {}\n",
                    if sim.parking_brake { 1 } else { 0 }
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
                push_arot(&mut out, sim);
                // VROT only while spinning, upstream threshold
                // `omega.length2() > 1e-8` rad^2/s^2 (Vessel.cpp:8349-8351).
                if sim.omega.length_sqr() > 1e-8 {
                    let w = sim.omega;
                    out.push_str(&format!(
                        "  VROT {:.12} {:.12} {:.12}\n",
                        w.x.to_degrees(),
                        w.y.to_degrees(),
                        w.z.to_degrees()
                    ));
                }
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
        // T61 (issue #15): our gear records (see `scn::TDPoint` for the
        // upstream class-config equivalent — not scn grammar upstream).
        for p in &sim.touchdown_points {
            out.push_str(&format!(
                "  TOUCHDOWN {:.9} {:.9} {:.9} {:.9} {:.9}\n",
                p.pos.x, p.pos.y, p.pos.z, p.stiffness, p.damping
            ));
        }
        if let Some((_, line)) = reciprocal.iter().find(|(p, _)| p == name) {
            out.push_str(line);
        }
        // A2 (AUDIT_TODOS): current propellant mass [kg], one record per
        // vessel (both status arms). Reload (from_scn_text below and the
        // app's apply_engine_specs) reseeds `VesselSim::fuel` from it; a
        // scenario without the record keeps full tanks from the class
        // spec — fresh-load semantics unchanged. Unknown-key tolerance:
        // PARKING_BRAKE precedent above.
        out.push_str(&format!("  FUEL {:.6}\n", sim.fuel));
        // A1 (AUDIT_TODOS): addon DLL state (see to_scn_text_addon).
        if let Some((_, payload)) = addon_state.iter().find(|(n, _)| n == name) {
            out.push_str(&format!("  ADDON_STATE {payload}\n"));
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

/// Emit the upstream `AROT` record (degrees) for one vessel. Upstream
/// writes it unconditionally in both status arms (`Vessel.cpp:8338,8347`);
/// `{:.12}` deg keeps the round-trip quat error ~1e-14 rad (vs upstream's
/// display precision of 3 decimals).
fn push_arot(out: &mut String, sim: &VesselSim) {
    let e = sim.att().to_euler_arot();
    out.push_str(&format!(
        "  AROT {:.12} {:.12} {:.12}\n",
        e.x.to_degrees(),
        e.y.to_degrees(),
        e.z.to_degrees()
    ));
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

/// A2 (AUDIT_TODOS): the saved `FUEL <kg>` record of a parsed vessel
/// (written by [`to_scn_text`]), if present. Callers keep their full-tank
/// seed when this is `None` (fresh scenarios). The scn crate models the
/// upstream `FUEL` key into `Vessel::fuel` (index:level records never
/// parse as a bare kg value, so they simply yield `None` here); our
/// record lands in `fields`, and `unknown` covers a permissive parser.
pub fn saved_fuel_kg(v: &Vessel) -> Option<f64> {
    v.unknown
        .iter()
        .chain(v.fuel.iter().flat_map(|f| f.fields.iter()))
        .find(|(k, _)| k.eq_ignore_ascii_case("FUEL"))
        .and_then(|(_, rest)| rest.trim().parse::<f64>().ok())
        .filter(|f| f.is_finite() && *f >= 0.0)
}

/// A1 (AUDIT_TODOS): payload for the one-line `ADDON_STATE` record —
/// version `1`, then the addon's clbkSaveState block hex-encoded (hex
/// keeps ANY block content on a single scn line). Paired with
/// [`decode_addon_block`].
pub fn encode_addon_block(block: &str) -> String {
    let mut s = String::with_capacity(2 + block.len() * 2);
    s.push_str("1 ");
    for b in block.bytes() {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Inverse of [`encode_addon_block`]; `None` on unknown version, odd
/// length, non-hex or non-UTF-8 payload (a corrupt record behaves like no
/// saved addon state — the vessel loads from its class defaults).
pub fn decode_addon_block(payload: &str) -> Option<String> {
    let hex = payload.trim().strip_prefix("1 ")?.trim();
    if hex.len() % 2 != 0 {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect();
    String::from_utf8(bytes?).ok()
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
        vsop87e: None,
        spk: None,
    };
    let mut out = Vec::new();
    for (name, state) in states {
        let built = || -> Option<VesselSim> {
            let v = sc.vessels.iter().find(|v| v.name == name)?;
            let body_name = vessel_body_name(v)?;
            let body = eph.body(&body_name)?;
            let primary = crate::vessel::Primary::from_body(body);
            // T32: AROT/VROT (degrees) → quat/omega, upstream read semantics
            // (Vesselstatus.cpp:92-97): absent = identity + zero rate.
            let arot = v
                .arot
                .map(|d| Vec3::new(d[0].to_radians(), d[1].to_radians(), d[2].to_radians()));
            let vrot = v
                .vrot
                .map(|d| Vec3::new(d[0].to_radians(), d[1].to_radians(), d[2].to_radians()));
            let quat = arot.map(obcore::Quat::from_euler_arot).unwrap_or_default();
            let landed = vessel_is_landed(v);
            let mut s = if landed {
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
                    // T56 (issue #14): pad `HEADING` → local vertical +
                    // compass heading (see `landed_quat`); our own saves
                    // write no HEADING (to_scn_text), so the AROT branch
                    // there keeps save→load→save a fixed point.
                    quat: Some(landed_quat(&eph, &body_name, &sc, v, &mjd)),
                };
                // T43: our landed PARKING_BRAKE record (see to_scn_text);
                // absent = landed default (ON, Orbiter #508 semantics —
                // what VesselSim::landed already set above).
                if let Some((_, rest)) = v
                    .unknown
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("PARKING_BRAKE"))
                {
                    s.parking_brake = rest.trim().starts_with('1');
                }
                s
            } else {
                let mut s = VesselSim::orbital(
                    config,
                    primary,
                    BodyState {
                        pos: state.pos,
                        vel: state.vel,
                        quat: Some(quat),
                    },
                );
                s.omega = vrot.unwrap_or(Vec3::ZERO);
                s
            };
            // T61 (issue #15): TOUCHDOWN records -> gear points (both
            // status arms). Positions are vessel-frame metres, verbatim.
            for t in &v.touchdown {
                s.touchdown_points.push(crate::touchdown::TDPoint {
                    pos: Vec3::new(t.pos[0], t.pos[1], t.pos[2]),
                    stiffness: t.stiffness,
                    damping: t.damping,
                });
            }
            // A2 (AUDIT_TODOS): saved propellant mass wins over the
            // config's full tank; absent (fresh scenario) = unchanged.
            if let Some(f) = saved_fuel_kg(v) {
                s.fuel = f;
            }
            Some(s)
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
