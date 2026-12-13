#!/usr/bin/env python3
"""Issue #32 broker v0 codegen: orbiter.def -> brokered Orbiter.exe inputs.

Reads the measured import list (orbiter.def, `"name"@ordinal` lines) and
emits three files into the output dir (argv[2], default cwd):

  broker_exports.c  typed cdecl wrappers (tiers A/B) calling the shared
                    TCP dispatcher in broker_client.c
  broker_stubs.s    hand asm: for EVERY export a quoted gas label with the
                    full decorated name PLUS the one-'@'-stripped alias lld
                    needs (same recipe as mkstub.sh); tier A/B labels `jmp`
                    to the C wrapper, tier C bodies are `mov $0xDEFE17,%eax`
                    defer stubs
  broker_export.rsp lld response file, /EXPORT:"name" for all exports

v0 tiers (scalar-cdecl only; everything else defers honestly, counted):
  A  scalar-call: cdecl (Y cc), by-value-marshallable args; refs to classes
     (AAU/AAV) and all pointers travel as OPAQUE u32 slots, never deref'd;
     reply scalar/void/double/float
  B  name-writeback: shape void f(void*, char*, int) (oapiGetObjectName,
     oapiWriteScenario_int): host returns the string bytes, thunk memcpy's
     into the caller's buffer
  C  defer-magic 0xDEFE17: thiscall/VESSEL-member calls, char* IN-args,
     class-by-value args, funcptr args, __int64, ctor/dtor/vtable/data.
     Defer bodies use plain `ret`: a deferred thiscall export would also
     need `ret $n` (callee pops) - v0 never expects those to be called;
     if an addon calls one it gets the magic, upgrade when measured.

Prints one summary line: BROKERGEN total= real= name= defer=
"""
import os
import re
import sys

DEFER_MAGIC = 0xDEFE17


class Deferred(Exception):
    pass


def parse_type(tail, i, seen, is_arg):
    """One MSVC type token at tail[i] -> (i_next, slot_bytes, kind).

    kind: 'v' void, 'i' int-ish4, 'u' uint-ish4, 'd' double, 'f' float,
    'p' opaque pointer/struct-ref. Raises Deferred for anything the
    scalar-cdecl v0 tier cannot marshal by raw slots (char* args when
    is_arg, class-by-value, funcptr, __int64, refs to non-class, ...).
    `seen` collects (bytes, kind) of parsed types for digit back-refs.
    """
    c = tail[i]
    if c == "X":
        return i + 1, 0, "v"
    if c == "_":                      # _N = bool
        if tail[i + 1] != "N":
            raise Deferred()
        return i + 2, 4, "u"
    if c.isdigit():                   # 0..9 back-ref: same type as nth parse
        k = int(c)
        if k >= len(seen):
            raise Deferred()
        nb, ck = seen[k]
        if is_arg and ck == "s":
            raise Deferred()
        return i + 1, nb, ck
    if c in "FGHI":                   # short ushort int uint
        return i + 1, 4, "i" if c in "FGH" else "u"
    if c in "JK":                     # long unsigned long (32-bit here)
        return i + 1, 4, "i" if c == "J" else "u"
    if c in "DE":                     # char/uchar: by-value OK; char* pointee
        return i + 1, 4, "s"          # is rejected by the P branch below
    if c == "M":
        return i + 1, 4, "f"
    if c == "N":
        return i + 1, 8, "d"
    if c == "Q":                      # __int64 return (not returned by v0 API)
        raise Deferred()
    if c in "W":                      # W0/W4 enum: int sized, name until '@'
        j = tail.find("@", i + 2)
        if j < 0:
            raise Deferred()
        return j + 1, 4, "i"
    if c == "P":                      # pointer: skip pointee without typing it
        j = i + 1
        while j < len(tail) and tail[j] in "AB":
            j += 1                    # const/volatile
        if j >= len(tail):
            raise Deferred()
        if tail[j] == "6":            # function pointer (callback in/out)
            raise Deferred()
        p = tail[j]
        if p in "DE":                 # char* / uchar*: string-ish
            if is_arg:
                seen.append((4, "s"))
                raise Deferred()      # string IN: v0 does not marshal it out
            raise Deferred()          # char* RETURN: host-owned string, defer
        if p in "VU":                 # class name: consume through closing '@@'
            j2 = tail.find("@@", j + 1)
            if j2 < 0:
                raise Deferred()
            j = j2 + 2
        elif p == "W":
            j = tail.find("@", j + 2) + 1
            if j == 0:
                raise Deferred()
        elif p == "A":                # ptr to ref? not modelled
            raise Deferred()
        else:                         # scalar pointee (PAX PBX PH PN ...)
            j += 1
            if tail[j - 1] == "_" and j < len(tail) and tail[j] == "N":
                j += 1                # _N
        return j, 4, "p"
    if c in "AU":                     # reference: A[AB] then type
        j = i + 1
        if j < len(tail) and tail[j] in "AB":
            j += 1
        if j < len(tail) and tail[j] in "UV":   # ref to class: opaque ptr
            j2 = tail.find("@@", j + 1)
            if j2 < 0:
                raise Deferred()
            return j2 + 2, 4, "p"
        raise Deferred()              # ref to scalar/char*: complex-in, defer
    raise Deferred()


