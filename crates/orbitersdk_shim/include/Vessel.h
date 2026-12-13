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
#include <type_traits>  // T71: VESSEL2 converting-ctor trait
#include "windows.h" // own minimal alias: DWORD/HANDLE etc — header must be self-contained (macOS clang found Vessel.h order-dependent)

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
/* classic altitude modes (2005 Vessel.h: SURFACE/RETRO spelled *_GROUND) */
enum AltitudeMode { ALTMODE_RADIAL = 0, ALTMODE_NORMAL = 1,
                    ALTMODE_GROUND = 2, ALTMODE_RETRO = 3 };
typedef void *AIRFOILHANDLE;     /* aerodynamic control surface */
typedef void *CTRLSURFHANDLE;    /* control surface (animation-linked) */
/* VESSEL2 base + VESSEL4 definition at bottom of this header */
typedef VESSEL4 VESSEL3;         /* Orbiter 2008-era vessel base name (T68) */
typedef void *SURFHANDLE;        /* texture/surface registration handle */
typedef void *PSTREAM_HANDLE;    /* classic particle-stream handle (T68) */
/* T67: 2010 device-mesh handle. Upstream aliases oapi::Mesh*; the shim's
 * mesh model is the DeclMESH name-handle, so alias that (SRB/SLC6 pass
 * these to oapiSetTexture/oapiEditMeshGroup, never touch geometry). */
typedef DeclMESH *DEVMESHHANDLE;
/* T71 (Atlantis purge-seal repaint): classic material record + mesh
 * material get/set. Declared here (not Orbitersdk.h) so shim.cpp, which
 * implements the warn-stubs, sees the type without the umbrella include. */
struct MHASSAUX { float r, g, b, a; };
struct MATERIAL {
    MHASSAUX ambient, diffuse, specular, emissive;
    float shininess = 0.0f;
    SURFHANDLE tex = NULL;
};
bool oapiMeshMaterial(DEVMESHHANDLE hMesh, unsigned int idx,
                      MATERIAL *mat);        /* warn-stub -> false */
bool oapiSetMaterial(DEVMESHHANDLE hMesh, unsigned int idx,
                     MATERIAL *mat);         /* warn-stub -> false */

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

/* SetMeshVisibilityMode flags — exact upstream values (2024 OrbiterAPI.h
 * 2112-2117; T69 replaces the earlier 3-value placeholder set, which
 * mis-numbered ALWAYS/VC and lacked EXTERNAL/COCKPIT/EXTPASS/NEVER that SSV
 * uses 250+ times). Shim has no renderer: values are source-compat only. */
#define MESHVIS_NEVER     0x00
#define MESHVIS_EXTERNAL  0x01
#define MESHVIS_COCKPIT   0x02
#define MESHVIS_ALWAYS    (MESHVIS_EXTERNAL|MESHVIS_COCKPIT)
#define MESHVIS_VC        0x04
#define MESHVIS_EXTPASS   0x10

/* classic particle/exhaust-stream handle (AddExhaustStream/AddExhaust
 * return value, 2010 VesselAPI.h; opaque PARTICULATE*) */
typedef void *PARTICULATEHANDLE;

/* T70 forward decls for clbkDrawHUD (full definitions: HUDPAINTSPEC in
 * Orbitersdk.h, Sketchpad in DrawAPI.h — DrawAPI includes Vessel.h, so
 * only forward names are visible here) */
struct HUDPAINTSPEC;
namespace oapi { class Sketchpad; }

/* manual-control device/mode vocabulary (GetManualControlLevel args) */
enum ManualControlDevice { MANCTRL_ANYDEVICE = 0, MANCTRL_JOYSTICK,
                           MANCTRL_RHC, MANCTRL_THC, MANCTRL_MDC };
enum ManualControlMode { MANCTRL_ANYMODE = 0, MANCTRL_ATTITUDEMODE,
                         MANCTRL_ATTMODE = MANCTRL_ATTITUDEMODE,
                         MANCTRL_TRANSLATIONMODE };

/* classic nav-mode ids (Atlantis ActivateNavmode set; 2010 VesselAPI.h) */
enum Navmode {
    NAVMODE_KILLROT = 0, NAVMODE_HLDATTITUDE, NAVMODE_HOLD,
    NAVMODE_PROGRADE, NAVMODE_RETROGRADE, NAVMODE_RADIAL,
    NAVMODE_ANTIRADIAL, NAVMODE_CIRCULARIZE, NAVMODE_HOLDALT,
    NAVMODE_INCLINATION, NAVMODE_KILLROT2 /* SSV spelling alias, inert */
};

/* MFD-addon mode-registration spec (third-party MFDAPI circa 2010-2016;
 * MFDAPI.h itself is NOT vendored — minimal re-declaration of ONLY the
 * fields Atlantis touches; Register/UnregisterMFDMode are warn-stubs). */
