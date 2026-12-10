// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Legacy `Body.cfg` parser (Orbiter 2016 distribution format).
//!
//! Grammar: top level accepts only `BEGIN_BODY <name>` … `END_BODY` blocks;
//! inside a body, `Key = tokens…` pairs and optional nested `BEGIN_X … END_X`
//! blocks. `;` starts a comment. Recognised keys are typed (missing ones
//! default to `None`); any other key is kept verbatim in [`BodyDef::unknown`]
//! and any nested block in [`BodyDef::blocks`] — unknown content is never
//! rejected, only structurally broken files are.
//!
//! Field naming follows the task contract for the legacy format:
//! `Radius` (m), `Mu` (m^3/s^2), `RotPeriod` (s), `AtmRadius` (m),
//! `CloudsTex`/`AlbedoTex`/`Mesh` (asset names), `Obliquity` (rad),
//! `Parent` (body name, moons only).

use std::collections::HashSet;
use std::path::Path;

use crate::error::BodyError;

/// One parsed `BEGIN_BODY … END_BODY` definition.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyDef {
    /// Body name as written after BEGIN_BODY.
    pub name: String,
    /// Radius [m].
    pub radius: Option<f64>,
    /// Gravitational parameter GM [m^3/s^2].
    pub mu: Option<f64>,
    /// Sidereal rotation period [s] (negative = retrograde).
    pub rot_period: Option<f64>,
    /// Outer atmosphere radius [m].
    pub atm_radius: Option<f64>,
    /// Cloud texture asset name.
    pub clouds_tex: Option<String>,
    /// Albedo (surface) texture asset name.
    pub albedo_tex: Option<String>,
    /// Surface mesh asset name.
    pub mesh: Option<String>,
    /// Axial obliquity [rad].
    pub obliquity: Option<f64>,
    /// Parent body name (moons); `None` for planets/star.
    pub parent: Option<String>,
    /// Unrecognised `Key = value` pairs, in file order.
    pub unknown: Vec<(String, String)>,
    /// Nested `BEGIN_… END_…` blocks as (name, ordered key/value entries).
    pub blocks: Vec<(String, Vec<(String, String)>)>,
}

impl BodyDef {
    fn new(name: String) -> Self {
        BodyDef {
            name,
            radius: None,
            mu: None,
            rot_period: None,
            atm_radius: None,
            clouds_tex: None,
            albedo_tex: None,
            mesh: None,
            obliquity: None,
            parent: None,
            unknown: Vec::new(),
            blocks: Vec::new(),
        }
    }

    /// Assign a recognised typed key; return false when unrecognised.
    fn set_typed(&mut self, key_upper: &str, value: &str, line: usize) -> Result<bool, BodyError> {
        let num = |k: &str| -> Result<f64, BodyError> {
            value
                .trim()
                .parse::<f64>()
                .map_err(|_| BodyError::BadNumber {
                    key: k.to_string(),
                    line,
                    value: value.trim().to_string(),
                })
        };
        let ok = match key_upper {
            "RADIUS" => self.radius = Some(num("Radius")?),
            "MU" => self.mu = Some(num("Mu")?),
            "ROTPERIOD" => self.rot_period = Some(num("RotPeriod")?),
            "ATMRADIUS" => self.atm_radius = Some(num("AtmRadius")?),
            "OBLIQUITY" => self.obliquity = Some(num("Obliquity")?),
            // Legacy aliases: 2016 Body.cfg used CloudsName/Texture.
            "CLOUDSTEX" | "CLOUDSNAME" => self.clouds_tex = Some(value.to_string()),
            "ALBEDOTEX" | "TEXTURE" => self.albedo_tex = Some(value.to_string()),
            "MESH" => self.mesh = Some(value.to_string()),
            "PARENT" => self.parent = Some(value.to_string()),
            _ => return Ok(false),
        };
        let _ = ok;
        Ok(true)
    }
}

