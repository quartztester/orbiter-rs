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
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ssvroot=${SSV_SRC_ROOT:-$root/../SSV}
# bash builtins do not msys-convert D:\-style env values; normalize once.
if command -v cygpath >/dev/null 2>&1; then ssvroot="$(cygpath -u "$ssvroot")"; fi
# dev-box default was /root/workspace/SSV; allow override, fall back to repo-sibling
[ -d "$ssvroot" ] || ssvroot=/root/workspace/SSV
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
rm -rf /tmp/ssvmeshc.*  # CRLF-normalized mesh copies from the compat driver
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

# 3. COMPOOL.h: generated at MSVC prebuild by SSV's own HALS2CPP tool from
# OV/dps/Software/COMPOOL.hals (utils/COMPOOL/COMPOOL.vcxproj CustomBuild).
# T69: build HALS2CPP natively (unmodified GPL source; -include algorithm is
# the only portability fix — MSVC pulled <algorithm> transitively) and replay
# the command. Output lands in build/geninc/ so the quoted include
# "Software/COMPOOL.h" resolves via -I build/geninc. Guard token embeds the
# output path (invalid macro chars under gcc) -> rewrite to _COMPOOL_H_;
# inline constexpr is C++17, sweep is -std=c++14 -> constexpr (same semantics
# at namespace scope).
hsrc="$ssv/utils/HALS2CPP/HALS2CPP.cpp"
hbin="$root/build/bin/hals2cpp"
hgen="$root/build/geninc"
if [ ! -x "$hbin" ] || [ "$hsrc" -nt "$hbin" ]; then
  g++ -std=gnu++14 -O1 -w -include algorithm -o "$hbin" "$hsrc"
fi
hals="$ssv/OV/dps/Software/COMPOOL.hals"
compool="$hgen/Software/COMPOOL.h"
mkdir -p "$hgen/Software"
if [ ! -f "$compool" ] || [ "$hals" -nt "$compool" ]; then
  "$hbin" "$hals" "$compool"
  python3 - "$compool" <<'PYEOF'
import re, sys
p = sys.argv[1]
t = open(p).read()
# HALS2CPP derives the guard/SIZE names from the OUTPUT PATH (upstream ran it
# relative to $(SolutionDir), so the name came out as bare 'COMPOOL'). Restore
# the upstream tokens: #ifndef/_SIMPLE*_SIZE/#endif lines.
t = re.sub(r'#\s*(ifndef|define)\s+_\S+_H_\b', r'#\1 _COMPOOL_H_', t)
t = re.sub(r'#endif//\s*_\S+_H_\b', '#endif// _COMPOOL_H_', t)
t = re.sub(r'\bSIMPLE\S*_SIZE\b', 'SIMPLECOMPOOL_SIZE', t)
t = t.replace('inline constexpr', 'constexpr')
open(p, 'w').write(t)
PYEOF
fi
# upstream vcxproj also emits OV/meshres_vc_*.h, included by OV/vc/*.cpp as
# '../meshres_vc_*.h'; quoted '../x' resolves as <I>/../x, so the dir passed
# as -I for the includer's module subdir must exist one level under OV/.
# T73: OV/eva_docking (ODS/TAA/ExtAL) and OV/comm (Ku) include
# '../meshres_*.h' too — same trick for their dirs. Case-variant includes
# (PanelA11_104_EDO.cpp wants meshres_vc_a11_104_EDO.h, vcxproj generated
# ..._edo.h; MSVC FS is case-insensitive) get an exact-case forwarder.
mkdir -p "$out/OV/vc" "$out/OV/eva_docking" "$out/OV/comm"
python3 - "$ssv" "$out" <<'PYEOF'
import re, sys, os
ssv, out = sys.argv[1:3]
made = 0
for dirpath, dirs, files in os.walk(os.path.join(ssv, "OV")):
    for fn in files:
        if not fn.endswith(".cpp"):
            continue
        txt = open(os.path.join(dirpath, fn), encoding="utf-8", errors="ignore").read()
        for inc in re.findall(r'#\s*include\s+"(\.\./meshres_[^"]+)"', txt):
            name = inc[3:]
            target = os.path.join(out, "OV", name)
            if os.path.exists(target):
                continue
            lower = {f.lower(): f for f in os.listdir(os.path.join(out, "OV"))
                     if os.path.isfile(os.path.join(out, "OV", f))}
            real = lower.get(name.lower())
            if real:  # case-variant forwarder (MSVC case-insensitive FS parity)
                open(target, "w").write(
                    "// generated alias: case-variant meshres include (ssv_gen_meshres.sh)\n"
                    f'#include "{real}"\n')
                made += 1
print(f'meshres case-alias: {made}')
PYEOF
[ -f "$hgen/README.md" ] || cat > "$hgen/README.md" <<'EOF'
# build/geninc — other SSV prebuild-generated headers

`Software/COMPOOL.h` is generated by `scripts/ssv_gen_meshres.sh` running
SSV's own GPL-2.0-or-later HALS2CPP tool (`utils/HALS2CPP/HALS2CPP.cpp`,
unmodified) on `OV/dps/Software/COMPOOL.hals`, replaying the
`utils/COMPOOL/COMPOOL.vcxproj` CustomBuild step. GPL derivative content;
consumed only by SSV sweep compiles via `-I build/geninc`. Regenerate; do
not edit by hand.
EOF

# 4. backslash-include aliases (build/compat-inc)
python3 - "$ssv" "$root/build/compat-inc" <<'PYEOF'
import re, sys, os
ssv, aliasdir = sys.argv[1:3]
made = 0
win = os.sep == "\\"
def alias_path(base, inc):
    # POSIX: literal 'lua\lua.h' filename (GCC keeps the backslash).
    # Windows: backslash IS a separator -> real subdir; and GCC's include
    # lookup resolves "lua\lua.h" through the same split path.
    return os.path.join(base, *(inc.split("\\"))) if win else os.path.join(base, inc)
for dirpath, dirs, files in os.walk(ssv):
    rel = os.path.relpath(dirpath, ssv)
    for fn in files:
        if not fn.endswith(('.cpp', '.h')): continue
        p = os.path.join(dirpath, fn)
        try: txt = open(p, encoding='utf-8', errors='ignore').read()
        except OSError: continue
        for inc in re.findall(r'#\s*include\s+"([^"\\]*\\[^"]*)"', txt):
            lit = alias_path(aliasdir, inc)               # 'vc\vc_defs.h' alias (OS-aware)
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
                '#pragma once\n'
                f'#include "{fwd}"\n')
            made += 1
# T73: VAB/VAB_lua.cpp includes "lua\\lua.h" style; the tree bundles no Lua
# (SSV linked the SDK's 5.4, code is 5.1-API). Forward to our own re-declared
# shim headers in crates/orbitersdk_shim/include/lua/ (compile-only).
for name in ("lua.h", "lualib.h", "lauxlib.h"):
    lit = alias_path(aliasdir, "lua\\" + name)
    if not os.path.exists(lit):
        os.makedirs(os.path.dirname(lit), exist_ok=True)
        open(lit, "w").write(
            "// generated alias: VAB lua\\ backslash include -> shim lua re-decl\n"
            "#pragma once\n"
            f'#include "lua/{name}"\n')
        made += 1
print(f'compat-inc: {made} backslash aliases')
PYEOF
