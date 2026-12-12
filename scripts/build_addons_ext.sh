#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 orbiter-rs contributors
# T65 (issue #24 milestone 3): build REAL third-party addons (unmodified
# sources) against the vendored shim. Addon trees are READ-ONLY: every
# compat fix (case-insensitive include aliases, author-relative SDK paths)
# is applied to a throwaway copy under $WORK, never to the source tree.
#
# Usage:
#   scripts/build_addons_ext.sh [addon...]        # build (default: all)
#   scripts/build_addons_ext.sh --sweep [addon...]  # -fsyntax-only, count errors
# Addons: hr1 luna3 pylon xr1. Capability-gated: a missing addon tree or
# compiler SKIPs (exit 0 with SKIP lines); CI without addon sources is green.
#
# Exit: 0 = every attempted addon reached its target state; built .so land
# in Addon/ext/<name>.so (classic-ABI addons get the classic_glue bridge).
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cxx="${CXX:-c++}"
src="${ADDON_SRC:-/root/workspace/addon_candidates}"
inc="$root/crates/orbitersdk_shim/include"
compat="$inc/orbitersdk_compat.h"
outdir="$root/Addon/ext"
sweep_only=0
if [ "${1:-}" = "--sweep" ]; then sweep_only=1; shift; fi
want="${*:-hr1 luna3 pylon xr1}"

if ! command -v "$cxx" >/dev/null 2>&1; then
    echo "build_addons_ext.sh: no C++ compiler ('$cxx') — SKIP all" >&2; exit 0
fi
work="$(mktemp -d "${TMPDIR:-/tmp}/orbiter-ext-$$.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir -p "$outdir"

# lowercase SDK-alias dir: 200x-era addons include "orbitersdk.h" (all
# lowercase). One shared dir for the whole script (our header guards make
# double inclusion harmless).
alias_inc="$work/alias-inc"
mkdir -p "$alias_inc"
ln -s "$inc/Orbitersdk.h" "$alias_inc/orbitersdk.h"

cxxflags=(-std=c++14 -w -fpermissive "-I$inc" "-I$alias_inc" -include "$compat") # -fpermissive: classic 32-bit pointer->int casts (Pylon (INT)handle idiom)

# sweep_tu <file> <extra -I dirs...> -> prints nothing, bumps counters
declare -i SW_ERRS=0 SW_UNDEC=0
sweep_tu() {
    local f="$1"; shift
    local adds=() a; for a in "$@"; do adds+=("-I$a"); done
    local txt
    txt="$("$cxx" -fsyntax-only "${cxxflags[@]}" "${adds[@]}" "$f" 2>&1)"
    local n u
    n="$(printf '%s' "$txt" | grep -c 'error:' || true)"
    u="$(printf '%s' "$txt" | grep -cE 'was not declared|has not been declared' || true)"
    SW_ERRS+=n; SW_UNDEC+=u
    LAST_ERR_TXT="$txt"
    return $((n > 0 ? 1 : 0))
}
report() { # name
    printf '%-6s errors=%d undeclared=%d\n' "$1" "$SW_ERRS" "$SW_UNDEC"
}

build_one() { # name out_so class <src-dir> <files/args...>
    local name="$1" so="$2" cls="$3" dir="$4"; shift 4
    local rc=0 f
    for f in "$@"; do sweep_tu "$f" "-I$dir" "-I$work/$name" || rc=1; done
    report "$name(sweep)"
    [ $sweep_only -eq 1 ] && return 0
    [ $rc -ne 0 ] && { echo "$name: sweep errors>0 — not linked"; return 1; }
    "$cxx" -shared -fPIC -O1 "${cxxflags[@]}" -DOSDK_GLUE_CLASS="\"$cls\"" \
        "-I$dir" "-I$work/$name" "$@" \
        "$root/crates/orbitersdk_shim/src/shim.cpp" \
        "$root/crates/orbitersdk_shim/src/classic_glue.cpp" \
        -o "$outdir/$so" && echo "built $outdir/$so" || return 1
}

overall=0
for a in $want; do
case "$a" in
hr1)
    d="$src/HR1_orbiter_addon"
    [ -d "$d" ] || { echo "SKIP hr1 ($d absent)"; continue; }
    cp -r "$d" "$work/hr1" && rm -rf "$work/hr1/.git"
    build_one hr1 HR1.so HR1 "$work/hr1/Linux" "$work/hr1/Linux/HR1.cpp" || overall=1
    ;;
