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

/* ---- T65 classic handle + enum vocabulary (third-party vessel addons) ----
 * Upstream shapes (VesselAPI.h, MIT); opaque pointers keep assignments
 * type-free exactly like the classic int-style handles. Undeclared symbols
 * here would be a compile-fail per coverage discipline — these are the
 * walls HR1/Luna3/Pylon actually hit, nothing speculative. */
struct DeclMESH; // fwd (Mesh.h) — needed by the typedefs below
class VESSEL4;   // fwd — VESSEL2/VESSEL/AirfoilDataFn reference it
typedef void *MESHHANDLE;        /* vessel mesh slot handle */
/* The 2005..2010 addons we build (Pylon/HR1) store these in plain ints and
 * compare against 0 — int handles fit both, void* broke `int h = ...`. */
typedef int PROPELLANT_HANDLE;   /* propellant resource */
/* 2005-era RCS/attitude modes (Get/SetAttitudeMode, Pylon) */
enum AttitudeModeEnum { RCS_NONE = 0, RCS_BOTH, RCS_ROT, RCS_LIN, RCS_USER,
                        RCS_USER2 };
typedef int THGROUP_HANDLE;      /* thruster group */
typedef void *AIRFOILHANDLE;     /* aerodynamic control surface */
typedef void *CTRLSURFHANDLE;    /* control surface (animation-linked) */
typedef VESSEL4 VESSEL2;         /* Orbiter 2005-era vessel base name
                                  * (Pylon); same collapsed v0 class */
typedef void *SURFHANDLE;        /* texture/surface registration handle */

/* classic CreateAirfoil3 lift-data callback (HR1 hlift/vlift; classic
 * signature: (vessel, aoa/beta, mach, reynolds, ctx, cl, cm, cd)) */
typedef void (*AirfoilDataFn)(VESSEL4 *v, double a, double M, double Re,
                              void *context, double *cl, double *cm,
                              double *cd);

/* classic airfoil control-surface vocabulary (VesselAPI.h values) */
enum AirfoilCtrlEnum {
    AIRCTRL_NONE = 0, AIRCTRL_ELEVATORTRIM, AIRCTRL_ELEVATOR,
    AIRCTRL_LEVATORR, AIRCTRL_LEVATORL, AIRCTRL_AILERON, AIRCTRL_RUDDER,
    AIRCTRL_FLAP, AIRCTRL_SPOILER, AIRCTRL_SPEEDBRAKE, AIRCTRL_LEV
};
enum AirfoilAxisEnum {
    AIRCTRL_AXIS_NONE = -1, AIRCTRL_AXIS_XPOS = 0, AIRCTRL_AXIS_XNEG,
    AIRCTRL_AXIS_YPOS, AIRCTRL_AXIS_YNEG, AIRCTRL_AXIS_ZPOS,
    AIRCTRL_AXIS_ZNEG
};

/* SetMeshVisibilityMode flags (upstream) */
#define MESHVIS_ALWAYS 0x01
#define MESHVIS_VC     0x02
#define MESHVIS_EXT   0x04

/* classic thruster-group ids used by CreateThrusterGroup (2010 enum, the
 * NA_* enum above is the navmode-group subset; names/values upstream) */
enum ThrusterGroupClassicEnum {
    THGROUP_MAIN = 0, THGROUP_RETRO, THGROUP_HOVER, THGROUP_REFUEL,
    THGROUP_DOCK, THGROUP_USER,
    THGROUP_ATT_PITCHUP, THGROUP_ATT_PITCHDOWN, THGROUP_ATT_BANKLEFT,
    THGROUP_ATT_BANKRIGHT, THGROUP_ATT_YAWLEFT, THGROUP_ATT_YAWRIGHT,
    THGROUP_ATT_LEFT, THGROUP_ATT_RIGHT, THGROUP_ATT_UP, THGROUP_ATT_DOWN,
    THGROUP_ATT_FORWARD, THGROUP_ATT_BACK
};

/* classic CreateAirfoil3 type argument */
enum LiftModelEnum { LIFT_VERTICAL = 0, LIFT_HORIZONTAL, LIFT_NORMAL };

/* classic touchdown point record (SetTouchdownPoints payload) */
struct TOUCHDOWNVTX {
    VECTOR3 pos;
    float size, rsize, sstatic, sdynamic;
};