struct MFDMODESPECEX {
    const char *name;
    int key;
    void *context;
    int (*msgproc)(unsigned int msg, unsigned int mfd, WPARAM wparam,
                   LPARAM lparam);
};
/* opaque MFD button-menu record (MDU/CRT pass it through; never read here) */
struct MFDBUTTONMENU;

/* classic thruster-group ids used by CreateThrusterGroup (2010 enum, the
 * NA_* enum above is the navmode-group subset; names/values upstream) */
enum ThrusterGroupType {
    THGROUP_MAIN = 0, THGROUP_RETRO, THGROUP_HOVER, THGROUP_REFUEL,
    THGROUP_DOCK, THGROUP_USER,
    THGROUP_ATT_PITCHUP, THGROUP_ATT_PITCHDOWN, THGROUP_ATT_BANKLEFT,
    THGROUP_ATT_BANKRIGHT, THGROUP_ATT_YAWLEFT, THGROUP_ATT_YAWRIGHT,
    THGROUP_ATT_LEFT, THGROUP_ATT_RIGHT, THGROUP_ATT_UP, THGROUP_ATT_DOWN,
    THGROUP_ATT_FORWARD, THGROUP_ATT_BACK
};
/* thruster-group type name (2016 spelling; SSV casts
 * static_cast<THGROUP_TYPE>(THGROUP_USER+n) in Atlantis/OV) */
typedef enum ThrusterGroupType THGROUP_TYPE;

/* classic CreateAirfoil3 type argument */
enum LiftModelEnum { LIFT_VERTICAL = 0, LIFT_HORIZONTAL, LIFT_NORMAL };

/* classic touchdown point record (SetTouchdownPoints payload) */
struct TOUCHDOWNVTX {
    VECTOR3 pos;
    /* T70: classic 2010 names (stiffness/damping/mu/mu_lng). The
     * size/rsize/sstatic/sdynamic spellings below must stay: SRB/OTS
     * positional brace-init maps 1e5,1e2,0.5[,0.005] onto them. */
    float stiffness = 0.f, damping = 0.f, mu = 0.f, mu_lng = 0.f;
    float size = 0.f, rsize = 0.f, sstatic = 0.f, sdynamic = 0.f;
};

/* classic colour records (VesselAPI.h; PARTICLESTREAMSPEC + light specs
 * carry them, T67) */
struct COLOUR4 {
    float r, g, b, a;
};
struct COLOUR3 {
    float r, g, b;
};

/* classic particle-stream spec (AddParticleStream payload). Field names/
 * order follow upstream; v0 stores nothing (warn-stub), the record is
 * accepted as-is so brace-init addon code compiles unchanged. */
struct PARTICLESTREAMSPEC {
    enum TYPE { DIFFUSE, EMISSIVE };
    /* upstream 2010 enumerator spellings (LVL_/ATM_ prefixed; SSV refers
     * to PARTICLESTREAMSPEC::LVL_PSQRT, ::ATM_PLOG, ::LVL_FLAT, ::ATM_FLAT
     * as qualified enum values, so the names are the full tokens) */
    enum LEVELMODEL { LVL_CONST, LVL_LIN, LVL_SQU, LVL_INV, LVL_SQRT,
                      LVL_PSQRT, LVL_PSLIN, LVL_EXP, LVL_FLAT,
                      LVL_PLIN /* T68: ET/MLP use it; appended (values are
                                  symbolic for SSV, order not load-bearing) */ };
    enum ATMMODELMODEL { ATM_NONE, ATM_LIN_P, ATM_LIN_ATM, ATM_EXP_P,
                         ATM_EXP_ATM, ATM_PLOG, ATM_ATM_PLOG, ATM_ATM_PLIN,
                         ATM_PEXP, ATM_EXP_DIST, ATM_EXP_ALT, ATM_FLAT,
                         ATM_CLOUD,
                         ATM_PLIN /* T71: SSV reentry spec spelling (Atlantis
                                    rps); appended, symbolic for SSV */ };
    /* T67: classic 2010 field order. SRB/OV brace-init positionally, so
     * order/count are load-bearing (verified against SSV SRB.cpp inits):
     * level/atm models sit AFTER 8 state fields, right before their ext
     * pairs, and the three COLOUR4 records come last. */
    int levelmodel;
    double maxage;
    int numpart;
    double maxemit, emitrate;
    int numemit;
    double minvc, maxvc; /* inter-particle spacing bounds */
    int type;
    int levelmap;  /* upstream field names */
    double lvlext1, lvlext2;
    int atmsmap;
    double atmext1, atmext2;
    COLOUR4 color1, color2, color;
    /* T67: SSV attaches a texture to exhaust/contrail specs (SSV 2017
     * build; upstream has no such field — appended, so the positional
     * 15-value classic brace inits above keep matching). */
    SURFHANDLE tex = NULL;
    /* T70: SSV's 2016 PSSpec field spelling (RCS/exhaust specs, assigned
     * by name; appended after tex so positional classic inits unaffected). */
    VECTOR3 srcpos;
    double srcsize = 0.0, srcrate = 0.0, v0 = 0.0, srcspread = 0.0,
           lifetime = 0.0, growthrate = 0.0, atmslowdown = 0.0,
           lmin = 0.0, lmax = 0.0, atmsmin = 0.0, atmsmax = 0.0;
    double amin = 0.0, amax = 0.0;  /* T71: 2016 atm-ext bounds (Atlantis RCS) */
    int ltype = DIFFUSE;
};

