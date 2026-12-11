// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Runtime loader for USER-SUPPLIED IMCCE VSOP87E data (T34).
//!
//! The repo ships NO VSOP87E coefficients: the IMCCE/CEA terms for the
//! `vsop87e_big.tgz` tables are non-commercial, so the data must be
//! downloaded by the user (who accepts those terms), never vendored here.
//! See `crates/ephem/README.md` for the download command and license note.
//!
//! # Format (per the IMCCE archive header + readme for vsop87e_big.tgz,
//! ftp.imcce.fr/pub/ephem/planets/vsop87/)
//!
//! Each series file (e.g. `ura_l.series`) is fixed ASCII records with
//! `#` comment/header lines. The header carries the theory tag
//! (`VSOP87E`, `VSOP87D`, ...) and the column description; data records
//! are whitespace-separated with either
//!
//! * 7 columns: `TAU A ALPHA BETA LAMBDA P Q` — the E-format description
//!   line in the file header. For PLANET series the last three columns
//!   (satellite-library arguments) are 0; non-zero values mean a satellite
//!   series, which this loader rejects (different evaluation math).
//! * 4 columns: `TAU A ALPHA BETA` — the classic VSOP87 series column set
//!   (small/planet-only files). Accepted for any theory tag whose frame
//!   this evaluator supports (see theory check below).
//!
//! Each record is one term `A * cos(ALPHA + BETA*tau)` of the tau-power
//! series for the file's variable (L, B or R); `TAU` is the tau-power
//! order (integer 0..5). Evaluation is then IDENTICAL to the embedded
//! VSOP87B path ([`crate::vsop87`] — E differs by data depth, not math).
//!
//! # Theory check (documented decisions)
//!
//! * Tag `VSOP87E` → accepted.
//! * Tag `VSOP87A/B/C` (moving equinox/equinox-of-date frame like B) →
//!   accepted with the same evaluator; `load_vsop87e_dir` keeps only what
//!   the header declares (no silent reframe).
//! * Tag `VSOP87D` → **rejected**: D is referred to the FIXED equinox of
//!   J2000 and requires the published D→(L,B,R) rotation polynomials that
//!   this evaluator does not implement; feeding D records to the B-style
//!   evaluator would corrupt positions.
//! * No tag found → rejected (precise error). Column count is NOT used to
//!   infer the theory — the header tag is authoritative.
//!
//! # File selection
//!
//! Files are matched by name on `<body>_<var>.<ext>` where `<var>` is
//! `l|b|r` and `<body>` is an IMCCE prefix or full name (Mercury `m3`,
//! Venus `v4`, Earth `e2`, Mars `mar`, Jupiter `jup`, Saturn `sat`,
//! Uranus `ura`, Neptune `nep`). Anything else in the directory (satellite
//! series, readme files) is ignored. ALL eight planets must be present so
//! a table can never silently mix E and B frames across bodies.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::vsop87::{Term, VsopSolution};

/// Max tau-power order supported by the evaluator (`[orders; 6]`).
const MAX_ORDER: usize = 6;

/// Bodies required in a complete table, with accepted filename prefixes
/// (lowercase; matched on the first `_`-separated stem component).
const BODIES: &[(&str, &[&str])] = &[
    ("Mercury", &["m3", "mer", "mercury"]),
    ("Venus", &["v4", "ven", "venus"]),
    ("Earth", &["e2", "ear", "earth"]),
    ("Mars", &["mar", "mars"]),
    ("Jupiter", &["jup", "jupiter"]),
    ("Saturn", &["sat", "saturn"]),
    ("Uranus", &["ura", "uranus"]),
    ("Neptune", &["nep", "neptune"]),
];

/// One body's L/B/R series, owned (runtime-loaded), tau-order indexed.
#[derive(Clone, Debug)]
pub struct BodySeries {
    pub l: [Vec<Term>; MAX_ORDER],
    pub b: [Vec<Term>; MAX_ORDER],
    pub r: [Vec<Term>; MAX_ORDER],
}

