/* Broker client: generated Orbiter.exe thunks -> live Rust host (issue #32).
 * One persistent TCP connection to 127.0.0.1:$ORBITER_BROKER_PORT (default
 * 49712); binary packets little-endian:
 *   request u32 ordinal | u32 len | payload (nslots * u32)
 *   reply   u32 len | payload (0 / 4 / 8 scalar bytes, or raw name bytes)
 * Runs INSIDE the wine process, so scalar slots were marshalled from the
 * addon's own stack. Connection dies -> every call answers the defer magic
 * 0xDEFE17 (host-side log then just stops growing; honest, not fake).
 */
#include <winsock2.h>
#include <windows.h>
#include <stdlib.h>
#include <string.h>
#include "broker_client.h"

#define BROKER_DEFER_MAGIC 0xDEFE17u

static SOCKET g_sock = INVALID_SOCKET;
static unsigned char g_reply[512];
static unsigned g_reply_len;

static int rd_exact(unsigned char *p, unsigned n)
{
    while (n) {
        int r = recv(g_sock, (char *)p, (int)n, 0);
        if (r <= 0)
            return 0;
        p += r;
        n -= (unsigned)r;
    }
    return 1;
}

static int wr_exact(const unsigned char *p, unsigned n)
{
    while (n) {
        int r = send(g_sock, (const char *)p, (int)n, 0);
        if (r <= 0)
            return 0;
        p += r;
        n -= (unsigned)r;
    }
    return 1;
}

static int ensure_connected(void)
{
    struct sockaddr_in sa;
    WSADATA wsa;
    const char *p;
    u_long one = 1;
    if (g_sock != INVALID_SOCKET)
        return 1;
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0)
        return 0;
    g_sock = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (g_sock == INVALID_SOCKET)
        return 0;
    memset(&sa, 0, sizeof(sa));
    sa.sin_family = AF_INET;
    /* ORBITER_BROKER_HOST: reach the host broker from inside a container
     * (docker bridge gw); unset keeps the 127.0.0.1 default. */
    p = getenv("ORBITER_BROKER_HOST");
    if (p && *p)
        sa.sin_addr.s_addr = inet_addr(p);
    else
        sa.sin_addr.s_addr = htonl(0x7f000001);

    p = getenv("ORBITER_BROKER_PORT");
    sa.sin_port = htons((unsigned short)(p ? atoi(p) : 49712));
    if (connect(g_sock, (struct sockaddr *)&sa, sizeof(sa)) != 0) {
        closesocket(g_sock);
        g_sock = INVALID_SOCKET;
        return 0;
    }
    setsockopt(g_sock, IPPROTO_TCP, TCP_NODELAY, (char *)&one, sizeof(one));
    return 1;
}

static void drop(void)
{
    if (g_sock != INVALID_SOCKET) {
        closesocket(g_sock);
        g_sock = INVALID_SOCKET;
    }
}

/* ---- tier E (issue #34 S1): REVERSE calls — host executes addon-code
 * pointers inside this wine process (MFDMODESPECEX.msgproc et al.).
 * Same socket, frames distinguished by sentinel reply/request lengths:
 *   server->client reverse request: u32 0xFFFFFFFF | u32 plen | LE u32
 *       words [addr, flags, ecx, nargs, args...]
 *       flags bit0 = thiscall (callee pops args), bit1 = memory-read op
 *   client->server reverse reply:   u32 0xFFFFFFFE | u32 plen | words
 *       call: [eax, double(st0) lo, hi]; read: [dwords...]
 * While any request is in flight the reply reader transparently services
 * reverse requests (addon code may itself make broker RPCs — nested). */
#define BK_REV_REQ   0xFFFFFFFFu
#define BK_REV_REPLY 0xFFFFFFFEu

