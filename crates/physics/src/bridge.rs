// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! ScenarioBridge: turn a parsed scenario into initial vessel states.
//!
//! Frame convention (T11): all returned states are in the **primary-body
//! centred, equatorial, non-rotating frame** (ẑ = body spin axis, the same
//! frame `ephem::ground` maps into). Heliocentric ecliptic J2000 states of
//! the *planets themselves* come from [`heliocentric_state`] (VSOP87B
//! positions, ±1 s finite-difference velocities via `ephem`); combine with
//! a vessel's planet-centred state through [`heliocentric_surface_state`]
//! / `Rx(obliquity)` (see `ephem::ground` module docs).
//!
//! Supported vessel forms:
//! - modern `STATUS { BASE_STATE { Pos / Vel } }`: taken verbatim as the
//!   primary-body ECI state. shortcut: BASE_STATE is base-relative upstream;
//!   treated as primary-body ECI until base-frame offsets exist.
//! - legacy one-line `STATUS Landed <body>` (optionally `ALT <m>`, `POS
//!   <lng> <lat>` degrees): *surface frame* — the vessel rides the rotating
//!   planet. `pos = Rz(rot_angle)·ECEF(lat, lon, alt)`, `vel = ω ẑ × pos`
//!   with ω = 2π/SidRotPeriod, mirroring upstream `Vessel::InitLanded`
//!   ground velocity (`orbiter-ref/Src/Orbiter/Vessel.cpp:3566-3569`). The
//!   old static point on the +X axis is gone. Without a `POS` key longitude
//!   defaults to 0 (documented, still rotating).
//! - T56 (issue #14): a landed vessel may name a base pad with
//!   `BASE <name>:<pad>` (upstream `Vesselstatus.cpp:169-189`: name
//!   resolved on the status body, pad centre coords via
//!   `Base::Pad_EquPos`, overriding `POS`; a bare `BASE <name>` without
//!   port only records the base and leaves `POS` in effect — same here).
//!   We resolve the few named anchors in [`named_base_anchor`]; an
//!   unresolvable name warns once and falls back to `POS` (upstream
//!   aborts the load, `Vesselstatus.cpp:177-182`; a warning is our
//!   documented tolerance). The pad `HEADING <deg>` token
//!   (`Vesselstatus.cpp:184-186` → `surf_hdg`; real use e.g.
//!   `Scenarios/2024 Edition/City lights at night.scn:88`) feeds
//!   [`landed_surface_rot`], the body→ECI surface attitude
//!   (local vertical + compass heading).
//! - legacy `STATUS Orbit <body> <altitude>`: circular prograde equatorial
//!   orbit at `radius + altitude` in the same primary-centred frame.
//! - upstream legacy `STATUS Orbiting <body>` (T16 compat): the same Orbit
//!   path. Real state comes from the sibling `RPOS`/`RVEL` keys (primary-body
//!   centred, taken verbatim — see `vessel_state`); with neither BASE_STATE
//!   nor RPOS/RVEL an `Orbiting` vessel falls back to a circular 300 km orbit
//!   (documented shortcut, `ORBITING_FALLBACK_ALT_M`).
//! - legacy `ELEMENTS a e inc node lPeri meanLng epoch` (T37): when no
//!   RPOS/RVEL is present, resolved through
//!   [`obcore::KeplerElements::to_state_vector`] around the status body.
//!   Field semantics per upstream (mean longitude at epoch, longitude of
//!   periapsis — see `scn::ScnElements`); an element epoch different from
//!   the scenario date is advanced by the unperturbed Kepler mean-anomaly
//!   rate (no J2; see `vessel_state`).
//!
//! T17: the Moon (base `Moon`/legacy `Luna`) is a real ephemeris body now
//! (`ephem::Ephemeris::heliocentric` adds the ELP2000-82 geocentric vector
//! to the VSOP Earth), so moon-attached vessels compose into the
//! heliocentric frame like planets. Bases with no ephemeris at all still
//! keep the static point-state treatment downstream.
//!
//! Vessels with none of the above are skipped.

use ephem::{ground, Ephemeris};
use obcore::{BodyState, Mat3, Mjd, Quat, Vec3};
use planetary::PlanetarySystem;
use scn::{Scenario, Vessel};

