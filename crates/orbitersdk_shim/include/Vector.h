// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T62 Orbitersdk shim — vector/matrix POD types.
//
// Layout and operator set modelled on the upstream OrbiterSDK math headers of
// the same file name (orbiter-ref 2024 tree, `Orbitersdk/include`, upstream
// header comment: "Copyright (c) Martin Schweiger / Licensed under the MIT
// License"). The upstream 2024 headers target the modern C++17 `oapi::math`
// API and do NOT compile 2010-era addon sources verbatim, so this shim
// re-declares the classic `VECTOR3`/`MATRIX3` POD surface that the 2010-era
// addon code (SSV, GLS) actually uses. See include/LICENSE-PROVENANCE.md.
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_VECTOR_H
#define ORBITERSDK_SHIM_VECTOR_H

#include <math.h>

typedef union VECTOR3 {
    double o[3];
    double data[3]; /* newer-SDK alias (oapi::math era); same storage as o[] */
    struct { double x, y, z; };
} VECTOR3;

typedef union MATRIX3 {
    double o[3][3];
    double data[3][3]; /* newer-SDK alias; same storage as o[][] */
    struct { double m11, m12, m13, m21, m22, m23, m31, m32, m33; };
} MATRIX3;

typedef union ROTMATRIX {
    double o[4];
    struct { double q0, q1, q2, q3; };
} ROTMATRIX;

inline VECTOR3 _V(double x, double y, double z)
{
    VECTOR3 v;
    v.x = x;
    v.y = y;
    v.z = z;
    return v;
}

inline VECTOR3 _MUL(double s, const VECTOR3 &v)
{
    VECTOR3 r;
    r.x = s * v.x;
    r.y = s * v.y;
    r.z = s * v.z;
    return r;
}

inline VECTOR3 _ADD(const VECTOR3 &a, const VECTOR3 &b)
{
    VECTOR3 r;
    r.x = a.x + b.x;
    r.y = a.y + b.y;
    r.z = a.z + b.z;
    return r;
}

inline VECTOR3 _SUB(const VECTOR3 &a, const VECTOR3 &b)
{
    VECTOR3 r;
    r.x = a.x - b.x;
    r.y = a.y - b.y;
    r.z = a.z - b.z;
    return r;
}

inline double _DOTP(const VECTOR3 &a, const VECTOR3 &b)
{
    return a.x * b.x + a.y * b.y + a.z * b.z;
}

inline VECTOR3 _CROSSP(const VECTOR3 &a, const VECTOR3 &b)
{
    VECTOR3 r;
    r.x = a.y * b.z - a.z * b.y;
    r.y = a.z * b.x - a.x * b.z;
    r.z = a.x * b.y - a.y * b.x;
    return r;
}

inline double _LENGTH(const VECTOR3 &v) { return sqrt(_DOTP(v, v)); }

inline VECTOR3 _NORMALISE(const VECTOR3 &v)
{
    double l = _LENGTH(v);
    return l > 0.0 ? _MUL(1.0 / l, v) : v;
}

// ---------------------------------------------------------------------------
// Classic lowercase math surface (upstream OrbiterSDK Vector.h legacy block:
// dotp/crossp/length/mul/tmul/rotm/unit/identity + VECTOR3/MATRIX3 operator
// grammar). Semantics follow the classic API: matrices act as M*v, tmul is
// the transpose product, rotm builds the rotation matrix for `angle` [rad]
// about `axis` (right-hand rule, axis renormalised internally).
// ---------------------------------------------------------------------------
inline MATRIX3 _M(double m11, double m12, double m13,
                  double m21, double m22, double m23,
                  double m31, double m32, double m33)
{
    MATRIX3 m;
    m.m11 = m11; m.m12 = m12; m.m13 = m13;
    m.m21 = m21; m.m22 = m22; m.m23 = m23;
    m.m31 = m31; m.m32 = m32; m.m33 = m33;
    return m;
}

inline VECTOR3 _G(int i)
{
    return i == 0 ? _V(1, 0, 0) : (i == 1 ? _V(0, 1, 0) : _V(0, 0, 1));
}

// classic unit-test of header-only math: all inline, no host needed.
inline double length(const VECTOR3 &v) { return _LENGTH(v); }
/* T72: classic in-place normalise (Centaur GNC vectors; 2016 Vector.h) */
inline void normalise(VECTOR3 &v) {
    double l = _LENGTH(v);
    if (l) { v.x /= l; v.y /= l; v.z /= l; }
}
inline double length2(const VECTOR3 &v) { return _DOTP(v, v); }
inline double dotp(const VECTOR3 &a, const VECTOR3 &b) { return _DOTP(a, b); }
inline VECTOR3 crossp(const VECTOR3 &a, const VECTOR3 &b) { return _CROSSP(a, b); }
inline VECTOR3 unit(const VECTOR3 &v) { return _NORMALISE(v); }

