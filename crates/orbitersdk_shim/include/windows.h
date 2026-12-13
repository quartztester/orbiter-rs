// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T63 Orbitersdk shim — minimal <windows.h> stand-in.
//
// Some 2010-era addon sources (e.g. SSV SSVlib Stopwatch.h) include the
// platform header directly. Only the handful of typedefs + the performance
// counter pair are provided; the query functions map onto CLOCK_MONOTONIC so
// Stopwatch measures real wall time. Deliberately NOT a general Win32
// emulation: anything beyond this is a compile error by design (coverage
// discipline — undeclared = implement here or in Orbitersdk.h, never lie).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_WINDOWS_H
#define ORBITERSDK_SHIM_WINDOWS_H

#include <stdlib.h>
#include <time.h>

typedef unsigned int DWORD;
/* T69: classic window-callback param types (SSV dialogs/DefWindowProc paths) */
typedef unsigned long long WPARAM;
typedef long long LPARAM;
typedef unsigned int UINT;
typedef int BOOL;
typedef unsigned char BYTE;
typedef unsigned short WORD;
typedef long LONG;
typedef long long LONGLONG;
typedef void *HANDLE;
typedef void *HWND;

/* ---- T68 GDI surface (SSV CT panels + DrawAPI consumers). Typedefs are
 * opaque; the drawing calls are compile-only stand-ins — the shim renders
 * nothing, matching its warn-stub model. ---- */
typedef unsigned int COLORREF;
typedef void *HDC;
typedef void *HGDIOBJ;
typedef void *HPEN;
typedef void *HBRUSH;
typedef void *HFONT;
typedef void *HBITMAP;
typedef struct tagPOINT { LONG x; LONG y; } POINT, *LPPOINT;
typedef struct tagSIZE { LONG cx; LONG cy; } SIZE, *LPSIZE;
typedef struct tagRECT { LONG left; LONG top; LONG right; LONG bottom; } RECT, *LPRECT;
typedef void *HTEXTURE;
/* Win32 calling-convention markers (no-ops here) + SDK rect helper macro */
#define CALLBACK
#define WINAPI
#define APIENTRY
#define _R(left, top, right, bottom) (RECT{left, top, right, bottom})
#define RGB(r, g, b) ((COLORREF)(((r) & 0xFF) | (((g) & 0xFF) << 8) | (((b) & 0xFF) << 16)))
/* T78: GDI object identity. SSV panel code treats a NULL GDI handle as a
 * fatal error (MDU.cpp:1419 `throw "CreateSolidBrush() failed"`), and the
 * classic Windows host always returns a valid handle. Hand out tagged
 * allocations so create/select/delete lifecycles run honestly; the DC
 * still rasterises nothing — drawing fns remain no-ops. (inline ⇒ one
 * shared stock table across TUs.) */
#define OSDK_GDI_TAG ((unsigned long)0x4F53444Bu) /* 'KDSO' */
static inline void *osdk_gdi_new(void) {
    unsigned long *p = (unsigned long *)malloc(16);
    if (p) *p = OSDK_GDI_TAG;
    return p;
}
static inline int osdk_gdi_free(void *o) {
    unsigned long *p = (unsigned long *)o;
    if (p && *p == OSDK_GDI_TAG) { *p = 0; free(p); return 1; }
    return 0; /* foreign/stock pointer: report ok without freeing */
}
/* Stock GDI objects: process-lifetime singletons, valid handles (SSV
 * SelectObject's them; must never be free()d — distinct tag). */