luna3)
    d="$src/Luna3_orbiter_addon"
    [ -d "$d" ] || { echo "SKIP luna3 ($d absent)"; continue; }
    # The author's Luna3.h reaches the SDK at
    # <6-up>/orbiter_test/Orbiter/Orbitersdk/include/Orbitersdk.h; rebuild
    # that path shape in $work pointing at our shim headers (no source edit).
    ldir="$work/a/b/c/d/Luna3"
    mkdir -p "$ldir"
    cp -r "$d" "$ldir/Luna3_orbiter_addon" && rm -rf "$ldir/Luna3_orbiter_addon/.git"
    ot="$work/a/orbiter_test/Orbiter/Orbitersdk/include"
    mkdir -p "$ot"
    for h in "$inc"/*.h; do ln -sf "$h" "$ot/"; done
    lp="$ldir/Luna3_orbiter_addon/Linux"
    build_one luna3 Luna3.so Luna3 "$lp" "$lp/Luna3.cpp" || overall=1
    ;;
pylon)
    d="$src/Pylon"
    [ -d "$d" ] || { echo "SKIP pylon ($d absent)"; continue; }
    cp -r "$d" "$work/pylon" && rm -rf "$work/pylon/.git"
    # Windows trees are case-insensitive; the code disagrees with itself.
    ln -sf cpylon.h "$work/pylon/pylon/CPylon.h"
    ln -sf PYLONSEQUENCE.H "$work/pylon/pylon/PylonSequence.h"
    ln -sf cpylonrt.h "$work/pylon/pylonrt/CPylonRT.h"
    ln -sf ../pylon/cpylon.h "$work/pylon/pylonrt/..\\Pylon\\CPylon.h"
    # gcc resolves quoted includes lexically: CPylonRT.h reached through the
    # pylon/ backslash-alias looks for `..\Pylon\CPylon.h` IN pylon/ too.
    ln -sf cpylon.h "$work/pylon/pylon/..\\Pylon\\CPylon.h"
    # same lexical-directory rule one level deeper: cpylon.h pulled in via
    # the pylonrt/ alias looks for its own "PylonSequence.h" in pylonrt/.
    ln -sf ../pylon/PYLONSEQUENCE.H "$work/pylon/pylonrt/PylonSequence.h"
    # backslash path literal from cpylon.cpp (works on Windows only):
    ln -sf ../pylonrt/cpylonrt.h "$work/pylon/pylon/..\\PYLONRT\\CPylonRT.h"
    p="$work/pylon"
    files=("$p/pylon/PYLONSEQUENCE.CPP" "$p/pylon/cpylon.cpp" "$p/pylonrt/cpylonrt.cpp")
    rc=0
    SW_ERRS=0; SW_UNDEC=0
    for f in "${files[@]}"; do sweep_tu "$f" "-I$p/pylon" "-I$p/pylonrt" || rc=1; done
    report pylon
    if [ $sweep_only -eq 1 ]; then printf "%s\n" "${LAST_ERR_TXT:-}" | grep "error:" | sed "s/.*error: //;s/；.*//" | sort | uniq -c | sort -rn | head -14; fi
    if [ $sweep_only -eq 1 ]; then continue; fi
    if [ $rc -ne 0 ]; then echo "pylon: sweep errors>0 — not linked"; overall=1; continue; fi
    "$cxx" -shared -fPIC -O1 "${cxxflags[@]}" -DOSDK_GLUE_CLASS='"Pylon"' \
        "-I$p/pylon" "-I$p/pylonrt" "${files[@]}" \
        "$root/crates/orbitersdk_shim/src/shim.cpp" \
        "$root/crates/orbitersdk_shim/src/classic_glue.cpp" \
        -o "$outdir/Pylon.so" && echo "built $outdir/Pylon.so" || overall=1
    ;;
xr1)
    d="$src/XRVessels-2.x"
    [ -d "$d" ] || { echo "SKIP xr1 ($d absent)"; continue; }
    cp -r "$d" "$work/xr1" && rm -rf "$work/xr1/.git"
    x="$work/xr1/XRVessels/DeltaGliderXR1"
    ln -sf deltagliderxr1.h "$x/XR1Lib/DeltaGliderXR1.h"
    # 2024-era API: honest syntax-only sweep, no link attempt (modern-handle
    # wall, T63 measurement OV=2101; see T65 coverage matrix).
    SW_ERRS=0; SW_UNDEC=0
    for f in "$x/DeltaGliderXR1/DeltaGliderXR1.cpp" "$x/DeltaGliderXR1/XR1Globals.cpp"; do
        sweep_tu "$f" "-I$x/DeltaGliderXR1" "-I$x/XR1Lib" "-I$work/xr1/XRVessels/framework/framework" || true
    done
    report xr1
    printf '%s\n' "${LAST_ERR_TXT:-}" | grep 'error:' | sed 's/.*error: //' \
        | sed 's/[0-9]//g' | sort | uniq -c | sort -rn | head -12
    ;;
*) echo "unknown addon '$a'" >&2; overall=1 ;;
esac
done
exit $overall