/// Initial `(name, state)` for every vessel in `scenario` that yields a
/// point-mass state under `system` (typically `planetary::sol()`) at
/// scenario date `mjd` (drives planet rotation for surface states).
pub fn initial_states(
    scenario: &Scenario,
    system: &PlanetarySystem,
    mjd: &Mjd,
) -> Vec<(String, BodyState)> {
    let eph = Ephemeris {
        system: system.clone(),
        vsop87e: None,
        spk: None,
    };
    initial_states_with(scenario, &eph, mjd)
}

/// [`initial_states`] over a caller-built [`Ephemeris`] — use this to opt
/// into user-supplied planet data (T34 `Ephemeris::with_vsop87e`) so
/// vessel base-body states share the ephemeris the renderer draws.
pub fn initial_states_with(
    scenario: &Scenario,
    eph: &Ephemeris,
    mjd: &Mjd,
) -> Vec<(String, BodyState)> {
    scenario
        .vessels
        .iter()
        .filter_map(|v| vessel_state(scenario, v, eph, mjd))
        .collect()
}

/// Heliocentric ecliptic J2000 state (pos [m], vel [m/s]) of a planet, the
/// Sun or the Moon (T17) at `mjd` — VSOP87B position (+ ELP2000-82 geocentric
/// for the Moon), ±1 s central-difference velocity (documented in
/// `ephem::bodies`). Other moons → `None`.
pub fn heliocentric_state(eph: &Ephemeris, name: &str, mjd: &Mjd) -> Option<BodyState> {
    let pos = eph.heliocentric(name, mjd)?;
    // Sun is static at the frame origin -> zero velocity (finite difference
    // would also give zero; keep the explicit fast path).
    let vel = eph.heliocentric_velocity(name, mjd).unwrap_or(Vec3::ZERO);
    Some(BodyState::new(pos, vel))
}

/// Planet-centred equatorial state of a vessel fixed to the surface at
/// geodetic `(lat_deg, lon_deg)` [deg], `alt` [m], at `mjd`:
/// `pos = Rz(rot_angle) · ECEF` via [`ephem::ground`], `vel = ω ẑ × pos`
/// (upstream `Vessel.cpp:3566-3569`, `vground = 2π r cos(lat)/RotT`).
pub fn landed_surface_state(
    eph: &Ephemeris,
    body: &str,
    lat_deg: f64,
    lon_deg: f64,
    alt: f64,
    mjd: &Mjd,
) -> Option<BodyState> {
    let b = eph.body(body)?;
    let rot = eph.rotation_angle(body, mjd).unwrap_or(0.0);
    let (lat, lon) = (lat_deg.to_radians(), lon_deg.to_radians());
    let pos = ground::geodetic_to_eci(lat, lon, alt, b.radius, rot);
    let omega = if b.rot_period != 0.0 {
        std::f64::consts::TAU / b.rot_period
    } else {
        0.0
    };
    let vel = Vec3::new(-omega * pos.y, omega * pos.x, 0.0);
    Some(BodyState::new(pos, vel))
}

/// Full heliocentric ecliptic J2000 state of a surface-attached vessel:
/// `planet_helio_state + Rx(obliquity) · [pos; vel]` of
/// [`landed_surface_state`] — the task formula `planet(state) +
/// R(rot_angle)·ECEF` plus the planet velocity term (sphere equatorial
/// frame rotated into the ecliptic by the body obliquity, see
/// `ephem::ground` module docs).
pub fn heliocentric_surface_state(
    eph: &Ephemeris,
    body: &str,
    lat_deg: f64,
    lon_deg: f64,
    alt: f64,
    mjd: &Mjd,
) -> Option<BodyState> {
    let b = eph.body(body)?;
    let local = landed_surface_state(eph, body, lat_deg, lon_deg, alt, mjd)?;
    let planet = heliocentric_state(eph, b.name, mjd)?;
    let tilt = obcore::Mat3::rotation_x(b.obliquity);
    Some(BodyState::new(
        planet.pos + tilt * local.pos,
        planet.vel + tilt * local.vel,
    ))
}

/// LC-39A pad-centre anchor, `(lat_deg, lon_deg)` — the repo's single
/// named landing base (T42/T56). Value is the `scenarios/dg_launch.scn`
/// spawn `POS` (the pad mesh is placed there; published LC-39A coords sit
/// ~51.8 m away — this anchor is ground truth, see `renderer::scenery`
/// module docs). `renderer::scenery::LC39A_ANCHOR` mirrors this constant;
/// the renderer test `physics_anchor_table_mirrors_scenery` pins them.
pub const LC39A_ANCHOR: (f64, f64) = (28.60807, -80.60400);

