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
#include "orbitersdk_compat.h"

/* classic constants (upstream Orbitersdk.h #define block, parenthesised so
 * they work in `angle * RAD` usage as SSVlib writes it) */
#define PI   3.1415926535897932384626433832795
#define PI2  (2.0 * PI)
#define PI05 (PI / 2.0)
#define PIQ  (PI / 4.0)
#define DEG  (PI / 180.0)
#define RAD  (180.0 / PI)

/* ---- MSVC-ism compat (sscanf_s/sprintf_s/_strnicmp/uint/UINT/DWORD/
 * max/min/std::exception("...")) lives in orbitersdk_compat.h — force-
 * included for TUs that include no Orbiter header at all. */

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

/* T63 additions (SSVlib surface). Coverage: oapiWriteLog/V + scenario
 * writers are REAL (host log / host scenario outbox where present); body
 * queries are warn-stubs returning neutral values until the host resolves
 * real bodies through HostFunctions. */
void oapiWriteLog(const char *text);               /* implemented (host log) */
void oapiWriteLogV(const char *fmt, ...);          /* implemented (host log) */
void oapiWriteLine(FILEHANDLE scn, const char *line); /* warn-stub */
int oapiReadScenario_nextline(FILEHANDLE scn, char *line); /* warn-stub -> NULL */
void oapiWriteScenario_string(FILEHANDLE scn, const char *label, const char *val); /* warn-stub */
void oapiWriteScenario_float(FILEHANDLE scn, const char *label, double val); /* warn-stub */
unsigned int oapiGetVesselCount(void);             /* warn-stub -> 0 */
OBJHANDLE oapiGetVesselByIndex(unsigned int i);    /* warn-stub -> NULL */
VESSEL4 *oapiGetVesselInterface(OBJHANDLE hV);     /* implemented (alias cast) */
double oapiGetSize(OBJHANDLE hObj);                /* warn-stub -> 0 */
double oapiSurfaceElevation(OBJHANDLE hBody, double lng, double lat); /* warn-stub -> 0 */
void oapiGetRotationMatrix(OBJHANDLE hObj, MATRIX3 *m);   /* warn-stub -> identity */
void oapiGetPlanetObliquityMatrix(OBJHANDLE hPlanet, MATRIX3 *m, int orbitref = 0); /* warn-stub -> identity */
double oapiGetPlanetPeriod(OBJHANDLE hPlanet);     /* warn-stub -> 0 */
void oapiGlobalToLocal(OBJHANDLE hObj, const VECTOR3 *r, VECTOR3 *loc); /* warn-stub -> copy */
void oapiLocalToGlobal(OBJHANDLE hObj, const VECTOR3 *loc, VECTOR3 *r); /* warn-stub -> copy */
void oapiEquToLocal(OBJHANDLE hPlanet, double lng, double lat, double rad, VECTOR3 *V); /* warn-stub -> zero */
void oapiVCTriggerRedrawArea(oapiVCRef vcr, int i); /* warn-stub */

#ifdef __cplusplus
} /* extern "C" */
/* classic no-arg debug-buffer form; C++ linkage so it can overload the
 * extern "C" sink above ([dcl.link] allows one C-linkage + C++ overloads). */
char *oapiDebugString(void);
#endif

#endif // ORBITERSDK_SHIM_ORBITERSDK_H