/* ---- T67 classic light + mesh-edit records (SSV SRB/CT/OV walls) -------
 * LightEmitter: upstream class returned by AddPointLight/SpotLight; v0
 * stores nothing (warn-stub), Activate is the only member SSV touches. */
class LightEmitter {
public:
    /* upstream VisibilityState enum (SightModel visibility), T68 */
    enum VisibilityState {
        VIS_ALWAYS = 0, VIS_FULLVIEW = 1, VIS_SURFACE = 2, VIS_NONE = 3
    };
    virtual ~LightEmitter() {}
    void Activate(bool enable);      // shim.cpp: warn-stub
    bool IsActive() const { return active; }
    /* T70: SSV moves/mutes its SSME/SRB lights every frame (warn-stub
     * inline: v0 has no light rig). */
    void SetPosition(const VECTOR3 &pos) { (void)pos; }
    void SetDirection(const VECTOR3 &dir) { (void)dir; }
    void SetIntensity(double level) { (void)level; }  // T71 warn-stub inline
    void SetVisibility(int mode) { (void)mode; }      // T71b warn-stub inline
    void SetEnabledState(bool enable) { active = enable; }
private:
    bool active = false;
};
typedef LightEmitter *LIGHTHANDLE;
struct BEACONLIGHTSPEC;         /* defined below (beacon block); fwd for AddBeacon */

/* classic group-edit spec (oapiEditMeshGroup payload, 2010 VesselAPI.h).
 * Field set = what SSV writes (flags/Vtx/nVtx/vIdx/UsrFlag); flag values
 * are shim-internal (the warn-stub never interprets them). */
enum GroupEditFlags {
    GRPEDIT_SETDIFFUSE = 0x1, GRPEDIT_SETAMBIENT = 0x2,
    GRPEDIT_SETSPECULAR = 0x4, GRPEDIT_SETSPECULAREXP = 0x8,
    GRPEDIT_SETTEXTURE = 0x10, GRPEDIT_SETEMISSIVITY = 0x20,
    GRPEDIT_SETTRANSPARENCY = 0x40, GRPEDIT_SETUSERFLAG = 0x80,
    GRPEDIT_VTXCOLARDIFFUSE = 0x100, GRPEDIT_VTXCOLARAMBIENT = 0x200,
    GRPEDIT_VTXCOLARSPECULAR = 0x400, GRPEDIT_VTXTEX = 0x800,
    GRPEDIT_VTXY = 0x1000, GRPEDIT_APPLYALL = 0x8000,
    /* T72: 2016 vertex-edit flags (CISS bellow animation) */
    GRPEDIT_VTXCRD = 0x10000, GRPEDIT_VTXNML = 0x20000,
    GRPEDIT_VTXTUVA = 0x40000
};
struct NTVERTEX; /* fwd: full definition below (GetMeshGroup record) */
struct GROUPEDITSPEC {
    unsigned int flags;
    COLOUR4 diffuse, ambient, specular;
    float specexp;
    SURFHANDLE tex;
    double emis, transp;
    unsigned int UsrFlag;
    unsigned int nVtx;
    NTVERTEX *Vtx;        /* T72: typed (CISS reads Vtx[k].x/.nx; 240 errors) */
    unsigned int *vIdx;   /* VERTTEXIDX* */
};

/* T71 (CISS.h): classic oapiGetMeshGroup request record. NTVERTEX is the
 * 2010 DrawAPI textured vertex; fields CISS stores/traverses. */
struct NTVERTEX {
    float x, y, z;
    float nx, ny, nz; /* T72: 2016 spelling (CISS ges.Vtx[k].nx etc.) */
    float tu, tv;
    DWORD color;
};
struct GROUPREQUESTSPEC {
    unsigned int igroup;
    unsigned int nVtx;
    NTVERTEX *Vtx;
    unsigned int nIdx;
    unsigned int *Idx;
    unsigned int *VtxPerm;
    unsigned int *IdxPerm;
    unsigned int TexIdx;
};

