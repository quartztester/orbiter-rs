#!/usr/bin/env bash
# T72 helper: dump full stderr for every SSV module TU (same flags as ssv_module_sweep.sh)
set -uo pipefail
root=/root/workspace/orbiter-rs
ssv="/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel"
inc="$root/crates/orbitersdk_shim/include"
compat="$inc/orbitersdk_compat.h"
ssvlibinc="$ssv/SSVlib/include"
OUT=${1:-/tmp/ssv_errs}
rm -rf "$OUT"; mkdir -p "$OUT"
one() {
  local f="$1"
  local mod; mod=$(dirname "$f"); local mod1=${mod%%/*}
  local o; o=$(echo "$f" | tr '/ ' '__')
  (cd "$ssv" && g++ -fsyntax-only -std=c++14 -w -fpermissive \
    -DORBITERSDK_MSVC_MINMAX -include "$compat" -I "$ssvlibinc" -I "$ssv/cJSON/inc" -I "$inc" -I "$root/build/compat-inc" -I "$root/build/geninc" -I "$root/build/meshres/$mod" -I "$root/build/meshres/$mod1" -I "$mod" \
    "$f") > "$OUT/$o.log" 2>&1
}
export -f one; export compat ssvlibinc inc root ssv OUT
(cd "$ssv" && find . -name '*.cpp' ! -path './SSVlib/*' ! -path './Mission Editor/*' ! -path './utils/*' ! -path './Chute/*' ! -path './cJSON/*' | sed 's|^\./||' | sort) | xargs -P "$(nproc)" -I{} bash -c 'one "$@"' _ {}
echo done $(find "$OUT" -name '*.log' | wc -l)