/* classic particle stream spec (AddParticleStream payload). Field names/
 * order follow upstream; v0 stores nothing (warn-stub), the record is
 * accepted as-is so brace-init addon code compiles unchanged. */
struct PARTICLESTREAMSPEC {
    enum TYPE { DIFFUSE, EMISSIVE };
    enum LVL_MODEL { CONST, LIN, SQU, INV, SQRT, LVL_PSQRT, LVL_PSLIN,
                     LVL_EXP };
    enum ATM_MODEL { NONE, LIN_P, LIN_ATM, EXP_P, EXP_ATM, PLOG, ATM_PLOG,
                     ATM_PLIN, ATM_PEXP };
    int type;
    double maxage;
    int numpart;
    double maxemit;
    double emitrate;
    int numemit;
    int lvlmodel;
    int atmmodel;
    double lvlext1, lvlext2, atmext1, atmext2;
    VECTOR3 color1, color2, color;
};

/* classic mesh-animation transforms live in Mesh.h (MGROUP_TRANSFORM);
 * T65 adds MGROUP_SCALE there (HR1 constructs one as a static). */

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
typedef void *VISHANDLE;         /* visual/texture instance (classic) */
typedef int THRUSTER_HANDLE;     /* classic int handle (see above) */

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
    /* T65 (Pylon 2005-era fields; the record is a superset of the classic
     * 2010 shape, `version` tells readers which fields are meaningful) */
    VECTOR3 rpos, rvel;    /* relative state (2005 VESSELSTATUS names) */
    OBJHANDLE rbody;       /* reference body for rpos/rvel */
    int flag;              /* 2005 status flags */
    void *fuel, *thruster, *dockinfo; /* 2005 optional detail arrays */
};

