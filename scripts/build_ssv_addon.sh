#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 orbiter-rs contributors
# T75 (issue #24): build the STAGED SSV OV module into a real shim addon,
# Addon/ext/SSV_Atlantis.so, so the classic in-game path works for it:
# startup /Addon scan -> class "Atlantis" -> Modules enable -> spawn.
#
# Recipe = build_t74_linkproofs.sh (same flags, same staged tree, same
# shim.cpp link base) plus what a dlopen-able addon needs on top:
#   * classic_glue.cpp with -DOSDK_GLUE_CLASS='"Atlantis"' — staged
#     OV/Atlantis.cpp already exports the classic ovcInit/ovcExit shape
#     (DLLCLBK VESSEL* ovcInit), so the HR1/Luna3 glue applies unchanged.
#   * every symbol must resolve at link (-Wl,--no-undefined): a .so with
#     undefined symbols cannot dlopen under the host's RTLD_NOW. The T74
#     single-TU proofs leave ~300 undefineds (PayloadBay, mission mgmt,
#     discsignals...), so all OV + SSVlib + root + cJSON TUs go into a
#     static archive and the linker pulls the transitive closure of
#     Atlantis.o. Objects are cached under build/ssv_addon/obj (rebuild
#     only when the staged source is newer).
#
# Capability gates (skip = exit 2, mirrors ssv_stage.sh): unix only, C++
# compiler present (CXX, default g++), staged SSV tree reachable.
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cxx="${CXX:-g++}"
inc="$root/crates/orbitersdk_shim/include"
ssv="$root/build/ssv_staged"
objdir="$root/build/ssv_addon/obj"
# MINGW detection must precede the out path (dll vs so)
MINGW_PRE=0
[ "${MSYSTEM:-}" = MINGW64 ] && MINGW_PRE=1
if [ "$MINGW_PRE" = 1 ]; then out="$root/Addon/ext/SSV_Atlantis.dll"; else out="$root/Addon/ext/SSV_Atlantis.so"; fi

if [ "$(uname)" != Linux ] && [ "${MSYSTEM:-}" != MINGW64 ]; then
    echo "build_ssv_addon.sh: linux/mingw addon build only — skipping" >&2; exit 2
fi
MINGW=0
[ "${MSYSTEM:-}" = MINGW64 ] && MINGW=1
command -v "$cxx" >/dev/null 2>&1 || { echo "build_ssv_addon.sh: no C++ compiler ('$cxx') — skipping" >&2; exit 2; }
bash "$root/scripts/ssv_stage.sh" || exit $?   # exit 2 = no SSV tree
[ -e "$root/build/meshres/OV" ] || bash "$root/scripts/ssv_gen_meshres.sh" >/dev/null
[ -d "$ssv" ] || { echo "build_ssv_addon.sh: no staged tree" >&2; exit 2; }

# T78: -DNDEBUG matches upstream's shipping configuration — every SSV
# vcxproj Release config defines NDEBUG (e.g. OBSS/SSV_OBSS_2017.vcxproj:102),
# so their runtime assert()s (e.g. StandardSwitch::DefineVCAnimations) are
# stripped in every SSV build that ever shipped. Without it we run a
# debug-only program no user has.
CXXFLAGS=(-std=c++14 -O1 -fPIC -w -fpermissive -DNDEBUG -DORBITERSDK_MSVC_MINMAX
          -include "$inc/orbitersdk_compat.h"
          -I "$ssv/SSVlib/include" -I "$ssv/cJSON/inc" -I "$inc"
          -I "$root/build/compat-inc" -I "$root/build/geninc")

