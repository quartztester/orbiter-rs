// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T62 Orbitersdk shim — v0 implementation (issue #24).
//
// Implements the VESSEL4 base-class subset declared in include/Vessel.h and
// the 2010-era free-function `oapi*` surface, as thunks over the
// ShimHostFunctions table installed by the host at init. Everything NOT in
// the implemented table below is a warn-once stub that reports through
// hf.log — no silent lies. Coverage table in crates/orbitersdk_shim
// module docs (src/lib.rs).
// ---------------------------------------------------------------------------
#include "Vessel.h"
#include "Mesh.h"
#include "orbitersdk_shim_abi.h"

#include <math.h>
#include <stdio.h>
#include <string.h>
#include <set>
#include <string>

// ---------------------------------------------------------------------------
// host table + warn-once
// ---------------------------------------------------------------------------
static ShimHostFunctions g_hf;
static bool g_hf_installed = false;

static void shim_log(const char *line)
{
    if (g_hf_installed && g_hf.log)
        g_hf.log(g_hf.ctx, line);
}

static void warn_once(const char *sym)
{
    static std::set<std::string> warned;
    if (warned.insert(sym).second) {
        char buf[256];
        snprintf(buf, sizeof(buf),
                 "orbitersdk-shim: %s is NOT IMPLEMENTED (v0) — returning default; "
                 "see orbitersdk_shim coverage table",
                 sym);
        shim_log(buf);
    }
}

static bool hf_ok(void) { return g_hf_installed; }

// ---------------------------------------------------------------------------
// ABI: init + driving
// ---------------------------------------------------------------------------
extern "C" int orbitersdk_shim_init(const ShimHostFunctions *hf)
{
    if (!hf || hf->magic != OSDK_SHIM_ABI_MAGIC ||
        hf->version != OSDK_SHIM_ABI_VERSION)
        return 0;
    if (g_hf_installed) {
        // v0: the Rust host installs the SAME table every load; dlopen of
        // an already-mapped .so re-inits. Idempotent rebind (magic/version
        // already checked) instead of a hard refusal — still one host
        // semantics, since a foreign second host would also rebind (trust
        // boundary = same-process plugin, see README).
        g_hf = *hf;
        return 1;
    }
    g_hf = *hf;
    g_hf_installed = true;
    return 1;
}

extern "C" unsigned orbitersdk_get_schema_version(void)
{
    return OSDK_SHIM_ABI_VERSION;
}

extern "C" void orbitersdk_addon_set_caps(void *v)
{
    FILEHANDLE cfg = NULL;
    static_cast<VESSEL4 *>(v)->clbkSetClassCaps(cfg);
}

extern "C" void orbitersdk_addon_pre_step(void *v, double simt, double simdt)
{
    static_cast<VESSEL4 *>(v)->DrivePreStep(simt, simdt);
}

extern "C" int orbitersdk_addon_msg(void *v, int msg, const char *charparam)
{
    return static_cast<VESSEL4 *>(v)->DriveMsg(msg, charparam);
}

extern "C" int orbitersdk_addon_navmode(void *v, int set)
{
    VESSEL4 *ves = static_cast<VESSEL4 *>(v);
    if (set >= 0)
        ves->SetNavMode(set);
    return ves->GetNavMode();
}

extern "C" void orbitersdk_addon_caps(void *v, ShimVesselCaps *out)
{
    *out = static_cast<VESSEL4 *>(v)->Caps();
}

extern "C" void orbitersdk_addon_destroy(void *v)
{
    delete static_cast<VESSEL4 *>(v);
}

// ---------------------------------------------------------------------------
// 2010-era free functions (oapi*): implemented vs warn-stub.
// ---------------------------------------------------------------------------
extern "C" void oapiDebugString(const char *dbgmsg)
{
    shim_log(dbgmsg ? dbgmsg : "");
}

extern "C" void oapiUserStatusline(int line, const char *text)
{
    // Host log is the status sink in v0; line index folded into the message.
    char buf[512];
    snprintf(buf, sizeof(buf), "status[%d]: %s", line, text ? text : "");
    shim_log(buf);
}

extern "C" double oapiGetSimTime(void)
{
    return hf_ok() ? g_hf.sim_time(g_hf.ctx) : 0.0;
}

extern "C" double oapiGetSimMJD(void)
{
    return hf_ok() ? g_hf.sim_mjd(g_hf.ctx) : 0.0;
}

extern "C" void oapiFgrav(const VECTOR3 *r, VECTOR3 *acc)
{
    // v0 magnitude-only gravity along -Z body axis (see coverage table):
    // real oapiFgrav resolves the full field at an arbitrary base-frame r.
    double g = hf_ok() ? g_hf.fgrav_mag(g_hf.ctx) : 0.0;
    VECTOR3 a = _V(0.0, 0.0, -g);
    if (acc)
        *acc = a;
    (void)r;
}

