// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! scn — tolerant parser for Orbiter `.scn` scenario files.
//!
//! Parses the `BEGIN_*`/`END_*` token grammar used by Orbiter scenario files,
//! both the legacy `BEGIN_SHIPS` vessel format (name:class entries, bare `END`
//! terminators) and the modern `BEGIN_VESSEL` format with brace-delimited
//! STATUS/ATTITUDE/FUEL/THRUST sub-blocks.
//!
//! Design rules:
//! - Line-oriented tokenizer; keywords are case-insensitive; `V3` = three
//!   whitespace-separated f64.
//! - Unknown content is never an error: unknown block types and unknown keys
//!   are preserved (`extra_blocks`, `Vessel::unknown`) so nothing is lost.
//! - Errors are raised only on structural problems: unclosed blocks, EOF in
//!   the middle of a block, duplicate top-level blocks, stray top-level `END`.

#![forbid(unsafe_code)]

mod parser;

pub use parser::{parse_file, parse_str};

use obcore::{Mjd, Vec3};
use std::fmt;

/// Which flavour of description block a scenario used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescKind {
    /// `BEGIN_DESC` — plain text.
    Plain,
    /// `BEGIN_HYPERDESC` — embedded HTML.
    HyperText,
    /// `BEGIN_URLDESC` — help-system URL index.
    UrlIndex,
}

/// Free-text description block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    pub kind: DescKind,
    pub text: String,
}

/// `BEGIN_ENVIRONMENT` block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Environment {
    pub system: Option<String>,
    pub date: Option<Mjd>,
    pub script: Option<String>,
    pub help: Option<String>,
    /// Any keys not modelled above (Context, SplashScreen, GFIX, ...), verbatim.
    pub extras: Vec<(String, String)>,
}

/// `BEGIN_FOCUS` block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    pub ship: Option<String>,
}

/// A block that scn does not model (CAMERA, HUD, MFD, ...) or an `ARRAY`
/// section: its name, argument and raw body lines are kept verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraBlock {
    pub name: String,
    pub arg: Option<String>,
    pub lines: Vec<String>,
    pub line: usize,
}

/// `BASE_STATE` sub-block: position/velocity in the base frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BaseState {
    pub pos: Option<Vec3>,
    pub vel: Option<Vec3>,
}

/// `STATUS` block (or legacy one-line `STATUS Landed Earth` form).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// Legacy one-line payload, e.g. `"Landed Earth"`.
    pub text: Option<String>,
    pub base_state: Option<BaseState>,
    /// Tolerated keys (BASE_ALTITUDE, BASE_TDA, ...).
    pub fields: Vec<(String, String)>,
}

/// `ATTITUDE` block: Euler angles (PANEL/PBR/AIM) or a `DIRECTION` vector.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attitude {
    pub panel: Option<f64>,
    pub pbr: Option<f64>,
    pub aim: Option<f64>,
    pub direction: Option<Vec3>,
    pub fields: Vec<(String, String)>,
}

/// `FUEL` block: propellant levels and tank configurations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fuel {
    pub propellant: Vec<(u32, f64)>,
    pub tanks: Vec<(u32, f64)>,
    pub fields: Vec<(String, String)>,
}

/// `THRUST` block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thrust {
    pub level: Option<f64>,
    pub lim: Option<f64>,
    pub fields: Vec<(String, String)>,
}

/// One `DOCKINFO` record: `ownPort:partnerPort,partnerName` (space-separated
/// records per line). Grammar source: upstream `Vessel::ParseStatus`,
/// `orbiter-ref/Src/Orbiter/Vesselstatus.cpp:295-310` — the record count is
/// the number of `:` on the line and each token is scanned with
/// `sscanf(pd, "%d:%d,%s", &idx, &ridx, cbuf)` where `idx` is the own docking
/// port index, `ridx` the partner's port index and `cbuf` the partner vessel
/// *name*. Ports are kept verbatim as strings (v0: physics does not need the
/// port indices). shortcut: only the first record of a multi-record line is
/// modelled; extra records stay in `Vessel::unknown`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DockInfo {
    /// Own docking port index (verbatim text, upstream `%d`).
    pub own_port: String,
    /// Partner's docking port index (upstream `%d`).
    pub partner_port: String,
    /// Partner vessel name (upstream `%s`).
    pub partner_name: String,
}

/// One `TOUCHDOWN x y z stiffness damping` record (T61, issue #15): a
/// landing-gear contact point in the **vessel frame** [m] with a normal
/// spring [N/m] and damper [N·s/m]. OUR scenario record — upstream never
/// puts touchdown points in the scn grammar: it declares them per vessel
/// class in the vessel config (`TouchdownPoints x y z x y z x y z`,
/// 3 points, stiffness/damping fixed 1e6/1e5, `Vessel.cpp:530-542`) or
/// from a mesh-derived file (`TouchdownPointsFromFile`, `Vessel.h:353`),
/// with per-point `TOUCHDOWNVTX {pos, stiffness, damping, mu, mu_lng}`
/// semantics (`Vessel::SetTouchdownPoints`, `Vessel.cpp:1169-1186`) and
/// default magnitudes `stiffness=1e6, damping=1e5` (`Vessel.cpp:405-406`).
/// We declare points in the scenario because our stock vessels have no
/// mesh gear groups to read them from (T56: DG is a flat mesh). No sphere
/// radius field: upstream points are vertices, and on a spherical v0
/// ground a per-point radial offset folds into `pos`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TDPoint {
    /// Contact point, vessel frame [m].
    pub pos: [f64; 3],
    /// Normal spring stiffness [N/m] (upstream `TOUCHDOWNVTX::stiffness`).
    pub stiffness: f64,
    /// Normal damping [N·s/m] (upstream `TOUCHDOWNVTX::damping`).
    pub damping: f64,
}

