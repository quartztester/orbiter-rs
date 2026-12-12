#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 orbiter-rs contributors
# T62 (issue #24): build the C++ test addon against the vendored Orbitersdk
# shim headers. Dev-scripted on purpose: CI must NOT require a C++ compiler,
# host tests skip when the .so or c++ is absent (capability gate).
#
# Usage: scripts/build_addon.sh [extra c++ flags...]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cxx="${CXX:-c++}"

if ! command -v "$cxx" >/dev/null 2>&1; then
    echo "build_addon.sh: no C++ compiler ('$cxx' not found) — skipping addon build" >&2
    exit 2
fi

"$cxx" -std=c++17 -O1 -fPIC -shared \
    -Wall -Wextra -Wno-unused-parameter \
    -I "$root/crates/orbitersdk_shim/include" \
    "$root/Addon/src/testaddon_vessel.cpp" \
    "$root/crates/orbitersdk_shim/src/shim.cpp" \
    -o "$root/Addon/testaddon_vessel.so" \
    "$@"

echo "built $root/Addon/testaddon_vessel.so"
