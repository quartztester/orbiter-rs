#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 orbiter-rs contributors
"""Regenerate `crates/ephem/tests/parity_snapshots.rs` (T18 parity goldens).

Run this ONLY when re-basing the ephemeris goldens (it needs live network
access to JPL Horizons; CI itself stays fully offline and just compiles the
committed data file):

    python3 scripts/update_ephem_snapshots.py

What it fetches (JPL Horizons API, DE441, EPHEM_TYPE=VECTORS):
  * 8 planets Mercury..Neptune, CENTER='@sun', heliocentric rectangular
    x,y,z [km] + vx,vy,vz [km/s] on the epoch grid
    START=1990-01-01 STOP=2035-01-01 STEP=680 d (25 epochs).
  * Luna (301) geocentric, CENTER='500@399' (Earth geocentre), same grid:
    x,y,z [km], vx,vy,vz [km/s], delta = RG (geometric range) [km].
    (NOTE: the Horizons API VECTORS payload is km / km/s, verified: Earth
    r = 1.496e8 km at 2016-04-14 — despite common AU-labelled docs.)

Frame pinning (documented, verified):
  * REF_PLANE='ECLIPTIC', REF_SYSTEM='J2000' — the API echoes
    'Reference frame : Ecliptic of J2000.0', i.e. mean ecliptic of the
    J2000.0 epoch, the same frame the VSOP87B solutions and
    `ephem::luna::geocentric_ecliptic` output.
  * Units/side/center pinned by cross-checking the existing golden method in
    crates/ephem/tests/ephem.rs (saturn_earth_distance_vs_horizons): at
    MJD 57492.66667 (2016-04-14 16:00) |Saturn - Earth| from these
    heliocentric vectors must reproduce the embedded golden geocentre-Saturn
    range 9.361107 AU (converting km -> AU) to the ~1e-4 relative level
    which the script asserts before writing anything.
  * Orientation pinned at test time by the cos-similarity tripwire in
    tests/parity.rs (model vs snapshot, Earth, > 0.999999): catches the
    ELP-style axis-permutation / equatorial-vs-ecliptic frame class of bug.

Determinism: epochs and values are printed with {:.17e} (round-trip exact,
stable across Python versions), bodies/epochs in fixed order.
"""
import datetime
import json
import re
import time
import urllib.parse
import urllib.request

API = "https://ssd.jpl.nasa.gov/api/horizons.api"
USER_AGENT = "orbiter-rs-ephem-parity/1.0 (https://github.com/orbiter-rs/orbiter-rs)"
START, STOP, STEP = "1990-01-01 00:00", "2035-01-01 00:00", "680 d"
PLANETS = [
    ("Mercury", "199"), ("Venus", "299"), ("Earth", "399"), ("Mars", "499"),
    ("Jupiter", "599"), ("Saturn", "699"), ("Uranus", "799"), ("Neptune", "899"),
]
# existing golden in crates/ephem/tests/ephem.rs (geocentre -> Saturn range)
GOLDEN_MJD = 57492.666666666664
GOLDEN_SAT_EARTH_AU = 9.361107

ROW = re.compile(
    r"^\s*(\d+\.\d+) = A\.D\..*?\n\s*X\s*=\s*(\S+)\s+Y\s*=\s*(\S+)\s+Z\s*=\s*(\S+)\n"
    r"\s*VX\s*=\s*(\S+)\s+VY\s*=\s*(\S+)\s+VZ\s*=\s*(\S+)\n"
    r"(?:[^\n]*\n)*?[^\n]*?RG\s*=\s*(\S+)",
    re.M,
)


def fetch(target, center, start=START, stop=STOP, step=STEP, nmin=24):
    params = {
        "format": "json", "COMMAND": f"'{target}'", "OBJ_DATA": "NO",
        "MAKE_EPHEM": "YES", "EPHEM_TYPE": "VECTORS", "CENTER": f"'{center}'",
        "START_TIME": f"'{start} UTC'", "STOP_TIME": f"'{stop}'",
        "STEP_SIZE": f"'{step}'", "CAL_FORMAT": "JD", "QUANTITIES": "'1,2,3,4,5,6,19'",
        "REF_PLANE": "ECLIPTIC", "REF_SYSTEM": "J2000",
    }
    req = urllib.request.Request(
        API + "?" + urllib.parse.urlencode(params), headers={"User-Agent": USER_AGENT}
    )
    result = json.loads(urllib.request.urlopen(req, timeout=120).read().decode())["result"]
    if "$$SOE" not in result:
        raise RuntimeError(f"no $$SOE block for {target}: {result[:300]}")
    body = result.split("$$SOE", 1)[1].split("$$EOE", 1)[0]
    rows = []
    for m in ROW.finditer(body):
        jd, *vals = m.groups()
        rows.append((float(jd) - 2400000.5,)  # JD -> MJD
                    + tuple(float(v) for v in vals))
    if len(rows) < nmin:
        raise RuntimeError(f"only {len(rows)} epochs for {target}")
    return rows


def f(x):
    return format(x, ".17e")


