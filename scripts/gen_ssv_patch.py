#!/usr/bin/env python3
"""One-shot generator for patches/ssv-msvc-isms.patch (dev-time tool, not CI).
Copies the 4 SSV files to orig/, applies minimal byte edits (CRLF preserved),
diffs into the committed patch."""
import os, shutil, subprocess, sys

SSV = os.environ.get("SSV_ROOT", "/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel")
STAGE = "/tmp/t74_patchgen"
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "patches", "ssv-msvc-isms.patch")

FILES = [
    "SSVlib/include/Subsystem.h",
    "OV/dps/Software/SimpleGPCSoftware.h",
    "OV/dps/SimpleGPCSystem.h",
    "OV/dps/SimpleGPCSystem.cpp",
    "OV/dps/Software/GNC/LandingSite.cpp",
]

EDITS = {
    "SSVlib/include/Subsystem.h": [
        (b": Subsystem(_director, \"[Empty]\") {",
         b": Subsystem<TVessel>(_director, \"[Empty]\") {"),
    ],
    "OV/dps/Software/SimpleGPCSoftware.h": [
        (b"inline void WriteCOMPOOL_VD(unsigned int addr, VECTOR3& val)",
         b"inline void WriteCOMPOOL_VD(unsigned int addr, const VECTOR3& val)"),
        (b"inline void WriteCOMPOOL_VS( unsigned int addr, VECTOR3& val )",
         b"inline void WriteCOMPOOL_VS( unsigned int addr, const VECTOR3& val )"),
    ],
    "OV/dps/SimpleGPCSystem.h": [
        (b"void WriteCOMPOOL_VD(unsigned int addr, VECTOR3& val);",
         b"void WriteCOMPOOL_VD(unsigned int addr, const VECTOR3& val);"),
        (b"void WriteCOMPOOL_VS( unsigned int addr, VECTOR3& val );",
         b"void WriteCOMPOOL_VS( unsigned int addr, const VECTOR3& val );"),
    ],
    "OV/dps/SimpleGPCSystem.cpp": [
        (b"void SimpleGPCSystem::WriteCOMPOOL_VD(unsigned int addr, VECTOR3& val)",
         b"void SimpleGPCSystem::WriteCOMPOOL_VD(unsigned int addr, const VECTOR3& val)"),
        (b"void SimpleGPCSystem::WriteCOMPOOL_VS( unsigned int addr, VECTOR3& val )",
         b"void SimpleGPCSystem::WriteCOMPOOL_VS( unsigned int addr, const VECTOR3& val )"),
    ],
    # SSV-crash-fix: "Config\\SSV_RunwayDB.csv" is a Linux no-op (backslash is
    # not a separator), open fails, LoadLandingSiteList throws, clbkPostCreation
    # catches and abort()s. Slash form works on both OSes; the SSV/ fallback
    # covers a CWD that is the repo root rather than an Orbiter install root.
    "OV/dps/Software/GNC/LandingSite.cpp": [
        (b'\t\tfs.open( "Config\\\\SSV_RunwayDB.csv" );',
         b'\t\tfs.open( "Config/SSV_RunwayDB.csv" );\r\n\t\tif (!fs.is_open()) fs.open( "SSV/Config/SSV_RunwayDB.csv" );'),
    ],
}

shutil.rmtree(STAGE, ignore_errors=True)
orig, edit = os.path.join(STAGE, "orig"), os.path.join(STAGE, "edit")
for d in (orig, edit):
    for f in FILES:
        os.makedirs(os.path.join(d, os.path.dirname(f)), exist_ok=True)
for f in FILES:
    src = os.path.join(SSV, f)
    data = open(src, "rb").read()
    open(os.path.join(orig, f), "wb").write(data)
    for old, new in EDITS[f]:
        n = data.count(old)
        assert n == 1, f"{f}: {old[:40]!r} occurs {n} times, want 1"
        data = data.replace(old, new)
    open(os.path.join(edit, f), "wb").write(data)

hdr = """# T74 (issue #24): platform walls that no host compiler option clears.
# Applied ONLY to the staged copy (scripts/ssv_stage.sh -> build/ssv_staged/);
# the raw SSV checkout stays byte-untouched. Regenerate with
# scripts/gen_ssv_patch.py after copying it; do not hand-edit line numbers.
#
# Hunk 1 (Subsystem.h:442): mem-init of dependent base Subsystem<TVessel> by
#   bare template name. gcc: "error: class 'EmptySubsystem<TVessel>' does not
#   have any field named 'Subsystem'". MSVC-only lookup extension; rejected by
#   gcc-12/14 and clang-14 at c++14/17/20 (see tests fixture ctad_repro.cpp);
#   a force-include macro cannot work: the token sequence `Subsystem(a,b)` is
#   also the ctor declaration (Subsystem.h:98) and the out-of-class definition
#   (:254), where expansion breaks compilation.
# Hunks 2-5 (WriteCOMPOOL_VD / WriteCOMPOOL_VS(VECTOR3) overloads): SSV call
#   sites pass rvalues (_V(...), ReadCOMPOOL_VD(..)-ReadCOMPOOL_VD(..),
#   VGO / VGOMAG at OMSBurnSoftware.cpp:2129). gcc: "error: cannot bind
#   non-const lvalue reference of type 'VECTOR3&' to an rvalue of type
#   'VECTOR3'" + "note: initializing argument 2 of 'void
#   dps::SimpleGPCSoftware::WriteCOMPOOL_VD(unsigned int, VECTOR3&)'". Member
#   lookup admits no overload slot, so the param becomes const VECTOR3& in the
#   wrapper decl + system decl + definition of BOTH overloads. Const is safe:
#   both definitions only read val (memcpy from &val.x/.y/.z); grep shows no
#   other definition/override (not virtual) and const& binds strictly more
#   call sites.
# Hunk 6 (LandingSite.cpp:113, Linux spawn abort): LoadLandingSiteList opens
#   "Config\\\\SSV_RunwayDB.csv" — a literal-backslash name that cannot exist on
#   POSIX — and throws std::exception on miss; clbkPostCreation's catch turns
#   that into abort() (both SSV scenarios, every spawn). The edit keeps the
#   classic CWD-relative lookup, slash-form (valid on both OSes) with an
#   "SSV/Config/" fallback for a repo-root CWD.
"""

parts = [hdr]
for f in FILES:
    r = subprocess.run(
        ["diff", "-u",
         "--label", f"a/{f}", "--label", f"b/{f}",
         os.path.join(orig, f), os.path.join(edit, f)],
        capture_output=True)
    assert r.returncode == 1, f"no diff for {f}?"
    parts.append(r.stdout.decode())

os.makedirs(os.path.dirname(OUT), exist_ok=True)
open(OUT, "wb").write("".join(parts).encode())
print("wrote", OUT, os.path.getsize(OUT), "bytes")
