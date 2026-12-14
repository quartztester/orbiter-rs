#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 orbiter-rs contributors
# Issue #28: build 2024-SDK addons (vendored include2024 surface) into
# Addon/ext2024/*.so, each self-contained with the shim2024 host object.
#
# Targets:
#   * MFDTemplate  — upstream Orbiter 2024 SDK sample, byte-identical
#     (tests/fixtures/sdk2024/MFDTemplate/), built against include2024.
#   * T28Probe     — our VESSEL4 fixture (include2024-style source).
#
# The vendored headers in include2024/ are VERBATIM upstream. Four lines
# are MSVC-only non-standard C++ gcc rejects even with -fms-extensions, so
# the build stages a copy under build/sdk2024_inc/ with a minimal,
# auditable sed patch list (fwd decls + one anonymous-struct tag; layout
# preserved). The classic include/ tree is never touched.
#
# Capability gates: unix + C++ compiler + include2024 present (else exit 2,
# mirrors build_ssv_addon.sh).
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cxx="${CXX:-g++}"
inc2024="$root/crates/orbitersdk_shim/include2024"
inc="$root/crates/orbitersdk_shim/include"
stage="$root/build/sdk2024_inc"
objdir="$root/build/sdk2024/obj"
out="$root/Addon/ext2024"

if [ "$(uname)" != Linux ]; then
    echo "build_sdk2024_addon.sh: unix-only build path — skipping" >&2; exit 2
fi
command -v "$cxx" >/dev/null 2>&1 || { echo "build_sdk2024_addon.sh: no C++ compiler ('$cxx')" >&2; exit 2; }
[ -e "$inc2024/Orbitersdk.h" ] || { echo "build_sdk2024_addon.sh: include2024 absent" >&2; exit 2; }

# --- stage + patch (re-stage whenever a vendored header is newer) ----------
if [ ! -d "$stage" ] || [ "$inc2024/DrawAPI.h" -nt "$stage/.staged" ]; then
    rm -rf "$stage"; mkdir -p "$stage"
    cp "$inc2024"/*.h "$stage/"
    # gcc: anonymous aggregate with non-trivial members (MSVC-ism) — tag it.
    sed -i 's/struct { FVECTOR4 _x, _y, _z, _p; };/struct Vec4Alias { FVECTOR4 _x, _y, _z, _p; };/' "$stage/DrawAPI.h"
    # MSVC legacy: names used before their later-file declaration.
    sed -i '1i class ATMOSPHERE;' "$stage/CelBodyAPI.h"
    sed -i '1i class Instrument_User;' "$stage/MFDAPI.h"
    touch "$stage/.staged"
fi
mkdir -p "$stage/alias" "$objdir" "$out"
# Stage TransX byte-identical then apply one auditable sed: MSVC tolerates
# ifstream::open(path, NULL); libstdc++ openmode is a class, so gcc needs
# the real mode. Same staged-copy doctrine as the four patched header lines.
txsrc="$root/crates/orbitersdk_shim/tests/fixtures/sdk2024/TransX"
txstage="$root/build/sdk2024_tx"
if [ ! -d "$txstage" ] || [ "$txsrc/globals.cpp" -nt "$txstage/.staged" ]; then
    rm -rf "$txstage"; mkdir -p "$txstage"
    cp "$txsrc"/*.cpp "$txsrc"/*.h "$txstage/"
    sed -i '/kstream\.open/s/,NULL);/,std::ios::in);/' "$txstage/globals.cpp"
    touch "$txstage/.staged"
fi
ln -sf "$stage/Orbitersdk.h" "$stage/alias/orbitersdk.h"  # lowercase alias (same trick as build_addons_ext.sh)
# case aliases: TransX sources include the mixed-case spellings gcc can't find
ln -sf "$stage/OrbiterAPI.h"  "$stage/alias/orbiterapi.h"
ln -sf "$stage/Orbitersdk.h"  "$stage/alias/OrbiterSdk.h"
ln -sf "$stage/Orbitersdk.h"  "$stage/alias/OrbiterSDK.h"

CXXFLAGS=(-std=c++17 -O1 -fPIC -w -fpermissive
          -include "$inc/orbitersdk2024_compat.h"
          -I "$stage/alias" -I "$stage" -I "$inc")

build() { # <name> <addon-src...> -> $out/<name>.so
    local name="$1"; shift
    local objs=() src
    for src in "$@"; do
        local o="$objdir/$(basename "$src" .cpp).o"
        [ -e "$o" ] && [ "$o" -nt "$src" ] || \
            "$cxx" "${CXXFLAGS[@]}" -c "$src" -o "$o" || { echo "build_sdk2024_addon.sh: compile FAILED $src" >&2; return 1; }
        objs+=("$o")
    done
    local host="$objdir/_shim2024.o"
    { [ -e "$host" ] && [ "$host" -nt "$root/crates/orbitersdk_shim/src/shim2024.cpp" ] && [ "$host" -nt "$inc/orbitersdk2024_compat.h" ] && [ "$host" -nt "$stage/.staged" ]; } || \
        "$cxx" "${CXXFLAGS[@]}" -D_GNU_SOURCE -I "$inc2024" -c "$root/crates/orbitersdk_shim/src/shim2024.cpp" -o "$host" || { echo "build_sdk2024_addon.sh: shim2024.cpp FAILED" >&2; return 1; }
    if ! "$cxx" -shared -Wl,--no-undefined "${objs[@]}" "$host" -lm -o "$out/$name.so"; then
        echo "build_sdk2024_addon.sh: $name --no-undefined link FAILED; remaining undefineds:" >&2
        "$cxx" -shared "${objs[@]}" "$host" -lm -o "$out/$name.so" 2>/dev/null
        nm -u "$out/$name.so" | grep -vE '@(GLIBC|CXXABI|GCC|GLIBCXX)' | head -40 >&2
        return 1
    fi
    echo "built $out/$name.so"
}

rc=0
build MFDTemplate "$root/crates/orbitersdk_shim/tests/fixtures/sdk2024/MFDTemplate/MFDTemplate.cpp" || rc=1
build T28Probe    "$root/crates/orbitersdk_shim/tests/fixtures/sdk2024/T28Probe.cpp" || rc=1
# TransX: real shipped 2024 MFD (vendored byte-identical, MIT; see the
# fixture README). Whole source set compiled + linked against shim2024.
build TransX "$txstage"/*.cpp || rc=1
exit $rc