#define OSDK_GDI_STOCK ((unsigned long)0x53544B4Eu) /* 'NKTS' */
static inline void **osdk_gdi_stock_table(void) {
    static void *tbl[64];
    return tbl;
}
static inline HGDIOBJ GetStockObject(int i) {
    void **tbl = osdk_gdi_stock_table();
    if (i < 0 || i >= 64) return 0;
    if (!tbl[i]) {
        unsigned long *p = (unsigned long *)malloc(16);
        if (p) *p = OSDK_GDI_STOCK;
        tbl[i] = p;
    }
    return (HGDIOBJ)tbl[i];
}
static inline HBRUSH CreateSolidBrush(COLORREF c) { (void)c; return (HBRUSH)osdk_gdi_new(); }
static inline HGDIOBJ SelectObject(HDC dc, HGDIOBJ o) { (void)dc; return o; }
static inline BOOL DeleteObject(HGDIOBJ o) { return (BOOL)osdk_gdi_free(o); }
static inline int FillRect(HDC dc, const RECT *r, HBRUSH b) { (void)dc; (void)r; (void)b; return 0; }
static inline BOOL MoveToEx(HDC dc, int x, int y, POINT *p) { (void)dc; (void)x; (void)y; (void)p; return 1; }
static inline BOOL LineTo(HDC dc, int x, int y) { (void)dc; (void)x; (void)y; return 1; }
/* T68 cont.: GDI call vocabulary used by SSV OV/vc panels (compile surface;
 * the shim renders nothing — constants match Win32 values where SSV compares
 * them, stubs return neutral defaults, warn-stub model as elsewhere). */
#define PS_SOLID 0
#define PS_DASH 1
#define PS_DOT 2
#define PS_USERSTYLE 7
#define PS_GEOMETRIC 0x10
#define FW_DONTCARE 0
#define FW_THIN 100
#define FW_NORMAL 400
#define FW_MEDIUM 500
#define FW_BOLD 700
#define FW_HEAVY 900
#define TA_LEFT 0
#define TA_RIGHT 2
#define TA_CENTER 6
#define TA_TOP 0
#define TA_BOTTOM 8
#define TA_BASELINE 24
#define TRANSPARENT 1
#define OPAQUE 2
#define NULL_PEN 1
#define NULL_BRUSH 2
#define WHITE_PEN 6
#define WHITE_BRUSH 0
#define BLACK_PEN 7
#define BLACK_BRUSH 3
#define SRCCOPY 0x00CC0020
static inline HPEN CreatePen(int style, int width, COLORREF c) { (void)style; (void)width; (void)c; return (HPEN)osdk_gdi_new(); }
static inline HFONT CreateFont(int h, int w = 0, int esc = 0, int ori = 0, int weight = FW_DONTCARE,
                               BOOL italic = 0, BOOL und = 0, BOOL strike = 0, UINT cs = 0,
                               UINT op = 0, UINT cp = 0, UINT q = 0, UINT pf = 0, const char *face = 0) {
    (void)h; (void)w; (void)esc; (void)ori; (void)weight; (void)italic; (void)und;
    (void)strike; (void)cs; (void)op; (void)cp; (void)q; (void)pf; (void)face;
    return (HFONT)osdk_gdi_new();
}
static inline int TextOut(HDC dc, int x, int y, const char *s, int n) { (void)dc; (void)x; (void)y; (void)s; (void)n; return 0; }
static inline int Rectangle(HDC dc, int x1, int y1, int x2, int y2) { (void)dc; (void)x1; (void)y1; (void)x2; (void)y2; return 0; }
static inline int Ellipse(HDC dc, int x1, int y1, int x2, int y2) { (void)dc; (void)x1; (void)y1; (void)x2; (void)y2; return 0; }
static inline int Polygon(HDC dc, const POINT *pts, int n) { (void)dc; (void)pts; (void)n; return 0; }
static inline int BitBlt(HDC d, int x, int y, int w, int h, HDC s, int xs, int ys, DWORD rop) {
    (void)d; (void)x; (void)y; (void)w; (void)h; (void)s; (void)xs; (void)ys; (void)rop; return 1;
}
static inline int SaveDC(HDC dc) { (void)dc; return 0; }
static inline BOOL RestoreDC(HDC dc, int n) { (void)dc; (void)n; return 1; }
static inline int SetBkMode(HDC dc, int m) { (void)dc; (void)m; return 0; }
static inline HDC CreateCompatibleDC(HDC dc) { (void)dc; return (HDC)osdk_gdi_new(); }
/* T70: remaining GDI bits (Atlantis texture-blit helpers; warn-stub 0) */
#define HALFTONE 4
#define COLORONCOLOR 3
static inline int SetStretchBltMode(HDC dc, int mode) { (void)dc; (void)mode; return 1; }
static inline int StretchBlt(HDC d, int x, int y, int w, int h, HDC s,
                             int xs, int ys, int sw, int sh, DWORD rop) {
    (void)d; (void)x; (void)y; (void)w; (void)h; (void)s; (void)xs; (void)ys;
    (void)sw; (void)sh; (void)rop; return 1;
}
static inline BOOL DeleteDC(HDC dc) { return (BOOL)osdk_gdi_free(dc); }
static inline HBITMAP CreateBitmap(int w, int h, int planes, int bpp,
                                   const void *bits) {
    (void)w; (void)h; (void)planes; (void)bpp; (void)bits;
    return (HBITMAP)osdk_gdi_new();
}
static inline HBITMAP CreateCompatibleBitmap(HDC dc, int w, int h) { (void)dc; (void)w; (void)h; return (HBITMAP)osdk_gdi_new(); }
/* T71: GDI resource-load calls (Atlantis DEU bitmap bootstrap); no GUI in
 * the shim host — every one returns NULL/0, callers only store the handle. */
