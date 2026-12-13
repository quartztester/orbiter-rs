// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T68 Orbitersdk shim — minimal DrawAPI.h stand-in.
//
// Modelled on upstream DrawAPI.h (orbiter-ref Orbitersdk/include, MIT:
// "// Copyright (c) Martin Schweiger / Licensed under the MIT License"),
// subset re-declaration after the Vector.h precedent (see
// LICENSE-PROVENANCE.md): class NAMES, member NAMES and parameter shapes
// follow upstream so addon sources (SSV OV/vc, CT) compile unchanged; no
// upstream file is copied. Bodies are no-op/return-default — the shim has
// no 2-D renderer; every member here is the "unimplemented" signal, exactly
// like the warn-once stubs in shim.cpp.
//
// Deliberate deviations: no D3D9/xmmintrin dependency, FontStyle is the
// classic plain enum (2016-era spelling SSV writes unqualified), and
// DrawMeshGroup takes an int flag (SSV passes 0).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_DRAWAPI_H
#define ORBITERSDK_SHIM_DRAWAPI_H

#include "windows.h"
#include "Vessel.h"
#include <string.h> /* SSV headers lean on strlen etc. being transitively available */
#include <stdlib.h>

/// \brief Poly object handle (upstream: void*)
typedef void *HPOLY;

namespace oapi {

/** \brief Integer 2-D vector (compatible with Windows POINT). */
union IVECTOR2 {
    long data[2];
    struct {
        long x;
        long y;
    };
};

/** \brief Float 2-D vector. */
struct FVECTOR2 {
    float x, y;
    FVECTOR2() : x(0.f), y(0.f) {}
    FVECTOR2(float q) : x(q), y(q) {}
    FVECTOR2(float _x, float _y) : x(_x), y(_y) {}
};

/** \brief Float 4x4 matrix (world-transform carrier for Sketchpad). */
struct FMATRIX4 {
    float data[4][4];
};

/** \brief Classic font style flags (unqualified FONT_* spelling). */
enum FontStyle {
    FONT_NORMAL = 0,
    FONT_BOLD = 1,
    FONT_UNDERLINE = 2,
    FONT_ITALIC = 4,
    FONT_STRIKEOUT = 8
};

class DrawingTool {
public:
    DrawingTool() {}
    virtual ~DrawingTool() {}
};

class Font : public DrawingTool {
public:
    virtual ~Font() {}
    virtual HFONT GetGDIFont() const { return 0; }
};

class Pen : public DrawingTool {
public:
    virtual ~Pen() {}
};

class Brush : public DrawingTool {
public:
    virtual ~Brush() {}
};

/**
 * \brief 2-D drawing environment (no-op in the shim; see file header).
 */
class Sketchpad {
public:
    enum TAlign_horizontal {
        LEFT = 0x1,
        CENTER = 0x2,
        RIGHT = 0x3
    };
    enum TAlign_vertical {
        TOP = 0x10,
        MIDDLE = 0x20,
        BOTTOM = 0x30
    };
    /* T73: nested vocab SSV spells qualified (MDU_AEPFD/MDU_OrbitPFD);
     * values follow upstream DrawAPI.h (BK_*, MeshFlags). */
    enum BgMode {
        BK_TRANSPARENT = 0x100, /* distinct from GDI BK-mode ints: no-overload design */
        BK_OPAQUE = 0x101
    };
    enum MeshFlags {
        SMOOTH_SHADE = 0x1,
        FLAT_SHADE = 0x2,
        NO_SMOOTHING = 0x4,
        SCALAR_MATERIAL = 0x8,
        RENDER_ALL = 0x1000
    };

    virtual ~Sketchpad() {}

    virtual HDC GetDC() { return 0; }
    virtual void ReleaseDC(HDC dc) { (void)dc; }

    virtual Font *SetFont(Font *font) { (void)font; return 0; }
    virtual Pen *SetPen(Pen *pen) { (void)pen; return 0; }
    virtual Brush *SetBrush(Brush *brush) { (void)brush; return 0; }
    virtual void SetTextAlign(TAlign_horizontal tah = LEFT,
                              TAlign_vertical tav = TOP) {
        (void)tah;
        (void)tav;
    }
    virtual DWORD SetTextColor(DWORD col) { return col; }
    virtual DWORD SetBackgroundColor(DWORD col) { return col; }

    virtual void Clear() {}
    virtual void Pixel(int x, int y, DWORD col) { (void)x; (void)y; (void)col; }
    virtual void MoveTo(int x, int y) { (void)x; (void)y; }
    virtual void LineTo(int x, int y) { (void)x; (void)y; }
    virtual void Line(int x0, int y0, int x1, int y1) { (void)x0; (void)y0; (void)x1; (void)y1; }
    virtual void Rectangle(int x0, int y0, int x1, int y1) { (void)x0; (void)y0; (void)x1; (void)y1; }
    virtual void Ellipse(int x0, int y0, int x1, int y1) { (void)x0; (void)y0; (void)x1; (void)y1; }
    virtual void Polygon(const IVECTOR2 *pt, int npt) { (void)pt; (void)npt; }
    virtual void Polyline(const IVECTOR2 *pt, int npt) { (void)pt; (void)npt; }
    virtual void Text(int x0, int y0, const char *alpha, DWORD len = 0) {
        (void)x0;
        (void)y0;
        (void)alpha;
        (void)len;
    }
    virtual void SetWorldTransform(const FMATRIX4 *pWT = 0) { (void)pWT; }
    /* T72: 2016 HUD/VC extras (OV/HUD.cpp, MDU compass roses) */
    virtual void SetWorldTransform2D(float scale, float angle,
                                     const IVECTOR2 *cntr = 0) {
        (void)scale; (void)angle; (void)cntr;
    }
    virtual unsigned int GetCharSize() { return 0; }
    virtual int GetTextWidth(const char *txt) { (void)txt; return 0; }
    virtual int DrawMeshGroup(const MESHHANDLE hMesh, DWORD grp, int flags = 0,
                              const SURFHANDLE hTex = 0) {
        (void)hMesh;
        (void)grp;
        (void)flags;
        (void)hTex;
        return -2;
    }
    virtual void CopyRect(const SURFHANDLE hSrc, const LPRECT src, int tx, int ty) {
        (void)hSrc;
        (void)src;
        (void)tx;
        (void)ty;
    }
    virtual void StretchRect(const SURFHANDLE hSrc, const LPRECT src = 0,
                             const LPRECT tgt = 0) {
        (void)hSrc;
        (void)src;
        (void)tgt;
    }
    virtual void GetRenderSurfaceSize(LPSIZE size) { (void)size; }
    virtual void QuickPen(DWORD color, float width = 1.0f, DWORD style = 1) {
        (void)color;
        (void)width;
        (void)style;
    }
    virtual void QuickBrush(DWORD color) { (void)color; }
};

} // namespace oapi

/* T73: FontStyle + FONT_* move to a GLOBAL plain enum (C++11 allows the
 * qualified `FontStyle::FONT_NORMAL` spelling MDU writes). The old macros
 * (`#define FONT_NORMAL oapi::FONT_NORMAL`) macro-expanded even in the
 * qualified spelling and produced `oapi::FontStyle::oapi::…` — the enum
 * fixes both spellings at once. oapi::FontStyle stays for qualified users. */
enum FontStyle {
    FONT_NORMAL = 0,
    FONT_BOLD = 1,
    FONT_UNDERLINE = 2,
    FONT_ITALIC = 4,
    FONT_STRIKEOUT = 8
};

#endif // ORBITERSDK_SHIM_DRAWSAPI_H
