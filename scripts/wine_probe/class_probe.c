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
static void puthexw(unsigned v)   /* 0x%08x without CRT */
{
    static const char hx[] = "0123456789abcdef";
    char b[11] = "0x????????\0";
    int i;
    for (i = 7; i >= 0; i--) { b[2 + i] = hx[v & 0xf]; v >>= 4; }
    WriteFile(GetStdHandle(-11), b, 10, &(DWORD){0}, 0);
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

/* ---- issue #34 tier E: REVERSE-call fixtures ----
 * rev_entry registers a fake MFDMODESPECEX (vendored layout, vendored
 * include2024/OrbiterAPI.h:1600: {char *name; DWORD key; void *context;
 * {name,key,context,msgproc}) whose msgproc is rev_msgproc IN THIS DLL. The host then
 * REVERSE-calls rev_msgproc with OAPI_MSG_MFD_OPENEDEX: the msgproc
 * derefs the MFDMODEOPENSPEC the host heap-allocated (write op) and runs
 * the BROKERED ??0MFD@@ ctor on a static object -> exercises S1
 * (roundtrip) + S2 (base fields + tagged handle) in one flow. spec+4
 * doubles as a thiscall-target hook: the host reverse-calls the pointer
 * there with ECX set (real specs hold a key code and skip). */
extern unsigned bk_mfd(void);                    /* Orbiter.exe (ctor tag) */
extern unsigned bk_ctor_probe(unsigned obj, unsigned w, unsigned h, unsigned pv);
extern int bk_spec_1066(unsigned spec);

static unsigned openshim[3] __attribute__((section(".data")));
static unsigned char rev_obj[64];
static unsigned msgproc_calls, last_action, last_mfdnum;

static int rev_msgproc(unsigned msg, unsigned mfd, void *wparam, void *lparam)
{
    unsigned *os = wparam ? (unsigned *)wparam : openshim;
    msgproc_calls++;
    last_action = msg;
    last_mfdnum = mfd;
    if (msg == 4 /* OAPI_MSG_MFD_OPENEDEX */) {
        /* ecx=this discipline (tier-D): thiscall-typed pointer to the
         * brokered ??0MFD@@ thunk — gcc loads ECX, pushes (w,h,vessel),
         * callee pops 12, exactly like the MSVC ctor call sites        */
        bk_ctor_probe((unsigned)(size_t)rev_obj, os[0], os[1],
                      (unsigned)(size_t)lparam);
        return (int)(size_t)rev_obj;
    }
    return 0;
}

/* thiscall reverse target: this in ECX, stack arg, callee pops 4 */
static unsigned __attribute__((thiscall)) rev_cb2(void *self, unsigned a)
{
    return (unsigned)(size_t)self + a;
}

/* host reverse targets must be DLL exports: expose both */
__declspec(dllexport) int rev_msgproc_x(unsigned m, unsigned f, void *w, void *l)
{ return rev_msgproc(m, f, w, l); }
__declspec(dllexport) unsigned __attribute__((thiscall)) rev_cb2_x(void *s, unsigned a)
{ return rev_cb2(s, a); }

__declspec(dllexport) int rev_entry(void)
{
    unsigned spec[12];
    int i;
    unsigned h;
    unsigned *o = (unsigned *)rev_obj;
    for (i = 0; i < 12; i++) spec[i] = 0;
    /* pre-seed the MFDMODEOPENSPEC the host will point wparam at:
       {w, h, spec} at a fixed address in THIS dll's .data */
    openshim[0] = 464; openshim[1] = 272; openshim[2] = 0;
    spec[0] = (unsigned)(size_t)"REVTEST";  /* name   +0  */
    spec[1] = (unsigned)(size_t)rev_cb2_x;  /* key +4 = thiscall test target */
    spec[2] = 0;                            /* ctx    +8  */
    spec[3] = (unsigned)(size_t)rev_msgproc_x;      /* msgproc +12 */
    h = (unsigned)bk_spec_1066((unsigned)(size_t)spec);
    outs("REVPROBE mode="); putdig(h);
    outs(" calls="); putdig(msgproc_calls);
    outs(" msg="); putdig(last_action);
    outs(" handle="); putdig(bk_mfd());
    outs(" w="); putdig(o[1]);
    outs(" h="); putdig(o[2]);
    outs(" W="); putdig(o[3]);
    outs(" H="); putdig(o[4]);
    outs(" pv="); putdig(o[5]);
    outs(" cb2="); putdig(rev_cb2((void *)0xC0FFEEu, 7));
    outs("\n");
    return (msgproc_calls == 1 && last_action == 4 && o[1] == 464
            && o[2] == 272 && o[5] == 1 && bk_mfd() == ((unsigned)(size_t)rev_obj | 0x80000000u))
        ? 7 : 1;
}

/* ---- issue #34 slice-B S3: draw-capture mechanism ----
 * draw_entry: make a 464x272 32bpp top-down DIB section (CreateDIBSection,
 * dims = broker MFD_DEFAULT_W/H, the same dims the OPENEDEX spec carries),
 * hand its HDC + this draw callback to the HOST, which REVERSE-thiscalls
 * draw_cb_x(this, hdc) through the rev channel; then upload the surface
 * back in 1KB RPC chunks. Host writes the BMP at ORBITER_BROKER_OUT.
 * The callback is the OWN-FIXTURE painter (honest mechanism proof: proves
 * reverse-thiscall draw dispatch + pixel roundtrip end to end; Pylon's own
 * Update(HDC) runs through the identical channel once S2 keeps it alive). */
extern unsigned bk_draw_request(unsigned addr, unsigned ecxv,
                                unsigned hdc, unsigned w, unsigned h);
extern unsigned bk_draw_send(unsigned offset, const unsigned char *d,
                             unsigned len);

#define DRAW_W 464
#define DRAW_H 272

__declspec(dllexport) void __attribute__((thiscall)) draw_cb_x(void *self,
                                                               void *hdc)
{
    unsigned i, j;
    (void)self;
    for (i = 0; i < 20; i++)
        for (j = 0; j < 17; j++) {
            RECT r;
            HBRUSH br;
            r.left = (LONG)(i * 24); r.top = (LONG)(j * 16);
            r.right = r.left + 20;   r.bottom = r.top + 12;
            br = CreateSolidBrush(RGB((BYTE)(i * 12), (BYTE)(255 - j * 12),
                                      (BYTE)((i + j) * 7)));
            FillRect((HDC)hdc, &r, br);
            DeleteObject(br);
        }
}

__declspec(dllexport) int draw_entry(void)
{
    BITMAPINFO bi;
    unsigned *u = (unsigned *)&bi;
    HDC mem, screen;
    HBITMAP bmp, old;
    void *bits = 0;
    unsigned char *b;
    unsigned i, need, nonblack = 0;

    for (i = 0; i < 14; i++) u[i] = 0;
    bi.bmiHeader.biSize = 40;
    bi.bmiHeader.biWidth = DRAW_W;
    bi.bmiHeader.biHeight = -DRAW_H;       /* top-down: matches the BMP */
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    screen = CreateCompatibleDC(0);
    bmp = CreateDIBSection(0, &bi, 0 /*DIB_RGB_COLORS*/, &bits, 0, 0);
    mem = CreateCompatibleDC(0);
    old = (HBITMAP)SelectObject(mem, bmp);
    (void)screen; (void)old;
    if (!bmp || !bits) { outs("DRAWPROBE dib fail\n"); return 1; }
    if (!bk_draw_request((unsigned)(size_t)draw_cb_x, 0xC0FFEEu,
                         (unsigned)(size_t)mem, DRAW_W, DRAW_H)) {
        outs("DRAWPROBE request died\n");
        return 1;
    }
    need = DRAW_W * DRAW_H * 4;
    b = (unsigned char *)bits;
    for (i = 0; i < need; i += 4)
        if (b[i] || b[i + 1] || b[i + 2]) nonblack++;
    outs("DRAWPROBE painted nonblack="); putdig(nonblack);
    outs(" bytes="); putdig(need);
    if (!bk_draw_send(0, b, need)) { outs(" UPLOAD_DIED\n"); return 1; }
    outs(" upload=ok\n");
    return (nonblack > 500) ? 7 : 1;
}

/* ---- issue #34 slice C: REAL Pylon pixels ----
 * pyupd_entry: InitModule under BROKER_MFDOPEN lets the host reverse-open
 * construct the live PylonMFD (bk_mfd() = tagged handle). Read its OWN
 * vtable in-process, reverse-thiscall the host-chosen slot through the
 * proven S3 DRAW channel, upload the DIB twice: the host flips the focus
 * record between frames, so the two BMPs must differ pixel-wise.
 * Slot id comes from $PYUPD_SLOT (default 1). Measured slot map of the
 * PylonMFD2010 vtable @ pylonmfd+0x6708 (RTTI-confirmed .?AVPylonMFD2010):
 * 0 dtor(+0x2f00) | 1 Update(HDC) (+0x3b20: all 21 print() call sites,
 * AttachmentCount/GetEmptyMass RPC pattern = pylonmfd.cpp:453) | 2 ctor-ish
 * (+0x4b30) | 3 MFD::ConsumeKeyImmediate base | 4 ConsumeButton(+0x4c40,
 * 12-case switch; live-called with an HDC: returns false, no paint, clean)
 * | 5 ButtonLabel | 6 ButtonMenu | 7 WriteStatus(oapiWriteScenario) |
 * 8 ReadStatus svc(+0x2740, scenario-read) | 9 StoreStatus base | 10
 * RecallStatus base. */
extern unsigned bk_mfd(void);

__declspec(dllexport) int pyupd_entry(void)
{
    HMODULE m;
    int (__cdecl *init)(void *);
    unsigned obj, *vt, fn, slot;
    char eb[8];
    DWORD en, i;
    BITMAPINFO bi;
    unsigned *u = (unsigned *)&bi;
    HDC mem;
    HBITMAP bmp;
    void *bits = 0;
    unsigned char *b;
    unsigned nonblack, need;
    int frame, rc = 7;

    m = LoadLibraryA("PylonMFD.dll");
    if (!m) { outs("PYUPD load fail\n"); return 1; }
    init = (int (__cdecl *)(void *))GetProcAddress(m, "InitModule");
    if (!init) { outs("PYUPD no InitModule\n"); return 3; }
    init(NULL); /* host open flow constructs the object here */
    obj = bk_mfd();
    if (obj & 0x80000000u) obj &= ~0x80000000u;
    if (obj < 0x10000) { outs("PYUPD no live obj\n"); return 2; }
    vt = *(unsigned **)(size_t)obj;
    en = GetEnvironmentVariableA("PYUPD_SLOT", eb, sizeof eb);
    slot = 1;
    if (en) { slot = 0; for (i = 0; i < en && eb[i] >= '0' && eb[i] <= '9'; i++) slot = slot * 10 + (unsigned)(eb[i] - '0'); }
    fn = vt[slot];
    outs("PYUPD obj="); puthexw(obj); outs(" vt="); puthexw((unsigned)(size_t)vt);
    outs(" slot="); putdig(slot); outs(" fn="); puthexw(fn); outs("\n");
    for (i = 0; i < 14; i++) u[i] = 0;
    bi.bmiHeader.biSize = 40;
    bi.bmiHeader.biWidth = DRAW_W;
    bi.bmiHeader.biHeight = -DRAW_H;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    need = DRAW_W * DRAW_H * 4;
    for (frame = 0; frame < 2; frame++) {
        if (bits) { VirtualFree(bits, 0, 0x8000 /*MEM_RELEASE*/); bits = 0; }
        mem = CreateCompatibleDC(0);
        bmp = CreateDIBSection(0, &bi, 0, &bits, 0, 0);
        if (!bmp || !bits) { outs("PYUPD dib fail\n"); return 4; }
        SelectObject(mem, bmp);
        if (!bk_draw_request(fn, obj, (unsigned)(size_t)mem, DRAW_W, DRAW_H)) {
            outs("PYUPD req died frame "); putdig((unsigned)frame); outs("\n");
            return frame ? 5 : 6; /* 6 = died before ANY frame */
        }
        b = (unsigned char *)bits;
        for (i = nonblack = 0; i < need; i += 4)
            if (b[i] || b[i + 1] || b[i + 2]) nonblack++;
        outs("PYUPD f="); putdig((unsigned)frame);
        outs(" nonblack="); putdig(nonblack);
        if (!bk_draw_send(0, b, need)) { outs(" UPLOAD_DIED\n"); rc = 8; break; }
        outs(" up=ok\n");
        if (frame == 0 && nonblack == 0) rc = 7; /* blank frame still measurable */
    }
    outs(rc == 7 ? "PYUPD done\n" : "PYUPD upload died\n");
    return rc;
}
