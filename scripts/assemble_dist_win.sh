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
cp -r "$ssvup/Config"    "$dist/Config"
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

# run-orbiter.bat with CRLF endings (cmd is fussy).
printf '@echo off\r\n' > "$dist/run-orbiter.bat"
printf 'cd /d "%%~dp0"\r\n' >> "$dist/run-orbiter.bat"
printf 'set ORBITER_MESH_ROOT=%%~dp0SSV\\Meshes\r\n' >> "$dist/run-orbiter.bat"
printf 'set ORBITER_ASSETS=%%~dp0assets\r\n' >> "$dist/run-orbiter.bat"
printf 'set ORBITER_ADDON_DIR=%%~dp0Addon\r\n' >> "$dist/run-orbiter.bat"
printf 'orbiter-app.exe "Scenarios\\Space Shuttle Vessel\\Theoretical missions\\STS-61G\\Atlantis in orbit.scn" %%*\r\n' >> "$dist/run-orbiter.bat"

cp "$root/scripts/dist/README-WINDOWS.md" "$dist/README.md"
echo "assembled $dist ($(du -sh "$dist" | cut -f1))"
