#!/usr/bin/env bash
# T68 sweep: -fsyntax-only all SSV module TUs against shim headers.
# Prereq: bash scripts/ssv_gen_meshres.sh (meshres_*.h + backslash aliases).
# Usage: ssv_sweep.sh [outfile.json]
set -uo pipefail
root=/root/workspace/orbiter-rs
ssv="/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel"
inc="$root/crates/orbitersdk_shim/include"
compat="$inc/orbitersdk_compat.h"
ssvlibinc="$ssv/SSVlib/include"
out="${1:-/tmp/ssv_sweep.json}"

# module = top-level dir under $ssv (root-level files -> "(root)"); SSVlib excluded.
run_one() {
  local f="$1"
  local mod
  mod=$(dirname "$f")
  local mod1=${mod%%/*}
  local n
  n=$(g++ -fsyntax-only -std=c++14 -w -fpermissive \
        -DORBITERSDK_MSVC_MINMAX -include "$compat" -I "$ssvlibinc" -I "/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel/cJSON/inc" -I "$inc" -I "$root/build/compat-inc" -I "$root/build/geninc" -I "$root/build/meshres/$mod" -I "$root/build/meshres/$mod1" -I "$mod" \
        "$f" 2>&1 | grep -c 'error:' )
  echo "$f $n" >> "$RESFILE"
}
export -f run_one
export compat ssvlibinc inc root

WORK=$(mktemp -d)
RESFILE="$WORK/res.txt"; export RESFILE
: > "$RESFILE"
: > "$WORK/all.txt"
(cd "$ssv" && find . -name '*.cpp' ! -path './SSVlib/*' ! -path './Mission Editor/*' ! -path './utils/*' ! -path './Chute/*' ! -path './cJSON/*' | sed 's|^\./||') | sort > "$WORK/all.txt"
total=$(wc -l < "$WORK/all.txt")
echo "sweeping $total files"
# run from $ssv so relative paths resolve; quoted includes are file-relative anyway
(cd "$ssv" && xargs -a "$WORK/all.txt" -P "$(nproc)" -I{} bash -c 'run_one "$@"' _ {})
python3 - "$WORK/res.txt" "$out" <<'EOF'
import sys, json, collections
mods = collections.defaultdict(lambda: [0,0])  # files, errors
for line in open(sys.argv[1]):
    f, n = line.rsplit(' ', 1)
    mod = f.split('/')[0] if '/' in f else '(root)'
    mods[mod][0] += 1
    mods[mod][1] += int(n)
res = {m: {"files": v[0], "errors": v[1]} for m, v in sorted(mods.items())}
json.dump(res, open(sys.argv[2], 'w'), indent=1)
for m, v in sorted(res.items(), key=lambda kv: -kv[1]["errors"]):
    print(f"{m:20s} files={v['files']:4d} errors={v['errors']}")
print("TOTAL errors:", sum(v["errors"] for v in res.values()), "files:", sum(v["files"] for v in res.values()))
EOF
rm -rf "$WORK"