/* classic lift-coefficient function (SetLiftCoeffFunc; 0/NULL = default) */
typedef double (*LIFTFUNCTION)(const VESSEL4 *vsl, float mach, float alpha,
                               void *param);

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
/* T73: OrbitDAP fork record tags (defined in Orbitersdk.h; fwd here keeps
 * Vessel.h self-contained for the GetElements warn-stub). */
struct ELEMENTS;
struct ORBITPARAM;
/* Undock(ALLDOCKS) classic sentinel */
#define ALLDOCKS ((DOCKHANDLE)-1)
typedef void *NOTEHANDLE;        /* nav-mode note (classic, opaque) */
typedef void *DOCKHANDLE;        /* docking port (classic, opaque) */
typedef void *CAMERAHANDLE;      /* D3D9Client camera (classic, opaque) */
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
    /* T73: 2005-era legacy detail counters (SSV DragChute clbkSetStateEx
     * probes them; version tells readers these are only meaningful for the
     * 2005 superset, same rule as fuel/thruster/dockinfo above) */
    int xpdr, port;        /* 2005 crosspair / port id */
    int nthruster, nfuel, ndockinfo; /* array counts for the above */
};

/* Orbiter 2005-era vessel base name. Real class (not a VESSEL4 typedef):
 * SSV OV/VCAI.h writes `class VESSEL2;` (legal only against a class) AND
 * Atlantis passes its `this` (VESSEL4-derived) to a VESSEL2* parameter —
 * the only way an implicit pointer conversion exists is base/derived, so
 * VESSEL2 is the (data-free) polymorphic base of VESSEL4: everything in
 * VESSEL4 is reachable through a VESSEL4*, while VESSEL2* carries just the
 * classic VESSEL2-era surface VCAI actually calls (clbkVCMouseEvent). */
class VESSEL2 {
public:
    virtual ~VESSEL2() {}
    virtual bool clbkVCMouseEvent(int id, int event, VECTOR3 &p); // shim: warn-stub -> false
};

class VESSEL4 : public VESSEL2 {
public:
    VESSEL4(void *ctx, const std::string &name);
    VESSEL4(OBJHANDLE hVessel, int flightmodel = 1); /* classic ctor (HR1 et al.);
                                  * T67: SSV vessel classes call it 1-arg
                                  * (SRB(OBJHANDLE hObj) : VESSEL4(hObj)) */
    virtual ~VESSEL4();

    // ---- callback virtuals (v0 subset; default no-ops, upstream order of
    // appearance in VesselAPI.h) ----
    virtual void clbkSetClassCaps(FILEHANDLE cfg);
    virtual void clbkPreStep(double simt, double simdt);
    virtual void clbkPostStep(double simt, double simdt, double ast);
    virtual int clbkMsg(int msg, const char *charparam);
    /* T68: VMSG vocabulary (values shim-internal; syntax surface only) */
#define VMSG_LUAINTERPRETER 1000
#define VMSG_LUAINSTANCE    1001
    /* T70: user-message base (SSV clbkGeneric protocol) */
#define VMSG_USER 0x10000
    virtual void clbkTACChange(int id1, int id2);
    // T63: extended state exchange (classic signatures; shim default =
    // no-op/0, addons overriding them get called through GetStatusEx path
    // in a later milestone — declared so vessel classes compile unchanged)
    virtual void clbkSetStateExt(VESSELSTATUS2 *status);
    virtual int clbkGetStateExt(VESSELSTATUS2 *status);
    /* T68: 2010 extended-state + focus callbacks (ET overrides these) */
    virtual void clbkSetStateEx(const void *status);
    virtual void clbkFocusChanged(bool input, OBJHANDLE hOldObj, OBJHANDLE hNewObj);


