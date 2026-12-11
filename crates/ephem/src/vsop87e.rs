// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Runtime loader for USER-SUPPLIED IMCCE VSOP87E data (T34/T35).
//!
//! The repo ships NO VSOP87E coefficients: the IMCCE/CEA terms are
//! non-commercial, so the data must be downloaded by the user (who accepts
//! those terms), never vendored here. See `crates/ephem/README.md` for the
//! per-file download commands and the license note.
//!
//! # Format (real IMCCE files: `VSOP87E.<ext>`, spec `vsop87.doc` +
//! `README` shipped in the IMCCE archive; verified against the E5 files)
//!
//! One file per body, named `VSOP87E.mer|ven|ear|mar|jup|sat|ura|nep|sun`
//! (case-insensitive). Each file holds up to 18 series back-to-back — one
//! header record followed by its term records — ordered by coordinate
//! (ic = 1,2,3 = X,Y,Z) and, within a coordinate, by increasing time-power
//! alpha (0..5).
//!
//! Header record (whitespace tokens):
//!
//! ```text
//! VSOP87 VERSION E5    EARTH     VARIABLE 1 (XYZ)       *T**0   1199 TERMS  ...
//! ```
//!
//! Term record (FORTRAN fixed columns `1x,4i1,i5,Ni3,f15.11,2f18.11,
//! f14.11,f20.11`): leading packed integer `iv ib ic it` (e.g. `5310` =
//! version 5, body 3, coordinate X, alpha 0), then the term rank, then the
//! mean-longitude frequency integers — THIRTEEN in the E5 revision, twelve
//! in the original 1996 files; this loader accepts both — then the reals
//! `S K A B C`. Only `A`, `B`, `C` are used; each term contributes
//! `T^alpha * A * cos(B + C*T)` with `T` = thousands of Julian years from
//! J2000. Note the frequency columns are fixed-width and can touch
//! (e.g. `7-15` = two integers), so whitespace column counting is NOT
//! reliable here; the loader counts digit runs instead.
//!
//! The repo evaluator uses `tau = (MJD - 51544.5) / 365250`, which is the
//! SAME numeric time variable as the E files' `T` (both divide the days
//! since J2000 by 365250 = 1000 Julian years), and the published `C`
//! frequencies of the embedded VSOP87B table match the E files' `C` column
//! scale exactly (Earth X0 lead term `6283.07584999` on both sides), so
//! `C` folds into the shared [`Term`] shape verbatim (amp=A, phase=B,
//! freq=C per tau). Evaluation reuses [`crate::vsop87::eval`].
//!
//! # Frame: barycentric -> heliocentric
//!
//! VSOP87E is BARYCENTRIC rectangular, same dynamical equinox + ecliptic
//! J2000 inertial frame as the embedded VSOP87B path (archive README
//! verbatim: "coordinates of the main version VSOP87 and of the versions
//! A, B, and E are given in the inertial frame defined by the dynamical
//! equinox and ecliptic J2000"). To sit in the same heliocentric frame as
//! the rest of the codebase, each planet's position is its own E series
//! MINUS the Sun E series; `VSOP87E.sun` is therefore REQUIRED by the
//! loader.
//!
//! # Theory check
//!
//! * Tag `E` / `E5` → accepted (barycentric rectangular J2000).
//! * Tag `D` → **rejected**: D is heliocentric *spherical* in the *equinox
//!   and ecliptic of date* — wrong variables AND wrong frame for this
//!   rectangular J2000 evaluator.
//! * Any other tag (`A`/`B`/`C`/main/missing) → rejected with a precise
//!   error; this loader implements the E evaluation only.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use obcore::Vec3;

use crate::vsop87::{eval, Term, AU_M, DATA_EPOCH_SHIFT, DAYS_PER_MILLENNIUM, MJD_J2000};

/// Max time-power order supported by the evaluator (alpha 0..5).
const MAX_ORDER: usize = 6;

/// Accepted file extension -> (canonical body name, header body name,
/// term-record body code). Body codes + names per vsop87.doc; code 9 is
/// the Sun in version E.
const BODIES: &[(&str, &str, &str, u32)] = &[
    ("ear", "Earth", "EARTH", 3),
    ("jup", "Jupiter", "JUPITER", 5),
    ("mar", "Mars", "MARS", 4),
    ("mer", "Mercury", "MERCURY", 1),
    ("nep", "Neptune", "NEPTUNE", 8),
    ("sat", "Saturn", "SATURN", 6),
    ("sun", "Sun", "SUN", 9),
    ("ura", "Uranus", "URANUS", 7),
    ("ven", "Venus", "VENUS", 2),
];

