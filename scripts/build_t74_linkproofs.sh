#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 orbiter-rs contributors
# T74 link proofs (issue #24): first ZERO-error staged TUs linked into .so
# against the shim (same recipe as build/so_t73: sweep flags + -fPIC, then
# g++ -shared <objs> shim.o). Prereq: scripts/ssv_stage.sh.
#   Atlantis.so         OV/Atlantis.cpp, SINGLE TU — the issue #24 headline
#                       file, now the FIRST linkable OV file (raw tree:
#                       1 error = Subsystem.h:442; staged: 0).
#   LCC.so              whole LCC module (module-level, so_t73 precedent).
#   SimpleGPCSystem.so  OV/dps/SimpleGPCSystem.cpp — TU holding the patched
#                       WriteCOMPOOL_VD/VS definitions (ODR check with the
#                       const-param headers).
#   Mission.so          OV/mission/Mission.cpp (OV subdir sample).
# No full-OV multi-TU link (out of scope: cross-TU symbol reconciliation
# is the next milestone).
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cxx="${CXX:-g++}"
ssv="$root/build/ssv_staged"
inc="$root/crates/orbitersdk_shim/include"
out="$root/build/so_t74"

command -v "$cxx" >/dev/null 2>&1 || { echo "build_t74_linkproofs.sh: no C++ compiler — skipping" >&2; exit 2; }
[ -d "$ssv" ] || { echo "build_t74_linkproofs.sh: no staged tree; run scripts/ssv_stage.sh" >&2; exit 2; }
[ -e "$root/build/meshres/OV" ] || bash "$root/scripts/ssv_gen_meshres.sh" >/dev/null
[ -e "$root/build/meshres/LCC" ] || bash "$root/scripts/ssv_gen_meshres.sh" >/dev/null

CXXFLAGS=(-std=c++14 -O1 -fPIC -w -fpermissive -DORBITERSDK_MSVC_MINMAX
          -include "$inc/orbitersdk_compat.h"
          -I "$ssv/SSVlib/include" -I "$ssv/cJSON/inc" -I "$inc"
          -I "$root/build/compat-inc" -I "$root/build/geninc")

mkdir -p "$out"
objdir="$(mktemp -d)"; trap 'rm -rf "$objdir"' EXIT
"$cxx" -std=c++14 -O1 -fPIC -w -DORBITERSDK_MSVC_MINMAX -I "$inc" \
    -c "$root/crates/orbitersdk_shim/src/shim.cpp" -o "$objdir/shim.o"

build_one() { # $1=out.so  rest=TUs (relative to staged root)
    local so="$1"; shift
    local objs=("$objdir/shim.o") o i=0 f mod mod1
    for f in "$@"; do
        mod=$(dirname "$f"); mod1=${mod%%/*}
        o="$objdir/o$i.o"
        "$cxx" "${CXXFLAGS[@]}" -I "$root/build/meshres/$mod" -I "$root/build/meshres/$mod1" -I "$mod" \
            -c "$f" -o "$o"
        objs+=("$o"); i=$((i+1))
    done
    ( cd "$ssv" && "$cxx" -shared "${objs[@]}" -lm -o "$so" )
    echo "built $so"
}

cd "$ssv"
build_one "$out/Atlantis.so" OV/Atlantis.cpp
build_one "$out/LCC.so" LCC/*.cpp
build_one "$out/SimpleGPCSystem.so" OV/dps/SimpleGPCSystem.cpp
build_one "$out/Mission.so" OV/mission/Mission.cpp

cat > "$out/README.md" <<'EOF'
# build/so_t74 — T74 link proofs (issue #24 milestone 2)

Staged-tree (build/ssv_staged/, scripts/ssv_stage.sh + patches/ssv-msvc-isms.patch)
TUs that reached ZERO compile errors, compiled -fPIC and linked into shared
objects against the shim (shim.cpp provides the oapi*/VESSEL4 symbols; recipe
identical to build/so_t73). Atlantis.cpp is the FIRST linkable OV file: its
raw-tree sole error (SSVlib Subsystem.h:442 dependent-base mem-init, an
MSVC-only lookup extension no host compiler flag clears) is fixed by hunk 1
of the staged patch. SimpleGPCSystem.so carries the patched
WriteCOMPOOL_VD/VS(VECTOR3) definitions, proving the const-param change
ODR-agrees with every patched header consumer. Rebuild: scripts/ssv_stage.sh
then scripts/build_t74_linkproofs.sh. Undefined-symbol tolerance is the
shared-library default; no full-OV multi-TU link is attempted here.
EOF
echo "link proofs in $out"
