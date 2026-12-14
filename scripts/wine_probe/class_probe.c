/* Issue #33 tier-2 class-ABI fixtures (C bodies + hand-asm thunks, same
 * proven shape as broker_probe.c/_thunks.s — lld+gas hand-written PE entry
 * code imported via plain-name data slots is NOT reliably bound by wine's
 * wow64 loader; measured the hard way, see README tier-2 notes).
 *
 * Entries (all cdecl, called via loadprobe32 `call <name>`):
 *   class_entry   pure-local proof of the exact asm pattern a per-vtable-
 *                 slot broker needs: 2-method fake class, MSVC layout
 *                 (vptr at +0), methods reached via [vtable+4*idx], `this`
 *                 in ECX (GCC thiscall via __attribute__ on a function
 *                 pointer cast), doubles returned in ST(0). 325 / 750.
 *   vessel_entry  class RPC roundtrip: oapiGetFocusObject (host handle)
 *                 fed as `this` into BROKERED VESSEL thiscall exports.
 *                 Mass values exist only in the host's handle table;
 *                 SetEmptyMass->GetEmptyMass proves host-side mutation.
 *   mfd_slot_entry fetches the fake ??_7MFD2@@6B@ vtable through the
 *                 bk_vtbl_addr accessor and calls every slot with a
 *                 fabricated `this` — every slot is an RPC thunk.
 *   mfd_entry     real-PylonMFD driver, see class_probe_c.c. */
#include <windows.h>

/* printf via msvcrt would drag libmingwex + its CRT-init needs into a
   NOENTRY DLL; broker_probe.c set the precedent — tiny WriteFile writer. */
static void outs(const char *s)
{
    DWORD n = 0, w;
    while (s[n]) n++;
    WriteFile(GetStdHandle(-11), s, n, &w, 0);
}
static void putdig(unsigned v)
{
    char b[12]; int i = 11, n = 0;
    b[i] = 0;
    if (!v) b[--i] = '0';
    while (v) { b[--i] = (char)('0' + v % 10); v /= 10; }
    while (i < 11) { char c = b[i++]; WriteFile(GetStdHandle(-11), &c, 1, &n, 0); }
}
static void putfix(double v)      /* %.4f for non-negative small magnitudes */
{
    unsigned ip = (unsigned)v, fp = (unsigned)((v - (double)ip) * 10000.0 + 0.5);
    int k, pad; char c;
    putdig(ip);
    WriteFile(GetStdHandle(-11), ".", 1, &k, 0);
    for (pad = 1000; pad >= 1; pad /= 10) {
        c = (char)('0' + (fp / pad) % 10);
        WriteFile(GetStdHandle(-11), &c, 1, &k, 0);
    }
}

/* thiscall member: this in ECX. gcc i386 models it via fastcall-style
   first arg; a plain indirect call with ecx-loaded `this` is what the
   thunks below do, so model it here the same way with inline asm. */
typedef struct VFAKE { const void **vt; double f0; double f8; } VFAKE;

static double __attribute__((thiscall)) m0_impl(void *self)
{
    (void)self;
    return 3.25;
}
static double __attribute__((thiscall)) m1_impl(void *self)
{
    return ((VFAKE *)self)->f8;
}

/* call [vtable+4*idx] with this in ECX, exactly what a brokered per-slot
   thunk does client-side; result via ST(0) into a double. */
static double vt_call(void *obj, const void **vt, int idx)
{
    double r;
    __asm__ volatile(
        "movl %1, %%ecx\n\t"
        "call *%3\n\t"
        "fstpl %0"
        : "=m"(r)
        : "r"(obj), "0"(r), "r"(vt[idx])
        : "eax", "edx", "ecx", "memory", "cc");
    return r;
}

__declspec(dllexport) int class_entry(void)
{
    static const void *vt[2];
    static VFAKE obj;
    vt[0] = (const void *)m0_impl;
    vt[1] = (const void *)m1_impl;
    obj.vt = vt;
    obj.f8 = 7.50;
    double a = vt_call(&obj, vt, 0);
    double b = vt_call(&obj, vt, 1);
    outs("THISCALL m0="); putdig((unsigned)(a * 100));
    outs(" m1="); putdig((unsigned)(b * 100)); outs("\n");
    return (a == 3.25 && b == 7.50) ? 7 : 1;
}

/* ---- brokered VESSEL thiscall members (thunks in class_probe_t.s) ----
 * thiscall declarations = the native MSVC call shape: this in ECX, stack
 * args pushed, callee pops the declared args (the stub-side wrappers in
 * genbroker.py balance that ledger exactly). */
extern void *bp_focus(void);
extern double __attribute__((thiscall)) vm_getmass(void *self);
extern double __attribute__((thiscall)) vm_getempty(void *self);
extern void __attribute__((thiscall)) vm_setempty(void *self, double v);
extern char *__attribute__((thiscall)) vm_classname(void *self);

__declspec(dllexport) int vessel_entry(void)
{
    char clsbuf[16];
    void *h = bp_focus();
    double mass = vm_getmass(h);
    double empty = vm_getempty(h);
    char *cls = vm_classname(h);
    int ci;
    /* hand copy: importing strncpy (msvcrt->ucrtbase forwarder) breaks
       wine-8 wow64 binding of ALL imports in the loader pass (measured) */
    for (ci = 0; ci < 15 && cls[ci]; ci++) clsbuf[ci] = cls[ci];
    clsbuf[ci] = 0;
    vm_setempty(h, 777.25);
    double empty2 = vm_getempty(h);
    outs("VESSELRT h="); putdig((unsigned)(size_t)h);
    outs(" mass="); putfix(mass);
    outs(" empty="); putfix(empty);
    outs(" cls="); outs(clsbuf);
    outs(" empty2="); putfix(empty2); outs("\n");
    return 7;
}

/* ---- fake ??_7MFD2@@6B@ slot sweep ----
 * accessor via plain C extern: gcc binds the implib's __imp__ slot
 * correctly; `jmp "__imp__X"` from gas lands on the data slot itself
 * (measured: page fault on execute at the returned "vtable").          */
extern unsigned bk_vtbl_addr_113(void);

__declspec(dllexport) int mfd_slot_entry(void)
{
    const unsigned *vt = (const unsigned *)(size_t)bk_vtbl_addr_113();
    int i;
    if (!vt) return 1;
    for (i = 0; i < 20; i++) {
        unsigned dummy, flag = (i == 1);
        /* native caller contract per slot: slot 1 is the deleting dtor,
         * called with a delete-flag the callee pops (ret $4); every other
         * slot pops nothing. Push the flag always, keep it for slot 1's
         * callee-pop, reclaim it elsewhere — frame stays balanced either
         * way (unbalanced here = the crash signature we bisected). */
        __asm__ volatile(
            "pushl $0\n\t"
            "movl %2, %%ecx\n\t"
            "call *%1\n\t"
            "testl %3, %3\n\t"
            "jnz 1f\n\t"               /* dtor slot: callee popped it */
            "addl $4, %%esp\n\t"
            "1:\n\t"
            : "=a"(dummy)
            : "r"(vt[i]), "r"(0xC0FFEEu), "r"(flag)
            : "ecx", "edx", "memory", "cc");
        outs("MFDPROBE slot"); putdig((unsigned)i); outs(" ok\n");
    }
    return 7;
}