/// One body's rectangular X/Y/Z series, tau-power (alpha) indexed.
/// Term frequencies are stored per `tau` exactly like the embedded
/// VSOP87B [`crate::vsop87::Term`] tables (see module docs: same units).
#[derive(Clone, Debug, Default)]
pub struct BodyRect {
    xyz: [[Vec<Term>; MAX_ORDER]; 3],
}

impl BodyRect {
    fn pos_au(&self, tau: f64) -> [f64; 3] {
        std::array::from_fn(|c| eval(&self.xyz[c], tau))
    }
}

/// A complete runtime-loaded VSOP87E set: all eight planets plus the Sun.
/// Obtain via [`load_vsop87e_dir`]; attach to [`crate::Ephemeris`] with
/// [`crate::Ephemeris::with_vsop87e`].
#[derive(Clone, Debug)]
pub struct Vsop87Table {
    bodies: BTreeMap<String, BodyRect>, // key: lowercase canonical name
}

impl Vsop87Table {
    /// Canonical names present in this table (always the 8 planets + Sun).
    pub fn bodies(&self) -> impl Iterator<Item = &str> {
        self.bodies.keys().map(String::as_str)
    }

    /// Raw BARYCENTRIC ecliptic-J2000 position [m] at `mjd` (case-
    /// insensitive). `Sun` returns the Sun's barycentric offset vector —
    /// useful for frame sanity checks (|r_sun| stays under ~0.01 AU).
    pub fn barycentric_m(&self, name: &str, mjd: f64) -> Option<Vec3> {
        let b = self.bodies.get(&name.to_ascii_lowercase())?;
        let tau = (mjd - (MJD_J2000 + DATA_EPOCH_SHIFT)) / DAYS_PER_MILLENNIUM;
        let p = b.pos_au(tau);
        Some(Vec3::new(p[0] * AU_M, p[1] * AU_M, p[2] * AU_M))
    }

    /// HELIOCENTRIC ecliptic-J2000 position [m] at `mjd`: planet E series
    /// minus the Sun E series (barycentric -> heliocentric, same frame as
    /// the embedded VSOP87B path). `Sun` gives the zero vector.
    pub fn heliocentric_m(&self, name: &str, mjd: f64) -> Option<Vec3> {
        let p = self.barycentric_m(name, mjd)?;
        let s = self.barycentric_m("Sun", mjd)?;
        Some(p - s)
    }
}

/// Fortran-style exponent markers some IMCCE files use ("1.23D+05").
fn parse_f64(tok: &str) -> Result<f64, ()> {
    let t = tok.replace('D', "E").replace('d', "e");
    t.parse::<f64>().map_err(|_| ())
}

/// Whitespace tokenizer keeping byte ranges (needed to locate the
/// frequency-int region between the rank token and the first real).
fn tokenize(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let st = i;
        while i < b.len() && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        out.push((st, i));
    }
    out
}

