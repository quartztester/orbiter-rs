#!/bin/sh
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
