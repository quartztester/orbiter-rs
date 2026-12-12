// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! TLE (two-line element set) reader for the `tle-to-scn` subcommand
//! (issue #17): strict 69-column parser with NORAD MOD-10 checksum
//! verification, plus a mean-elements → `scn` `ELEMENTS` conversion that
//! reuses the T37 Kepler path (no SGP4 — deferred per the issue).
//!
//! Checksum rule (NORAD "Spacetrack Report #3" / CelesTrak "TLE Format
//! Explained"): over columns 1–68, digits add their value, a minus sign
//! adds 1, every other character (spaces, letters, decimal points, plus
//! signs) adds 0; column 69 (the last character of the 69-wide modern
//! format) must equal the sum mod 10.
//!
//! Conversion (documented v0 accuracy limit, SGP4 deferred per issue #17):
//! mean motion → semi-major axis through Kepler's third law; `e`, `i`,
//! node, argp and `M` are TLE *mean* elements used as osculating stand-ins.
//! No J2 secular rates, no drag, no leap seconds: position error grows at
//! the km-per-day class for LEO. Upgrade when a vetted SGP4 lands.

use obcore::{KeplerElements, Mjd};

/// Earth GM in m^3/s^2 — the canonical value the `planetary` Sol registry
/// stores for Earth (`planetary/src/sol.rs:111 mu: 3.986004418e14`). Held
/// here as a plain const so this module stays dependency-free for tests;
/// `mu_matches_planetary_registry` pins equality with the registry, so the
/// two can never drift silently.
pub const MU_EARTH_M3: f64 = 3.986004418e14;

/// One parsed, checksum-verified TLE (2-line, or 3-line with title).
#[derive(Clone, Debug, PartialEq)]
pub struct Tle {
    /// Optional title line (3-line format), trimmed.
    pub title: Option<String>,
    /// Satellite catalog number (e.g. 25544).
    pub catalog_number: u32,
    /// Classification letter (U/C/S).
    pub classification: char,
    /// International designator (COSPAR ID), e.g. "98067A", passthrough.
    pub intl_designator: String,
    /// Full epoch year (2-digit field pivoted at 57: >=57 → 19xx else 20xx).
    pub epoch_year: i32,
    /// Epoch day-of-year + fraction as written (1-based, e.g. 345.9045…).
    pub epoch_day: f64,
    /// First time derivative of mean motion / 2 (days^-3).
    pub ndot_over_2: f64,
    /// Second time derivative of mean motion / 6 (days^-4).
    pub nddot_over_6: f64,
    /// B* drag term (earth radii^-1).
    pub bstar: f64,
    /// Inclination [deg].
    pub inc_deg: f64,
    /// Right ascension of ascending node [deg].
    pub node_deg: f64,
    /// Eccentricity (fixed field, implicit leading "0.").
    pub e: f64,
    /// Argument of periapsis [deg].
    pub argp_deg: f64,
    /// Mean anomaly [deg].
    pub mean_anom_deg: f64,
    /// Mean motion [rev/day].
    pub mean_motion_revday: f64,
    /// Revolutions at epoch.
    pub rev_number: u32,
}

/// NORAD MOD-10 checksum over the first 68 columns (see module docs).
pub fn checksum(line: &str) -> u32 {
    line.chars()
        .take(68)
        .map(|c| match c {
            '0'..='9' => c as u32 - '0' as u32,
            '-' => 1,
            _ => 0,
        })
        .sum::<u32>()
        % 10
}

