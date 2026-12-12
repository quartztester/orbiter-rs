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
    struct { double x, y, z; };
} VECTOR3;

typedef union MATRIX3 {
    double o[3][3];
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

#endif // ORBITERSDK_SHIM_VECTOR_H