#define MAKEINTRESOURCE(i) ((const char *)(size_t)(i))
typedef void *HINSTANCE;
static inline HBITMAP LoadBitmap(HINSTANCE h, const char *id) { (void)h; (void)id; return 0; }
static inline HDC CreateDC(const char *d, const char *s, const char *o,
                           void *dm) { (void)d; (void)s; (void)o; (void)dm; return (HDC)osdk_gdi_new(); }
/* T72: GDI call surface for OV/vc MDU panels (compile-only stubs, same model). */
typedef float FLOAT;
static inline COLORREF SetTextColor(HDC dc, COLORREF c) { (void)dc; return c; }
static inline COLORREF SetBkColor(HDC dc, COLORREF c) { (void)dc; return c; }
static inline UINT SetTextAlign(HDC dc, UINT mode) { (void)dc; return mode; }
static inline BOOL Arc(HDC dc, int x1, int y1, int x2, int y2,
                       int x1a, int y1a, int x2a, int y2a) {
    (void)dc; (void)x1; (void)y1; (void)x2; (void)y2;
    (void)x1a; (void)y1a; (void)x2a; (void)y2a; return 1;
}
static inline BOOL Chord(HDC dc, int x1, int y1, int x2, int y2,
                         int x1a, int y1a, int x2a, int y2a) {
    (void)dc; (void)x1; (void)y1; (void)x2; (void)y2;
    (void)x1a; (void)y1a; (void)x2a; (void)y2a; return 1;
}
static inline BOOL Pie(HDC dc, int x1, int y1, int x2, int y2,
                       int x1a, int y1a, int x2a, int y2a) {
    (void)dc; (void)x1; (void)y1; (void)x2; (void)y2;
    (void)x1a; (void)y1a; (void)x2a; (void)y2a; return 1;
}
static inline BOOL RoundRect(HDC dc, int x1, int y1, int x2, int y2, int w, int h) {
    (void)dc; (void)x1; (void)y1; (void)x2; (void)y2; (void)w; (void)h; return 1;
}
static inline int Polyline(HDC dc, const POINT *pts, int n) { (void)dc; (void)pts; (void)n; return 1; }
static inline COLORREF SetPixel(HDC dc, int x, int y, COLORREF c) { (void)dc; (void)x; (void)y; return c; }
static inline int ExtTextOut(HDC dc, int x, int y, UINT opts, const RECT *r,
                             const char *s, UINT n, const int *dx) {
    (void)dc; (void)x; (void)y; (void)opts; (void)r; (void)s; (void)n; (void)dx; return 1;
}
static inline BOOL GetTextExtentPoint32(HDC dc, const char *s, int n, SIZE *sz) {
    (void)dc; (void)s; (void)n; if (sz) { sz->cx = 0; sz->cy = 0; } return 1;
}
typedef struct tagXFORM { FLOAT eM11, eM12, eM21, eM22, eDx, eDy; } XFORM;
#define MWT_IDENTITY 1
#define MWT_LEFTMULTIPLY 2
#define MWT_RIGHTMULTIPLY 3
static inline BOOL SetWorldTransform(HDC dc, const XFORM *x) { (void)dc; (void)x; return 1; }
static inline BOOL ModifyWorldTransform(HDC dc, const XFORM *x, UINT mode) {
    (void)dc; (void)x; (void)mode; return 1;
}

