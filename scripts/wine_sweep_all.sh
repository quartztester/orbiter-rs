#!/usr/bin/env bash
# Full-mission sweep against the SHIPPING Windows exe under Wine.
# Usage: wine_sweep_all.sh <run_dir> <wine_bin> <wineprefix>
set -u
run="$1"; wine="$2"; export WINEPREFIX="$3"
export WINEDEBUG=-all WGPU_BACKEND=vulkan
applog="$WINEPREFIX/drive_c/users/$(id -un)/AppData/Roaming/orbiter-rs/orbiter-app.log"
bad=0; total=0; : > /tmp/wine_sweep_bad.txt
loads_before=$(grep -c 'scenario loaded' "$applog" 2>/dev/null || echo 0)
cd "$run"
while IFS= read -r -d '' s; do
  total=$((total+1))
  before=$(stat -c %s "$applog" 2>/dev/null || echo 0)
  timeout 150 "$wine" orbiter-app.exe "$s" --frames 5 --capture /tmp/ws.png >/dev/null 2>&1
  line=$(tail -c +$((before+1)) "$applog" 2>/dev/null \
    | grep -iE 'panic|unresolved CLASSNAME|unresolved texture|window/renderer init' \
    | grep -v monitor.rs:238 | head -2)
  if [ -n "$line" ]; then
    bad=$((bad+1))
    { echo "== $s"; echo "$line"; } >> /tmp/wine_sweep_bad.txt
  fi
done < <(find "$run/Scenarios" -name '*.scn' -print0)
# anti-silent-zero: a missing wine binary or dead prefix exits 0 with an
# untouched log. Require the AppLog to have advanced ~one load per scenario.
loads_after=$(grep -c 'scenario loaded' "$applog" 2>/dev/null || echo 0)
grew=$((loads_after - loads_before))
echo "WINE_SWEEP_DONE total=$total bad=$bad loads=$grew"
if (( grew * 2 < total )); then
  echo "FAIL: only $grew/$total runs logged a scenario load — sweep invalid, not clean"
  exit 1
fi
head -40 /tmp/wine_sweep_bad.txt
