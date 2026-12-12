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
#include "Mesh.h"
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
class VESSEL4;   // defined below; needed by the handle typedefs

/* ---- legacy handle typedefs (classic VesselAPI.h story) ----------------
 * Upstream: OBJHANDLE was an opaque object handle that the vessel code
 * treats as VESSEL* (oapiGetVesselInterface bridged the two); in the 2016
 * API they collapsed into one class. For source compat we collapse the
 * same way: OBJHANDLE == VESSEL4* and VESSEL is the classic name of the
 * vessel class. Consistency: oapiGetVesselInterface becomes an alias cast,
 * `hV == oapiGetVesselByIndex(i)` comparisons stay valid. */
typedef VESSEL4 VESSEL;          /* classic class name */
typedef VESSEL4 *OBJHANDLE;      /* object handle == vessel pointer (v0) */
typedef void *ATTACHMENTHANDLE;  /* opaque (classic) */
typedef void *THRUSTER_HANDLE;   /* opaque (classic) */

/* classic VESSELSTATUS2 (GetStatusEx/DefSetStateEx payload). Field set =
 * what 2010-era addon code touches (SSVlib: version, status, surf_*,
 * vrot, arot); version lets a shim reader detect the record shape. */
struct VESSELSTATUS2 {
    int version;
    double mjd;
    int status;            /* surface/orbital/landed mode (classic enum int) */
    VECTOR3 pos, vel;      /* state vector (classic layout) */
    double fv1, fv2;       /* throttle groups */
    int navmode;
    VECTOR3 vrot, arot;    /* rotational state */
    double surf_lat, surf_lng, surf_hdg, surf_rad;
    OBJHANDLE base;
};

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
    // T63: extended state exchange (classic signatures; shim default =
    // no-op/0, addons overriding them get called through GetStatusEx path
    // in a later milestone — declared so vessel classes compile unchanged)
    virtual void clbkSetStateExt(VESSELSTATUS2 *status);
    virtual int clbkGetStateExt(VESSELSTATUS2 *status);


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

    // ---- T63 vessel-query surface (SSVlib). Coverage per line; shim.cpp
    // implements the real ones, warn-once stubs otherwise. ----
    OBJHANDLE GetHandle();                    // implemented: self (v0 collapse)
    double GetMass() const;                   // implemented: empty mass
    void GetRelativePos(OBJHANDLE hObj, VECTOR3 &rpos) const; // warn-stub -> zero
    void GetGlobalPos(VECTOR3 &pos) const;      // warn-stub -> zero
    void GetRelativeVel(OBJHANDLE hObj, VECTOR3 &rvel) const; // warn-stub -> zero
    void GetRotationMatrix(MATRIX3 &m) const; // warn-stub -> identity
    OBJHANDLE GetSurfaceRef();                // warn-stub -> self
    void GetStatusEx(VESSELSTATUS2 *status) const;      // warn-stub (version stamped)
    void DefSetStateEx(const VESSELSTATUS2 *status);    // warn-stub
    unsigned int AttachmentCount(bool excludeExternal) const;   // warn-stub -> 0
    ATTACHMENTHANDLE GetAttachmentHandle(bool excludeExternal, unsigned int idx) const; // -> NULL
    OBJHANDLE GetAttachmentStatus(ATTACHMENTHANDLE ah) const;   // warn-stub -> NULL
    unsigned int GetThrusterCount() const;    // implemented: recorded thrusters
    THRUSTER_HANDLE GetThrusterHandleByIndex(unsigned int idx) const; // implemented
    bool GetThrusterDir(THRUSTER_HANDLE h, VECTOR3 &dir) const;  // implemented: recorded
    bool GetThrusterRef(THRUSTER_HANDLE h, VECTOR3 &ref) const;  // implemented: recorded
    bool GetThrusterLevel(THRUSTER_HANDLE h, double &level) const; // implemented: recorded
    double GetThrusterLevel(THRUSTER_HANDLE h) const; // implemented: host throttle (2010 scalar form)
    double GetThrusterMax(THRUSTER_HANDLE h) const; // implemented: recorded
    double GetThrusterIsp(THRUSTER_HANDLE h) const; // warn-stub -> 0 (no ISP model yet)
    void Local2Global(const VECTOR3 &l, VECTOR3 &g) const; // warn-stub -> copy
    void Global2Local(const VECTOR3 &g, VECTOR3 &l) const; // warn-stub -> copy
    void LocalRot(const VECTOR3 &l, VECTOR3 &g) const;     // warn-stub -> copy
    void GlobalRot(const VECTOR3 &g, VECTOR3 &l) const;    // warn-stub -> copy
    int CreateAnimation(double t0 = 0.0);      // warn-stub -> -1 (no anim rig v0)
    ANIMATIONCOMPONENT_HANDLE AddAnimationComponent(int anim, double t0,
                                                    double t1,
                                                    MGROUP_TRANSFORM *transf,
                                                    ANIMATIONCOMPONENT_HANDLE parent = NULL); // warn-stub -> NULL
    void SetAnimation(int anim, double t);     // warn-stub (no anim rig v0)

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
