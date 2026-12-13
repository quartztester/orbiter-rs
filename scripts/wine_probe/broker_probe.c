/* Broker probe fixture (issue #32): a classic-style PE32 addon DLL whose
 * Orbiter.exe imports are served LIVE by the legacy_broker host over TCP.
 * Linked against Orbiter.lib (dlltool from orbiter.def, NO --kill-at, so
 * the import symbols keep the exact decorated names declared here).
 * Runs via loadprobe32.exe <dll> call broker_entry. Output goes through
 * WriteFile on the process stdout: no CRT under the /NOENTRY lld link, and
 * the bytes still land in the container's captured stdout.
 * Build in the wine32mgw:probe container (see legacy_broker_probe.rs).
 */
#include <windows.h>

/* bp_* shims live in broker_probe_thunks.s (hand asm): gas rejects the
 * unquoted '?' gcc emits for asm-label-named declarations. */
extern int bp_version(void);
extern double bp_simtime(void);
extern void *bp_focus(void);
extern void bp_name(void *h, char *buf, int len);


static void out(const char *s)
{
    DWORD n = 0;
    while (s[n])
        n++;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), s, n, &n, 0);
}

static void out_val(const char *tag, unsigned v)
{
    char b[64];
    char *p = b + sizeof(b);
    *--p = 0;
    if (!v)
        *--p = '0';
    while (v) {
        *--p = (char)('0' + v % 10);
        v /= 10;
    }
    out(tag);
    out(p);
    out("\n");
}

/* f64 -> decimal with 12 fractional digits (ms-precision => two calls in
 * a row differ in the last digits; proves a LIVE host, not a baked stub). */
static void out_f64(const char *tag, double x)
{
    char b[64];
    char *p = b + sizeof(b);
    unsigned ip = (unsigned)x;
    unsigned fp;
    int i;
    *--p = 0;
    x -= (double)ip;
    fp = (unsigned)(x * 1e12 + 0.5);
    for (i = 0; i < 12; i++) {
        *--p = (char)('0' + fp % 10);
        fp /= 10;
    }
    *--p = '.';
    if (!ip)
        *--p = '0';
    while (ip) {
        *--p = (char)('0' + ip % 10);
        ip /= 10;
    }
    out(tag);
    out(p);
    out("\n");
}

int broker_entry(void)
{
    char name[64];
    double t0, t1;
    void *focus;
    out("BROKER version=");
    out_val("", (unsigned)bp_version());
    t0 = bp_simtime();
    t1 = bp_simtime();
    out_f64("BROKER simtime0=", t0);
    out_f64("BROKER simtime1=", t1);
    focus = bp_focus();
    out_val("BROKER focus=", (unsigned)(size_t)focus);
    name[0] = 0;
    bp_name(focus, name, (int)sizeof(name));
    out("BROKER name=");
    out(name);
    out("\n");
    return 0;
}