fn empty_orders() -> [Vec<Term>; MAX_ORDER] {
    std::array::from_fn(|_| Vec::new())
}

/// A complete runtime-loaded VSOP87 solution set for all eight planets.
/// Obtain via [`load_vsop87e_dir`]; attach to [`crate::Ephemeris`] with
/// [`crate::Ephemeris::with_vsop87e`].
#[derive(Clone, Debug)]
pub struct Vsop87Table {
    bodies: BTreeMap<String, BodySeries>, // key: lowercase canonical name
}

impl Vsop87Table {
    /// Borrowed solution view for a planet (case-insensitive), same shape
    /// and evaluation as the embedded `vsop87::solution`.
    pub fn solution(&self, name: &str) -> Option<VsopSolution<'_>> {
        let s = self.bodies.get(&name.to_ascii_lowercase())?;
        Some(VsopSolution {
            l: s.l.iter().map(Vec::as_slice).collect(),
            b: s.b.iter().map(Vec::as_slice).collect(),
            r: s.r.iter().map(Vec::as_slice).collect(),
        })
    }

    /// Canonical names present in this table.
    pub fn bodies(&self) -> impl Iterator<Item = &str> {
        self.bodies.keys().map(String::as_str)
    }
}

/// Fortran-style exponent markers some IMCCE files use ("1.23D+05").
fn parse_f64(tok: &str) -> Result<f64, ()> {
    let t = tok.replace('D', "E").replace('d', "e");
    t.parse::<f64>().map_err(|_| ())
}

/// Parse one .series file into tau-order term lists.
fn parse_series(path: &Path) -> Result<([Vec<Term>; MAX_ORDER], String), String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("{}: cannot read: {e}", path.display()))?;
    let mut orders = empty_orders();
    let mut theory: Option<String> = None;
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let loc = format!("{}:{}", path.display(), lineno + 1);
        if line.starts_with('#') {
            // Theory tag lives in a header comment (e.g. "... the VSOP87E
            // solution ..."); first tag wins, contradictions are errors.
            if let Some(i) = line.find("VSOP87") {
                let tag: String = line[i..].chars().take(7).collect();
                match &theory {
                    Some(prev) if *prev != tag => {
                        return Err(format!(
                            "{loc}: contradictory theory tags {prev:?} / {tag:?}"
                        ))
                    }
                    _ => theory = Some(tag),
                }
            }
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        let (tau_tok, (a, al, be)) = match cols.len() {
            4 | 7 => match (
                cols[0].parse::<usize>(),
                parse_f64(cols[1]),
                parse_f64(cols[2]),
                parse_f64(cols[3]),
            ) {
                (Ok(t), Ok(a), Ok(al), Ok(be)) => (t, (a, al, be)),
                _ => {
                    let bad = [cols[0], cols[1], cols[2], cols[3]]
                        .iter()
                        .find(|t| t.parse::<f64>().is_err() && parse_f64(t).is_err())
                        .copied()
                        .unwrap_or(cols[0]);
                    return Err(format!("{loc}: non-numeric field {bad:?} in record"));
                }
            },
            n => {
                return Err(format!(
                    "{loc}: expected 4 (TAU A ALPHA BETA) or 7 (… LAMBDA P Q) columns, got {n}"
                ))
            }
        };
        if cols.len() == 7 {
            // LAMBDA/P/Q are the E-theory satellite-library arguments; any
            // non-zero value marks a satellite series (different math).
            let extra_ok = cols[4..7]
                .iter()
                .all(|t| parse_f64(t).map(|v| v == 0.0).unwrap_or(false));
            if !extra_ok {
                return Err(format!(
                    "{loc}: non-zero LAMBDA/P/Q — satellite series not supported"
                ));
            }
        }
        if tau_tok >= MAX_ORDER {
            return Err(format!(
                "{loc}: tau order {tau_tok} exceeds supported range 0..{}",
                MAX_ORDER - 1
            ));
        }
        orders[tau_tok].push(Term::new(a, al, be));
    }
    let theory = theory.ok_or_else(|| {
        format!(
            "{}: no VSOP87 theory tag found in header comments",
            path.display()
        )
    })?;
    if theory == "VSOP87D" {
        return Err(format!(
            "{}: theory VSOP87D uses the fixed equinox-of-J2000 frame and needs the \
             D-rotation polynomials, which this evaluator does not implement; supply \
             VSOP87E files",
            path.display()
        ));
    }
    let last = theory.chars().last().unwrap_or(' ');
    if !(theory.starts_with("VSOP87") && theory.chars().count() == 7 && ('A'..='F').contains(&last))
    {
        return Err(format!(
            "{}: unrecognised theory tag {theory:?}",
            path.display()
        ));
    }
    Ok((orders, theory))
}