/// Resolve a scenario `BASE <name>:<pad>` name to a named landing anchor
/// (T56). Matching is case-insensitive on the alphanumeric skeleton of the
/// name (`LC-39A`, `lc 39 a`, `KSC` all hit). Only the anchors in this
/// table resolve. shortcut: one anchor per base name — upstream keeps a
/// per-pad table (`Base::Pad_EquPos`, `Vesselstatus.cpp:180-184`); upgrade
/// when more KSC pads matter.
pub fn named_base_anchor(name: &str) -> Option<(f64, f64)> {
    let key: String = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    match key.as_str() {
        "lc39a" | "ksc" => Some(LC39A_ANCHOR),
        _ => None,
    }
}

/// `BASE <name>:<pad>` of a legacy vessel block (top-level key, lands in
/// `Vessel::unknown` via the scn parser's tolerant arm) — `Some((name,
/// anchor))` when it names a resolvable pad, `None` otherwise. A bare
/// `BASE <name>` without `:pad` never overrides position, matching
/// upstream's `strtok` structure (`Vesselstatus.cpp:171-185`: pad coords
/// are applied only when a port token follows). Warns once on an
/// unresolvable pad name (upstream aborts the load instead,
/// `Vesselstatus.cpp:177-182`).
fn base_pad_anchor(v: &Vessel) -> Option<(f64, f64)> {
    let raw = v
        .unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("base"))?
        .1
        .clone();
    let (name, port) = raw.split_once(':')?;
    let name = name.trim();
    if port.trim().is_empty() || name.is_empty() {
        return None;
    }
    match named_base_anchor(name) {
        Some(a) => Some(a),
        None => {
            eprintln!(
                "physics::bridge: landing base '{name}' has no known anchor on Earth; \
                 falling back to POS (documented default 0,0 if absent)"
            );
            None
        }
    }
}

/// Landed surface position `(lat_deg, lon_deg)`: named base pad anchor if
/// the vessel names one (T56), else legacy `POS`, else documented (0, 0).
/// Shared by [`vessel_state`] and [`landed_surface_params`] so placement
/// and save round-trip can never disagree.
fn landed_pos(v: &Vessel) -> (f64, f64) {
    base_pad_anchor(v)
        .or_else(|| pos_latlon(v))
        .unwrap_or((0.0, 0.0))
}

/// The vessel and its `ATTACHED`/`DOCKINFO` partners, self first,
/// depth-capped at 8 with cycle stop (R2-A1). Shared by [`landed_pos_in`]
/// and [`landed_heading_in`]: an anchored landed hull inherits its
/// anchor's position AND heading through the same chain (upstream attaches
/// it to the partner OBJECT, not a coordinate).
fn attached_chain<'a>(scenario: &'a Scenario, v: &'a Vessel) -> Vec<&'a Vessel> {
    let mut out: Vec<&'a Vessel> = vec![v];
    while out.len() < 8 {
        let Some(d) = &out[out.len() - 1].dock_info else {
            break;
        };
        let Some(p) = scenario
            .vessels
            .iter()
            .find(|p| p.name == d.partner_name)
            .or_else(|| {
                scenario
                    .vessels
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&d.partner_name))
            })
        else {
            break;
        };
        if out.iter().any(|q| q.name == p.name) {
            break;
        }
        out.push(p);
    }
    out
}

/// [`landed_pos`] with scenario context: an attached landed hull that
/// records no own anchor (`ATTACHED 0:0,MLP-3`, SSV style) inherits its
/// partner's anchor transitively. Without this the hull seeds at the
/// documented (0, 0) default and `dock_to` captures the (0,0)→pad
/// chord as its rigid offset — thousands of km of garbage (R2-A1).
/// Cyclic ATTACHED chains fall back to (0, 0).
pub fn landed_pos_in(scenario: &Scenario, v: &Vessel) -> (f64, f64) {
    attached_chain(scenario, v)
        .into_iter()
        .find_map(|c| base_pad_anchor(c).or_else(|| pos_latlon(c)))
        .unwrap_or((0.0, 0.0))
}

/// Landed pad heading [deg] from the upstream `HEADING` token
/// (`Vesselstatus.cpp:184-186` → `surf_hdg`), `None` when absent
/// (upstream default 0).
pub fn landed_heading_deg(v: &Vessel) -> Option<f64> {
    v.unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("heading"))
        .and_then(|(_, val)| val.trim().parse().ok())
}

