// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T62 Orbitersdk shim — host function table + addon handshake (issue #24).
//
// This is OUR ABI (not the MSVC Orbiter 2010 DLL ABI): addons are recompiled
// from source against these headers as native .so/.dylib, so the vtable
// layout is defined by this file. Mirrors the magic/version gate of
// crates/plugin_api.
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_ABI_H
#define ORBITERSDK_SHIM_ABI_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ABI family id for the Orbitersdk-shim addon ABI ("OSHP" little-endian).
 * Distinct from the plugin_api ABI magic: a shim addon is not a tick plugin. */
#define OSDK_SHIM_ABI_MAGIC 0x4F534850u
/* Bump by exactly 1 on ANY change to ShimHostFunctions/ShimVesselCaps
 * layout or the entry-point signatures below. */
#define OSDK_SHIM_ABI_VERSION 1u

/* The host capabilities the shim thunks call into. One global table per
 * addon .so, installed at init. Every fn is non-null when passed to
 * orbitersdk_shim_init. ctx is opaque host state passed back verbatim; the
 * addon may NOT retain it past a call (same contract as plugin_api HostApi). */
typedef struct ShimHostFunctions {
    uint32_t magic;   /* must be OSDK_SHIM_ABI_MAGIC */
    uint32_t version; /* must be OSDK_SHIM_ABI_VERSION */
    void *ctx;
    /* oapiDebugString / status line sink (NUL-terminated, one line). */
    void (*log)(void *ctx, const char *line);
    /* Elapsed sim time [s] since scenario start (oapiGetSimTime). */
    double (*sim_time)(void *ctx);
    /* Current sim date as Modified Julian Date (oapiGetSimMJD). */
    double (*sim_mjd)(void *ctx);
    /* Gravity acceleration magnitude [m/s^2] at the vessel's position
     * (oapiFgrav magnitude; see shim coverage table). */
    double (*fgrav_mag)(void *ctx);
    /* Main-engine throttle outbox: addon SetThrusterLevel -> host. */
    void (*throttle_set)(void *ctx, double level);
    /* Main-engine throttle the host last commanded (readback). */
    double (*throttle_get)(void *ctx);
    /* Host navmode: 0=KILLROT 1=HOLD 2=PROGRADE 3=RETROGRADE. */
    int (*navmode_get)(void *ctx);
} ShimHostFunctions;

/* Vessel class capabilities captured by the shim after clbkSetClassCaps;
 * read back by the host via orbitersdk_addon_caps. */
#define OSDK_MAX_THRUSTERS 8
typedef struct ShimVesselCaps {
    double empty_mass_kg;
    double size_m;
    int n_thrusters;
    /* Per thruster: exhaust dir x,y,z; max thrust [N]; pos x,y,z. */
    double thruster[OSDK_MAX_THRUSTERS][7];
} ShimVesselCaps;

typedef void *(*OsdkCreateFn)(void);
typedef struct OsdkClassDesc {
    const char *classname; /* static NUL-terminated */
    OsdkCreateFn create;   /* returns a heap VESSEL4* */
} OsdkClassDesc;

/* ---- entry points every shim addon exports (host resolves these) ---- */
/* Install the host function table; returns 1 on magic/version match, 0
 * otherwise (never called with a mismatched table by our host, but the gate
 * is two-sided like plugin_api). Called exactly once after dlopen. */
int orbitersdk_shim_init(const ShimHostFunctions *hf);
/* Class table (static, lives as long as the library). */
const OsdkClassDesc *orbitersdk_addon_classes(unsigned *count_out);
/* Informational schema version (mirrors the handshake constants). */
unsigned orbitersdk_get_schema_version(void);

/* ---- vessel driving (exported by the shim object, NOT the addon) ---- */
void orbitersdk_addon_set_caps(void *vessel); /* -> clbkSetClassCaps(NULL) */
void orbitersdk_addon_pre_step(void *vessel, double simt, double simdt);
int orbitersdk_addon_msg(void *vessel, int msg, const char *charparam);
/* set < 0: read navmode; set >= 0: set navmode, return new value. */
int orbitersdk_addon_navmode(void *vessel, int set);
void orbitersdk_addon_caps(void *vessel, ShimVesselCaps *out);
void orbitersdk_addon_destroy(void *vessel);

/* ---- T66 OPTIONAL mesh readback (issue #24 milestone 4) ----
 * Additive exports: NO ShimHostFunctions/ShimVesselCaps layout and NO
 * existing entry-point signature changed, so OSDK_SHIM_ABI_VERSION stays 1
 * (the two-sided magic/version gate covers exactly those). The host
 * resolves these OPTIONALLY via dlsym: an older .so without them behaves
 * exactly as before (no mesh introspection, spawn/physics unaffected),
 * and an older host simply never calls them.
 * mesh_name copies the vessel's idx-th recorded mesh key (normalised,
 * lowercase, no dirs, no .msh) into buf; returns 1 on success, 0 when out
 * of range / bad args. Keys resolve host-side via renderer::addon_meshes. */
int orbitersdk_addon_mesh_count(void *vessel);
int orbitersdk_addon_mesh_name(void *vessel, int idx, char *buf, int buflen);

/* upstream message ids (subset) */
#define MESG_DOCKSTATECHANGE 0x0002

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* ORBITERSDK_SHIM_ABI_H */
