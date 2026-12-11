#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Regenerate scenarios/2024/ from the upstream Orbiter 2024 x64 zip.
#
# Selection (reproduces the curated 139-file staging set exactly):
#   * only Scenarios/**.scn; skip any path containing Orbitersdk/, Tests/ or Lua/
#   * take the FIRST vessel header inside BEGIN_SHIPS (indent-agnostic;
#     `Name:CLASS` or bare `Name` -> class = name; key lines contain spaces)
#   * keep the file iff that class is in the registry-resolvable whitelist
#   * files with no BEGIN_SHIPS ship are skipped
# NOTE: the rule is first-vessel-class, NOT all-classes: many DG/ISS demos
# dock Wheel/Mir modules, so an all-classes rule would keep only 50 files.
#
# Usage: python3 scripts/vendor_2024_scenarios.py [zip] [out-dir] [--check]
import io, os, re, sys, zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_ZIP = "/root/data/orbiter2024/Orbiter-x64.zip"
DEFAULT_OUT = os.path.normpath(os.path.join(HERE, "..", "scenarios", "2024"))
WHITELIST = {
    "ProjectAlpha_ISS", "LDEF", "DeltaGlider", "DeltaGliderIV", "DG", "DG-S",
    "Deltaglider", "ShuttleA", "ShuttleB", "ShuttlePB", "Atlantis",
}
HDR = re.compile(r"^(\S+?)(?::(\S+))?$")


def first_ship_class(text):
    m = re.search(r"(?mi)^[ \t]*BEGIN_SHIPS[ \t]*\r?$", text)
    if not m:
        return None
    e = re.search(r"(?mi)^[ \t]*END_SHIPS[ \t]*\r?$", text[m.end():])
    body = text[m.end(): m.end() + e.start()] if e else text[m.end():]
    for line in body.split("\n"):
        s = line.strip()
        if not s or s.upper() == "END" or s.startswith("#"):
            continue
        mm = HDR.match(s)
        if mm:  # name[:class]; key lines always contain spaces
            return mm.group(2) or mm.group(1)
    return None


def select(zf):
    out = {}
    for name in zf.namelist():
        if not name.lower().endswith(".scn"):
            continue
        parts = name.split("/")
        if parts[0] != "Scenarios" or any(p in ("Orbitersdk", "Tests", "Lua") for p in parts):
            continue
        raw = zf.read(name)
        if first_ship_class(raw.decode("utf-8", errors="replace")) not in WHITELIST:
            continue
        out["/".join(parts[1:])] = raw
    return out


def main(argv):
    check = "--check" in argv
    argv = [a for a in argv if a != "--check"]
    zip_path = argv[0] if argv else DEFAULT_ZIP
    out_dir = argv[1] if len(argv) > 1 else DEFAULT_OUT
    with zipfile.ZipFile(zip_path) as zf:
        sel = select(zf)
    if len(sel) != 139:  # reproducibility gate: the curated pack is 139 files
        sys.exit(f"selection is {len(sel)} files, expected 139 — logic drift?")
    changed = 0
    for rel in sorted(sel):
        path = os.path.join(out_dir, *rel.split("/"))
        if check:
            old = open(path, "rb").read() if os.path.exists(path) else None
            if old != sel[rel]:
                print("DRIFT", rel)
                changed += 1
            continue
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(sel[rel])
        changed += 1
    print(f"{'check: drift in' if check else 'wrote'} {changed} files, {len(sel)} selected under {out_dir}")


if __name__ == "__main__":
    main(sys.argv[1:])
