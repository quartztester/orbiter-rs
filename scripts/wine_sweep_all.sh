#!/usr/bin/env bash
# Full-mission sweep against the SHIPPING Windows exe under Wine.
# Usage: wine_sweep_all.sh <run_dir> <wine_bin> <wineprefix>
set -u
run="$1"; wine="$2"; export WINEPREFIX="$3"
export WINEDEBUG=-all WGPU_BACKEND=vulkan
applog="$WINEPREFIX/drive_c/users/$(id -un)/AppData/Roaming/orbiter-rs/orbiter-app.log"
bad=0; total=0; : > /tmp/wine_sweep_bad.txt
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
echo "WINE_SWEEP_DONE total=$total bad=$bad"
head -40 /tmp/wine_sweep_bad.txt
