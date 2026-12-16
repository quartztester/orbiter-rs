#!/usr/bin/env bash
# Playability harness: run the SHIPPING exe interactively (real window +
# real X key events) and assert every core control changes what it should.
# Headless log/capture tests proved "renders + no errors"; this proves the
# game RESPONDS: pilot arrows rotate the vessel, T throttles, C switches to
# camera mode, Esc/O open panels, warp speeds time up.
#   usage: wine_playtest_input.sh <zip-or-dir> [workdir] [scenario-rel-path]
# Exit 0 only if every interaction moved pixels beyond the scene's own
# animation noise floor (measured per run, per region).
set -uo pipefail
src=${1:?usage: wine_playtest_input.sh <zip-or-dir> [workdir] [scenario]}
wd=${2:-/tmp/orbiter-playinput}
scn=${3:-Scenarios/dg_launch.scn}
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
rm -rf "$wd"; mkdir -p "$wd/shots"
if [[ -d "$src" ]]; then cp -r "$src/." "$wd/run/" 2>/dev/null || { mkdir -p "$wd/run"; cp -r "$src/." "$wd/run/"; }
else mkdir -p "$wd/run"; curl -sfL -o "$wd/rel.zip" "$src"; unzip -q "$wd/rel.zip" -d "$wd/run"; fi
[[ -f "$wd/run/orbiter-app.exe" && -f "$wd/run/$scn" ]] || { echo "FAIL: exe or $scn missing"; exit 1; }
[[ -f "$here/wineproxy/bcryptprimitives.dll" ]] && cp "$here/wineproxy/bcryptprimitives.dll" "$wd/run/"

export WINEPREFIX="$wd/prefix" WINEDEBUG=-all WGPU_BACKEND=vulkan
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export VK_DRIVER_FILES=$VK_ICD_FILENAMES
export WINEDLLOVERRIDES="vulkan-1=n,b"
WINE=${WINE:-$(command -v wine)}
export DISPLAY=:97
Xvfb $DISPLAY -screen 0 1280x720x24 >/dev/null 2>&1 & XPID=$!
openbox >/dev/null 2>&1 & OPID=$!
cleanup() { pkill -f "orbiter-app.exe" 2>/dev/null; kill $OPID $XPID 2>/dev/null; wineserver -k 2>/dev/null; }
trap cleanup EXIT
sleep 2
"$WINE" wineboot -u >/dev/null 2>&1
( cd "$wd/run" && "$WINE" orbiter-app.exe "$wd/run/$scn" >"$wd/stdout.log" 2>&1 ) &
APID=$!

# window must appear and accept input
WID=""
for _ in $(seq 1 40); do
  WID=$(xdotool search --class "orbiter" 2>/dev/null | head -1)
  [[ -n "$WID" ]] && break
  sleep 2
done
[[ -n "$WID" ]] || { echo "FAIL: no game window after 80s"; exit 1; }
xdotool windowactivate --sync "$WID" 2>/dev/null || xdotool windowfocus --sync "$WID"
sleep 15  # first frames + menus settle

shot() { scrot -o "$wd/shots/$1.png" >/dev/null 2>&1; }
# crop helper: region = WxH+X+Y
crop() { convert "$wd/shots/$1.png" -crop "$2" +repage "$wd/shots/$1.crop.png"; }
ae() { compare -metric AE "$wd/shots/$1.crop.png" "$wd/shots/$2.crop.png" null: 2>&1 || true; }
keyseq() { for k in "$@"; do xdotool key --window "$WID" --clearmodifiers "$k"; sleep 0.4; done; }

FAILS=0
report() { # name ae floor region-desc
  local name=$1 got=$2 floor=$3 desc=$4
  local need=$(( floor * 3 + 200 ))
  if (( got >= need )); then echo "PASS $name (AE=$got > $need) $desc"
  else echo "FAIL $name (AE=$got < $need) $desc"; FAILS=$((FAILS+1)); fi
}