/// Parse one `VSOP87E.<ext>` body file into its X/Y/Z series tables.
fn parse_body_file(
    path: &Path,
    want_body: &str,
    want_code: u32,
) -> Result<[[Vec<Term>; MAX_ORDER]; 3], String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("{}: cannot read: {e}", path.display()))?;
    let mut xyz: [[Vec<Term>; MAX_ORDER]; 3] =
        std::array::from_fn(|_| std::array::from_fn(|_| Vec::new()));
    let mut tag: Option<(String, usize)> = None;
    // Open series: (ic 1..3, alpha, declared nterms, header line no.).
    let mut open: Option<(u32, usize, usize, usize)> = None;
    let mut count = 0usize;
    let mut seen = [0u8; 3]; // bitmask of alpha series per coordinate
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let loc = format!("{}:{}", path.display(), idx + 1);
        if line.starts_with("VSOP87") {
            // ---- header record ----
            let t: Vec<&str> = line.split_whitespace().collect();
            if t.len() < 10 || t[0] != "VSOP87" || t[1] != "VERSION" || t[4] != "VARIABLE" {
                return Err(format!("{loc}: malformed header record: {line:?}"));
            }
            let file_tag = t[2];
            if file_tag != "E" && file_tag != "E5" {
                if file_tag == "D" {
                    return Err(format!(
                        "{loc}: theory VSOP87D is heliocentric SPHERICAL variables in the \
                         equinox/ecliptic of DATE — wrong variables AND wrong frame for this \
                         rectangular J2000 evaluator; supply VSOP87E files"
                    ));
                }
                return Err(format!(
                    "{loc}: unsupported theory tag {file_tag:?}; this loader accepts only \
                     VSOP87E/E5 (barycentric rectangular J2000)"
                ));
            }
            match &tag {
                Some((prev, _)) if prev != file_tag => {
                    return Err(format!(
                        "{loc}: contradictory theory tags {prev:?} / {file_tag:?} in one file"
                    ))
                }
                None => tag = Some((file_tag.to_string(), idx + 1)),
                _ => {}
            }
            if t[3] != want_body {
                return Err(format!(
                    "{loc}: header body {:?} does not match {want_body} expected from file \
                     name {}",
                    t[3],
                    path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
                ));
            }
            let ic: u32 = t[5]
                .parse()
                .map_err(|_| format!("{loc}: bad coordinate index {:?}", t[5]))?;
            if !(1..=3).contains(&ic) {
                return Err(format!(
                    "{loc}: coordinate index {ic} outside 1..3 (E files are rectangular X/Y/Z)"
                ));
            }
            let alpha: usize = t[7]
                .strip_prefix("*T**")
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("{loc}: bad time-power field {:?}", t[7]))?;
            if alpha >= MAX_ORDER {
                return Err(format!(
                    "{loc}: time power {alpha} exceeds supported range 0..{}",
                    MAX_ORDER - 1
                ));
            }
            let nterms: usize = t[8]
                .parse()
                .map_err(|_| format!("{loc}: bad term count {:?}", t[8]))?;
            if t[9] != "TERMS" || nterms == 0 {
                return Err(format!(
                    "{loc}: malformed header record (nterms/TERMS): {line:?}"
                ));
            }
            // Close the previous series and open this one.
            if let Some((pic, pa, want, hloc)) = open {
                if count != want {
                    return Err(format!(
                        "{loc} (header {}): series VARIABLE {pic} *T**{pa} declares {want} \
                         terms, found {count}",
                        hloc
                    ));
                }
            }
            if seen[ic as usize - 1] & (1 << alpha) != 0 {
                return Err(format!("{loc}: duplicate series VARIABLE {ic} *T**{alpha}"));
            }
            seen[ic as usize - 1] |= 1 << alpha;
            open = Some((ic, alpha, nterms, idx + 1));
            count = 0;
            continue;
        }
        // ---- term record ----
        let (ic, alpha, _, _) =
            open.ok_or_else(|| format!("{loc}: term record before any header record"))?;
        let toks = tokenize(raw);
        if toks.len() < 7 {
            return Err(format!(
                "{loc}: term record has {} whitespace fields, need at least 7",
                toks.len()
            ));
        }
        let get = |k: usize| &raw[toks[k].0..toks[k].1];
        let packed: u32 = get(0).parse().map_err(|_| {
            format!(
                "{loc}: bad packed version/body/coord/power field {:?}",
                get(0)
            )
        })?;
        let (iv, ib, tic, tit) = (
            packed / 1000,
            (packed / 100) % 10,
            (packed / 10) % 10,
            packed % 10,
        );
        if iv != 5 {
            return Err(format!(
                "{loc}: term version code {iv} != 5 (E) in record {:?}",
                get(0)
            ));
        }
        if ib != want_code || tic != ic || tit as usize != alpha {
            return Err(format!(
                "{loc}: term record {:?} disagrees with open series (body {want_code}, \
                 VARIABLE {ic}, *T**{alpha}): got body {ib}, VARIABLE {tic}, *T**{tit}",
                get(0)
            ));
        }
        get(1)
            .parse::<u32>()
            .map_err(|_| format!("{loc}: bad term rank {:?}", get(1)))?;
        // Frequency integers sit between the rank token and the first of
        // the five trailing reals S K A B C; fixed-width fields may touch
        // ("7-15" is two integers), so count digit runs, not columns.
        let mid = &raw[toks[1].1..toks[toks.len() - 5].0];
        let mut nfreq = 0usize;
        let mut indigit = false;
        for &ch in mid.as_bytes() {
            let d = ch.is_ascii_digit();
            if d && !indigit {
                nfreq += 1;
            }
            indigit = d;
            if !(d || ch == b'-' || ch.is_ascii_whitespace()) {
                return Err(format!(
                    "{loc}: non-integer byte {ch:?} in frequency column region {mid:?}"
                ));
            }
        }
        if !(12..=13).contains(&nfreq) {
            return Err(format!(
                "{loc}: expected 12 (original 1996 files) or 13 (E5 revision) frequency \
                 columns, found {nfreq}"
            ));
        }
        let n = toks.len();
        let reals = |k| {
            parse_f64(get(k))
                .map_err(|_| format!("{loc}: non-numeric field {:?} in S K A B C", get(k)))
        };
        let (_s, _k) = (reals(n - 5)?, reals(n - 4)?);
        let (a, b, c) = (reals(n - 3)?, reals(n - 2)?, reals(n - 1)?);
        xyz[ic as usize - 1][alpha].push(Term::new(a, b, c));
        count += 1;
    }
    let _tag = tag.ok_or_else(|| {
        format!(
            "{}: no 'VSOP87 VERSION' header record found",
            path.display()
        )
    })?;
    if let Some((pic, pa, want, hloc)) = open {
        if count != want {
            return Err(format!(
                "{}:{}: series VARIABLE {pic} *T**{pa} declares {want} terms, found {count} \
                 (truncated file?)",
                path.display(),
                hloc
            ));
        }
    }
    Ok(xyz)
}