inline MATRIX3 identity(void)
{
    return _M(1, 0, 0, 0, 1, 0, 0, 0, 1);
}

inline VECTOR3 mul(double s, const VECTOR3 &v) { return _MUL(s, v); }

inline VECTOR3 mul(const MATRIX3 &m, const VECTOR3 &v)
{
    return _V(m.m11 * v.x + m.m12 * v.y + m.m13 * v.z,
              m.m21 * v.x + m.m22 * v.y + m.m23 * v.z,
              m.m31 * v.x + m.m32 * v.y + m.m33 * v.z);
}

inline MATRIX3 mul(const MATRIX3 &a, const MATRIX3 &b)
{
    MATRIX3 r;
    for (int i = 0; i < 3; ++i)
        for (int j = 0; j < 3; ++j)
            r.o[i][j] = a.o[i][0] * b.o[0][j] + a.o[i][1] * b.o[1][j] +
                        a.o[i][2] * b.o[2][j];
    return r;
}

inline VECTOR3 tmul(const MATRIX3 &m, const VECTOR3 &v)
{
    return _V(m.m11 * v.x + m.m21 * v.y + m.m31 * v.z,
              m.m12 * v.x + m.m22 * v.y + m.m32 * v.z,
              m.m13 * v.x + m.m23 * v.y + m.m33 * v.z);
}

inline MATRIX3 rotm(const VECTOR3 &axis, double angle)
{
    VECTOR3 k = _NORMALISE(axis);
    double c = cos(angle), s = sin(angle), t = 1.0 - c;
    return _M(t * k.x * k.x + c,      t * k.x * k.y - s * k.z, t * k.x * k.z + s * k.y,
              t * k.x * k.y + s * k.z, t * k.y * k.y + c,      t * k.y * k.z - s * k.x,
              t * k.x * k.z - s * k.y, t * k.y * k.z + s * k.x, t * k.z * k.z + c);
}

// ---- VECTOR3 operator grammar (classic inline operators) -----------------
inline VECTOR3 operator+(const VECTOR3 &a, const VECTOR3 &b) { return _ADD(a, b); }
inline VECTOR3 operator-(const VECTOR3 &a, const VECTOR3 &b) { return _SUB(a, b); }
inline VECTOR3 operator-(const VECTOR3 &v) { return _MUL(-1.0, v); }
inline VECTOR3 operator*(const VECTOR3 &v, double s) { return _MUL(s, v); }
inline VECTOR3 operator*(double s, const VECTOR3 &v) { return _MUL(s, v); }
inline VECTOR3 operator/(const VECTOR3 &v, double s) { return _MUL(1.0 / s, v); }
inline VECTOR3 &operator+=(VECTOR3 &a, const VECTOR3 &b) { a = _ADD(a, b); return a; }
inline VECTOR3 &operator-=(VECTOR3 &a, const VECTOR3 &b) { a = _SUB(a, b); return a; }
inline VECTOR3 &operator*=(VECTOR3 &v, double s) { v = _MUL(s, v); return v; }
inline VECTOR3 &operator/=(VECTOR3 &v, double s) { v = _MUL(1.0 / s, v); return v; }

inline MATRIX3 operator*(const MATRIX3 &a, const MATRIX3 &b) { return mul(a, b); }
inline VECTOR3 operator*(const MATRIX3 &m, const VECTOR3 &v) { return mul(m, v); }
inline MATRIX3 operator/(const MATRIX3 &m, double s)
{
    MATRIX3 r = m;
    for (int i = 0; i < 3; ++i)
        for (int j = 0; j < 3; ++j)
            r.o[i][j] /= s;
    return r;
}

/* classic Vector.h helper functions (upstream, MIT). Value/reference
 * forms first (the classic originals), pointer aliases after. */
inline void veccpy(VECTOR3 &dst, const VECTOR3 &src) { dst = src; }
inline void veccpy(VECTOR3 *dst, const VECTOR3 *src) { *dst = *src; }
inline void vecadd(VECTOR3 *dst, const VECTOR3 *a, const VECTOR3 *b)
{
    *dst = *a + *b;
}
inline void vecsub(VECTOR3 *dst, const VECTOR3 *a, const VECTOR3 *b)
{
    *dst = *a - *b;
}
inline double vecdot(const VECTOR3 *a, const VECTOR3 *b) { return dotp(*a, *b); }
/* T73: bare `dot(a,b)` spelling (SSV ODS + GNC use it alongside dotp) */
inline double dot(const VECTOR3 &a, const VECTOR3 &b) { return dotp(a, b); }
inline void vcross(VECTOR3 *dst, const VECTOR3 *a, const VECTOR3 *b)
{
    *dst = crossp(*a, *b);
}
inline double vecnorm(const VECTOR3 *v) { return length(*v); }

#endif // ORBITERSDK_SHIM_VECTOR_H
