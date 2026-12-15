#!/usr/bin/env bash
# Assemble the Windows+SSV playable bundle from a built tree + SSV checkout.
#   usage: assemble_dist_win.sh <ssv_checkout_root>
# Run from the repo root on msys2 after cargo build --release + build_ssv_addon.sh.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ssvup=${1:?usage: assemble_dist_win.sh <ssv_checkout_root>}
ssv="$ssvup/Orbitersdk/Space Shuttle Vessel"
dist="$root/dist"

rm -rf "$dist"
mkdir -p "$dist/Addon/ext" "$dist/licenses"

cp "$root/target/release/orbiter-app.exe" "$dist/orbiter-app.exe"
cp "$root/Addon/ext/SSV_Atlantis.dll" "$dist/Addon/ext/SSV_Atlantis.dll"

# Engine base assets (planet textures the renderer loads via ORBITER_ASSETS).
cp -r "$root/assets" "$dist/assets"

# SSV runtime data, keeping the upstream sibling layout (Meshes next to
# Textures). Upstream ships these at the checkout root, not under Orbitersdk/.
mkdir -p "$dist/SSV"
cp -r "$ssvup/Meshes"    "$dist/SSV/Meshes"
cp -r "$ssvup/Textures"  "$dist/SSV/Textures"
# Engine base meshes + DG textures share the mesh root (single-root design):
# deltaglider.msh and DG/*.dds resolve relative to ORBITER_MESH_ROOT.
cp "$root/tests/fixtures/deltaglider.msh" "$dist/SSV/Meshes/" 2>/dev/null || true
cp -r "$root/tests/fixtures/DG" "$dist/SSV/Meshes/DG" 2>/dev/null || true
cp -r "$ssvup/Config"    "$dist/Config"
# engine base class defs (ISS/Mir/Carina/...) ship with our fixtures
cp "$root"/tests/fixtures/*.cfg "$dist/Config/" 2>/dev/null || true
# full fixtures dir next to the exe: the scan roots it exe-relative
# (app::fixtures_root), so release builds see ProjectAlpha_ISS/
# Carina cfgs + vendored ShuttleA/Atlantis textures + ksc/ISS/Mir meshes.
cp -r "$root/tests/fixtures" "$dist/fixtures"
cp -r "$ssvup/Sound"     "$dist/Sound" 2>/dev/null || true
cp -r "$ssvup/Scenarios" "$dist/Scenarios"
# engine's own scenarios ride alongside (merged namespace)
cp -r "$root/scenarios/." "$dist/Scenarios/" 2>/dev/null || true
cp -r "$ssvup/Missions" "$dist/Missions"

# Licenses: SSV is GPL-2; our side AGPL-3. Source-complete = upstream pin +
# our patches (patches/ssv-*.patch), both referenced in THIRD_PARTY.md.
cp "$ssvup/SSV-LICENSE.txt" "$dist/licenses/SSV-LICENSE.txt"
cp "$root/LICENSE" "$dist/licenses/orbiter-rs-AGPL-3.0.txt" 2>/dev/null || true
cp "$root/THIRD_PARTY.md" "$dist/THIRD_PARTY.md"

# No run-orbiter.bat (issue #35): the exe resolves assets next to itself
# and self-elevates at runtime (main.rs elevate, UAC runas re-exec) — one UX
# path only. (An embedded requireAdministrator manifest was tried first: the
# /MANIFEST:EMBED linker route is silently ignored by rust-lld.)

cp "$root/scripts/dist/README-WINDOWS.md" "$dist/README.md"
echo "assembled $dist ($(du -sh "$dist" | cut -f1))"