    /* T67: classic returns a raw char* (SSV strcmp/printf the result);
     * buffer owned by this object, stable for the vessel's lifetime. */
    const char *GetName() const { return name.c_str(); }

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
    /* T73: horizon-frame rotator + relative-frame converter (SSV fork API;
     * DragChute/AerojetDAP/AscentDAP call sites re-declared from usage).
     * Inline bodies so .so links never miss them. */
    void HorizonRot(const VECTOR3 &l, VECTOR3 &g) const { g = l; } // warn-stub -> copy
    void Local2Rel(const VECTOR3 &l, VECTOR3 &g) const { g = l; }  // warn-stub -> copy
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
    /* ---- T71 Atlantis surface (all warn-stubs; signatures re-declared
     * from SSV call sites, classic 2010/2016 spellings) ---- */
    double Version() const { return 2016; }  /* classic compat stamp */
    double GetAltitude(int altmode) const;    // warn-stub -> 0
    double GetGroundspeed() const;            // warn-stub -> 0
    double GetDynPressure() const;            // warn-stub -> 0
    static double GetAtmPressure(double altitude = 0.0);   // -> 0
    static double GetAtmDensity(double altitude = 0.0);    // -> 0
    static double GetAtmTemperature(double altitude = 0.0);// -> 0
    bool GroundContact() const;               // warn-stub -> false
    bool GetTouchdownPoints(VECTOR3 &pt1, VECTOR3 &pt2,
                            VECTOR3 &pt3) const;  // warn-stub -> false
    void SetTouchdownPoints(const VECTOR3 &pt_nose, const VECTOR3 &pt_left,
                            const VECTOR3 &pt_right); // warn-stub
    void ClearThrusterDefinitions();          // warn-stub
    void DelThruster(THRUSTER_HANDLE hthr);   // warn-stub
    bool GetThrusterMoment(THRUSTER_HANDLE hthr, VECTOR3 &Moment,
                           VECTOR3 &Force) const;   // warn-stub -> false
    bool GetThrusterDirection(THRUSTER_HANDLE hthr,
                              VECTOR3 &dir) const;  // warn-stub -> false
    bool GetThrusterParams(THRUSTER_HANDLE hthr, VECTOR3 &pos,
                           VECTOR3 &dir, double &maxthrust,
                           PROPELLANT_HANDLE &ph, double &isp0,
                           double &isp1) const;      // warn-stub -> false
    bool SetAttachmentParams(ATTACHMENTHANDLE ah, const VECTOR3 &pos,
                             const VECTOR3 &fdir,
                             const VECTOR3 &rdir);   // warn-stub -> false
    bool SetCameraMovement(const VECTOR3 &fwd_ofs, double fwd_az, double fwd_el,
                           const VECTOR3 &l_ofs, double l_az, double l_el,
                           const VECTOR3 &r_ofs, double r_az, double r_el); // -> false
    /* T71b: groundpad/CT/Xenon vocabulary (2016 VesselAPI spellings) */
    LIGHTHANDLE AddSpotLight(const VECTOR3 &pos, const VECTOR3 &dir,
                             double range, double att0, double att1,
                             double att2, double umbra, double penumbra,
                             const COLOUR4 &diffuse, const COLOUR4 &specular,
                             const COLOUR4 &ambient);   // warn-stub -> NULL
    LIGHTHANDLE AddBeacon(const BEACONLIGHTSPEC *spec); // warn-stub -> NULL
    const char *GetAttachmentId(ATTACHMENTHANDLE ah) const; // warn-stub -> ""
    int GetFlightStatus() const;                    // warn-stub -> 0
    char *GetClassNameA() const;                    // warn-stub -> ""
    double GetYaw() const;                          // warn-stub -> 0
    /* T72: trivial 2016 attitude/state getters (SSV GNC + vc consumers) */
    double GetPitch() const { return 0.0; }         // warn-stub
    double GetBank() const { return 0.0; }          // warn-stub
    double GetAOA() const { return 0.0; }           // warn-stub
    double GetSlipAngle() const { return 0.0; }     // warn-stub
    void GetAngularVel(VECTOR3 &w) const { w.x = w.y = w.z = 0; }   // warn-stub
    void GetForceVector(VECTOR3 &f) const { f.x = f.y = f.z = 0; }  // warn-stub
    bool GetThrustVector(VECTOR3 &t) const { t.x = t.y = t.z = 0; return true; } // 2016 bool form
    void GetCameraOffset(VECTOR3 &ofs) const { ofs.x = ofs.y = ofs.z = 0; } // warn-stub
    void RegisterAnimation() {}                     // warn-stub (CISS)
    /* ---- T73: GNC/vector + misc 2016/fork surface (SSV OV walls; all
     * inline warn-stubs: accept the call, change nothing) ---- */
    bool GetWeightVector(VECTOR3 &g) const { g.x = g.y = g.z = 0; return true; }
    bool GetLiftVector(VECTOR3 &l) const { l.x = l.y = l.z = 0; return true; }
    bool GetDragVector(VECTOR3 &d) const { d.x = d.y = d.z = 0; return true; }
    bool GetAirspeedVector(int frame, VECTOR3 &v) const { v.x = v.y = v.z = 0; return true; }
    bool GetGroundspeedVector(int frame, VECTOR3 &v) const { v.x = v.y = v.z = 0; return true; }
    OBJHANDLE GetEquPos(double &longitude, double &latitude, double &radius) const {
        longitude = latitude = radius = 0; return 0; }        // warn-stub
    void GetPMI(VECTOR3 &pmi) const { pmi.x = pmi.y = pmi.z = 0; } // warn-stub
    double GetAnimation(int anim) const { (void)anim; return 0.0; } // warn-stub -> 0
    bool NonsphericalGravityEnabled() const { return true; }  // fork API
    void SetWheelbrakeLevel(double level, int wheel, bool disable) {
        (void)level; (void)wheel; (void)disable; }            // fork API
    void SetMaxWheelbrakeForce(double force) { (void)force; } // fork API
    void SetDefaultPropellantResource(PROPELLANT_HANDLE h) { (void)h; } // fork API
    DWORD GetAttachmentIndex(ATTACHMENTHANDLE ah) const { (void)ah; return 0; } // 2016
    bool DelLightEmitter(LightEmitter *le) const { (void)le; return true; }     // 2016
    void CreateVariableDragElement(double *drag, double factor,
                                   const VECTOR3 &ref) const {
        (void)drag; (void)factor; (void)ref; }                // 2016
    void GetElements(OBJHANDLE body, ELEMENTS &el, ORBITPARAM *param) const {
        (void)body; (void)el; (void)param; }          // fork; records in Orbitersdk.h
    /* T73: classic docking rig (SSV ODS; warn-stubs: no dock rig in host). */
    DOCKHANDLE CreateDock(const VECTOR3 &pos, const VECTOR3 &dir,
                          const VECTOR3 &rot, bool autolock = false) {
        (void)pos; (void)dir; (void)rot; (void)autolock; return 0; }
    bool Dock(OBJHANDLE hVessel, DOCKHANDLE adock, DOCKHANDLE vdoock, int model) {
        (void)hVessel; (void)adock; (void)vdoock; (void)model; return true; }
    void Undock(DOCKHANDLE dock, double push = 0.0) { (void)dock; (void)push; }
    OBJHANDLE GetDockStatus(DOCKHANDLE dock) const { (void)dock; return 0; }
    int GetDockIndex(DOCKHANDLE dock) const { (void)dock; return -1; }
    DOCKHANDLE GetProxyDock(DOCKHANDLE dock) const { (void)dock; return 0; }
    void GetDockParams(DOCKHANDLE dock, VECTOR3 &pos, VECTOR3 &dir,
                       VECTOR3 &rot) const {
        (void)dock; pos.x = pos.y = pos.z = 0;
        dir.x = dir.y = dir.z = 0; rot.x = rot.y = rot.z = 0; }
    void MoveDock(DOCKHANDLE dock, const VECTOR3 &pos, const VECTOR3 &dir,
                  const VECTOR3 &rot) {
        (void)dock; (void)pos; (void)dir; (void)rot; }
    bool GetTargetDockAlignment(DOCKHANDLE dock, DOCKHANDLE proxydock,
                                VECTOR3 *ref, VECTOR3 *dir, VECTOR3 *rot) const {
        (void)dock; (void)proxydock; (void)ref; (void)dir; (void)rot; return false; }
    OBJHANDLE GetGravityRef() const;                // warn-stub -> NULL
    void SetCameraShiftRange(const VECTOR3 &ofsmin, const VECTOR3 &ofsmax,
                             const VECTOR3 &ofsdef);
    void SetYawMomentScale(double scale);
    void SetPitchMomentScale(double scale);
    MESHHANDLE GetMeshTemplate(MESHHANDLE proto);   // warn-stub -> proto
    int vccVis;                 /* active VC camera visibility (SSV reads) */
    PARTICULATEHANDLE AddReentryStream(const PARTICLESTREAMSPEC *spec); // NULL
    AIRFOILHANDLE CreateAirfoil2(int type, const VECTOR3 &pos,
                                 LIFTFUNCTION fn, double cl, double wa,
                                 double ar);         // warn-stub -> NULL
    /* T71: SSV's 2016 CreateAirfoil3 passes a context pointer where the
     * classic API took a numeric arg — template so any ctx type fits. */
    template <typename Fn, typename Ctx>
    AIRFOILHANDLE CreateAirfoil3(int type, const VECTOR3 &p1, Fn fndata,
                                 Ctx *ctx, double d2, double d3, double d4);
    void EditAirfoil(AIRFOILHANDLE h, int editmask, const VECTOR3 &pos,
                     LIFTFUNCTION fn, double cl, double wa,
                     double ar);               // warn-stub
    void SetTouchdownPoints(const TOUCHDOWNVTX *ctx, int nctx,
                            int active = -1);       // warn-stub
    void SetDockParams(const VECTOR3 &pos, const VECTOR3 &dir,
                       const VECTOR3 &rot);         // warn-stub
    void ParseScenarioLineEx(const char *line, void *status); // warn-stub
    void SaveDefaultState(FILEHANDLE scn);          // warn-stub