# noise floor: two frames 3 s apart, no input
shot base0; sleep 3; shot base1
noise_full=$( cd "$wd/shots" && compare -metric AE base0.png base1.png null: 2>&1 || true )
noise_center=$( convert base0.png -crop 900x500+190+120 +repage c0.png && convert base1.png -crop 900x500+190+120 +repage c1.png && compare -metric AE c0.png c1.png null: 2>&1 || true )
noise_hud=$( convert base0.png -crop 420x220+0+500 +repage h0.png && convert base1.png -crop 420x220+0+500 +repage h1.png && compare -metric AE h0.png h1.png null: 2>&1 || true )
echo "noise floors: full=$noise_full center=$noise_center hud=$noise_hud"

# --- T: throttle up must move the HUD (throttle readout bottom-left) ---
keyseq t t t t t t t t t t
sleep 2; shot thr
convert base1.png -crop 420x220+0+500 +repage hudA.png; convert thr.png -crop 420x220+0+500 +repage hudB.png
a=$(compare -metric AE hudA.png hudB.png null: 2>&1 || true)
report throttle-hud "${a%% *}" "${noise_hud%% *}" "(10x T changed throttle HUD)"

# --- Pilot-mode Up: vessel attitude -> center view content changes ---
shot p0; keyseq Up Up Up Up Up Up Up Up Up; sleep 2; shot p1
a=$( cd "$wd/shots" && convert p0.png -crop 900x500+190+120 +repage pc0.png && convert p1.png -crop 900x500+190+120 +repage pc1.png && compare -metric AE pc0.png pc1.png null: 2>&1 || true )
report pilot-up "${a%% *}" "${noise_center%% *}" "(10x Up in PILOT moved view)"

# --- C: Look mode toggle, then arrows move CAMERA ---
keyseq c
shot l0; keyseq Left Left Left Left Left Left Left Left; sleep 2; shot l1
a=$( cd "$wd/shots" && convert l0.png -crop 900x500+190+120 +repage lc0.png && convert l1.png -crop 900x500+190+120 +repage lc1.png && compare -metric AE lc0.png lc1.png null: 2>&1 || true )
report look-left "${a%% *}" "${noise_center%% *}" "(8x Left in LOOK moved camera)"

# --- Esc: menu must open (huge full-frame change) ---
keyseq Escape; sleep 2; shot esc
a=$(cd "$wd/shots" && compare -metric AE l1.png esc.png null: 2>&1 || true)
report esc-menu "${a%% *}" "$noise_full" "(Esc opened menu)"
keyseq Escape; sleep 1

# --- O: time-modulation panel ---
shot o0; keyseq o; sleep 1.5; shot o1
a=$(cd "$wd/shots" && compare -metric AE o0.png o1.png null: 2>&1 || true)
report time-panel "${a%% *}" "$noise_full" "(O opened time panel)"

# --- ]: warp faster -> ground/scene advances faster than noise next frames ---
keyseq o  # close panel
keyseq bracketright bracketright
shot w0; sleep 4; shot w1
a=$( cd "$wd/shots" && convert w0.png -crop 900x500+190+120 +repage wc0.png && convert w1.png -crop 900x500+190+120 +repage wc1.png && compare -metric AE wc0.png wc1.png null: 2>&1 || true )
report warp-faster "${a%% *}" "${noise_center%% *}" "(warp>1x advances scene)"

# --- log must stay clean ---
applog=$(find "$WINEPREFIX" -path '*orbiter-rs/orbiter-app.log' | head -1)
if grep -iE 'panic|window/renderer init' "${applog:-/dev/null}" | grep -v monitor.rs:238 | grep -q .; then
  echo "FAIL log shows panic/init error"; FAILS=$((FAILS+1))
else echo "PASS applog clean"; fi

echo "PLAYTEST_INPUT $([ $FAILS -eq 0 ] && echo PASS || echo "FAIL ($FAILS issues)") shots: $wd/shots"
exit $((FAILS > 0))