static unsigned rev_dispatch(unsigned addr, unsigned ecxv,
                             unsigned nargs, const unsigned *argv, double *std0)
{
    register unsigned rtar asm("eax") = addr;
    /* pinned locals (NO %ebx: PIC register under mingw -fPIC DLL):
     * EAX=target, ECX=this, EDX=count, EDI=argv, ESI=entry-ESP carried
     * across the call. The asm pushes the args (shifting every
     * esp-relative address, ours included); the epilogue restores esp
     * from esi — that cleans the arg area identically for cdecl (we pop)
     * and thiscall (callee popped), so the thiscall variant is exactly
     * "ECX = this". No %ebp use: the memory outputs stay addressable. */
    register unsigned rcx asm("ecx") = ecxv;
    register unsigned rdx asm("edx") = nargs;
    register unsigned rdi asm("edi") = (unsigned)(size_t)argv;
    register unsigned restk asm("esi");
    __asm__ volatile(
        "movl  %%esp, %%esi\n\t"
        "testl %%edx, %%edx\n\t"
        "jz 2f\n"
        "1:\n\t"
        "decl %%edx\n\t"
        "pushl (%%edi,%%edx,4)\n\t"
        "jnz 1b\n"
        "2:\n\t"
        "call  *%%eax\n\t"
        /* x87 return register: spill ST(0), reset the FPU (a cdecl callee
         * may never have used it), reload; the fstpl lands post-restore */
        "subl  $12, %%esp\n\t"
        "fstpt (%%esp)\n\t"
        "finit\n\t"
        "fldt  (%%esp)\n\t"
        "movl  %%esi, %%esp\n\t"
        "fstpl %[std]\n\t"
        : "+a"(rtar), [std] "=m"(*std0), "=&S"(restk)
        : "c"(rcx), "d"(rdx), "D"(rdi)
        : "memory", "cc");
    return rtar;
}

/* execute one reverse frame; reply is framed back on g_sock.
 * flags: bit0 thiscall (ecx=this; logged + ECX-set above),
 *        bit1 memory-read op  (ecxv=source addr, nargs dwords),
 *        bit2 memory-write op (heap-alloc, args = data, eax = new ptr) */
static void rev_run(const unsigned *p, unsigned nwords)
{
    unsigned addr, flags, ecxv, nargs, eax, i, nout;
    unsigned rp[3 + 64];
    double std0 = 0.0;
    unsigned rlen;
    if (nwords < 4)
        return;
    addr = p[0]; flags = p[1]; ecxv = p[2]; nargs = p[3];
    if (nargs > 64)
        nargs = 64;
    if (4 + nargs > nwords)
        nargs = nwords > 4 ? nwords - 4 : 0;
    if (flags & 2u) {               /* read op: ecxv=src, args[0]=count */
        const unsigned *src = (unsigned *)(size_t)ecxv;
        unsigned cnt = nwords > 4 ? p[4] : nargs;
        if (cnt > 63)
            cnt = 63;
        rp[0] = 0xC0DEu;            /* provenance tag */
        for (i = 0; i < cnt; i++)
            rp[1 + i] = src[i];
        nout = 1 + cnt;
    } else if (flags & 4u) {        /* write op */
        unsigned *dst = (unsigned *)HeapAlloc(GetProcessHeap(), 0, nargs * 4);
        for (i = 0; i < nargs; i++)
            dst[i] = p[4 + i];
        rp[0] = (unsigned)(size_t)dst;
        nout = 1;
    } else {
        eax = rev_dispatch(addr, ecxv, nargs, p + 4, &std0);
        rp[0] = eax;
        rp[1] = (unsigned)((*(unsigned long long *)&std0) & 0xffffffffu);
        rp[2] = (unsigned)(*(unsigned long long *)&std0 >> 32);
        nout = 3;
    }
    rlen = 4 * nout;
    {
        unsigned hdr[2] = { BK_REV_REPLY, rlen };
        if (!wr_exact((unsigned char *)hdr, 8)) { drop(); return; }
        for (i = 0; i < rlen; i += 4) {
            unsigned char w[4];
            unsigned j, word = rp[i / 4];
            for (j = 0; j < 4; j++)
                w[j] = (unsigned char)(word >> (8 * j));
            if (!wr_exact(w, 4)) { drop(); return; }
        }
    }
}

/* Read one reply header; reverse requests are serviced inline, so the
 * value returned is always the actual RPC reply length. */