mkdir -p "$objdir" "$(dirname "$out")"
compile() { # <src rel-to-ssv> — cached: rebuild iff src newer than obj
    # T78: shim compat headers are a compile dep too (nextline char*&
    # signature change must not silently keep stale cached objects).
    local f="$1" o="$objdir/$(echo "$f" | tr '/' '_').o" mod mod1
    [ -e "$o" ] && [ "$o" -nt "$ssv/$f" ] \
        && [ "$o" -nt "$root/crates/orbitersdk_shim/include/Orbitersdk.h" ] \
        && [ "$o" -nt "$root/crates/orbitersdk_shim/include/windows.h" ] \
        && [ "$o" -nt "$inc/orbitersdk_compat.h" ] \
        && { echo "$o"; return 0; }
    mod=$(dirname "$f"); mod1=${mod%%/*}
    "$cxx" "${CXXFLAGS[@]}" -I "$root/build/meshres/$mod" -I "$root/build/meshres/$mod1" -I "$ssv/$mod" \
        -c "$ssv/$f" -o "$o" || { echo "build_ssv_addon.sh: compile FAILED $f" >&2; return 1; }
    echo "$o"
}

# Candidate TU set = everything the T74 staged sweep compiles error-free in
# OV/ + SSVlib sources + the two root TUs + cJSON (the closure the sweep
# proves zero-error; the linker takes only what Atlantis actually needs).
mapfile -t tu < <(cd "$ssv" && { find OV -name '*.cpp'; find SSVlib -name '*.cpp'; \
    find . -maxdepth 1 -name '*.cpp'; ls cJSON/src/cJSON.c 2>/dev/null; } | grep -v '^\./cJSON' | sort)
[ "${#tu[@]}" -gt 0 ] || { echo "build_ssv_addon.sh: no staged TUs" >&2; exit 2; }
objs=(); atlantis_obj=""
for f in "${tu[@]}"; do
    f="${f#./}"
    o=$(compile "$f") || exit 1
    objs+=("$o")
    [ "$f" = "OV/Atlantis.cpp" ] && atlantis_obj="$o"
done
[ -n "$atlantis_obj" ] || { echo "build_ssv_addon.sh: OV/Atlantis.cpp absent from staged tree" >&2; exit 1; }

"$cxx" -std=c++14 -O1 -fPIC -w -DORBITERSDK_MSVC_MINMAX -I "$inc" \
    -DSSV_MESH_ROOT_DEFAULT="\"$root/SSV/Meshes\"" \
    -c "$root/crates/orbitersdk_shim/src/shim.cpp" -o "$objdir/_shim.o"
"$cxx" "${CXXFLAGS[@]}"    -DOSDK_GLUE_CLASS='"Atlantis"' -DOSDK_GLUE_ALIAS='"SSV_OV"' \
    -c "$root/crates/orbitersdk_shim/src/classic_glue.cpp" -o "$objdir/_glue.o" || exit 1
# Link-time warn-stubs for the 24 declared-but-undefined host fns the SSV
# OV closure calls (sketchpad/MFD/mesh/XRSound) — see the file header.
"$cxx" "${CXXFLAGS[@]}" -c "$root/scripts/ssv_addon_stubs.cpp" -o "$objdir/_stubs.o" || exit 1

# Archive WITHOUT Atlantis.o (passed explicitly): archive members are
# pulled only for still-undefined symbols, so no duplicate-definition
# race with the explicit objects.
archive="$objdir/libssvstaged.a"
rest=(); for o in "${objs[@]}"; do [ "$o" != "$atlantis_obj" ] && rest+=("$o"); done
rm -f "$archive"; ar rcs "$archive" "${rest[@]}" || exit 1

# mingw: ship without libgcc/libstdc++ DLL deps (release bundle must be
# self-contained); the exe is MSVC and only crosses a pure C ABI boundary.
ldextra=()
[ "$MINGW" = 1 ] && ldextra=(-static-libgcc -static-libstdc++)

if ! "$cxx" -shared -Wl,--no-undefined "${ldextra[@]}" "$objdir/_shim.o" "$objdir/_stubs.o" "$atlantis_obj" "$objdir/_glue.o" \
        "$archive" -lm -o "$out"; then
    echo "build_ssv_addon.sh: --no-undefined link FAILED; remaining undefineds:" >&2
    "$cxx" -shared "$objdir/_shim.o" "$objdir/_stubs.o" "$atlantis_obj" "$objdir/_glue.o" "$archive" -lm -o "$out" 2>/dev/null
    nm -u "$out" | grep -vE '@(GLIBC|CXXABI|GCC|GLIBCXX)' | head -30 >&2
    exit 1
fi
echo "built $out ($(du -h "$out" | cut -f1), $(nm -D --defined-only "$out" | grep -c orbitersdk_addon) addon ABI exports, closure from ${#tu[@]} staged TUs)"