/// Load the complete VSOP87E set (8 planets + Sun) from a directory of
/// user-downloaded IMCCE files (`VSOP87E.mer ... VSOP87E.sun`). std-only,
/// no new deps. See module docs for format, frame and theory rules.
///
/// Fails (leaves nothing half-loaded) on: missing files (the Sun is
/// REQUIRED — E is barycentric and heliocentric positions subtract it),
/// duplicate or unreadable files, malformed header/term records
/// (precise `file:line` errors), non-E/E5 theory tags (VSOP87D is
/// explicitly rejected: wrong variables AND wrong frame), or term counts
/// that disagree with the headers (truncated file).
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
    let mut found: BTreeMap<&'static str, &Path> = BTreeMap::new();
    for path in &entries {
        let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if !lower.to_ascii_lowercase().starts_with("vsop87e.") {
            continue; // readmes, vsop87.doc, Fortran sources, other data
        }
        let Some(&(key, _, _, _)) = BODIES.iter().find(|(k, ..)| k.eq_ignore_ascii_case(ext))
        else {
            continue; // unknown VSOP87E.* body code
        };
        if let Some(prev) = found.insert(key, path.as_path()) {
            return Err(format!(
                "{}: duplicate VSOP87E file for {key} (also {})",
                path.display(),
                prev.display()
            ));
        }
    }
    if found.is_empty() {
        return Err(format!(
            "{}: no VSOP87E.<body> files found (need VSOP87E.mer..nep + VSOP87E.sun; \
             download per crates/ephem/README.md)",
            dir.display()
        ));
    }
    let mut bodies: BTreeMap<String, BodyRect> = BTreeMap::new();
    let mut missing: Vec<&str> = Vec::new();
    for (_, name, hname, code) in BODIES {
        let Some(path) = found.get(name_to_ext(name)) else {
            missing.push(name);
            continue;
        };
        let xyz = parse_body_file(path, hname, *code)?;
        bodies.insert(name.to_ascii_lowercase(), BodyRect { xyz });
    }
    if !missing.is_empty() {
        let sun = if missing.contains(&"Sun") {
            " — VSOP87E.sun is REQUIRED: VSOP87E is barycentric and heliocentric \
             positions are computed as planet minus Sun series"
                .to_string()
        } else {
            String::new()
        };
        return Err(format!(
            "{}: incomplete VSOP87E set, missing: {}{sun}",
            dir.display(),
            missing.join(", ")
        ));
    }
    Ok(Vsop87Table { bodies })
}

/// Canonical name -> accepted file extension key.
fn name_to_ext(name: &str) -> &'static str {
    BODIES
        .iter()
        .find(|(_, n, _, _)| *n == name)
        .map(|(e, ..)| *e)
        .unwrap_or("")
}
