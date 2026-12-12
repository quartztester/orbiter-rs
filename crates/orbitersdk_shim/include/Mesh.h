// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// T62 shim: DeclMESH declaration stub. Upstream (MIT, orbiter-ref) defines
// the full mesh type in Mesh.h; the shim v0 treats meshes as opaque — the
// only way to obtain a DeclMESH is oapiLoadMeshGlobal, which is a warn-once
// stub until the mesh-registry hookup lands (coverage table, src/lib.rs).
#ifndef ORBITERSDK_SHIM_MESH_H
#define ORBITERSDK_SHIM_MESH_H

struct DeclMESH {
    const char *name;
    void *opaque; // v0: never populated
};

#endif // ORBITERSDK_SHIM_MESH_H
