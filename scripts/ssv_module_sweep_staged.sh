#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 orbiter-rs contributors
# T74 sweep: clone of ssv_module_sweep.sh pointed at the STAGED tree
# (build/ssv_staged/, see scripts/ssv_stage.sh). Identical flags, identical
# module roll-up; only the SSV root differs, so raw-vs-staged totals are
# directly comparable. Prereq: ssv_stage.sh + ssv_gen_meshres.sh.
# Output: stdout per-module "name files errors" lines + final
#   "TOTAL errors=<N> files=<M>"; JSON copy to ${1:-/tmp/ssv_sweep_staged.json}.
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ssv="$root/build/ssv_staged"
inc="$root/crates/orbitersdk_shim/include"
compat="$inc/orbitersdk_compat.h"
ssvlibinc="$ssv/SSVlib/include"
out="${1:-/tmp/ssv_sweep_staged.json}"

[ -d "$ssv" ] || { echo "ssv_module_sweep_staged.sh: no staged tree; run scripts/ssv_stage.sh" >&2; exit 2; }
[ -e "$root/build/meshres/OV" ] || bash "$root/scripts/ssv_gen_meshres.sh" >/dev/null

run_one() {
  local f="$1"
  local mod
  mod=$(dirname "$f")
  local mod1=${mod%%/*}
  local n
  n=$(g++ -fsyntax-only -std=c++14 -w -fpermissive \
        -DORBITERSDK_MSVC_MINMAX -include "$compat" -I "$ssvlibinc" -I "$ssv/cJSON/inc" -I "$inc" -I "$root/build/compat-inc" -I "$root/build/geninc" -I "$root/build/meshres/$mod" -I "$root/build/meshres/$mod1" -I "$mod" \
        "$f" 2>&1 | grep -c 'error:' )
  echo "$f $n" >> "$RESFILE"
}
export -f run_one
export compat ssvlibinc inc root ssv

WORK=$(mktemp -d)
RESFILE="$WORK/res.txt"; export RESFILE
: > "$RESFILE"
: > "$WORK/all.txt"
(cd "$ssv" && find . -name '*.cpp' ! -path './SSVlib/*' ! -path './Mission Editor/*' ! -path './utils/*' ! -path './Chute/*' ! -path './cJSON/*' | sed 's|^\./||') | sort > "$WORK/all.txt"
total=$(wc -l < "$WORK/all.txt")
echo "sweeping $total staged files"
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
    print(f"{m} {v['files']} {v['errors']}")
print("TOTAL errors=%d files=%d" % (sum(v["errors"] for v in res.values()), sum(v["files"] for v in res.values())))
EOF
rm -rf "$WORK"