def parse_fn(name):
    """decorated name -> {'ret':k,'params':[(bytes,k),..]} or raise Deferred."""
    idx = name.find("@@")
    if idx < 0 or not name.startswith("?") or not name.endswith("Z"):
        raise Deferred()
    head = name[1:idx]
    if head[:2] in ("?0", "?1", "?_"):    # ctor / dtor / vtable / data
        raise Deferred()
    tail = name[idx + 2:]
    cc = tail[0]
    i = 1
    if cc == "Y":                       # cdecl free function (the v0 tier)
        if i < len(tail) and tail[i] in "ABGPQ":
            i += 1                      # ptr-size code (A = 32-bit near)
    elif cc in "QAU":                   # thiscall member / virtual
        raise Deferred()                # v0 = scalar-cdecl tier only
    else:
        raise Deferred()
    seen = []
    i, _, ret = parse_type(tail, i, seen, is_arg=False)
    seen.append((0, ret))
    params = []
    while i < len(tail):
        c = tail[i]
        if c == "Z":
            break
        if c == "@":
            if tail[i + 1:i + 2] == "Z":
                break
            raise Deferred()
        i2, nb, ck = parse_type(tail, i, seen, is_arg=True)
        if nb:
            params.append((nb, ck))
            seen.append((nb, ck))
        i = i2
    else:
        raise Deferred()                # ran off without a 'Z' terminator
    return {"ret": ret, "params": params}


CT = {"i": "int", "u": "unsigned int", "d": "double", "f": "float",
      "p": "void *", "v": "void"}
# Name-writeback tier: the exact measured void f(void*, char*, int) names
# whose contract is "host returns bytes, thunk writes them". Shape-matching
# would wrongly catch oapiWriteScenario_int (its char* is an input tag), so
# match by name. Extend only against the real Orbiter semantics.
NAME_WRITEBACK = {"?oapiGetObjectName@@YAXPAXPADH@Z"}


def main():
    def_path = sys.argv[1]
    out = sys.argv[2] if len(sys.argv) > 2 else "."
    os.makedirs(out, exist_ok=True)

    entries = []
    for line in open(def_path):
        m = re.match(r'^"(.+)"@(\d+)$', line.strip())
        if m:
            entries.append((m.group(1), int(m.group(2))))
    exports_c, stubs, rsp = [], [], []
    n_real = n_name = n_defer = 0
    for name, ordn in entries:
        rsp.append('/EXPORT:"%s"' % name)
        alias = name.rsplit("@", 1)[0]
        labels = '.globl "%s"\n"%s":\n' % (name, name)
        if alias != name:
            labels += '.globl "%s"\n"%s":\n' % (alias, alias)
        info = None
        if name in NAME_WRITEBACK:
            info = {"tier": "B"}
        else:
            try:
                info = parse_fn(name)
                info["tier"] = "A"
            except (Deferred, IndexError):
                info = None
        if info is None:
            n_defer += 1
            stubs.append(".text\n" + labels +
                         "\tmov $%d, %%eax\n\tret\n" % DEFER_MAGIC)
            continue
        if info["tier"] == "B":
            n_name += 1
            stubs.append(".text\n" + labels + "\tjmp _bk_name_%d\n" % ordn)
            exports_c.append(
                "void __cdecl bk_name_%d(void *h, char *buf, int len) {\n"
                "    bk_name_call(%d, (unsigned int)(size_t)h, (unsigned int)len, buf);\n"
                "}\n" % (ordn, ordn))
            continue
        n_real += 1
        plist = ", ".join("%s a%d" % (CT[ck], k) for k, (nb, ck) in enumerate(info["params"])) or "void"
        body = []
        for k, (nb, ck) in enumerate(info["params"]):
            if ck == "d":
                body.append("    n += bk_putd(&a[n], a%d);" % k)
            elif ck == "f":
                body.append("    n += bk_putf(&a[n], a%d);" % k)
            else:
                body.append("    a[n++] = (unsigned int)(size_t)a%d;" % k)
        ret = info["ret"]
        if ret == "d":
            call = "(void)bk_call(%d, n, a);\n    return bk_retd();" % ordn
        elif ret == "f":
            call = "(void)bk_call(%d, n, a);\n    return bk_retf();" % ordn
        elif ret == "v":
            call = "(void)bk_call(%d, n, a);" % ordn
        else:
            call = "return (%s)bk_call(%d, n, a);" % (CT[ret], ordn)
        exports_c.append(
            "%s __cdecl bk_%d(%s) {\n"
            "    unsigned int a[8]; unsigned n = 0;\n"
            "%s%s\n    (void)n;\n}\n"
            % (CT[ret], ordn, plist, "".join(b + "\n" for b in body), call))
        stubs.append(".text\n" + labels + "\tjmp _bk_%d\n" % ordn)
    with open(os.path.join(out, "broker_exports.c"), "w") as f:
        f.write('#include <stddef.h>\n#include "broker_client.h"\n\n' + "\n".join(exports_c))
    with open(os.path.join(out, "broker_stubs.s"), "w") as f:
        f.write("\n".join(stubs))
    with open(os.path.join(out, "broker_export.rsp"), "w") as f:
        f.write("\n".join(rsp) + "\n")
    print("BROKERGEN total=%d real=%d name=%d defer=%d"
          % (len(entries), n_real, n_name, n_defer))


main()
