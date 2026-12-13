#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 orbiter-rs contributors
# T63 (issue #24 milestone 2): compile the whole SSV SSVlib sources into
# SSVlib.so against the vendored Orbitersdk shim — proof the compat headers
# carry a real subsystem library. Dev-scripted like build_addon.sh: CI must
# NOT require a C++ compiler nor the (read-only, external) SSV checkout.
#
# Usage: scripts/build_ssvlib.sh [extra c++ flags...]
#   SSV_SRC=/path/to/SSV/Orbitersdk/Space\ Shuttle\ Vessel/SSVlib  (default below)
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cxx="${CXX:-c++}"
ssvlib="${SSV_SRC:-/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel/SSVlib}"

if ! command -v "$cxx" >/dev/null 2>&1; then
    echo "build_ssvlib.sh: no C++ compiler ('$cxx' not found) — skipping" >&2
    exit 2
fi
if [ ! -d "$ssvlib/src" ]; then
    echo "build_ssvlib.sh: SSV SSVlib tree not found at '$ssvlib' (set SSV_SRC) — skipping" >&2
    exit 2
fi

# Addon/lib/, NOT Addon/: the startup scan loads only top-level Addon/*.so,
# SSVlib is a support library, not a loadable module (avoid warn-skip noise).
out="$root/Addon/lib/SSVlib.so"
mkdir -p "$(dirname "$out")"
objdir="$(mktemp -d)"
trap 'rm -rf "$objdir"' EXIT

CXXFLAGS=(
    -std=c++14 -O1 -fPIC -shared
    -w
    # -fpermissive: MSVC-isms that g++ rejects in strict mode but that do not
    # change behaviour here — (a) implicit narrowing in old initializer lists,
    # (b) dependent name lookups MSVC defers (two-phase lookup lenience),
    # (c) legacy string-literal-to-char* conversions in SSV utility code.
    -fpermissive
    # MSVC's CRT leaks sscanf_s/max/min/... into every TU; force-include the
    # compat header so SSV TUs that include no Orbiter header see them too
    # (see header docs).
    -DORBITERSDK_MSVC_MINMAX
    -include "$root/crates/orbitersdk_shim/include/orbitersdk_compat.h"
    -I "$ssvlib/include"
    -I "$root/crates/orbitersdk_shim/include"
)

# glob array: handles the space in "Space Shuttle Vessel" (ls|word-split does not)
sources=("$ssvlib"/src/*.cpp)
echo "build_ssvlib.sh: ${#sources[@]} SSVlib sources -> $out"

"$cxx" "${CXXFLAGS[@]}" "${sources[@]}" \
    "$root/crates/orbitersdk_shim/src/shim.cpp" \
    -o "$out" "$@"

echo "built $out"