/// NORAD fixed-exponent implicit-decimal field: `"14493-3"` → 0.014493e-3,
/// `"00000+0"` → exactly 0.0. The leading mantissa sign may be absent
/// (positive); the decimal point of the mantissa is implicit.
fn parse_tle_exp(field: &str) -> Result<f64, String> {
    let f = field.trim();
    // Split at the LAST sign, keeping it with the exponent ("14493-3" →
    // mantissa "14493", exponent "-3"; rsplit_once would drop the sign).
    let cut = f
        .rfind(['+', '-'])
        .filter(|i| *i > 0)
        .ok_or_else(|| format!("no exponent in '{field}'"))?;
    let (mant, exp) = (&f[..cut], &f[cut..]);
    let sign = if mant.starts_with('-') { -1.0 } else { 1.0 };
    let digits = mant.trim_start_matches(['+', '-']);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("bad mantissa '{mant}'"));
    }
    let exp: i32 = exp.parse().map_err(|_| format!("bad exponent '{exp}'"))?;
    let mant_val: f64 = digits
        .parse::<f64>()
        .map_err(|_| format!("bad mantissa '{mant}'"))?
        / 1e5;
    Ok(sign * mant_val * 10f64.powi(exp))
}

/// Two-digit epoch year pivot (NORAD convention: 57→1957, 56→2056).
fn pivot_year(yy: i32) -> i32 {
    if yy >= 57 {
        1900 + yy
    } else {
        2000 + yy
    }
}

/// Trimmed f64 slice of the line, with a `ctx`-tagged error.
fn num(line: &str, a: usize, b: usize, ctx: &str) -> Result<f64, String> {
    line[a..b]
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("cannot parse {ctx}: '{}'", line[a..b].trim()))
}

/// Parse a strict TLE: 2 lines, or a title line + 2 lines. Fixed-column
/// layout of the modern 69-wide NORAD GP format (validated against live
/// CelesTrak data, see the fixtures below); every failure names the
/// offending line (1/2 as written).
pub fn parse_tle(text: &str) -> Result<Tle, String> {
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
        .collect();
    let (title, l1, l2) = match lines.len() {
        2 => (None, lines[0], lines[1]),
        3 => (Some(lines[0].trim().to_string()), lines[1], lines[2]),
        n => return Err(format!("expected 2 or 3 lines, got {n}")),
    };
    for (n, l) in [(1u8, l1), (2, l2)] {
        if l.chars().count() != 69 {
            return Err(format!(
                "line {n}: expected 69 columns, got {}",
                l.chars().count()
            ));
        }
        if !l.starts_with((b'0' + n) as char) {
            return Err(format!("line {n}: first column must be '{n}'"));
        }
        let last = l.as_bytes()[68];
        if !last.is_ascii_digit() {
            return Err(format!("line {n}: column 69 not a digit"));
        }
        let (stated, got) = ((last - b'0') as u32, checksum(l));
        if stated != got {
            return Err(format!(
                "line {n}: checksum mismatch — stated {stated}, computed {got} (MOD-10 over columns 1-68)"
            ));
        }
    }
    let cat1 = num(l1, 2, 7, "line 1 catalog number")? as u32;
    let cat2 = num(l2, 2, 7, "line 2 catalog number")? as u32;
    if cat1 != cat2 {
        return Err(format!(
            "catalog number mismatch: line 1 has {cat1}, line 2 has {cat2}"
        ));
    }
    let classification = l1.as_bytes()[7] as char;
    if !matches!(classification, 'U' | 'C' | 'S') {
        return Err(format!("line 1: bad classification '{classification}'"));
    }
    let epoch_year = pivot_year(num(l1, 18, 20, "epoch year")? as i32);
    let epoch_day = num(l1, 20, 32, "epoch day")?;
    if !(1.0..367.0).contains(&epoch_day) {
        return Err(format!("line 1: epoch day {epoch_day} out of range"));
    }
    let e = format!("0.{}", l2[25..34].trim())
        .parse::<f64>()
        .map_err(|_| "line 2: bad eccentricity field")?;
    if !(0.0..1.0).contains(&e) {
        return Err(format!(
            "eccentricity {e} outside [0,1) — only elliptic orbits convert"
        ));
    }
    let mm = num(l2, 52, 63, "mean motion")?;
    if mm <= 0.0 {
        return Err(format!("line 2: mean motion {mm} must be positive"));
    }
    Ok(Tle {
        title,
        catalog_number: cat1,
        classification,
        intl_designator: l1[9..16].trim_end().to_string(),
        epoch_year,
        epoch_day,
        ndot_over_2: num(l1, 33, 44, "ndot/2")?,
        nddot_over_6: parse_tle_exp(l1[44..52].trim())?,
        bstar: parse_tle_exp(l1[52..61].trim())?,
        inc_deg: num(l2, 7, 16, "inclination")?,
        node_deg: num(l2, 16, 25, "RAAN")?,
        e,
        argp_deg: num(l2, 34, 43, "argument of periapsis")?,
        mean_anom_deg: num(l2, 43, 52, "mean anomaly")?,
        mean_motion_revday: mm,
        rev_number: num(l2, 63, 68, "rev number")? as u32,
    })
}

