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
    hdr[4] = (unsigned char)(nslots * 4);
    hdr[5] = hdr[6] = hdr[7] = 0;
    if (!wr_exact(hdr, 8)) { drop(); return BROKER_DEFER_MAGIC; }
    for (i = 0; i < nslots; i++) {
        unsigned char w[4];
        w[0] = (unsigned char)slots[i];
        w[1] = (unsigned char)(slots[i] >> 8);
        w[2] = (unsigned char)(slots[i] >> 16);
        w[3] = (unsigned char)(slots[i] >> 24);
        if (!wr_exact(w, 4)) { drop(); return BROKER_DEFER_MAGIC; }
    }
    if (!rd_exact(hdr, 4)) { drop(); return BROKER_DEFER_MAGIC; }
    g_reply_len = hdr[0] | (hdr[1] << 8) | (hdr[2] << 16) | (hdr[3] << 24);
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
    if (!rd_exact(hdr, 4)) { drop(); return BROKER_DEFER_MAGIC; }
    g_reply_len = hdr[0] | (hdr[1] << 8) | (hdr[2] << 16) | ((unsigned)hdr[3] << 24);
    if (g_reply_len > sizeof(g_reply)) { drop(); return BROKER_DEFER_MAGIC; }
    if (g_reply_len && !rd_exact(g_reply, g_reply_len)) { drop(); return BROKER_DEFER_MAGIC; }
    if (g_reply_len >= 4)
        mode = g_reply[0] | (g_reply[1] << 8) | (g_reply[2] << 16) |
               ((unsigned)g_reply[3] << 24);
    return mode;
}