static int rd_reply_len(unsigned *len)
{
    unsigned char hdr[4];
    for (;;) {
        unsigned plen;
        if (!rd_exact(hdr, 4))
            return 0;
        *len = hdr[0] | (hdr[1] << 8) | (hdr[2] << 16) | ((unsigned)hdr[3] << 24);
        if (*len != BK_REV_REQ)
            return 1;
        if (!rd_exact(hdr, 4))
            return 0;
        plen = hdr[0] | (hdr[1] << 8) | (hdr[2] << 16) | ((unsigned)hdr[3] << 24);
        if (plen > 4096)
            return 0;
        {   /* payload: static scratch (single-threaded client; a 4K
             * stack buffer would drag ___chkstk_ms into the link) */
            static unsigned char buf[4096];
            unsigned n = plen / 4;
            if (!rd_exact(buf, plen))
                return 0;
            rev_run((unsigned *)buf, n);
        }
    }
}

unsigned int bk_call(unsigned int ordinal, unsigned int nslots,
                     const unsigned int *slots)
{
    unsigned char hdr[8];
    unsigned i;
    g_reply_len = 0;
    if (!ensure_connected())
        return BROKER_DEFER_MAGIC;
    hdr[0] = (unsigned char)ordinal;        /* LE u32 ordinal */
    hdr[1] = (unsigned char)(ordinal >> 8);
    hdr[2] = (unsigned char)(ordinal >> 16);
    hdr[3] = (unsigned char)(ordinal >> 24);
    hdr[4] = (unsigned char)(nslots * 4);         /* slice-B: full LE u32 */
    hdr[5] = (unsigned char)(nslots * 4 >> 8);
    hdr[6] = (unsigned char)(nslots * 4 >> 16);
    hdr[7] = (unsigned char)(nslots * 4 >> 24);
    if (!wr_exact(hdr, 8)) { drop(); return BROKER_DEFER_MAGIC; }
    for (i = 0; i < nslots; i++) {
        unsigned char w[4];
        w[0] = (unsigned char)slots[i];
        w[1] = (unsigned char)(slots[i] >> 8);
        w[2] = (unsigned char)(slots[i] >> 16);
        w[3] = (unsigned char)(slots[i] >> 24);
        if (!wr_exact(w, 4)) { drop(); return BROKER_DEFER_MAGIC; }
    }
    if (!rd_reply_len(&g_reply_len)) { drop(); return BROKER_DEFER_MAGIC; }
    if (g_reply_len > sizeof(g_reply)) { drop(); return BROKER_DEFER_MAGIC; }
    if (g_reply_len && !rd_exact(g_reply, g_reply_len)) {
        drop();
        return BROKER_DEFER_MAGIC;
    }
    if (g_reply_len >= 4)
        return g_reply[0] | (g_reply[1] << 8) | (g_reply[2] << 16) |
               ((unsigned)g_reply[3] << 24);
    return 0;
}

double bk_retd(void)
{
    double v = 0.0;
    if (g_reply_len >= 8)
        memcpy(&v, g_reply, 8);
    return v;
}

float bk_retf(void)
{
    float v = 0.0f;
    if (g_reply_len >= 4)
        memcpy(&v, g_reply, 4);
    return v;
}

void bk_name_call(unsigned int ordinal, unsigned int handle,
                  unsigned int bufcap, char *buf)
{
    unsigned int slots[2];
    unsigned int n;
    slots[0] = handle;
    slots[1] = bufcap;
    n = bk_call(ordinal, 2, slots);         /* n unused for name tier */
    (void)n;
    if (!buf || bufcap == 0)
        return;
    n = g_reply_len < bufcap - 1 ? g_reply_len : bufcap - 1;
    memcpy(buf, g_reply, n);
    buf[n] = 0;
}

unsigned int bk_putd(unsigned int *slot, double v)
{
    memcpy(slot, &v, 8);
    return 2;
}

unsigned int bk_putf(unsigned int *slot, float v)
{
    memcpy(slot, &v, 4);
    return 1;
}

/* ---- tier D (issue #33 class ABI) ---- */

static char g_str[512];          /* persistent copy of the last reply */
static unsigned char g_dbl[8];
static unsigned int g_last_spec; /* last MFDMODESPEC address captured */
/* the spec lives on the registering call's stack and is dead by the time
 * a driver can read it — snapshot the bytes at capture time (same process) */
static unsigned char g_spec_bytes[1024];
static unsigned g_spec_len;