/// Parse Body.cfg content from a string.
pub fn parse_str(src: &str) -> Result<Vec<BodyDef>, BodyError> {
    enum State {
        Top,
        Body(BodyDef, usize), // body, opening line
        Nested(BodyDef, usize, String, Vec<(String, String)>, usize), // owner, owner-open line, block, entries, block-open line
    }

    let mut bodies: Vec<BodyDef> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut state = State::Top;

    for (idx, raw) in src.lines().enumerate() {
        let line = idx + 1;
        let stmt = raw.split(';').next().unwrap_or("").trim();
        if stmt.is_empty() {
            continue;
        }
        let toks: Vec<&str> = stmt.split_whitespace().collect();
        let head = toks[0].to_ascii_uppercase();

        if head.starts_with("BEGIN_") {
            // BEGIN_BODY <name> carries the body name as next token; nested
            // blocks are named by the BEGIN_<NAME> suffix (legacy grammar).
            let bname = if head == "BEGIN_BODY" {
                match toks.get(1) {
                    Some(n) => n.to_string(),
                    None => return Err(BodyError::MissingValue { key: head, line }),
                }
            } else {
                toks[0]["BEGIN_".len()..].to_string()
            };
            state = match state {
                State::Top if head == "BEGIN_BODY" => {
                    if !seen.insert(bname.clone()) {
                        return Err(BodyError::Duplicate { block: bname, line });
                    }
                    State::Body(BodyDef::new(bname), line)
                }
                State::Body(owner, oopen) | State::Nested(owner, oopen, _, _, _) => {
                    if head == "BEGIN_BODY" || bname.is_empty() {
                        return Err(BodyError::NestedAtTopLevel { line });
                    }
                    State::Nested(owner, oopen, bname, Vec::new(), line)
                }
                State::Top => return Err(BodyError::NestedAtTopLevel { line }),
            };
        } else if head.starts_with("END_") {
            state = match state {
                State::Nested(owner, oopen, bname, entries, _open)
                    if head == format!("END_{bname}").to_ascii_uppercase() =>
                {
                    let mut owner = owner;
                    owner.blocks.push((bname, entries));
                    State::Body(owner, oopen)
                }
                State::Body(body, _) if head == "END_BODY" => {
                    bodies.push(body);
                    State::Top
                }
                State::Top => return Err(BodyError::StrayEnd { line }),
                // END_ that matches nothing open below it
                State::Body(..) | State::Nested(..) => return Err(BodyError::StrayEnd { line }),
            };
        } else {
            // plain `Key [=] tokens…`
            let (key, value) = match toks.as_slice() {
                [k] => (k.to_string(), String::new()),
                [k, "=", rest @ ..] => (k.to_string(), rest.join(" ")),
                [k, rest @ ..] => (k.to_string(), rest.join(" ")),
                [] => continue,
            };
            match &mut state {
                State::Nested(_, _, _, entries, _) => entries.push((key, value)),
                State::Body(body, _) => {
                    let k = key.to_ascii_uppercase();
                    if !body.set_typed(&k, &value, line)? {
                        if value.is_empty() {
                            return Err(BodyError::MissingValue { key, line });
                        }
                        body.unknown.push((key, value));
                    }
                }
                State::Top => return Err(BodyError::NestedAtTopLevel { line }),
            }
        }
    }

    match state {
        State::Top => Ok(bodies),
        State::Body(b, open) => Err(BodyError::Unclosed {
            block: b.name,
            line: open,
        }),
        State::Nested(_, _, b, _, open) => Err(BodyError::Unclosed {
            block: b,
            line: open,
        }),
    }
}

/// Parse Body.cfg from a file path.
pub fn parse_file(path: impl AsRef<Path>) -> Result<Vec<BodyDef>, BodyError> {
    let path = path.as_ref();
    let src = std::fs::read_to_string(path).map_err(|e| BodyError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    parse_str(&src)
}