class VESSEL4 {
public:
    VESSEL4(void *ctx, const std::string &name);
    VESSEL4(OBJHANDLE hVessel, int flightmodel); /* classic ctor (HR1 et al.) */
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
                 VECTOR3 *pos = NULL); // T66: records the mesh key (rot/pos ignored)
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

    // ---- T65 classic vessel-definition surface (HR1/Luna3/Pylon walls;
    // coverage discipline: warn-stub = accepts the call, changes nothing) --
    int AddMesh(const char *fname, const MATRIX3 *rot = NULL,
                const VECTOR3 *pos = NULL, int meshgrp = 0); // T66 -> mesh index, -1 unknown
    int AddMesh(const char *fname, const VECTOR3 *pos,
                int meshgrp = 0);                   // T66 -> mesh index, -1 unknown
    PROPELLANT_HANDLE CreatePropellantResource(double maxprop); // warn-stub
    THRUSTER_HANDLE CreateThruster(const VECTOR3 &pos, const VECTOR3 &dir,
                                   double maxthrust, PROPELLANT_HANDLE prp,
                                   double isp);     // warn-stub -> recorded thruster
    THGROUP_HANDLE CreateThrusterGroup(const THRUSTER_HANDLE *thlist, int n,
                                       int type);   // warn-stub
    void AddExhaust(THRUSTER_HANDLE hthr, double len, double rad,
                    const VECTOR3 &pos, const VECTOR3 &dir,
                    const void *tex = NULL);        // warn-stub
    double GetEmptyMass() const;                    // implemented: empty mass
    double GetPropellantMass(PROPELLANT_HANDLE h) const;    // warn-stub -> 0
    double GetPropellantMaxMass(PROPELLANT_HANDLE h) const; // warn-stub -> 0
    unsigned int GetPropellantCount() const;        // warn-stub -> 0
    PROPELLANT_HANDLE GetPropellantHandleByIndex(unsigned int idx) const; // warn-stub -> 0
    double GetThrusterGroupLevel(int group) const;  // warn-stub -> 0 (v0 single throttle)
    bool SetThrusterGroupLevel(int group, double level); // warn-stub (v0 = main throttle)
    void SetPropellantMass(PROPELLANT_HANDLE h, double m); // warn-stub
    void SetThrusterRef(THRUSTER_HANDLE h, const VECTOR3 &pos); // warn-stub
    void ClearMeshes(int meshgrp = 0);              // T66: clears recorded mesh keys
    void SetEnableFocus(bool enable);               // warn-stub
    bool SetThrusterLevel(THRUSTER_HANDLE h, double level); // warn-stub (2010 per-thruster form)
    bool SendBufferedKey(int key, bool down, char *kstate); // warn-stub -> false
    int GetAttitudeMode() const;              // warn-stub -> RCS_NONE
    void SetAttitudeMode(int mode);           // warn-stub
    bool ActivateNavmode(int navmode);        // warn-stub (host navmode later)
    bool DeactivateNavmode(int navmode);      // warn-stub
    char *GetClassName();                     // warn-stub -> class name buffer
    bool AttachChild(OBJHANDLE child, ATTACHMENTHANDLE &parentAtt,
                     ATTACHMENTHANDLE &childAtt); // warn-stub -> false
    bool DetachChild(ATTACHMENTHANDLE &att, double vel); // warn-stub -> false
    void AddForce(const VECTOR3 &f, const VECTOR3 &pos); // warn-stub (no force rig)
    int InsertMesh(const char *fname, int meshgrp = 0,
                   const VECTOR3 *pos = NULL); // T66 -> mesh index, -1 unknown
    void GetAttachmentParams(ATTACHMENTHANDLE ah, VECTOR3 &pos, VECTOR3 &dir,
                             VECTOR3 &rot) const;    // warn-stub -> zeros
    void AddParticleStream(PARTICLESTREAMSPEC *css, const VECTOR3 &pos,
                           const VECTOR3 &dir, const double *level = NULL,
                           int model = 0);          // warn-stub
    AIRFOILHANDLE CreateAirfoil3(int type, const VECTOR3 &p1,
                                 AirfoilDataFn fndata, double d1, double d2,
                                 double d3, double d4); // warn-stub -> NULL
    int AddMesh(MESHHANDLE mh, const VECTOR3 *offset = NULL,
                int meshgrp = 0);               // T66: mh from oapiLoadMeshGlobal; -1 if NULL
    void SetMeshVisibilityMode(int meshgrp, int vismode); // v0: no-op
    CTRLSURFHANDLE CreateControlSurface3(int type, double size1, double size2,
                                         const VECTOR3 &pos, int axis,
                                         double defl);   // warn-stub -> NULL
    double GetAirspeed() const;                 // warn-stub -> 0
    double GetMachNumber() const;               // warn-stub -> 0
    void SetCameraOffset(const VECTOR3 &ofs);   // warn-stub
    void SetCameraDefaultDirection(const VECTOR3 &dir,
                                   double rot = 0.0); // warn-stub
    void SetCameraRotationRange(double lmin, double lmax, double pmin,
                                double pmax);   // warn-stub
    void SetTouchdownPoints(const TOUCHDOWNVTX *ctx, int nctx,
                            int active = -1);       // warn-stub
    void SetDockParams(const VECTOR3 &pos, const VECTOR3 &dir,
                       const VECTOR3 &rot);         // warn-stub
    void ParseScenarioLineEx(const char *line, void *status); // warn-stub
    void SaveDefaultState(FILEHANDLE scn);          // warn-stub

    // ---- T65 classic callback virtuals (default no-op/0) ----
    virtual void clbkLoadStateEx(FILEHANDLE scn, void *status);
    virtual void clbkSaveState(FILEHANDLE scn);
    virtual int clbkConsumeBufferedKey(int key, bool down, char *kstate);
    virtual bool clbkLoadVC(int id);

    // ---- shim internals ----
    void DrivePreStep(double simt, double simdt) { clbkPreStep(simt, simdt); }
    int DriveMsg(int msg, const char *p) { return clbkMsg(msg, p); }
    ShimVesselCaps Caps() const;
    int record_mesh(const char *fname); // T66 (shim.cpp mesh table)
    const std::vector<std::string> &MeshNames() const { return meshnames; }

protected:
    void *vesselctx;
    std::string name;
    double empty_mass;
    double size;
    /* T66: normalised mesh keys requested via AddMesh/SetMesh/InsertMesh
     * (vendored addon mesh table only); read back by the host through the
     * optional orbitersdk_addon_mesh_count/_mesh_name exports. */
    std::vector<std::string> meshnames;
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