    // ---- T67 classic vessel surface (SSV SRB/OTS/IUS_SRM1/ET walls; all
    // warn-stubs: accept the call, change nothing) ----
    DEVMESHHANDLE GetDevMesh(VISHANDLE vis, unsigned int meshidx = 0); // -> NULL
    void SetCW(double cw, double cl0 = 0.0, double cla = 0.0,
               double dcl0 = 0.0);                 // warn-stub (2010 4-arg)
    int CreateThruster(const VECTOR3 &pos, const VECTOR3 &dir,
                       double maxthrust, PROPELLANT_HANDLE prp, double isp0,
                       double isp1);               // warn-stub (2010 isp curve)
    LightEmitter *AddPointLight(const VECTOR3 &pos, double range,
                                double angle, double cosmin, double cosmax,
                                const COLOUR4 &diffuse,
                                const COLOUR4 &specular,
                                const COLOUR4 &ambient); // warn-stub -> NULL
    ATTACHMENTHANDLE CreateAttachment(bool breakable, const VECTOR3 &pos,
                                      const VECTOR3 &dir,
                                      const VECTOR3 &rot,
                                      const std::string &name); // warn-stub -> NULL
    double GetAltitude() const;                     // warn-stub -> 0
    void SetRotDrag(const VECTOR3 &rd);             // warn-stub
    void SetPMI(const VECTOR3 &pmi);                // warn-stub
    void SetCrossSections(const VECTOR3 &cs);       // warn-stub
    void SetLiftCoeffFunc(LIFTFUNCTION fn, void *param = NULL); // warn-stub
    /* T71: SSV stores the 5-arg and pos/dir forms' return in UINT slots
     * (Atlantis ex_main[]/vExRCS) — those overloads return UINT (index-like,
     * NULL never compared); stream handles stay void*. */
    UINT AddExhaust(THRUSTER_HANDLE hthr, double len, double rad,
                    const VECTOR3 &pos, const VECTOR3 &dir,
                    SURFHANDLE tex);             // warn-stub -> 0
    UINT AddExhaust(THRUSTER_HANDLE hthr, double len, double rad,
                    double tail, SURFHANDLE tex);  // warn-stub -> 0 (5-arg)
    /* T71: the 2-arg stream form now returns the handle like its 3-arg
     * sibling (Atlantis pushes it into std::vector<PARTICULATEHANDLE>). */
    PARTICULATEHANDLE AddExhaustStream(THRUSTER_HANDLE hthr,
                                       const PARTICLESTREAMSPEC *css); // warn-stub -> NULL
    /* T70: SSV (2016) spellings: 3-pos-arg + meshgroup forms returning the
     * stream handle, DelExhaustStream, and the 6-arg AddExhaust whose
     * handle SSV stores. Warn-stubs -> NULL (no particle rig in v0).
     * The 5-arg AddExhaust above lost its tex default (returns the handle
     * now); a distinct 4-arg form keeps ET's 4-arg calls unambiguous. */
    void AddExhaust(THRUSTER_HANDLE hthr, double len, double rad,
                    double tail = 0.0);            // warn-stub (3/4-arg, Centaur)
    void DelThrusterGroup(THGROUP_HANDLE hgroup);  // warn-stub
    PARTICULATEHANDLE AddExhaustStream(THRUSTER_HANDLE hthr, const VECTOR3 &pos,
                                       const PARTICLESTREAMSPEC *css);
    void DelExhaustStream(PARTICULATEHANDLE hstream); // warn-stub
    void DelExhaust(PARTICULATEHANDLE hexh);          // warn-stub