/// One `ELEMENTS a e inc node lPeri meanLng epoch` line (T37), angles kept
/// in **radians, unwrapped**, as read from degrees. Upstream grammar:
/// `Vessel::ParseStatus` / `ParseStatusEx`
/// (`orbiter-ref/Src/Orbiter/Vesselstatus.cpp:80-90` and `324-335`) scans 7
/// `%lf` and calls `el->Set(a, e, i*RAD, theta*RAD, omegab*RAD, L*RAD, elmjd)`
/// where (per `Element.cpp:106-144` `Setup` and the Developer Manual
/// `Doc/Orbiter Developer Manual/SCENARIO.tex:418-426`)
/// - field 5 `omegab` is the **longitude of periapsis** (ϖ): `Setup` derives
///   the argument of periapsis as `omega = omegab - theta`;
/// - field 6 `L` is the **mean longitude at epoch** (l = ϖ + M), *not* the
///   mean or true anomaly — real 2024 scenarios carry values > 360° (e.g.
///   `Demo__Earth.scn` ISS line: 361.47656), impossible for an anomaly.
/// `mean_anom = l - lPeri` (the unwrapped value is fine: every consumer
/// takes it mod 2π).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScnElements {
    /// Semi-major axis [m].
    pub a: f64,
    /// Eccentricity.
    pub e: f64,
    /// Inclination [rad].
    pub inc: f64,
    /// Longitude of ascending node [rad].
    pub node: f64,
    /// Longitude of periapsis [rad, unwrapped].
    pub lon_peri: f64,
    /// Mean longitude at epoch [rad, unwrapped].
    pub mean_lon: f64,
    /// Element epoch [MJD] — may differ from the scenario date.
    pub epoch: Mjd,
}

impl ScnElements {
    /// Convert to `obcore` Kepler elements: argument of periapsis
    /// `omega = lPeri - node`, mean anomaly `M = l - lPeri` (upstream
    /// `Element.cpp:141` `priv_omega = omegab - theta`).
    pub fn to_kepler(&self) -> obcore::KeplerElements {
        obcore::KeplerElements::new(
            self.a,
            self.e,
            self.inc,
            self.node,
            self.lon_peri - self.node,
            self.mean_lon - self.lon_peri,
        )
    }
}

/// One vessel (legacy `name:class` entry or modern `BEGIN_VESSEL` block).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vessel {
    pub name: String,
    pub class_name: Option<String>,
    pub config: Option<String>,
    pub fleet: Option<String>,
    pub module: Option<String>,
    pub mainsail: Option<String>,
    pub document: Option<String>,
    pub star: bool,
    pub surface: bool,
    pub navmode: Option<i64>,
    pub status: Option<Status>,
    pub attitude: Option<Attitude>,
    pub fuel: Option<Fuel>,
    pub thrust: Option<Thrust>,
    /// First `DOCKINFO` record of the vessel block (T30 docking).
    pub dock_info: Option<DockInfo>,
    /// `ELEMENTS` line (T37): alternative to RPOS/RVEL for `Orbiting`
    /// vessels; see [`ScnElements`] for the field semantics.
    pub elements: Option<ScnElements>,
    /// `AROT` triple: attitude Euler angles in **degrees** as written,
    /// upstream `Vessel::WriteStatus` (Vessel.cpp:8346) /
    /// `Vesselstatus.cpp:92-94,316-318` (which multiply by RAD on read).
    pub arot: Option<[f64; 3]>,
    /// `VROT` triple: body-frame angular rate in **degrees/s**
    /// (Vessel.cpp:8349-8351; the third slot doubles as ALT for landed
    /// vessels, Vesselstatus.cpp:322 — physics only applies it in free flight).
    pub vrot: Option<[f64; 3]>,
    /// `TOUCHDOWN` gear contact points (T61, issue #15), see [`TDPoint`].
    pub touchdown: Vec<TDPoint>,
    /// `ARRAY <name>` sections, generic (body lines when brace-delimited).
    pub arrays: Vec<ExtraBlock>,
    /// Every key scn does not model, preserved as (key, value) verbatim.
    pub unknown: Vec<(String, String)>,
}

/// A parsed scenario file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scenario {
    pub description: Option<Description>,
    pub environment: Environment,
    pub focus: Option<Focus>,
    pub vessels: Vec<Vessel>,
    pub extra_blocks: Vec<ExtraBlock>,
}

/// Structural parse errors. Unknown content never produces one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScnError {
    Io { path: String, message: String },
    Unclosed { block: String, line: usize },
    Duplicate { block: String, line: usize },
    StrayEnd { line: usize },
}

impl fmt::Display for ScnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScnError::Io { path, message } => write!(f, "cannot read {path}: {message}"),
            ScnError::Unclosed { block, line } => {
                write!(f, "unclosed {block} block (opened at line {line})")
            }
            ScnError::Duplicate { block, line } => {
                write!(f, "duplicate top-level block {block} at line {line}")
            }
            ScnError::StrayEnd { line } => write!(f, "unexpected END at top level (line {line})"),
        }
    }
}

impl std::error::Error for ScnError {}
