#!/bin/sh
# From orbiter.def emit, on stdout: the stub.s assembly body, and to the
# second argument path an lld response file of /EXPORT:"name"@ord lines.
# Why lld: GNU ld on i386 parses `name@ord` in .def as stdcall decoration and
# cannot set explicit ordinals; the addon import tables bind BY ORDINAL, so
# exact ordinals are mandatory. Quoted labels: decorated MSVC names contain
# ?? @ which bare asm labels choke on.
sed -n 's/^"\(.*\)"@[0-9]*$/"\1"/p' "$1" | while read -r q; do
    printf '.text\n.globl %s\n%s:\n\tret\n' "$q" "$q"
done
sed -n 's/^\(".*"@[0-9]*\)$/\/EXPORT:\1/p' "$1" > "${2:?usage: mkstub.sh orbiter.def export.rsp}"