/// [`landed_heading_deg`] resolved through the ATTACHED chain (R3-A1):
/// an anchored landed hull (Discovery→MLP-3→LC-39B) rides its anchor
/// pad's compass heading — first HEADING on the chain wins.
pub fn landed_heading_in(scenario: &Scenario, v: &Vessel) -> Option<f64> {
    attached_chain(scenario, v)
        .into_iter()
        .find_map(|c| landed_heading_deg(c))
}

/// Body→ECI attitude of a landed vessel: columns `(right, up, nose)` with
/// body `+y` = local vertical, `+z` (nose) at compass heading
/// `heading_deg` measured clockwise from local north toward east — the
/// same mesh convention as the T42 scenery placement
/// (`renderer::scenery::ksc_scenery`: columns `(u×f, u, f)`), carried
/// through the identical `ecef_to_eci` chain as [`landed_surface_state`],
/// so vessel and pad frames are consistent to rounding.
pub fn landed_surface_rot(
    eph: &Ephemeris,
    body: &str,
    lat_deg: f64,
    lon_deg: f64,
    heading_deg: f64,
    mjd: &Mjd,
) -> Option<Mat3> {
    let rot = eph.rotation_angle(body, mjd).unwrap_or(0.0);
    let (lat, lon) = (lat_deg.to_radians(), lon_deg.to_radians());
    // Sphere model (same as scenery): geodetic == geocentric.
    let up = ground::geodetic_to_ecef(lat, lon, 0.0, 1.0);
    let east = Vec3::Z.cross(up).normalized();
    let north = up.cross(east);
    let h = heading_deg.to_radians();
    let f = north * h.cos() + east * h.sin();
    let cols = [up.cross(f), up, f].map(|v| ground::ecef_to_eci(v, rot));
    // Mat3::new is row-major; columns (right, up, nose).
    Some(Mat3::new(
        [cols[0].x, cols[1].x, cols[2].x],
        [cols[0].y, cols[1].y, cols[2].y],
        [cols[0].z, cols[1].z, cols[2].z],
    ))
}

/// Fallback circular-orbit altitude [m] for upstream
/// `STATUS Orbiting <body>` vessels that carry no BASE_STATE and no
/// RPOS/RVEL (ISS-class LEO). shortcut: fixed 300 km; see `vessel_state`.
pub const ORBITING_FALLBACK_ALT_M: f64 = 300_000.0;

/// T61 (issue #15): a scenario vessel's `TOUCHDOWN` records as physics
/// gear points (vessel frame, verbatim units — see `scn::TDPoint`).
/// Shared by every host that steps a scenario vessel (CLI, app) so a
/// declared-vessel save round-trip through `persist::to_scn_text` keeps
/// its gear (the writer serialises from the SIM, like AROT/DOCKINFO).
pub fn touchdown_points(v: &Vessel) -> Vec<crate::touchdown::TDPoint> {
    v.touchdown
        .iter()
        .map(|t| crate::touchdown::TDPoint {
            pos: obcore::Vec3::new(t.pos[0], t.pos[1], t.pos[2]),
            stiffness: t.stiffness,
            damping: t.damping,
        })
        .collect()
}

/// Body whose centre-frame the bridge places this vessel in (T16: moved here
/// from the CLI so the scenario renderer and `simulate` share one rule).
/// Legacy `STATUS <kind> <body>` names it directly; BASE_STATE vessels are
/// base-relative upstream: use the vessel's OWN `BASE <body>` field first,
/// then the scenario focus body (kept for old scenarios without BASE),
/// then Sun — never Sun when a real base is named.
pub fn primary_body(v: &Vessel, focus_body: Option<&str>) -> &'static str {
    if let Some(status) = v.status.as_ref() {
        if let Some(body) = status
            .fields
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("BASE"))
            .map(|(_, val)| val.trim())
        {
            if let Some(b) = planetary::sol().lookup(body) {
                return b.name;
            }
        }
        if let Some(text) = status.text.as_deref() {
            let mut words = text.split_whitespace();
            let _kind = words.next();
            if let Some(body) = words.next() {
                if let Some(b) = planetary::sol().lookup(body) {
                    return b.name;
                }
            }
        }
    }
    if let Some(name) = focus_body {
        if let Some(b) = planetary::sol().lookup(name) {
            return b.name;
        }
    }
    "Sun"
}

