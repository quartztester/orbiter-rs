// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T62 Orbitersdk shim — VESSEL4 base-class compatibility header.
//
// Declares the v0 subset of upstream `VESSEL4` (orbiter-ref
// Orbitersdk/include/VesselAPI.h, MIT — see LICENSE-PROVENANCE.md) with the
// 2010-era 2-argument constructor SSV sources use
// (`Atlantis(void* ctx, const std::string& name) : VESSEL4(ctx, name)`,
// SSV OV/Atlantis.h:319 area). Method NAMES and parameter shapes follow
// upstream so real addon code compiles unchanged; the vtable layout is OURS
// (source-level recompilation, no MSVC-ABI constraint).
// Unimplemented upstream methods are NOT declared: compilation fails loudly
// rather than lying at runtime. Declared-but-stubbed methods warn once.
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_VESSEL_H
#define ORBITERSDK_SHIM_VESSEL_H

#include <string>
#include <vector>

#include "Vector.h"
#include "orbitersdk_shim_abi.h"

typedef void *FILEHANDLE; /* upstream legacy typedef */
typedef void *oapiVCRef;  /* vessel-context handle (opaque here) */

/* upstream ThrusterGroupEnum (subset, values match VesselAPI.h) */
enum ThrusterGroupEnum {
    NA_ANY = 0,
    NA_MAIN = 1,
    NA_ASCENT = 2,
    NA_DESCENT = 3,
    NA_ORBITAL = 4,
    NA_LATERAL = 5,
    NA_UP = 6,
    NA_DOWN = 7,
    NA_FWD = 8,
    NA_AFT = 9,
    NA_ROT = 10
};

/* shim v0 navmode vocabulary (host-owned; see ShimHostFunctions::navmode_get) */
enum NavModeEnum { KILLROT = 0, HOLD = 1, PROGRADE = 2, RETROGRADE = 3 };

struct DeclMESH; // Mesh.h

class VESSEL4 {
public:
    VESSEL4(void *ctx, const std::string &name);
    virtual ~VESSEL4();

    // ---- callback virtuals (v0 subset; default no-ops, upstream order of
    // appearance in VesselAPI.h) ----
    virtual void clbkSetClassCaps(FILEHANDLE cfg);
    virtual void clbkPreStep(double simt, double simdt);
    virtual void clbkPostStep(double simt, double simdt, double ast);
    virtual int clbkMsg(int msg, const char *charparam);
    virtual void clbkTACChange(int id1, int id2);

    const std::string &GetName() const { return name; }

    // ---- class-definition methods (called from clbkSetClassCaps) ----
    void SetEmptyMass(double mass);   // [kg], recorded + host-notified
    void SetSize(double dim);         // [m], recorded + host-notified
    void SetSize(double x, double y, double z); // upstream 3-arg form: records max
    void SetMesh(int meshgrp, const char *fname, MATRIX3 *rot = NULL,
                 VECTOR3 *pos = NULL); // warn-stub (mesh registry v0)
    int AddThruster(int group, int model, const VECTOR3 &pos, double maxthrust,
                    double maxlim = 1.0); // recorded; default dir -Z
    bool SetThrusterDir(int idx, const VECTOR3 &dir); // recorded

    // ---- runtime methods ----
    void SetThrusterLevel(double level); // host throttle outbox
    double GetThrusterLevel() const;     // host throttle readback
    int GetNavMode() const;              // host navmode
    void SetNavMode(int navmode);        // host navmode
    double GetSimTime() const;           // oapiGetSimTime shortcut

    // ---- shim internals ----
    void DrivePreStep(double simt, double simdt) { clbkPreStep(simt, simdt); }
    int DriveMsg(int msg, const char *p) { return clbkMsg(msg, p); }
    ShimVesselCaps Caps() const;

protected:
    void *vesselctx;
    std::string name;
    double empty_mass;
    double size;
    struct Thruster {
        VECTOR3 pos, dir;
        double maxthrust;
    };
    std::vector<Thruster> thrusters;

private:
    VESSEL4(const VESSEL4 &);
    VESSEL4 &operator=(const VESSEL4 &);
};

#endif // ORBITERSDK_SHIM_VESSEL_H