/// Map a filename stem like `ura_l` (extension stripped, lowercased) to
/// `(canonical body, variable)`. Returns `None` for non-planet files.
fn match_planet_file(stem: &str) -> Option<(&'static str, usize)> {
    let mut parts = stem.rsplitn(2, '_');
    let var = match parts.next()? {
        "l" => 0,
        "b" => 1,
        "r" => 2,
        _ => return None,
    };
    let body = parts.next()?;
    BODIES
        .iter()
        .find(|(_, prefixes)| prefixes.contains(&body))
        .map(|(name, _)| (*name, var))
}

/// Load all eight planets' VSOP87E series from a directory of
/// user-downloaded IMCCE ASCII series files (e.g. the extracted
/// `vsop87e_big.tgz`). std-only, no new deps.
///
/// Selection, theory check and rejection rules: see the module docs.
/// Fails (leaves nothing half-loaded) on: unreadable/invalid records,
/// missing theory tag, `VSOP87D` data, non-zero LAMBDA/P/Q records,
/// duplicate files for the same body+variable, or an incomplete set of
/// bodies (all 8 planets with all 3 variables are required so a table can
/// never mix E and B frames).
pub fn load_vsop87e_dir(dir: impl AsRef<Path>) -> Result<Vsop87Table, String> {
    let dir = dir.as_ref();
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: cannot read directory: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: directory entry error: {e}", dir.display()))?
        .into_iter()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    entries.sort(); // deterministic across filesystems
    let mut found: BTreeMap<(&str, usize), [Vec<Term>; MAX_ORDER]> = BTreeMap::new();
    let mut any_planet_file = false;
    for path in entries {
        let Some(stem) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
        else {
            continue;
        };
        let Some((body, var)) = match_planet_file(&stem) else {
            continue; // satellite series, readmes, ...
        };
        any_planet_file = true;
        let (orders, _theory) = parse_series(&path)?;
        if found.insert((body, var), orders).is_some() {
            return Err(format!(
                "{}: duplicate series file for {body} variable {:?}",
                path.display(),
                ["l", "b", "r"][var]
            ));
        }
    }
    if !any_planet_file {
        return Err(format!(
            "{}: no VSOP87 planet series files (<body>_l|b|r.<ext>) found",
            dir.display()
        ));
    }
    let mut bodies: BTreeMap<String, BodySeries> = BTreeMap::new();
    let mut missing: Vec<String> = Vec::new();
    for (name, _) in BODIES {
        let mut series = [empty_orders(), empty_orders(), empty_orders()];
        let mut have = true;
        for var in 0..3 {
            match found.remove(&(*name, var)) {
                Some(o) => series[var] = o,
                None => have = false,
            }
        }
        if !have {
            missing.push((*name).to_string());
            continue;
        }
        bodies.insert(
            name.to_ascii_lowercase(),
            BodySeries {
                l: series[0].clone(),
                b: series[1].clone(),
                r: series[2].clone(),
            },
        );
    }
    if !missing.is_empty() {
        return Err(format!(
            "{}: incomplete VSOP87E set, missing l+b+r for: {}",
            dir.display(),
            missing.join(", ")
        ));
    }
    Ok(Vsop87Table { bodies })
}