/* T73: GDI batch #2 (SSV MDU/MDU_*_Display, MFD LOWORD/HIWORD idiom).
 * Compile-only stubs, same model as above; constants match Win32 values. */
#ifndef FALSE
#define FALSE 0
#endif
#ifndef TRUE
#define TRUE 1
#endif
#define LOWORD(l) ((WORD)((DWORD)(l) & 0xFFFF))
#define HIWORD(l) ((WORD)(((DWORD)(l) >> 16) & 0xFFFF))
#define ANSI_CHARSET 0
#define DEFAULT_CHARSET 1
#define OUT_DEFAULT_PRECIS 0
#define CLIP_DEFAULT_PRECIS 0
#define DEFAULT_QUALITY 0
#define DRAFT_QUALITY 1
#define PROOF_QUALITY 2
#define NONANTIALIASED_QUALITY 3
#define ANTIALIASED_QUALITY 4
#define DEFAULT_PITCH 0
#define FIXED_PITCH 1
#define VARIABLE_PITCH 2
#define BS_SOLID 0
#define BS_NULL 1
#define BS_HOLLOW 1
#define HOLLOW_BRUSH NULL_BRUSH
#define SRCCOPY 0x00CC0020
#define SRCPAINT 0x00EE0086
#define SRCAND 0x008800C6
#define SRCINVERT 0x00660046
#define GM_COMPATIBLE 1
#define GM_ADVANCED 2
#define GM_LAST 3
typedef struct tagLOGBRUSH { UINT lbStyle; COLORREF lbColor; LONG lbHatch; } LOGBRUSH;
static inline HDC GetDC(HWND hwnd) { (void)hwnd; return 0; }
static inline int ReleaseDC(HWND hwnd, HDC dc) { (void)hwnd; (void)dc; return 1; }
static inline int SetGraphicsMode(HDC dc, int mode) { (void)dc; (void)mode; return GM_COMPATIBLE; }
/* message-box/dialog vocabulary (SSV pads) */
#define WM_COMMAND 0x0111
#define WM_SHOWWINDOW 0x0018
#define WM_CLOSE 0x0010
#define WM_DESTROY 0x0002
#define WM_LBUTTONDOWN 0x0201
#define IDCANCEL 2
#define IDOK 1
static inline HWND GetDlgItem(HWND d, int id) { (void)d; (void)id; return 0; }
static inline BOOL EnableWindow(HWND w, BOOL e) { (void)w; (void)e; return 1; }
static inline DWORD GetLastError(void) { return 0; }
static inline HPEN ExtCreatePen(int pstyle, int width, const LOGBRUSH *lb,
                                int nstyle, const DWORD *styledashes) {
    (void)pstyle; (void)width; (void)lb; (void)nstyle; (void)styledashes;
    return (HPEN)osdk_gdi_new();
}

typedef union LARGE_INTEGER {
    struct { DWORD LowPart; LONG HighPart; };
    LONGLONG QuadPart;
} LARGE_INTEGER;

static inline BOOL QueryPerformanceFrequency(LARGE_INTEGER *f)
{
    f->QuadPart = 1000000000LL; /* clock_gettime resolution we report */
    return 1;
}

static inline BOOL QueryPerformanceCounter(LARGE_INTEGER *c)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    c->QuadPart = (LONGLONG)ts.tv_sec * 1000000000LL + ts.tv_nsec;
    return 1;
}

#endif // ORBITERSDK_SHIM_WINDOWS_H