/// Frame body named by the scenario's focus ship (BASE field first, then the
/// legacy `STATUS <kind> <body>` word), raw as spelled. Moved from the CLI
/// together with [`primary_body`] so both consumers agree.
pub fn focus_body(scenario: &Scenario) -> Option<String> {
    scenario
        .focus
        .as_ref()
        .and_then(|f| f.ship.as_deref())
        .and_then(|ship| scenario.vessels.iter().find(|v| v.name == ship))
        .and_then(|v| v.status.as_ref())
        .and_then(|s| {
            s.fields
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("BASE"))
                .map(|(_, val)| val.trim().to_string())
                .or_else(|| {
                    s.text
                        .as_deref()
                        .and_then(|t| t.split_whitespace().nth(1))
                        .map(str::to_string)
                })
        })
}

/// One rigid dock link declared by scenario `DOCKINFO` records (T30).
/// Upstream both vessels of a mated pair list each other
/// (`Vesselstatus.cpp:559-565` resolves both sides); v0 needs one directed
/// edge, so reciprocal records are deduped and the partner is the parent
/// whose name sorts first (deterministic "mothership" rule; upstream's dock
/// master concept is not modelled).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DockPair {
    /// Child vessel whose state is partner-derived.
    pub vessel: String,
    /// Parent partner vessel.
    pub partner: String,
    /// Child's docking port index, verbatim from its `DOCKINFO` record
    /// (T31: only re-emitted on save, never used by the physics).
    pub own_port: String,
    /// Parent's docking port index, verbatim from that same record.
    pub partner_port: String,
}

/// Directed rigid-dock pairs from scenario `DOCKINFO` records: each
/// vessel's `dock_info.partner_name` is resolved against the scenario's
/// vessel names (exact first, case-insensitive fallback — upstream resolves
/// the name to the vessel object at scenario load). Unresolvable partner
/// names are skipped (tolerant, like the rest of the bridge).
pub fn dock_links(scenario: &Scenario) -> Vec<DockPair> {
    let edges: Vec<(String, String, String, String)> = scenario
        .vessels
        .iter()
        .filter_map(|v| {
            let d = v.dock_info.as_ref()?;
            let p = scenario
                .vessels
                .iter()
                .find(|p| p.name == d.partner_name)
                .or_else(|| {
                    scenario
                        .vessels
                        .iter()
                        .find(|p| p.name.eq_ignore_ascii_case(&d.partner_name))
                })?;
            Some((
                v.name.clone(),
                p.name.clone(),
                d.own_port.clone(),
                d.partner_port.clone(),
            ))
        })
        .collect::<Vec<(String, String, String, String)>>();
    edges
        .iter()
        .filter(|(child, partner, ..)| {
            child != partner
                && (child > partner || !edges.iter().any(|(c, p, ..)| c == partner && p == child))
        })
        .map(|(vessel, partner, own_port, partner_port)| DockPair {
            vessel: vessel.clone(),
            partner: partner.clone(),
            own_port: own_port.clone(),
            partner_port: partner_port.clone(),
        })
        .collect()
}

/// Case-insensitive V3 lookup in vessel `unknown` keys (legacy `RPOS`/`RVEL`
/// end up there).
fn vec3_unknown(v: &Vessel, key: &str) -> Option<Vec3> {
    let raw = v
        .unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))?
        .1
        .clone();
    let mut w = raw.split_whitespace();
    Some(Vec3::new(
        w.next()?.parse().ok()?,
        w.next()?.parse().ok()?,
        w.next()?.parse().ok()?,
    ))
}