impl Tle {
    /// Epoch as MJD (UTC) through the repo `Mjd` helper (`obcore::time`,
    /// proleptic Gregorian, same basis as Orbiter's `DateToMjd`). Leap
    /// seconds are NOT applied — TLE epochs are plain UTC day fractions;
    /// documented v0 limit.
    pub fn epoch_mjd(&self) -> Mjd {
        Mjd::from_calendar_time(self.epoch_year, 1, 1, self.epoch_day - 1.0)
    }

    /// Mean elements → `obcore` Kepler elements: mean motion → `a` via
    /// Kepler's third law `a = (mu / n^2)^(1/3)`; `e`/`i`/node/argp/`M`
    /// carried over verbatim (TLE mean elements used as osculating
    /// stand-ins — see module docs for the accuracy gap).
    pub fn to_kepler(&self, mu: f64) -> KeplerElements {
        let n = self.mean_motion_revday * std::f64::consts::TAU / 86400.0; // rad/s
        let a = (mu / (n * n)).cbrt();
        KeplerElements::new(
            a,
            self.e,
            self.inc_deg.to_radians(),
            self.node_deg.to_radians(),
            self.argp_deg.to_radians(),
            self.mean_anom_deg.to_radians(),
        )
    }

    /// Vessel name for the emitted block: title if present, else the
    /// international designator, else the catalog number.
    pub fn default_name(&self) -> String {
        self.title
            .clone()
            .filter(|t| !t.is_empty())
            .or_else(|| (!self.intl_designator.is_empty()).then(|| self.intl_designator.clone()))
            .unwrap_or_else(|| format!("CATALOG-{}", self.catalog_number))
    }