extern "C" DeclMESH *oapiLoadMeshGlobal(const char *fname)
{
    (void)fname;
    warn_once("oapiLoadMeshGlobal"); // mesh registry hook: next milestone
    return NULL;
}

extern "C" void *oapiCreateVesselEx(const char *clsname, const char *name,
                                    void *ctx, int model)
{
    (void)clsname; (void)name; (void)ctx; (void)model;
    warn_once("oapiCreateVesselEx"); // host-side spawn path only in v0
    return NULL;
}

// ---------------------------------------------------------------------------
// VESSEL4 base implementation
// ---------------------------------------------------------------------------
VESSEL4::VESSEL4(void *ctx, const std::string &nm)
    : vesselctx(ctx), name(nm), empty_mass(0.0), size(0.0)
{
}

VESSEL4::~VESSEL4() {}

void VESSEL4::clbkSetClassCaps(FILEHANDLE) {}
void VESSEL4::clbkPreStep(double, double) {}
void VESSEL4::clbkPostStep(double, double, double) {}
int VESSEL4::clbkMsg(int, const char *) { return 0; }
void VESSEL4::clbkTACChange(int, int) {}

void VESSEL4::SetEmptyMass(double mass)
{
    empty_mass = mass;
    char buf[128];
    snprintf(buf, sizeof(buf), "caps: empty_mass %.1f kg", mass);
    shim_log(buf);
}

void VESSEL4::SetSize(double dim)
{
    size = dim;
    char buf[128];
    snprintf(buf, sizeof(buf), "caps: size %.2f m", dim);
    shim_log(buf);
}

void VESSEL4::SetSize(double x, double y, double z)
{
    double m = x > y ? (x > z ? x : z) : (y > z ? y : z);
    SetSize(m);
}

void VESSEL4::SetMesh(int meshgrp, const char *fname, MATRIX3 *, VECTOR3 *)
{
    (void)meshgrp;
    (void)fname;
    warn_once("VESSEL4::SetMesh");
}

int VESSEL4::AddThruster(int group, int model, const VECTOR3 &pos,
                         double maxthrust, double maxlim)
{
    (void)group; (void)model; (void)maxlim;
    Thruster t;
    t.pos = pos;
    t.dir = _V(0.0, 0.0, -1.0); // upstream default exhaust aft (-Z)
    t.maxthrust = maxthrust;
    if ((int)thrusters.size() >= OSDK_MAX_THRUSTERS) {
        warn_once("VESSEL4::AddThruster beyond OSDK_MAX_THRUSTERS");
        return (int)thrusters.size() - 1;
    }
    thrusters.push_back(t);
    return (int)thrusters.size() - 1;
}

bool VESSEL4::SetThrusterDir(int idx, const VECTOR3 &dir)
{
    if (idx < 0 || idx >= (int)thrusters.size())
        return false;
    thrusters[idx].dir = dir;
    return true;
}

void VESSEL4::SetThrusterLevel(double level)
{
    if (hf_ok())
        g_hf.throttle_set(g_hf.ctx, level);
}

double VESSEL4::GetThrusterLevel() const
{
    return hf_ok() ? g_hf.throttle_get(g_hf.ctx) : 0.0;
}

int VESSEL4::GetNavMode() const
{
    return hf_ok() ? g_hf.navmode_get(g_hf.ctx) : KILLROT;
}

void VESSEL4::SetNavMode(int navmode)
{
    char buf[64];
    snprintf(buf, sizeof(buf), "caps: navmode -> %d", navmode);
    shim_log(buf); // v0: navmode is host-owned; record the intent
}

double VESSEL4::GetSimTime() const
{
    return hf_ok() ? g_hf.sim_time(g_hf.ctx) : 0.0;
}

ShimVesselCaps VESSEL4::Caps() const
{
    ShimVesselCaps c;
    memset(&c, 0, sizeof(c));
    c.empty_mass_kg = empty_mass;
    c.size_m = size;
    c.n_thrusters = (int)thrusters.size();
    for (size_t i = 0; i < thrusters.size() && i < OSDK_MAX_THRUSTERS; ++i) {
        const Thruster &t = thrusters[i];
        c.thruster[i][0] = t.dir.x;
        c.thruster[i][1] = t.dir.y;
        c.thruster[i][2] = t.dir.z;
        c.thruster[i][3] = t.maxthrust;
        c.thruster[i][4] = t.pos.x;
        c.thruster[i][5] = t.pos.y;
        c.thruster[i][6] = t.pos.z;
    }
    return c;
}
