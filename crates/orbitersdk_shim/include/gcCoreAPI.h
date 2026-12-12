// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// gcCoreAPI.h — RE-DECLARED from SSV usage (not vendored). Provenance:
// the classic (R1-R4 era) D3D9Client gcCoreAPI.h was not obtainable at
// T70 (search misses + repo 404), so this file re-declares ONLY the
// symbols SSV's call sites touch:
//   OV/Atlantis.cpp:605          gcGetCoreInterface() -> gcCore*
//   OV/VideoControlUnit.cpp:623  gcCore::SetupCustomCamera(h, hVessel,
//                                    VECTOR3 x3, fov, SURFHANDLE, flags)
//   OV/VideoControlUnit.cpp:75+  gcCore::DeleteCustomCamera(h)
//   OV/vc/MDU_{AEPFD,OrbitPFD}_Display.cpp  gcCore::WorldMatrix(FMATRIX4*,
//                                    VECTOR3 pos, xdir, zdir, scale)
//   CUSTOMCAM_DEFAULTS flag constant
// Layout need is pointer/opaque only (SSV holds gcCore* and CAMERAHANDLE
// and never dereferences fields), so no ABI risk. Host-side functions are
// warn-stubs (cameras no-op): see coverage table in src/lib.rs.
#ifndef GCOREAPI_H
#define GCOREAPI_H

#include "Orbitersdk.h" /* VECTOR3, MATRIX4x4, SURFHANDLE, OBJHANDLE */
#include "DrawAPI.h"    /* oapi::FMATRIX4 (WorldMatrix payload) */

typedef void *CAMERAHANDLE; /* opaque D3D9Client custom-camera handle */

/* SetupCustomCamera flag bits (classic spelling; only DEFAULTS used by SSV) */
enum CustomCameraFlag {
    CUSTOMCAM_DEFAULTS = 0,
    CUSTOMCAM_KEEPFOV = 1,
    CUSTOMCAM_KEEPClip = 2
};

/* Classic D3D9Client core interface. Opaque class: SSV only ever passes
 * gcCore* around and calls the three methods below. */
class gcCore {
public:
    virtual ~gcCore() {}
    /* create-or-update a custom camera rendering hVessel into hSurface;
     * returns the (possibly new) camera handle */
    virtual CAMERAHANDLE SetupCustomCamera(CAMERAHANDLE hOld, OBJHANDLE hVessel,
        const VECTOR3 &Pos, const VECTOR3 &Dir, const VECTOR3 &Up,
        float FOV, SURFHANDLE hSurface, int flags) {
        (void)hOld; (void)hVessel; (void)Pos; (void)Dir; (void)Up;
        (void)FOV; (void)hSurface; (void)flags;
        oapiDebugString("gcCore warn-stub: SetupCustomCamera (no D3D9 host; camera no-op)");
        return hOld;
    }
    virtual void DeleteCustomCamera(CAMERAHANDLE h) { (void)h; }
    /* fill a sketchpad world matrix from position + axis directions + scale */
    virtual void WorldMatrix(oapi::FMATRIX4 *mat, const VECTOR3 &Pos,
        const VECTOR3 &xDir, const VECTOR3 &zDir, float scale) {
        (void)Pos; (void)xDir; (void)zDir; (void)scale;
        if (mat) memset(mat, 0, sizeof(*mat));
    }
};

/* singleton accessor; NULL = D3D9Client client not active */
inline gcCore *gcGetCoreInterface() { return 0; }
/* classic sketchpad version probe (SSV has these call sites commented out) */
inline int gcSketchpadVersion(oapi::Sketchpad *skp) { (void)skp; return 1; }

#endif /* GCOREAPI_H */
