#!/bin/sh
# BROKER=1 mode (issue #32 broker v0): instead of the ret-stub bodies, run
# genbroker.py to emit broker_stubs.s (jmp thunks + honest 0xDEFE17 defer
# bodies), broker_exports.c (typed dispatch wrappers) and broker_export.rsp
# into the response-file directory; compile the two .c files with mingw and
# link with the SAME lld /EXPORT recipe. Without BROKER=1 nothing below
# this block runs and the stub path stays byte-identical (issue #29).
if [ -n "$BROKER" ]; then
    set -e
    def="${1:?usage: BROKER=1 mkstub.sh orbiter.def export.rsp}"
    rsp="${2:?usage: BROKER=1 mkstub.sh orbiter.def export.rsp}"
    here=$(dirname "$0")
    out=$(dirname "$rsp")
    python3 "$here/genbroker.py" "$def" "$out"
    i686-w64-mingw32-gcc -c -O1 -I"$here" -o "$out/broker_exports.o" "$out/broker_exports.c"
    i686-w64-mingw32-gcc -c -O1 -I"$here" -o "$out/broker_client.o" "$here/broker_client.c"
    cp "$out/broker_export.rsp" "$rsp"
    exit 0
fi
# From orbiter.def emit, on stdout: the stub.s assembly body, and to the
# second argument path an lld response file of /EXPORT:"name" lines.
# Why lld: GNU ld on i386 refuses to export decorated names containing @
# at all. lld accepts them, but resolves each /EXPORT name through its own
# symbol lookup, which on x86 strips one trailing '@<...>' component
# (stdcall/thiscall decoration) before searching — so every export also
# gets an alias label with that tail removed. The export table keeps the
# exact full decorated name, which is what the addon import tables bind by
# (measured: every Orbiter.exe import in PylonMFD.dll/pylon3.dll has a
# NAME entry; ordinals are hints only, so none are emitted).
python3 - "$1" "${2:?usage: mkstub.sh orbiter.def export.rsp}" <<'PY'
import os, re, sys
# MKSTUB_MAGIC='name=value[;name=value]' makes those exports return the
# constant instead of plain `ret` — the oapi round-trip proof for issue #29
# (a value that exists nowhere but the stub body proves the call executed).
magic = {}
for pair in filter(None, os.environ.get('MKSTUB_MAGIC', '').split(';')):
    k, v = pair.split('=', 1)
    magic[k] = int(v)
names = [m.group(1) for m in
         (re.match(r'^"(.+)"@\d+$', l.strip()) for l in open(sys.argv[1])) if m]
lines = []
for n in names:
    body = '\tmov $%d, %%eax\n\tret' % magic[n] if n in magic else '\tret'
    a = n.rsplit('@', 1)[0] if '@' in n else n
    if a != n:
        lines.append('.text\n.globl "%s"\n"%s":\n.globl "%s"\n"%s":\n%s'
                     % (n, n, a, a, body))
    else:
        lines.append('.text\n.globl "%s"\n"%s":\n%s' % (n, n, body))
sys.stdout.write('\n'.join(lines) + '\n')
open(sys.argv[2], 'w').write('\n'.join('/EXPORT:"%s"' % n for n in names) + '\n')
PY