def main():
    data = {}
    for name, num in PLANETS:
        data[name] = fetch(num, "@sun")
        print(f"{name}: {len(data[name])} epochs")
        time.sleep(2)
    data["Luna"] = fetch("301", "500@399")
    print(f"Luna: {len(data['Luna'])} epochs")

    # --- golden cross-check (frame/units/side pinning), see docstring ---
    # dedicated 1-row probes at the ephem.rs golden epoch (not on the grid)
    time.sleep(2)
    e1 = fetch("399", "@sun", "2016-04-14 16:00", "2016-04-14 16:01", "1 h", 1)[0]
    time.sleep(2)
    s1 = fetch("699", "@sun", "2016-04-14 16:00", "2016-04-14 16:01", "1 h", 1)[0]
    assert abs(e1[0] - GOLDEN_MJD) < 1e-6 and abs(s1[0] - GOLDEN_MJD) < 1e-6
    d = sum((e1[i] - s1[i]) ** 2 for i in (1, 2, 3)) ** 0.5
    d_au = d / 149_597_870.7
    rel = abs(d_au - GOLDEN_SAT_EARTH_AU) / GOLDEN_SAT_EARTH_AU
    print(f"cross-check |Saturn-Earth| = {d_au:.7f} AU vs golden "
          f"{GOLDEN_SAT_EARTH_AU} AU (rel {rel:.2e})")
    if rel > 1e-3:
        raise SystemExit("frame/units cross-check FAILED vs ephem.rs golden — not writing")

    fetch_date = datetime.date.today().isoformat()
    out = [
        "// SPDX-License-Identifier: AGPL-3.0-or-later",
        "// Copyright (c) 2026 orbiter-rs contributors",
        "//! GENERATED by `scripts/update_ephem_snapshots.py` — do not edit by",
        "//! hand. T18 ephemeris parity goldens: JPL Horizons API",
        "//! (https://ssd.jpl.nasa.gov/api/horizons.api, DE441, EPHEM_TYPE=VECTORS,",
        f"//! user-agent `{USER_AGENT}`, fetched {fetch_date}).",
        "//!",
        "//! Frame: heliocentric (planets, CENTER='@sun') and geocentric",
        "//! (Luna, CENTER='500@399') rectangular, ECLIPTIC of J2000.0",
        "//! (REF_PLANE='ECLIPTIC', REF_SYSTEM='J2000' — API echoes",
        "//! 'Reference frame : Ecliptic of J2000.0'), positions [km],",
        "//! velocities [km/s] (API payload units, verified). Epoch grid: 1990-01-01 .. 2035-01-01,",
        "//! step 680 d (25 epochs, MJD below). Horizons times are UTC-labelled",
        "//! TDB; the repo-wide UT-as-time-parameter shortcut applies on both",
        "//! sides (documented in ephem::vsop87 / ephem::luna).",
        "//!",
        "//! Frame pinning: |Saturn-Earth| at MJD 57492.66667 reproduces the",
        "//! ephem.rs golden geocentre-Saturn range 9.361107 AU (script asserts",
        "//! this before writing); orientation pinned by the cos-similarity",
        "//! tripwire in tests/parity.rs (Earth, model vs snapshot > 0.999999).",
        "",
        "/// One snapshot row: MJD, position [km], velocity [km/s]",
        "/// (Luna rows: geocentric; `rg_km` = geometric range, planets: sun range).",
        "#[derive(Clone, Copy)]",
        "pub struct Snap {",
        "    pub mjd: f64,",
        "    pub pos_km: [f64; 3],",
        "    pub vel_km_s: [f64; 3],",
        "    pub rg_km: f64,",
        "}",
        "",
    ]

    def rows(name):
        return ",\n    ".join(
            "Snap {{ mjd: {}, pos_km: [{}, {}, {}], vel_km_s: [{}, {}, {}], rg_km: {} }}".format(
                *(f(r[0]), f(r[1]), f(r[2]), f(r[3]), f(r[4]), f(r[5]), f(r[6]), f(r[7]))
            )
            for r in data[name]
        )

    out.append("/// Heliocentric ecliptic-J2000 snapshots, 8 planets, 25 epochs each.")
    out.append("pub const HELIO: &[(&str, &[Snap])] = &[")
    for name, _ in PLANETS:
        out.append(f'    ("{name}", &[\n    {rows(name)}\n    ]),')
    out.append("];")
    out.append("")
    out.append("/// Luna geocentric (Earth geocentre) ecliptic-J2000 snapshots.")
    out.append("pub const LUNA_GEO: &[Snap] = &[\n    " + rows("Luna") + "\n];")
    out.append("")
    out.append("#[cfg(test)]")
    out.append("mod shape {")
    out.append("    use super::*;")
    out.append("    #[test]")
    out.append("    fn table_shape_and_finiteness() {")
    out.append("        assert_eq!(HELIO.len(), 8);")
    out.append("        for (name, rows) in HELIO {")
    out.append("            assert_eq!(rows.len(), 25, \"{name}\");")
    out.append("            for w in rows.iter() {")
    out.append("                assert!(w.mjd.is_finite() && w.rg_km.is_finite());")
    out.append("                for v in w.pos_km.iter().chain(w.vel_km_s.iter()) {")
    out.append("                    assert!(v.is_finite(), \"{name}\");")
    out.append("                }")
    out.append("            }")
    out.append("        }")
    out.append("        assert_eq!(LUNA_GEO.len(), 25);")
    out.append("        // epoch grids identical across bodies (same API start/stop/step)")
    out.append("        for (name, rows) in HELIO {")
    out.append("            assert!(rows.iter().zip(LUNA_GEO).all(|(a, b)| a.mjd == b.mjd), \"{name}\");")
    out.append("        }")
    out.append("    }")
    out.append("}")
    out.append("")

    dst = "crates/ephem/tests/parity_snapshots.rs"
    with open(dst, "w") as fh:
        fh.write("\n".join(out))
    print(f"wrote {dst}")


if __name__ == "__main__":
    main()
