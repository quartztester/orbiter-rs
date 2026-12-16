#!/usr/bin/env bash
# Play the SHIPPING Windows artifact on Linux: unzip -> wine + winevulkan
# (llvmpipe) -> headless scenario runs -> collect orbiter-app.log + PNGs.
#   usage: wine_smoketest.sh <zip-path-or-url> [workdir]
# Exit 0 only if every scenario runs clean AND its capture exists.
set -uo pipefail
zip=${1:?usage: wine_smoketest.sh <zip-path-or-url> [workdir]}
wd=${2:-"${TMPDIR:-/tmp}/orbiter-wine-smoke"}
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

[[ "$zip" == http* ]] && { mkdir -p "$wd"; curl -sfL -o "$wd/rel.zip" "$zip"; zip="$wd/rel.zip"; }
rm -rf "$wd/run" "$wd/out"; mkdir -p "$wd/run" "$wd/out"
unzip -q "$zip" -d "$wd/run"
exe="$wd/run/orbiter-app.exe"
[[ -f "$exe" ]] || { echo "FAIL: orbiter-app.exe not at zip root"; exit 1; }
# Wine<=8 has no bcryptprimitives.dll (single ProcessPrng import). Proxy is
# injected ONLY into this scratch copy — never ships (app-dir DLL search
# order would shadow the real system DLL on genuine Windows).
[[ -f "$(dirname "${BASH_SOURCE[0]}")/wineproxy/bcryptprimitives.dll" ]] \
  && cp "$(dirname "${BASH_SOURCE[0]}")/wineproxy/bcryptprimitives.dll" "$wd/run/"
export WGPU_BACKEND=vulkan   # Wine has no usable DX12; lavapipe Vulkan works

export WINEPREFIX="$wd/prefix"
export WINEDEBUG=-all
# WineHQ staging (>=9.0) ships bcryptprimitives.dll that MSVC exes import;
# distro wine-8 does not.
WINE=${WINE:-$(command -v wine)}
[[ -x /opt/wine-staging/bin/wine ]] && WINE=/opt/wine-staging/bin/wine
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export VK_DRIVER_FILES=$VK_ICD_FILENAMES
export WINEDLLOVERRIDES="vulkan-1=n,b"
"$WINE" wineboot -u >/dev/null 2>&1

# Windows-side paths (wine drive_c), so the exe writes where we can grab them.
win() { printf 'Z:\\%s\n' "${1//\//\\}"; }

# scenario list: explicit paths (names collide across packs; find-based
# selection picked duplicates and dropped dg_launch)
scen=()
if [[ "${SWEEP_ALL:-0}" == 1 ]]; then
  # every shipped mission against the release exe (SWEEP_ALL=1 FRAMES=2)
  while IFS= read -r -d '' f; do scen+=("$f"); done \
    < <(find "$wd/run/Scenarios" -name '*.scn' -print0 | sort -z)
else
for p in "Scenarios/dg_launch.scn" \
         "Scenarios/Space Shuttle Vessel/Theoretical missions/STS-61G/Atlantis in orbit.scn" \
         "Scenarios/2024/2024 Edition/Space Shuttle ascent autopilot.scn" \
         "Scenarios/2024/2024 Edition/Space Shuttle to ISS.scn" \
         "Scenarios/2024/Delta-glider/Atmospheric autopilot.scn" \
         "Scenarios/2024/Shuttle-A/Shuttle-A Launch.scn"; do
  [[ -f "$wd/run/$p" ]] && scen+=("$wd/run/$p")
done
fi
[[ ${#scen[@]} -gt 0 ]] || { echo "FAIL: no scenarios found in zip"; exit 1; }

rc=0
# Warmup: a freshly wineboot'd prefix fails its first CreateWindowExW with
# ACCESS_DENIED until wineserver settles; retry until the probe capture lands.
for try in 1 2 3 4; do
  xvfb-run -a -s "-screen 0 800x600x24" timeout 120 "$WINE" "$exe" \
    "${scen[0]}" --frames 2 --capture "$(win "$wd/run/warm.png")" \
    >/dev/null 2>&1
  [[ -s "$wd/run/warm.png" ]] && break
  wineserver -w 2>/dev/null; sleep 5
done
# The app log is append-only across runs; slice only the bytes each run adds
# so one scenario's errors can't cascade-fail the others.
applog_of() { find "$WINEPREFIX" -path '*orbiter-rs/orbiter-app.log' | head -1; }
for s in "${scen[@]}"; do
  # path-hash suffix: scenario basenames collide across packs (STS-1 etc.),
  # second writer clobbered the first's log/shots — 19 vanished on sweep3.
  name="$(basename "$s" .scn | tr ' ' '_')-$(printf %s "$s" | cksum | cut -d' ' -f1)"
  log="$wd/out/$name.log"
  shot="$wd/run/shots_$name.png"
  frames=${FRAMES:-120}
  for attempt in 1 2; do
    applog="$(applog_of || true)"
    before=0
    [[ -n "$applog" && -f "$applog" ]] && before=$(stat -c%s "$applog")
    xvfb-run -a -s "-screen 0 1280x720x24" \
      timeout ${TIMEOUT:-300} "$WINE" "$exe" "$s" --frames "$frames" \
        --capture "$(win "$shot")" >"$wd/out/$name.stdout" 2>&1
    code=$?
    applog=$(applog_of)
    [[ -n "$applog" ]] && tail -c +$((before + 1)) "$applog" > "$log"
    fails=0
    # known-recovered: winit monitor.rs dmFields assert under Wine — app.rs
    # catches it (settings combo degrades); frames render, so not a failure.
    # unresolved TEXTURES are a hard fail too: every mesh we ship must have
    # its texture tree vendored (user-reported ISS/Mir/Carina/ShuttlePB gap).
    grep -iE 'panic|unresolved CLASSNAME|unresolved texture' "$log" 2>/dev/null \
      | grep -v 'monitor.rs:238' | grep -q . && fails=1
    grep -qi 'window/renderer init' "$log" 2>/dev/null && fails=1
    # anti-silent-zero per run: dead exe/prefix exits 0 with untouched log
    grep -q 'scenario loaded' "$log" 2>/dev/null || fails=1
    (( code != 0 )) && fails=1
    # deep-space scenarios legitimately spawn to near-black frames
    # (camera pointed at void) — 10 KB of PNG still proves a real render.
    [[ -f "$shot" && $(stat -c%s "$shot") -gt 10000 ]] || fails=1
    (( fails == 0 )) && break
    [[ $attempt -eq 1 ]] && { wineserver -w 2>/dev/null; sleep 5; }
  done
  if (( fails )); then
    echo "FAIL $name (exit $code)"
    grep -iE 'panic|unresolved|error|WARN' "$log" 2>/dev/null | head -6
    tail -3 "$wd/out/$name.stdout" | sed 's/^/  /'
    rc=1
  else
    echo "PASS $name ($(stat -c%s "$shot") byte capture)"
  fi
done
echo "workdir: $wd (logs+PNGs in $wd/out)"
exit $rc
