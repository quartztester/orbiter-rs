// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// T62 shim: DeclMESH declaration stub. Upstream (MIT, orbiter-ref) defines
// the full mesh type in Mesh.h; the shim treats meshes as NAME HANDLES:
// since T66 the only way to obtain a DeclMESH is oapiLoadMeshGlobal, which
// resolves the normalised name against the vendored addon mesh table
// (shim.cpp; bytes vendored under crates/renderer/assets/addons/) and
// returns a stable handle whose `name` is the registry key. Geometry itself
// is parsed and drawn host-side (renderer::addon_meshes). Unknown names
// still warn once and return NULL.
#ifndef ORBITERSDK_SHIM_MESH_H
#define ORBITERSDK_SHIM_MESH_H

#include <cstddef> // NULL for standalone use (clang order-dependence, ef74e75 macOS)
#include "Vector.h"

struct DeclMESH {
    const char *name;
    void *opaque; // v0: never populated
};

/* ---- animation transform records (classic Mesh.h) ----------------------
 * MGROUP_TRANSFORM/..._ROTATE/..._TRANSLATE are pure data holders upstream
 * (mesh-group lists + rotation/translation parameters); the shim keeps the
 * data, with no mesh attached (animation rig = later milestone). Upstream
 * handle typedef: ANIMATIONCOMPONENT_HANDLE is the transform pointer. */
#ifndef ORBITERSDK_UINT_T
#define ORBITERSDK_UINT_T
typedef unsigned int UINT;
#endif

struct MGROUP_TRANSFORM {
    int mesh;
    const UINT *grps;
    int ngrps;
    /* T67: 3-arg ctor — SSV builds bare transforms for position lists
     * (Atlantis: MGROUP_TRANSFORM(LOCALVERTEXLIST, MAKEGROUPARRAY(v), n));
     * data-holder pattern as elsewhere. */
    MGROUP_TRANSFORM(int mesh_, const UINT *grps_, int n)
        : mesh(mesh_), grps(grps_), ngrps(n)
    {
    }
    MGROUP_TRANSFORM() : mesh(0), grps(NULL), ngrps(0) {} // T67: SSV holds
                                                          // members by value
    virtual ~MGROUP_TRANSFORM() {}
};

struct MGROUP_ROTATE : MGROUP_TRANSFORM {
    int mesh;
    const UINT *grps;
    int ngrps;
    VECTOR3 center, axis;
    double angle;
    MGROUP_ROTATE(int mesh_, const UINT *grps_, int n, VECTOR3 c, VECTOR3 a,
                  float ang)
        : mesh(mesh_), grps(grps_), ngrps(n), center(c), axis(a), angle(ang)
    {
    }
};

struct MGROUP_TRANSLATE : MGROUP_TRANSFORM {
    int mesh;
    const UINT *grps;
    int ngrps;
    VECTOR3 move;
    MGROUP_TRANSLATE(int mesh_, const UINT *grps_, int n, VECTOR3 m)
        : mesh(mesh_), grps(grps_), ngrps(n), move(m)
    {
    }
};

/* T65 (HR1): scale transform, same data-holder pattern. */
struct MGROUP_SCALE : MGROUP_TRANSFORM {
    int mesh;
    const UINT *grps;
    int ngrps;
    VECTOR3 center, scale;
    MGROUP_SCALE(int mesh_, const UINT *grps_, int n, VECTOR3 c, VECTOR3 s)
        : mesh(mesh_), grps(grps_), ngrps(n), center(c), scale(s)
    {
    }
};

typedef MGROUP_TRANSFORM *ANIMATIONCOMPONENT_HANDLE;

/* classic Mesh.h helper macros: LOCALVERTEXLIST selects the mesh's own
 * vertex groups; MAKEGROUPARRAY adapts a single uint/float variable. */
#define LOCALVERTEXLIST (-1)
#define MAKEGROUPARRAY(x) (static_cast<const UINT *>(static_cast<const void *>(x)))

#endif // ORBITERSDK_SHIM_MESH_H