unsigned int bk_last_spec(void)
{
    return g_last_spec;
}

unsigned int bk_last_spec_bytes(void *dst, unsigned int cap)
{
    unsigned n = g_spec_len < cap ? g_spec_len : cap;
    memcpy(dst, g_spec_bytes, n);
    return n;
}

unsigned int bk_class_call(unsigned int sid, const unsigned int *frame,
                           unsigned int nslots)
{
    unsigned int r = bk_call(sid, nslots, frame);
    if (g_reply_len < sizeof(g_str)) {
        memcpy(g_str, g_reply, g_reply_len);
        g_str[g_reply_len] = 0;
    }
    memset(g_dbl, 0, 8);
    if (g_reply_len >= 8)
        memcpy(g_dbl, g_reply, 8);
    return r;
}

double bk_reply_d(void)
{
    double v = 0.0;
    memcpy(&v, g_dbl, 8);
    return v;
}

const char *bk_reply_ptr(void)
{
    return g_str;
}

unsigned int bk_spec_call(unsigned int sid, unsigned int spec,
                          unsigned int nbytes)
{
    unsigned char hdr[8];
    unsigned int mode = 0;
    const unsigned char *p = (const unsigned char *)spec;  /* same process */
    unsigned i, len;
    g_reply_len = 0;
    g_spec_len = nbytes > 1024 ? 1024 : nbytes;
    g_last_spec = spec;
    memcpy(g_spec_bytes, (const void *)spec, g_spec_len);
    if (!ensure_connected())
        return BROKER_DEFER_MAGIC;
    if (nbytes > 1024)
        nbytes = 1024;
    len = nbytes + 4;
    hdr[0] = (unsigned char)sid; hdr[1] = (unsigned char)(sid >> 8);
    hdr[2] = (unsigned char)(sid >> 16); hdr[3] = (unsigned char)(sid >> 24);
    hdr[4] = (unsigned char)len; hdr[5] = (unsigned char)(len >> 8);
    hdr[6] = hdr[7] = 0;
    if (!wr_exact(hdr, 8)) { drop(); return BROKER_DEFER_MAGIC; }
    {   /* payload = [spec address, raw spec bytes] */
        unsigned char w[4];
        w[0] = (unsigned char)spec; w[1] = (unsigned char)(spec >> 8);
        w[2] = (unsigned char)(spec >> 16); w[3] = (unsigned char)(spec >> 24);
        if (!wr_exact(w, 4)) { drop(); return BROKER_DEFER_MAGIC; }
        for (i = 0; i < nbytes; i += 4) {
            unsigned j;
            for (j = 0; j < 4; j++)
                w[j] = (i + j < nbytes) ? p[i + j] : 0;
            if (!wr_exact(w, 4)) { drop(); return BROKER_DEFER_MAGIC; }
        }
    }
    if (!rd_reply_len(&g_reply_len)) { drop(); return BROKER_DEFER_MAGIC; }
    if (g_reply_len > sizeof(g_reply)) { drop(); return BROKER_DEFER_MAGIC; }
    if (g_reply_len && !rd_exact(g_reply, g_reply_len)) { drop(); return BROKER_DEFER_MAGIC; }
    if (g_reply_len >= 4)
        mode = g_reply[0] | (g_reply[1] << 8) | (g_reply[2] << 16) |
               ((unsigned)g_reply[3] << 24);
    return mode;
}

/* ---- tier-E S3 (issue #34 slice B): draw-capture bulk byte upload.
 * Chunked through bk_call: sid | payload [offset, len, bytes...]. */
unsigned int bk_draw_upload(unsigned int sid, unsigned int offset,
                            const unsigned char *data, unsigned int len)
{
    static unsigned char chunk[1024 + 8];
    unsigned int i, n;
    for (i = 0; i < len; i += 1024) {
        n = len - i < 1024 ? len - i : 1024;
        ((unsigned int *)chunk)[0] = offset + i;
        ((unsigned int *)chunk)[1] = n;
        memcpy(chunk + 8, data + i, n);
        if (bk_call(sid, (n + 8) / 4 + ((n % 4) ? 1 : 0),
                    (unsigned int *)chunk) == 0xDEFE17u)
            return 0;
    }
    return 1;
}