    /// Emit a legacy `ELEMENTS` vessel block, field order and units exactly
    /// as the T37 reader parses them (`scn/src/parser.rs:551-572`):
    /// `ELEMENTS a[m] e inc node lonPeri meanLng epochMJD`, angles in
    /// degrees, lonPeri = node + argp and meanLng = lonPeri + M (upstream
    /// `Element.cpp` `Set` semantics, see `scn::ScnElements` docs).
    /// `{:.12}` keeps the decimal round-trip error ≪ 1e-9 for every field.
    /// shortcut: `physics::persist::to_scn_text` serialises only the
    /// RPOS/RVEL arm (no ELEMENTS support), so the ELEMENTS arm is emitted
    /// here; the shared path is the *reader* (`scn::parse_str` →
    /// `ScnElements::to_kepler`), pinned by the round-trip tests.
    pub fn to_scn_block(&self, name: &str) -> String {
        // Degree-domain sums, no radian hop: the f64 add error is ~1e-14 deg.
        let lon_peri = self.node_deg + self.argp_deg;
        let mean_lon = lon_peri + self.mean_anom_deg;
        format!(
            "BEGIN_VESSEL {name}\n  STATUS Orbiting Earth\n  ELEMENTS {:.12} {:.12} {:.12} {:.12} {:.12} {:.12} {:.12}\nEND_VESSEL\n",
            self.to_kepler(MU_EARTH_M3).a,
            self.e,
            self.inc_deg,
            self.node_deg,
            lon_peri,
            mean_lon,
            self.epoch_mjd().0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REAL published TLEs, fetched verbatim from CelesTrak GP data
    /// (`https://celestrak.org/NORAD/elements/gp.php?CATNR=<n>&FORMAT=TLE`,
    /// no auth) on 2026-12-12 (epoch 26345.x = 2026-12-11 UTC). All six
    /// line checksums were independently recomputed (python) and match.
    const ISS: &str = "ISS (ZARYA)\n\
        1 25544U 98067A   26345.90453227  .00007782  00000+0  14493-3 0  9999\n\
        2 25544  51.6308 140.5419 0007170 119.4032 240.7674 15.49842334599303";
    const VANGUARD: &str = "THOR ABLESTAR R/B\n\
        1 00059U 60013B   26345.93560936  .00000140  00000+0  72533-4 0  9993\n\
        2 00059  28.2499 290.1653 0188729   8.3010 352.0596 13.53180445267260";
    const TERRA: &str = "TERRA\n\
        1 25994U 99068A   26345.92290252  .00000281  00000+0  63947-4 0  9995\n\
        2 25994  97.9224  28.2159 0004682 173.4699 251.6344 14.62741861435568";

    fn fixtures() -> Vec<&'static str> {
        vec![ISS, VANGUARD, TERRA]
    }

    #[test]
    fn real_fixtures_pass_mod10() {
        for fix in fixtures() {
            for l in fix.lines().skip(1) {
                assert_eq!(
                    checksum(l),
                    (l.as_bytes()[68] - b'0') as u32,
                    "checksum: {l}"
                );
            }
        }
    }

    #[test]
    fn parses_all_fields_of_real_iss_tle() {
        let t = parse_tle(ISS).unwrap();
        assert_eq!(t.title.as_deref(), Some("ISS (ZARYA)"));
        assert_eq!(t.catalog_number, 25544);
        assert_eq!(t.classification, 'U');
        assert_eq!(t.intl_designator, "98067A");
        assert_eq!(t.epoch_year, 2026);
        assert!((t.epoch_day - 345.90453227).abs() < 1e-11);
        assert!((t.ndot_over_2 - 0.00007782).abs() < 1e-12);
        assert!(t.nddot_over_6.abs() < 1e-12);
        assert!((t.bstar - 0.14493e-3).abs() < 1e-12);
        assert!((t.inc_deg - 51.6308).abs() < 1e-9);
        assert!((t.node_deg - 140.5419).abs() < 1e-9);
        assert!((t.e - 0.0007170).abs() < 1e-12);
        assert!((t.argp_deg - 119.4032).abs() < 1e-9);
        assert!((t.mean_anom_deg - 240.7674).abs() < 1e-9);
        assert!((t.mean_motion_revday - 15.49842334).abs() < 1e-9);
        assert_eq!(t.rev_number, 59930);
        // 2-line form (no title) parses too.
        let two = ISS.lines().skip(1).collect::<Vec<_>>().join("\n");
        assert_eq!(parse_tle(&two).unwrap().title, None);
    }

    #[test]
    fn epoch_mjd_known_value() {
        // Independent reference: MJD = 40587 + unix_days. 2026-01-01 is
        // unix day 20454 → MJD 61041.0; epoch DOY 345 (Dec 11, non-leap:
        // 334 + 11) → +344 days → 61385.90453227. (python-verified.)
        let t = parse_tle(ISS).unwrap();
        assert!(
            (t.epoch_mjd().0 - 61385.90453227).abs() < 1e-8,
            "got {}",
            t.epoch_mjd().0
        );
        let v = parse_tle(VANGUARD).unwrap();
        assert!((v.epoch_mjd().0 - 61385.93560936).abs() < 1e-8);
        // NORAD two-digit year pivot.
        assert_eq!(pivot_year(57), 1957);
        assert_eq!(pivot_year(56), 2056);
        assert_eq!(pivot_year(26), 2026);
    }

    #[test]
    fn mean_motion_gives_physical_semi_major_axis() {
        // ISS n=15.498 rev/day → a ≈ 6.796e6 m (LEO); Vanguard n=13.53 →
        // higher orbit (Kepler 3rd law order must invert with n).
        let i = parse_tle(ISS).unwrap().to_kepler(MU_EARTH_M3);
        let v = parse_tle(VANGUARD).unwrap().to_kepler(MU_EARTH_M3);
        assert!((i.a - 6.796e6).abs() / i.a < 1e-3, "ISS a = {}", i.a);
        assert!(v.a > i.a && v.a < 3.0e7, "Vanguard a = {}", v.a);
    }

    #[test]
    fn mu_matches_planetary_registry() {
        // Pin the local const to the registry Earth GM it reuses.
        assert_eq!(planetary::sol().lookup("Earth").unwrap().mu, MU_EARTH_M3);
    }

    #[test]
    fn scn_block_round_trips_through_real_parser() {
        for fix in fixtures() {
            let t = parse_tle(fix).unwrap();
            let name = t.default_name();
            let scn_text = format!(
                "BEGIN_ENVIRONMENT\n  System Sol\n  Date MJD {:.12}\nEND_ENVIRONMENT\n{}",
                t.epoch_mjd().0,
                t.to_scn_block(&name)
            );
            let sc = scn::parse_str(&scn_text).expect("emitted scn must parse");
            let v = sc.vessels.iter().find(|v| v.name == name).unwrap();
            let el = v.elements.expect("ELEMENTS line must be modelled");
            // Read back through the real T37 path: to_kepler gives
            // (a, e, i, node, argp = lonPeri - node, M = meanLng - lonPeri).
            let k = t.to_kepler(MU_EARTH_M3);
            let got = el.to_kepler();
            assert!((got.a - k.a).abs() / k.a < 1e-12, "a: {} vs {}", got.a, k.a);
            for (g, w, what) in [
                (got.e, k.e, "e"),
                (got.i, k.i, "inc"),
                (got.omega_asc, k.omega_asc, "node"),
                (got.arg_peri, k.arg_peri, "argp"),
            ] {
                assert!((g - w).abs() < 1e-9, "{what}: {g} vs {w}");
            }
            // M may come back unwrapped; compare mod 2pi.
            let two_pi = std::f64::consts::TAU;
            let dm = (got.mean_anom - k.mean_anom).rem_euclid(two_pi);
            assert!(dm.min(two_pi - dm) < 1e-9, "M mod 2pi: {dm}");
            assert!((el.epoch.0 - t.epoch_mjd().0).abs() < 1e-8, "epoch MJD");
        }
    }

    #[test]
    fn corrupted_checksum_rejects_with_line_report() {
        // Flip one digit of the mean anomaly: MOD-10 sum changes, stated
        // checksum no longer matches.
        let bad = ISS.replace("240.7674", "240.7675");
        let err = parse_tle(&bad).unwrap_err();
        assert!(err.contains("line 2"), "{err}");
        assert!(err.contains("checksum"), "{err}");
    }

    #[test]
    fn structural_rejects() {
        assert!(parse_tle("one line only").is_err());
        // line 2 content in line-1 position (wrong first column)
        let l = ISS.lines().skip(2).next().unwrap();
        assert!(parse_tle(&format!("{l}\n{}", ISS.lines().nth(2).unwrap()))
            .unwrap_err()
            .contains("first column"));
        // 68-column (truncated) line
        let l2 = ISS.lines().nth(2).unwrap();
        let mut short = l2[..68].to_string();
        short.pop(); // keep checksum consistency irrelevant: length fails first
        let err = parse_tle(&format!("{}\n{short}", ISS.lines().nth(1).unwrap())).unwrap_err();
        assert!(err.contains("69 columns"), "{err}");
        // catalog mismatch between lines (both re-checksummed)
        let remount = |l: &str, a: usize, b: usize, rep: &str| {
            let mut s = l.to_string();
            s.replace_range(a..b, rep);
            let mut s = s[..68].to_string();
            let ck = checksum(&s);
            s.push(char::from_digit(ck, 10).unwrap());
            s
        };
        let l1 = ISS.lines().nth(1).unwrap();
        let bad1 = remount(l1, 2, 7, "12345");
        let err = parse_tle(&format!("{bad1}\n{l2}")).unwrap_err();
        assert!(err.contains("catalog number mismatch"), "{err}");
    }
}
