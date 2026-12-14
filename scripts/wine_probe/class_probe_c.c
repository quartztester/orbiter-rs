/* Issue #33 tier-2 slot-survival driver (built into class_probe.dll).
 * Drives the REAL PylonMFD.dll deeper than InitModule against the brokered
 * Orbiter.exe. PylonMFD!InitModule(spec) builds a mode spec on its stack
 * (disasm 0x10004eb0: [name, 0x19, 0, clbk] then registerMFDMode(&spec));
 * our brokered registerMFDMode (tier-D SPEC_CAPTURE) stores the spec
 * address in the in-process client. We fetch it, locate the clbk dword by
 * "pointer inside PylonMFD's image" (no layout guessing), and fire the
 * create action (4) exactly like Orbiter's MFD machinery would.
 * Every survived step prints an MFDPROBE line; the first missing line is
 * the death point, and the server trace gives the exact last symbol.
 * shortcut: single-shot, no SEH (posix-threads mingw); a crash = the
 * harness reports EXIT instead of CALL_OK, which IS the measurement. */
#include <windows.h>

typedef struct {
    DWORD cb;
    void *lpBaseOfDll;
    DWORD SizeOfImage;
    void *EntryPoint;
} MY_MODULEINFO;
typedef int (*GMI)(HANDLE, HMODULE, MY_MODULEINFO *, DWORD);

extern unsigned int bk_last_spec(void);   /* broker_client.c (exe import) */
extern unsigned int bk_last_spec_bytes(void *dst, unsigned int cap);

typedef void *(*MFDFUNC)(void *, void *, void *, int);

/* CRT-free output: printf drags libmingwex + CRT init into a DLL that
   never runs the CRT startup; WriteFile+hand hex keeps the link minimal.
   fmt chars: 'x' = u32 hex, 'd' = u32 dec; everything else verbatim. */
static void puthex(unsigned v)
{
    static const char hx[] = "0123456789abcdef";
    char b[10] = "0x????????";
    int i;
    for (i = 7; i >= 0; i--) { b[2 + i] = hx[v & 0xf]; v >>= 4; }
    WriteFile(GetStdHandle(-11), b, 10, &(DWORD){0}, 0);
}
static void putdec(unsigned v)
{
    char b[10], s[11]; int i = 10, n = 0;
    if (!v) b[--i] = '0';
    while (v) { b[--i] = '0' + v % 10; v /= 10; }
    while (i < 10) s[n++] = b[i++];
    WriteFile(GetStdHandle(-11), s, n, &(DWORD){0}, 0);
}
static void put(const char *fmt, unsigned a, unsigned b, unsigned c)
{
    HANDLE h = GetStdHandle(-11);
    const char *s = fmt; unsigned *arg = &a;
    unsigned dummy = 0; (void)dummy;
    while (*fmt) {
        const char *e = fmt;
        while (*e && *e != 'x' && *e != 'd') e++;
        if (e != fmt) WriteFile(h, fmt, (DWORD)(e - fmt), &(DWORD){0}, 0);
        if (!*e) break;
        if (*e == 'x') puthex(*arg); else putdec(*arg);
        if (arg == &a) arg = &b; else if (arg == &b) arg = &c;
        fmt = e + 1;
    }
    (void)s;
}

__declspec(dllexport) int mfd_entry(void)
{
    HMODULE m;
    unsigned int specimg[16];
    unsigned int spec, *sw, lo, hi, clbkv = 0;
    MFDFUNC clbk;
    void *obj, *dummy;
    GMI gmi;
    int i;

    m = LoadLibraryA("PylonMFD.dll");
    if (!m) { put("MFDPROBE load err=" "x\012", GetLastError(), 0, 0); return 1; }
    /* wine-8 wow64 K32GetModuleInformation serves a bogus base/size
       (measured: base 0xe000) — read the in-memory PE headers directly. */
    {
        unsigned char *b = (unsigned char *)m;
        unsigned lf = *(unsigned *)(b + 0x3C);          /* e_lfanew */
        hi = (unsigned)(size_t)m + *(unsigned *)(b + lf + 24 + 56); /* SizeOfImage */
    }
    lo = (unsigned int)(size_t)m;
    put("MFDPROBE image=[" "x,x)\012", lo, hi, 0);
    {
        int (__cdecl *init)(void *) =
            (int (__cdecl *)(void *))GetProcAddress(m, "InitModule");
        put("MFDPROBE init=" "x\012", (unsigned)(size_t)init, 0, 0);
        if (!init) return 3;
        init(NULL);
        /* literal write: put() consumes 'd'/'x' as placeholders and the
           line contains a 'd' ("survived") — WriteFile keeps it verbatim */
        WriteFile(GetStdHandle(-11), "MFDPROBE survived InitModule\n", 29,
                  &(DWORD){0}, 0);
    }
    /* the registering call's stack is dead now; scan the snapshot the
     * client kept at capture time (broker_client.c bk_spec_call) */
    if (!bk_last_spec_bytes(specimg, sizeof specimg)) return 4;
    put("MFDPROBE spec=" "x\012", bk_last_spec(), 0, 0);
    sw = specimg;
    for (i = 0; i < 16; i++)          /* scan 64 bytes of spec for clbk */
        if (sw[i] > lo && sw[i] < hi) { clbkv = sw[i]; break; }
    put("MFDPROBE clbk@+" "x=x\012", 4 * i, clbkv, 0);
    if (!clbkv) return 5;
    clbk = (MFDFUNC)(size_t)clbkv;
    dummy = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, 0x200);
    {   /* MFD_PARAM{ client, VESSEL* }: ctor site 0x10004c04 reads both;
         * VESSEL* = host handle 1 (the ISS record) */
        unsigned int p[2];
        p[0] = (unsigned int)(size_t)dummy;
        p[1] = 1;
        obj = clbk(NULL, p, NULL, 4);
        put("MFDPROBE clbk-create obj=" "x\012", (unsigned)(size_t)obj, 0, 0);
    }
    return 7;
}
