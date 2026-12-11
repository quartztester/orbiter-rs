# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 orbiter-rs contributors
"""Regenerate src/vsop87_data.rs from the Orbiter reference VSOP87B files.

Reads orbiter-ref/Src/Celbody/Vsop87/Data/Vsop87B_*.dat (real truncated
VSOP87 series; see Vsop87.cpp ReadData for the format) and embeds the
FULL series (all terms; the .dat files themselves are truncated by
Orbiter at amplitude ~1e-10).

usage: python3 scripts/gen_vsop87_data.py [path-to-orbiter-ref]
"""
import os
import sys

CAP = None  # keep all terms per tau-power order (full series)
FILES = [
    ("MERCURY", "Vsop87B_mer.dat"), ("VENUS", "Vsop87B_ven.dat"),
    ("EARTH", "Vsop87B_ear.dat"), ("MARS", "Vsop87B_mar.dat"),
    ("JUPITER", "Vsop87B_jup.dat"), ("SATURN", "Vsop87B_sat.dat"),
    ("URANUS", "Vsop87B_ura.dat"), ("NEPTUNE", "Vsop87B_nep.dat"),
]

HEADER = """// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Embedded FULL VSOP87B series (spherical heliocentric ecliptic
//! coordinates, equinox/ecliptic J2000). Coefficients are verbatim terms
//! from the real VSOP87B data files shipped with the Orbiter reference
//! tree: orbiter-ref/Src/Celbody/Vsop87/Data/Vsop87B_{mer,ven,ear,mar,jup,sat,ura,nep}.dat
//! (ALL terms kept, ~35k total; those .dat files are themselves truncated
//! by Orbiter at amplitude ~1e-10; regenerated with
//! crates/ephem/scripts/gen_vsop87_data.py).
//! Format and evaluation convention per
//! orbiter-ref/Src/Celbody/Vsop87/Vsop87.cpp (ReadData:63, VsopEphem:151):
//! term = A*cos(B + C*tau), tau = (MJD - 51544.5)/365250; L,B radians, R AU.
//! Per VSOP87 convention Earth is the Earth-Moon barycentre and
//! Jupiter..Neptune are their system barycentres.
//! NOTE: Vsop87B_{mar,nep}.dat contain one stray '}' after a 2e-11 term in
//! the source files; the generator strips it (term is far below any cutoff).

use crate::vsop87::Term;
"""


def parse(path):
    toks = []
    for line in open(path):
        toks += line.replace("}", "").split()
    it = iter(toks)
    nalpha = int(next(it))
    out = []
    for _coord in range(3):  # L, B, R
        orders = []
        for _alpha in range(nalpha + 1):
            n = int(next(it))
            orders.append(
                [(float(next(it)), float(next(it)), float(next(it))) for _ in range(n)]
            )
        out.append(orders)
    return out


def fmt(x):
    s = f"{x:.11e}"
    m, e = s.split("e")
    return m.rstrip("0").rstrip(".") + "e" + e


def main():
    ref = sys.argv[1] if len(sys.argv) > 1 else "/root/workspace/orbiter-ref"
    data_dir = os.path.join(ref, "Src/Celbody/Vsop87/Data")
    out = [HEADER, ""]
    tot = 0
    for name, f in FILES:
        series = parse(os.path.join(data_dir, f))
        for ci, coord in enumerate("LBR"):
            orders = series[ci]
            for terms in orders:
                terms.sort(key=lambda t: -abs(t[0]))
            tot += sum(len(o) if CAP is None else min(len(o), CAP[a]) for a, o in enumerate(orders))
            out.append(
                "/// %s %s series, one slice per tau-power order."
                % (name.title(), ["longitude L", "latitude B", "radius R"][ci])
            )
            out.append("pub static %s_%s: [&[Term]; 6] = [" % (name, coord))
            for alpha in range(6):
                terms = (
                    orders[alpha]
                    if CAP is None
                    else (orders[alpha][: CAP[alpha]] if alpha < len(orders) else [])
                ) if alpha < len(orders) else []
                if not terms:
                    out.append("    &[],")
                    continue
                out.append("    &[")
                for a, b, c in terms:
                    out.append("        Term::new(%s, %s, %s)," % (fmt(a), fmt(b), fmt(c)))
                out.append("    ],")
            out.append("];")
            out.append("")
    dest = os.path.join(os.path.dirname(__file__), "..", "src", "vsop87_data.rs")
    open(dest, "w").write("\n".join(out) + "\n")
    print("wrote", dest, "| terms:", tot)


if __name__ == "__main__":
    main()
