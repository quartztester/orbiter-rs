// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T62 shim aggregator header — the single include an addon source needs
// (name-matches upstream `Orbitersdk.h`, orbiter-ref Orbitersdk/include,
// MIT: "// Copyright (c) Martin Schweiger / Licensed under the MIT License").
//
// This is the COMPAT LAYER: 2010-era sources call the free oapiXxx
// functions declared here; they are implemented in shim.cpp as thunks over
// the host function table. 2016+-era code that uses the OrbiterAPI
// function-pointer struct does NOT compile against this shim (v0 scope).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_ORBITERSDK_H
#define ORBITERSDK_SHIM_ORBITERSDK_H

#include "Vector.h"
#include "Mesh.h"
#include "Vessel.h"
#include "orbitersdk_shim_abi.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ---- 2010-era free-function OAPI surface (implemented in shim.cpp;
 * coverage: implemented vs warn-once stub — orbitersdk_shim::docs table) -- */
void oapiDebugString(const char *dbgmsg);          /* implemented (host log) */
void oapiUserStatusline(int line, const char *text); /* implemented (host log) */
double oapiGetSimTime(void);                       /* implemented */
double oapiGetSimMJD(void);                        /* implemented */
void oapiFgrav(const VECTOR3 *r, VECTOR3 *acc);    /* v0: |g| along -Z body */
DeclMESH *oapiLoadMeshGlobal(const char *fname);   /* warn-stub -> NULL */
void *oapiCreateVesselEx(const char *clsname, const char *name, void *ctx,
                         int model);               /* warn-stub -> NULL */

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif // ORBITERSDK_SHIM_ORBITERSDK_H