    // ---- T70 2016 vessel surface (Atlantis wall; warn-stubs) ----
    void SetThrusterResource(THRUSTER_HANDLE hthr, PROPELLANT_HANDLE hres); // warn-stub
    void SetPropellantMaxMass(PROPELLANT_HANDLE hres, double max); // warn-stub
    void SetClipRadius(double r);                 // warn-stub (VC camera)
    void ClearAirfoilDefinitions();               // warn-stub
    void SetADCtrlMode(int mode);                 // warn-stub (flight-dir)
    void SetThrusterMax0(THRUSTER_HANDLE hthr, double max0);    // warn-stub
    void SetThrusterMax(THRUSTER_HANDLE hthr, double max);      // warn-stub
    void SetThrusterIsp(THRUSTER_HANDLE hthr, double isp0, double isp1); // warn-stub
    void ShiftCG(const VECTOR3 &shift);               // warn-stub
    void SetGravityGradientDamping(double damp);      // warn-stub
    void ClearVariableDragElements();                 // warn-stub
    void SetGravityGradientCoefficient(const VECTOR3 &gg); // warn-stub
    double GetManualControlLevel(int thgattr, int device = MANCTRL_ANYDEVICE,
                                 int mode = MANCTRL_ANYMODE); // warn-stub -> 0
    bool DetachChild(ATTACHMENTHANDLE ah);            // warn-stub -> false
    bool DetachChild(OBJHANDLE child);                // warn-stub -> false
    /* MFD-addon registration (warn-stub: id 0 = default; no MFD host) */
    int RegisterMFDMode(const MFDMODESPECEX &spec);   // warn-stub -> 0
    void UnregisterMFDMode(int id);                   // warn-stub

