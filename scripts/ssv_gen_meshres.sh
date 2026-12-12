#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 orbiter-rs contributors
# T68 (issue #24): generate the meshres_*.h headers SSV modules include.
#
# Upstream these are produced at MSVC prebuild time by SSV's own generator
# (SSV "Orbitersdk/Space Shuttle Vessel/utils/meshres/meshres.vcxproj" shells
# out to utils/ssvmeshc for each .msh under SSV/Meshes/SSV). We build
# ssvmeshc natively from the UNMODIFIED GPL source (compat shims in
# scripts/ssvmeshc_compat/, driver adapts _tmain) and replay the exact
# vcxproj command lines here. Generated headers land in build/meshres/<mod>/
# (build artifacts, gitignored; derived from GPL-2.0 meshes -> GPL notice in
# build/meshres/README, and no Rust crate ever includes them).
#
# Also builds build/compat-inc/: MSVC treats '\' and '/' alike in quoted
# includes, g++ does not, so SSV files like OV/VCAI.cpp ("vc\vc_defs.h") or
# T0UmbilicalReference.cpp ("OV\Atlantis.h") cannot resolve on Linux. For
# every backslash quoted include whose forward-slash target EXISTS in the
# SSV tree we drop a literal-backslash-named alias file in build/compat-inc
# that just forward-includes the real header. SSV tree stays untouched;
# -I build/compat-inc makes those includes resolve.
#
# Idempotent: skips work when outputs are newer than inputs.
set -euo pipefail
root=/root/workspace/orbiter-rs
ssvroot=${SSV_SRC_ROOT:-/root/workspace/SSV}
ssv="$ssvroot/Orbitersdk/Space Shuttle Vessel"
out="$root/build/meshres"
bin="$root/build/bin/ssvmeshc"

mkdir -p "$root/build/bin" "$out" "$root/build/compat-inc"

# 1. build ssvmeshc (unmodified GPL source + our compat layer)
src="$ssv/utils/ssvmeshc/ssvmeshc.cpp"
if [ ! -x "$bin" ] || [ "$src" -nt "$bin" ] || [ -n "$(find "$root/scripts/ssvmeshc_compat" -newer "$bin" 2>/dev/null)" ]; then
  g++ -std=gnu++14 -O1 -w -include "$root/scripts/ssvmeshc_compat/ssvmeshc_compat.h" \
      -I "$root/scripts/ssvmeshc_compat" \
      -o "$bin" "$root/scripts/ssvmeshc_compat/driver.cpp" "$src"
fi

# 2. replay the vcxproj generation commands
python3 - "$ssv/utils/meshres/meshres.vcxproj" "$ssvroot/Meshes/SSV" "$ssv" "$out" "$bin" <<'PYEOF'
import re, sys, subprocess, os, pathlib
vcx, meshroot, solution, outroot, binp = sys.argv[1:6]
txt = open(vcx, encoding='utf-8-sig').read()
# Release|Win32 command bodies: '<exe>" "<in>" -o"<out>" [flags]'
pat = r'\$\(SolutionDir\)utils\\ssvmeshc\\[^"]*"\s+"([^"]+)"\s+-o"([^"]+)"([^<\r\n]*)'
cmds = set(re.findall(pat, txt))
norm = lambda p: p.replace('\\', '/')
made = 0
for inp, outf, flags in sorted(cmds):
    # $(SolutionDir)..\..\Meshes\SSV\X  ->  <ssvroot>/Meshes/SSV/X
    i = norm(inp); i = i[i.index('Meshes/SSV/') + len('Meshes/SSV/'):]
    src = os.path.join(meshroot, i)
    # MSVC path flavour: last separator as backslash so ssvmeshc's own
    # basename logic (find_last_of '\\') yields e.g. "OV.msh" and the include
    # guard matches the upstream `_MESH_OV_H_` style (bare '/' is not a valid
    # macro character). compat w2s() turns it back into '/' for open().
    src_arg = src.rsplit('/', 1)[0] + '\\' + src.rsplit('/', 1)[1]
    o = norm(outf).replace('$(SolutionDir)', '')
    dst = os.path.join(outroot, o)
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    if os.path.exists(dst) and os.path.getmtime(dst) > os.path.getmtime(src):
        continue
    args = [binp, src_arg, '-o' + dst] + flags.split()
    r = subprocess.run(args, capture_output=True, text=True)
    if r.returncode != 0 or not os.path.exists(dst) or os.path.getsize(dst) == 0:
        sys.exit(f'ssvmeshc failed on {src}: rc={r.returncode} {r.stderr[:400]}')
    # ssvmeshc emits C++17 `inline constexpr` vars; sweep compiles -std=c++14.
    # namespace-scope constexpr ints have internal linkage -> same semantics.
    data = open(dst).read()
    if data.startswith('// =====') and 'inline constexpr' in data:
        open(dst, 'w').write(data.replace('inline constexpr', 'constexpr'))
    made += 1
print(f'meshres: {made} headers generated/refreshed in {outroot}')
PYEOF
[ -f "$out/README.md" ] || cat > "$out/README.md" <<'EOF'
# build/meshres — generated SSV mesh-resource headers

Produced by `scripts/ssv_gen_meshres.sh` running SSV's own GPL-2.0-or-later
generator (`SSV/utils/ssvmeshc/ssvmeshc.cpp`, unmodified) over SSV's GPL
`.msh` meshes, replaying `utils/meshres/meshres.vcxproj` prebuild commands.
Outputs are derivative works of GPL-2.0-or-later content (SSV-LICENSE.txt in
the SSV checkout applies). Consumed ONLY by SSV module compiles in the sweep
gates (`-I build/meshres/<module>`); no Rust crate includes them. Regenerate;
do not edit by hand.
EOF

# 3. backslash-include aliases (build/compat-inc)
python3 - "$ssv" "$root/build/compat-inc" <<'PYEOF'
import re, sys, os
ssv, aliasdir = sys.argv[1:3]
made = 0
for dirpath, dirs, files in os.walk(ssv):
    rel = os.path.relpath(dirpath, ssv)
    for fn in files:
        if not fn.endswith(('.cpp', '.h')): continue
        p = os.path.join(dirpath, fn)
        try: txt = open(p, encoding='utf-8', errors='ignore').read()
        except OSError: continue
        for inc in re.findall(r'#\s*include\s+"([^"\\]*\\[^"]*)"', txt):
            lit = os.path.join(aliasdir, inc)            # literal 'vc\vc_defs.h' filename
            fwd = inc.replace('\\', '/')                   # real relative path
            # target must exist somewhere reachable from an -I root we use:
            # SSV module root or the includer's own module dir
            cand = [os.path.join(ssv, fwd), os.path.join(dirpath, fwd)]
            if not any(os.path.exists(c) for c in cand):
                continue                                   # genuinely absent (e.g. lua)
            if os.path.exists(lit): continue
            os.makedirs(os.path.dirname(lit), exist_ok=True)
            open(lit, 'w').write(
                '// generated alias: MSVC backslash include for g++ (scripts/ssv_gen_meshres.sh)\n'
                f'#include "{fwd}"\n')
            made += 1
print(f'compat-inc: {made} backslash aliases')
PYEOF
