#!/usr/bin/env python3
"""Issue #32/#33 broker codegen: orbiter.def -> brokered Orbiter.exe inputs.

Reads the measured import list (orbiter.def, `"name"@ordinal` lines) and
emits three files into the output dir (argv[2], default cwd):

  broker_exports.c  typed cdecl wrappers (tiers A/B/D) calling the shared
                    TCP dispatcher in broker_client.c
  broker_stubs.s    hand asm: for EVERY export a quoted gas label with the
                    full decorated name PLUS the one-'@'-stripped alias lld
                    needs (same recipe as mkstub.sh); tier A/B labels `jmp`
                    to the C wrapper, tier D thunks capture ECX + the caller
                    stack frame, tier C bodies are `mov $0xDEFE17,%eax`
                    defer stubs
  broker_export.rsp lld response file, /EXPORT:"name" for all exports

v0 tiers (scalar-cdecl; everything else defers honestly, counted):
  A  scalar-call: cdecl (Y cc), by-value-marshallable args; refs to classes
     (AAU/AAV) and all pointers travel as OPAQUE u32 slots, never deref'd;
     reply scalar/void/double/float
  B  name-writeback: shape void f(void*, char*, int) (oapiGetObjectName,
     oapiWriteScenario_int): host returns the string bytes, thunk memcpy's
     into the caller's buffer
  C  defer-magic 0xDEFE17: un-modelled calls -> honest 0 + poison marker.
  D  class ABI (issue #33): thiscall VESSEL members, imported vtables as
     DATA exports (fake N-slot RPC vtables), base ctors that would undo a
     vtable install, and the MFDMODESPEC callback-table capture.

Prints one summary line: BROKERGEN total= real= name= class= defer=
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
        raise Deferred()                # tier D models the good ones by name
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

# ---------------- tier D (issue #33 class ABI) ----------------
# `this` is ALWAYS in ECX at these call sites (measured on the PylonMFD
# disasm: 0x100013be `mov %edi,%ecx; call *IAT(?GetMass@VESSEL...); fstpl
# mem` — no push of this, no caller stack cleanup; MSVC pops only the
# DECLARED stack args, which the @NN mangling tail states exactly).
# Uniform class wire frame (broker_client.c bk_class_call):
#   payload = [ ordinal, this, arg0..argN ]          (LE u32 slots)
# reply per `ret`: 'd' f64 | 's' raw bytes (static NUL-terminated client
# buffer, pointer returned) | 'v' empty. RPC id = ordinal | 0x10000 so the
# host trace reader maps class calls straight back to the orbiter.def
# ordinal (import hint) it mirrors.
CLASS_SID_BIT = 0x10000
CLASS_MEMBERS = {
    #                       ret  stack-arg slots  callee-popped bytes
    "?GetMass@VESSEL@@QBENXZ":         ("d", 0, 0),
    "?GetEmptyMass@VESSEL@@QBENXZ":    ("d", 0, 0),
    "?GetClassNameA@VESSEL@@QBEPADXZ": ("s", 0, 0),
    "?SetEmptyMass@VESSEL@@QBEXN@Z":   ("v", 2, 8),   # double only; this=ECX
}
# issue #34 slice B (disasm-verified): PylonMFD2010's PylonMFD ctor body
# (pylonmfd+0x42f6..0x4345) thiscalls these two VESSEL members through the
# IAT. MSVC thiscall callees pop their DECLARED args; the generic defer
# stub's plain `ret` leaks 4/8 bytes of caller stack (next fastfail once
# the base-ctor frame is fixed). Model them: AttachmentCount answers 0 so
# the attachment-scan loop is skipped cleanly, GetAttachmentHandle 0.
CLASS_MEMBERS["?AttachmentCount@VESSEL@@QBEK_N@Z"]     = ("v", 1, 4)
CLASS_MEMBERS["?GetAttachmentHandle@VESSEL@@QBEPAX_NK@Z"] = ("v", 2, 8)
# issue #34 slice C (disasm-verified): PylonMFD2010's draw path thiscalls
# these MFD/MFD2 base members through the IAT. The generic defer stub's
# plain `ret` leaks the declared stack args (MSVC thiscall pops them).
CLASS_MEMBERS["?Title@MFD@@QBEXPAUHDC__@@PBD@Z"]        = ("v", 2, 8)
CLASS_MEMBERS["?GetDefaultColour@MFD2@@QBEKKK@Z"]       = ("v", 2, 8)
# Imported vtables (??_7..@@6B@) bind by NAME to the vtable ADDRESS: the
# addon copies the imported value straight into object[0] (measured:
# PylonMFD 0x10002f59 and 0x10004b7f `mov IAT,%eax; mov %eax,(%esi)`), so
# the export MUST be a DATA symbol — a call stub can never satisfy it.
# Emit a fake 20-slot vtable in .rdata; every slot is a thiscall RPC thunk
# (logs the call, answers 0). Slots 0..3 are the four MSVC destructor
# forms; the complete-object dtor (slot 1) pops the int delete-flag.
# shortcut: non-dtor slots assume 0 stack args (`ret`); upgrade to a
# per-slot pop table when a probed slot faults on its caller's args.
VTABLE_EXPORTS = {"??_7MFD2@@6B@": {"slots": 20, "label": "fakev_MFD2"}}
# Base ctor of the class whose vtable we fake: a base ctor OVERWRITES the
# vptr, so a defer stub there undoes the vtable install the moment an
# addon chains to it. Emit a stub that (re)writes our fake vtable and
# returns `this` in EAX (the MSVC ctor contract), popping declared args.
CTOR_EXPORTS = {"??0MFD@@QAE@KKPAVVESSEL@@@Z": {"pop": 12, "label": "fakev_MFD2"}}
# NOTE pop=12 measured: PylonMFD create-callback call site 0x10004b40
# pushes 3 dwords (HDC, VESSEL*, MFD_PARAM*) then `call IAT(ctor)`.
# oapiRegisterMFDMode(MFDMODESPECEX&): the addon fills the spec with
# function pointers INTO itself; the host cannot call wine addresses, so
# capture the raw spec bytes client-side (we run in-process) and let the
# host parse + answer the mode id.
SPEC_CAPTURE = {"?oapiRegisterMFDMode@@YAHAAUMFDMODESPECEX@@@Z": 48}


def _cid(name):
    return re.sub(r"\W", "_", name)


def _member_asm(name, cm):
    """thiscall thunk: ecx=this, esp->[retn, stack args...]. Capture `this`
    and the caller frame pointer, CALL the wrapper, then return with the
    callee-pop bytes the member's ABI declares. pop counts are the DECLARED
    stack args only (MSVC thiscall keeps `this` in ECX, never on the stack:
    SetEmptyMass(double) pops 8 — a 12 there over-pops 4 bytes of caller and
    faults on the next push, measured)."""
    _, slots, pop = cm
    cid = _cid(name)
    # push [this][esp@entry] then CALL (a tail-jmp would make the wrapper
    # pop its own arg slot as the return address — measured crash):
    # at the wrapper, arg0 = frame -> [this, retn, args...], arg1 = this.
    return ("push %%ecx\npush %%esp\ncall _bk_cls_%s\n"
            "add $8, %%esp\nret%s\n"
            % (cid, " $%d" % pop if pop else ""))


def _vtbl_asm(label, slots, ordn):
    lines = ['\t.section .rdata,"dr"',
             '\t.align 4\n.globl "%s"\n.globl "_%s"\n"%s":\n"_%s":'
             % (label, label, label, label)]
    for i in range(slots):
        lines.append('\t.long "vtc_%d_%d"' % (ordn, i))
    lines.append("\t.text")
    for i in range(slots):
        ret = "ret $4" if i == 1 else "ret"
        lines += ['.globl "vtc_%d_%d"' % (ordn, i),
                  '"vtc_%d_%d":' % (ordn, i),
                  '\tpush %%ecx\npush $%d\npush %%esp\n'
                  '\tcall _bk_vt_%d\nadd $12, %%esp\n%s' % (i, ordn, ret)]
    return "\n".join(lines) + "\n"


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
    n_real = n_name = n_defer = n_class = 0
    vtbl_ems = []   # (name, vtbl-label) -> rsp DATA exports emitted last

    def labels_for(name):
        alias = name.rsplit("@", 1)[0]
        labels = '.globl "%s"\n"%s":\n' % (name, name)
        if alias != name:
            labels += '.globl "%s"\n"%s":\n' % (alias, alias)
        return labels

    def emit(name, asm_body, c_src=None):
        stubs.append(".text\n" + labels_for(name) + asm_body)
        rsp.append('/EXPORT:"%s"' % name)
        if c_src:
            exports_c.append(c_src)

    for name, ordn in entries:
        vt = VTABLE_EXPORTS.get(name)
        if vt is not None:
            n_class += 1
            # DATA export: the import yields the vtable ADDRESS. The addon
            # MEASURED (lld 14, this image): lld-link has NO /EXPORT DATA
            # keyword — `sym,DATA` parses ",DATA" as a bad ordinal, and its
            # implib only ever defines __imp_<name>, never the plain-name
            # binding MSVC's implibs provide. Consequence for #33: a gas
            # fixture cannot `mov ??_7MFD2@@6B@,%reg` against our implib;
            # it must fetch the table through an accessor import instead.
            # MSVC-linked addons (PylonMFD) reference __imp_ directly and
            # DO bind fine, so the export stays DATA-shaped in the rsp.
            rsp.append('/EXPORT:"%s"="%s"' % (name, vt["label"]))
            rsp.append('/EXPORT:bk_vtbl_addr_%d' % ordn)
            vtbl_ems.append(_vtbl_asm(vt["label"], vt["slots"], ordn))
            exports_c.append(
                "extern const unsigned %s[];\n"
                "unsigned bk_vtbl_addr_%d(void) { return (unsigned)%s; }\n"
                % (vt["label"], ordn, vt["label"]))
            exports_c.append(
                "void bk_vt_%d(unsigned int frame, unsigned int slot) {\n"
                "    /* thunk pushed [this][slot][esp@entry]; arg order is\n"
                "     * push order from the low slot: (frame, slot), and\n"
                "     * frame -> [slot, this, retn, args...]. `this` is at\n"
                "     * f[1] (f[-2] read the CALLER's frame — measured crash) */\n"
                "    unsigned int *f = (unsigned *)frame, p[4];\n"
                "    p[0] = slot; p[1] = f[1]; p[2] = f[3]; p[3] = f[4];\n"
                "    (void)bk_class_call(%d, p, 4);\n}\n"
                % (ordn, ordn | CLASS_SID_BIT))
            continue
        ct = CTOR_EXPORTS.get(name)
        if ct is not None:
            n_class += 1
            # issue #34 S2: pass the caller frame so the base ctor fills
            # the MFD2 fields the vendored headers declare (include/
            # Orbitersdk.h:550-559 mx/my/W/H/vessel/pV -> +4..+24; the
            # real MFD2 base body is inline in the addon, only ??0MFD@@
            # is imported, so THESE writes are the base subobject a real
            # binary sees). Handle convention: MFD2* = this | 0x80000000
            # tag (VESSEL handles stay untagged); g_last_mfd exposes it.
            emit(name,
                 # slice-B fix (disasm-verified, call-site pylonmfd+0x4a79/0x4b79):
                 # wrapper C signature is (obj, frame) cdecl, so `frame`
                 # must be the LAST push. The old `push eax; push esp`
                 # swapped them: obj=stack addr -> the field writes
                 # smashed PylonMFD2010 SEH frame -> __report_gsfailure
                 # 0xc0000409 at pylonmfd+0x5a1a, and frame=this made
                 # w/h/vessel read fresh-heap zeros (the #34 trace).
                 "mov %%ecx, %%eax\npush %%esp\npush %%eax\n"
                 "call _bk_ctor_%d\nadd $8, %%esp\nret $%d\n" % (ordn, ct["pop"]),
                 (
                 "extern const unsigned {lbl}[];\n"
                 "unsigned g_last_mfd;\n"
                 "unsigned int bk_mfd(void) {{ return g_last_mfd; }}\n"
                 "void *bk_ctor_{ordn}(unsigned int obj, unsigned int *frame) {{\n"
                 "    unsigned int *o = (unsigned int *)obj; unsigned h;\n"
                 "    unsigned int p[5];\n"
                 "    /* frame -> esp@entry = [retn, w, h, vessel]: the\n"
                 "     * disasm call-site pushes 3 dwords then call *IAT\n"
                 "     * (callee pops all three -> ret $12 in the thunk) */\n"
                 "    *(const unsigned **)obj = {lbl};\n"
                 "    o[1] = frame[1]; o[2] = frame[2];   /* mx my = (w, h) */\n"
                 "    o[3] = frame[1]; o[4] = frame[2];   /* W H aliases    */\n"
                 "    o[5] = frame[3];                    /* vessel         */\n"
                 "    o[6] = frame[3];                    /* pV             */\n"
                 "    h = obj | 0x80000000u;              /* MFD2 handle tag */\n"
                 "    g_last_mfd = h;\n"
                 "    p[0] = obj; p[1] = frame[1]; p[2] = frame[2];\n"
                 "    p[3] = frame[3]; p[4] = h;\n"
                 "    (void)bk_class_call({ordn} | 0x10000, p, 5);\n"
                 "    return (void *)(size_t)obj;\n}}\n"
                 ).format(lbl=ct["label"], ordn=ordn))
            rsp.append('/EXPORT:bk_mfd')
            continue
        nbytes = SPEC_CAPTURE.get(name)
        if nbytes is not None:
            n_class += 1
            emit(name, "mov %%ecx, %%eax\njmp _bk_spec_%d\n" % ordn,
                 "unsigned int bk_spec_%d(void *spec) {\n"
                 "    return bk_spec_call(%d, (unsigned)(size_t)spec, %d);\n}\n"
                 % (ordn, ordn | CLASS_SID_BIT, nbytes))
            rsp.append('/EXPORT:bk_spec_%d' % ordn)  # tier-E fixture driver
            continue
        cm = CLASS_MEMBERS.get(name)
        if cm is not None:
            n_class += 1
            # wrapper C type must match the member's ABI: 'd' wrappers
            # return `double` so mingw emits the fld ST(0) the caller's
            # fstpl expects (bk_reply_d keeps the bits exact).
            ctype = {"d": "double", "s": "void *", "v": "void *"}[cm[0]]
            emit(name, _member_asm(name, cm),
                 "%s bk_cls_%s(unsigned int frame, unsigned int handle) {\n"
                 "    /* thunk pushed [this][esp@entry]: f -> [this, retn,\n"
                 "     * args...], handle is the ecx copy — args start at\n"
                 "     * f[2] (f[1] is the return address) */\n"
                 "    unsigned int *f = (unsigned *)frame, p[4]; unsigned i;\n"
                 "    p[0] = handle;\n"
                 "    for (i = 0; i < %d; i++) p[1 + i] = f[2 + i];\n"
                 "    (void)bk_class_call(%d, p, %d);\n"
                 "    return %s;\n}\n"
                 % (ctype, _cid(name), cm[1], ordn | CLASS_SID_BIT, 1 + cm[1],
                    {"d": "bk_reply_d()", "s": "(void *)bk_reply_ptr()",
                     "v": "0"}[cm[0]]))
            continue
        rsp.append('/EXPORT:"%s"' % name)
        labels = labels_for(name)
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
    stubs.extend(vtbl_ems)
    exports_c.append(
        "unsigned int bk_cls_test(unsigned int handle) {\n"
        "    unsigned int h = handle;\n"
        "    (void)bk_class_call(%d, &h, 1);\n"
        "    return (unsigned int)bk_reply_d();\n"
        "}\n"
        % (343 | 0x10000))
    exports_c.append(
        "unsigned int bk_draw_request(unsigned int addr, unsigned int ecxv,\n"
        "                             unsigned int hdc, unsigned int w,\n"
        "                             unsigned int h) {\n"
        "    unsigned int p[5];\n"
        "    p[0] = addr; p[1] = ecxv; p[2] = hdc; p[3] = w; p[4] = h;\n"
        "    return bk_class_call(0x44524157u, p, 5);  /* 'DRAW' */\n"
        "}\n")
    exports_c.append(
        "unsigned int bk_draw_upload(unsigned int sid, unsigned int offset,\n"
        "                     const unsigned char *data, unsigned int len);\n"
        "unsigned int bk_draw_send(unsigned int offset, const unsigned char *d,\n"
        "                          unsigned int len) {\n"
        "    return bk_draw_upload(0x44415441u, offset, d, len);  /* 'DATA' */\n"
        "}\n")
    exports_c.append(
        "unsigned int bk_ctor_probe(unsigned int obj, unsigned int w,\n"
        "                         unsigned int h, unsigned int pv) {\n"
        "    unsigned int frame[5];\n"
        "    frame[0] = 0;  /* esp@entry: [retn, w, h, pv] slice-B */\n"
        "    frame[1] = w; frame[2] = h; frame[3] = pv; frame[4] = 0;\n"
        "    return (unsigned int)(size_t)bk_ctor_35(obj, frame);\n"
        "}\n")
    with open(os.path.join(out, "broker_exports.c"), "w") as f:
        f.write('#include <stddef.h>\n#include "broker_client.h"\n\n'
                + "\n".join(exports_c))
    with open(os.path.join(out, "broker_stubs.s"), "w") as f:
        f.write("\n".join(stubs))
    # The brokered exe doubles as the fixture's "host-side" accessor for
    # tier-D captures (bk_last_spec): exported so any fixture can link it
    # through this implib instead of re-implementing the RPC framing.
    rsp.append('/EXPORT:bk_last_spec')
    rsp.append('/EXPORT:bk_last_spec_bytes')
    # tier-2 debug hook: direct class-RPC driver, lets fixtures bisect
    # "is it the thiscall stub ABI or the RPC path" without a stub layer.
    rsp.append('/EXPORT:bk_cls_test')
    # tier-E fixture driver: call the brokered ??0MFD@@ ctor stub WITHOUT a
    # per-fixture import thunk (measured #34: a gas `jmp "??0MFD@@..."`
    # thunk bound through the implib reaches the thunk but its __imp__ slot
    # is NULL at runtime — only C externs bind reliably, README rule).
    rsp.append('/EXPORT:bk_ctor_probe')
    rsp.append('/EXPORT:bk_draw_request')
    rsp.append('/EXPORT:bk_draw_send')
    with open(os.path.join(out, "broker_export.rsp"), "w") as f:
        f.write("\n".join(rsp) + "\n")
    print("BROKERGEN total=%d real=%d name=%d class=%d defer=%d"
          % (len(entries), n_real, n_name, n_class, n_defer))


main()
