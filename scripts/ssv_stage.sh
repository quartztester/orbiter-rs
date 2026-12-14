#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 orbiter-rs contributors
# T74 (issue #24): stage SSV module sources into build/ssv_staged/ and apply
# patches/ssv-msvc-isms.patch there. The raw SSV checkout is NEVER written to
# (policy): staging is copy-then-patch, wipe-and-restage makes it idempotent.
#   SSV_ROOT (or SSV_SRC, .../SSVlib accepted) — default below, dev-box only.
# Exit 2 = capability absent (no SSV tree) — callers/tests skip cleanly.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

ssv="${SSV_ROOT:-${SSV_SRC:-/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel}}"
# ssvlib_compat_sweep.rs convention: SSV_SRC may point at .../SSVlib
[ "$(basename "$ssv")" = "SSVlib" ] && ssv="$(dirname "$ssv")"
[ -d "$ssv" ] || { echo "ssv_stage.sh: SSV tree not found at '$ssv' — skipping" >&2; exit 2; }

stage="$root/build/ssv_staged"
mkdir -p "$root/build"
lock="$root/build/.ssv_stage.lock"
exec 9>"$lock"
flock 9

# Fresh iff staged tree exists and was built from this exact SSV root + patch.
# Concurrent callers (cargo test threads) serialize on the flock and then all
# skip; the tree is only ever wiped here, so sweeps reading it stay consistent.
marker="$stage/.staged_from"
want="$ssv|$(tr -d '\r' < "$root/patches/ssv-msvc-isms.patch" | sha256sum | cut -d' ' -f1)"
if [ "$(cat "$marker" 2>/dev/null || true)" = "$want" ] && [ "${SSV_STAGE_FORCE:-0}" != 1 ]; then
    echo "ssv_stage.sh: staged tree fresh ($stage) — skipping restage"
    exit 0
fi
rm -rf "$stage"
mkdir -p "$stage"

# Source-bearing trees only. Module dirs the sweep compiles + SSVlib (patched
# Subsystem.h) + cJSON/inc (-I'd by the sweep); everything else is data
# (Sources is 281 MB of meshes/config) or non-C++ (Mission Editor = C#).
for d in SSVlib cJSON SRB OTS IUS_SRM1 IUS_SRM2 OBSS ET MLP Xenon_Lights \
         LC39 SLC6 VAB Centaur LCC CT OV; do
    [ -e "$ssv/$d" ] && cp -a "$ssv/$d" "$stage/"
done
# root-level .cpp/.h TUs (BaseSSVPad.cpp, T0UmbilicalReference.cpp, ...)
find "$ssv" -maxdepth 1 \( -name '*.cpp' -o -name '*.h' \) -print0 | \
    xargs -0 -r cp -t "$stage/"

# Line-ending determinism: upstream commits some targets CRLF, the patch was
# generated from them, and checkouts smudge differently per platform. LF the
# patch-target files AND the patch itself, then apply. Raw checkout untouched.
awk '/^--- |^\+\+\+ /{print $2}' "$root/patches/ssv-msvc-isms.patch" \
    | cut -d'/' -f2- | sort -u | while read -r f; do
    [ -n "$f" ] && [ -f "$stage/$f" ] && sed -i 's/\r$//' "$stage/$f"
done
tr -d '\r' < "$root/patches/ssv-msvc-isms.patch" > "$stage/.ssv-msvc-isms.lf.patch"
patch -p1 -d "$stage" --fuzz=0 -i "$stage/.ssv-msvc-isms.lf.patch"

# Probe: patched header must actually win. Decisive because every -I the
# staged sweep passes lives under $root (this check) — no raw-SSV path can be
# found by an include; plus the patched token is what the staged header holds.
grep -q 'Subsystem<TVessel>(_director, "\[Empty\]")' "$stage/SSVlib/include/Subsystem.h"
bad=0
while read -r incarg; do
    case "$incarg" in
        '$ssvlibinc'|'$ssv'/*|'$inc'|'$compat'|'$root'/*|'$mod') ;;
        *) bad=1;;
    esac
done < <(grep -o '\-I [^ ]*' "$root/scripts/ssv_module_sweep_staged.sh" | awk '{print $2}' | sed 's/"//g')
[ "$bad" = 0 ] || { echo "ssv_stage.sh: FATAL: staged sweep leaks a non-repo include path" >&2; exit 1; }
printf '%s' "$want" > "$marker"
echo "ssv_stage.sh: staged $(find "$stage" -name '*.cpp' | wc -l) cpp + $(find "$stage" -name '*.h' | wc -l) h under $stage (patched)"