    // ---- T70 classic callback virtuals (Atlantis override set; default
    // no-op/0 so the `override` markers match) ----
    virtual bool clbkPlaybackEvent(double simt, double event_t,
                                   const char *event_type, const char *event);
    virtual void clbkAnimate(double simt);
    virtual int clbkConsumeDirectKey(char *kstate);
    virtual bool clbkLoadGenericCockpit();
    virtual bool clbkVCMouseEvent(int id, int event, VECTOR3 &p);
    virtual bool clbkVCRedrawEvent(int id, int event, SURFHANDLE surf);
    virtual bool clbkDrawHUD(int mode, const HUDPAINTSPEC *hps,
                             oapi::Sketchpad *skp); /* HUDPAINTSPEC + Sketchpad forward-declared above; full types in Orbitersdk.h/DrawAPI.h */
    virtual int clbkGeneric(int operation, int code, void *ref);

    // ---- T65 classic callback virtuals (default no-op/0) ----
    virtual void clbkLoadStateEx(FILEHANDLE scn, void *status);
    virtual void clbkSaveState(FILEHANDLE scn);
    virtual int clbkConsumeBufferedKey(int key, bool down, char *kstate);
    virtual bool clbkLoadVC(int id);

    // ---- T67 classic callback virtuals (SSV SRB/OTS/IUS override these;
    // default no-op/0. clbkPreStep 3-arg = 2005 (simt,simdt,mjd) form,
    // declared as an overload so both-arg overrides keep matching.) ----
    virtual void clbkPreStep(double simt, double simdt, double mjd);
    virtual void clbkPostCreation();
    virtual void clbkVisualCreated(VISHANDLE vis, int refcount);
    virtual void clbkVisualDestroyed(VISHANDLE vis, int refcount);
    virtual int clbkConsumeBufferedKey(DWORD key, bool down, char *kstate);

    // ---- shim internals ----
    void DrivePreStep(double simt, double simdt) { clbkPreStep(simt, simdt); }
    void DrivePostStep(double simt, double simdt, double ast) { clbkPostStep(simt, simdt, ast); }
    void DrivePostCreation() { clbkPostCreation(); }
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

/* T71: ctx-pointer CreateAirfoil3 form (see decl) — warn-stub -> NULL. */
template <typename Fn, typename Ctx>
AIRFOILHANDLE VESSEL4::CreateAirfoil3(int, const VECTOR3 &, Fn, Ctx *,
                                      double, double, double) {
    return NULL;
}

/* T69 (issue #24): classic animation-state + beacon surface, modelled on
 * the MIT upstream declarations (VesselAPI.h class AnimState ~line 6512,
 * OrbiterAPI.h BEACONLIGHTSPEC) — shim re-declaration, same relationship as
 * the rest of include/ (LICENSE-PROVENANCE.md). SSV OV/MLP/BaseSSVPad use
 * AnimState members and BEACONLIGHTSPEC + WriteScenario_state/sscan_state. */
class AnimState {
public:
    enum Action { STOPPED, CLOSED, OPEN, CLOSING, OPENING } action;
    double pos;
    void Set(Action a, double p) { action = a, pos = p; }
    bool Move(double dp) {
        if (!Moving()) return false;
        if (Closing()) { pos -= dp; if (pos <= 0.0) { pos = 0.0; action = CLOSED; } }
        else           { pos += dp; if (pos >= 1.0) { pos = 1.0; action = OPEN; } }
        return true;
    }
    bool Moving()   const { return action >= CLOSING; }
    bool Static()   const { return action < CLOSING; }
    bool Stopped()  const { return action == STOPPED; }
    bool Closed()   const { return action == CLOSED; }
    bool Open()     const { return action == OPEN; }
    bool Closing()  const { return action == CLOSING; }
    bool Opening()  const { return action == OPENING; }
};
void WriteScenario_state(FILEHANDLE f, char *tag, const AnimState &s); // warn-stub
void sscan_state(char *str, AnimState &s);                            // warn-stub

#define BEACONSHAPE_COMPACT 0
#define BEACONSHAPE_GEMINI  1
#define BEACONSHAPE_MERCURY 2
#define BEACONSHAPE_FLARE   3
#define BEACONSHAPE_FLASH   4
#define BEACONSHAPE_DIFFUSE 5
#define BEACONSHAPE_STAR    6
typedef struct BEACONLIGHTSPEC {
    DWORD shape;       /* beacon shape identifier (BEACONSHAPE_*) */
    VECTOR3 *pos;      /* position in vessel coordinates */
    VECTOR3 *col;      /* beacon RGB colour */
    double size;       /* beacon radius */
    double falloff;    /* distance falloff parameter */
    double period;     /* strobe period (0 for continuous) */
    double duration;   /* strobe duration */
    double tofs;       /* strobe time offset */
    bool active;       /* beacon lit? */
} BEACONLIGHTSPEC;

#endif // ORBITERSDK_SHIM_VESSEL_H