fn vessel_state(
    scenario: &Scenario,
    v: &Vessel,
    eph: &Ephemeris,
    mjd: &Mjd,
) -> Option<(String, BodyState)> {
    let status = v.status.as_ref()?;
    if let Some(bs) = status.base_state {
        if let (Some(pos), Some(vel)) = (bs.pos, bs.vel) {
            let mut st = BodyState::new(pos, vel);
            // LIVEQA-3: the `AROT` attitude beside a BASE_STATE block is
            // part of the vessel state — dropping it resurrected every F9
            // reload at identity attitude. Same convention as
            // `persist::from_scn_text` / `renderer::vessel_attitude`;
            // absent AROT = `None` (point mass, behaviour unchanged).
            st.quat = v.arot.map(|d| {
                Quat::from_euler_arot(Vec3::new(
                    d[0].to_radians(),
                    d[1].to_radians(),
                    d[2].to_radians(),
                ))
            });
            return Some((v.name.clone(), st));
        }
    }
    let mut words = status.text.as_deref()?.split_whitespace();
    let (kind, body_name) = (words.next()?, words.next()?);
    let body = eph.body(body_name)?;
    match kind.to_ascii_lowercase().as_str() {
        "landed" => {
            // Surface frame (T11): rotating-planet attachment replaces the
            // old static point at +X. Orbiter legacy `POS` = "lng lat" deg;
            // a named `BASE <name>:<pad>` takes precedence (T56, upstream
            // `Pad_EquPos` overrides `surf_lng/lat`, Vesselstatus.cpp:180-184).
            let alt = extra_f64(v, "alt").unwrap_or(0.0);
            let (lat, lon) = landed_pos_in(scenario, v);
            let s = landed_surface_state(eph, body.name, lat, lon, alt, mjd)?;
            Some((v.name.clone(), s))
        }
        "orbit" | "orbiting" => {
            // T16 compat: upstream legacy `STATUS Orbiting <body>` carries its
            // real state in sibling `RPOS`/`RVEL` keys (primary-body centred).
            // shortcut: RPOS/RVEL are the Orbiter vessel global frame; taken
            // verbatim as primary-body ECI until frame transforms exist.
            if let (Some(pos), Some(vel)) = (vec3_unknown(v, "rpos"), vec3_unknown(v, "rvel")) {
                return Some((v.name.clone(), BodyState::new(pos, vel)));
            }
            // T37: no RPOS/RVEL — an `ELEMENTS` line resolves at the
            // scenario date. Upstream does the same at load
            // (`Vesselstatus.cpp:80-90`: `el->Set(...); el->Update(rpos, rvel)`
            // with the element epoch rebased to the scenario MJD,
            // `Element.cpp:129-131`).
            // shortcut: unperturbed Kepler propagation only — the epoch
            // offset is applied as a mean-anomaly advance
            // (`mean_anomaly_at`: M += n*dt, i.e. `Element.cpp:130`'s
            // `L += (mjd-mjd_epoch)*86400*n` in disguise). No J2 or other
            // perturbations; upgrade when a perturbation model exists.
            if let Some(el) = v.elements {
                let dt = (mjd.0 - el.epoch.0) * 86400.0;
                if let Ok(s) = el.to_kepler().to_state_vector(body.mu, dt) {
                    return Some((v.name.clone(), s));
                }
            }
            // `Orbit <body> <alt>` names the altitude; upstream
            // `Orbiting <body>` does not.
            // shortcut: circular 300 km fallback when no state source exists
            // (ISS-class LEO); upgrade when scenario grammar carries altitude.
            let alt: f64 = match words.next() {
                Some(a) => a.parse().ok()?,
                None => ORBITING_FALLBACK_ALT_M,
            };
            let r = body.radius + alt;
            let v_circ = (body.mu / r).sqrt();
            Some((
                v.name.clone(),
                BodyState::new(Vec3::new(r, 0.0, 0.0), Vec3::new(0.0, v_circ, 0.0)),
            ))
        }
        _ => None,
    }
}

/// `POS <lng> <lat>` (degrees, Orbiter legacy surface-pos grammar) from the
/// vessel's preserved unknown keys -> `(lat_deg, lon_deg)`.
fn pos_latlon(v: &Vessel) -> Option<(f64, f64)> {
    let raw = v
        .unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("pos"))?
        .1
        .as_str();
    let mut it = raw.split_whitespace();
    let lon: f64 = it.next()?.parse().ok()?;
    let lat: f64 = it.next()?.parse().ok()?;
    Some((lat, lon))
}

/// Legacy surface parameters of a `STATUS Landed` vessel as
/// `(lat_deg, lon_deg, alt_m)` with the bridge's own defaults (0, 0, 0) —
/// the same values [`vessel_state`] integrates; exposed for
/// [`crate::persist`] so a save→load cycle recovers the anchor exactly.
pub fn landed_surface_params(v: &Vessel) -> (f64, f64, f64) {
    let alt = extra_f64(v, "alt").unwrap_or(0.0);
    let (lat, lon) = landed_pos(v);
    (lat, lon, alt)
}

/// Case-insensitive numeric lookup in vessel `unknown` keys (legacy block
/// keys such as `ALT` end up there).
fn extra_f64(v: &Vessel, key: &str) -> Option<f64> {
    v.unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, val)| val.trim().parse().ok())
}
