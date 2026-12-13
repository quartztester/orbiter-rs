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
#include "DrawAPI.h" /* T72: complete oapi::Sketchpad/Font for HUD+VC TUs */
#include "orbitersdk_shim_abi.h"
#include "orbitersdk_compat.h"

/* T72: classic global gravity constant (2024 OrbiterAPI.h spelling; const
 * => internal linkage, TU-local shadowing is legal) */
const double G = 9.81;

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
DeclMESH *oapiLoadMeshGlobal(const char *fname);   /* T66: vendored addon mesh table; NULL unknown */
void *oapiCreateVesselEx(const char *clsname, const char *name, void *ctx,
                         int model = 1);           /* warn-stub -> NULL */

/* T63 additions (SSVlib surface). Coverage: oapiWriteLog/V + scenario
 * writers are REAL (host log / host scenario outbox where present); body
 * queries are warn-stubs returning neutral values until the host resolves
 * real bodies through HostFunctions. */
void oapiWriteLog(const char *text);               /* implemented (host log) */
void oapiWriteLogV(const char *fmt, ...);          /* implemented (host log) */
void oapiWriteLine(FILEHANDLE scn, const char *line); /* warn-stub */
/* T78 grounded: FILEHANDLE = shim line queue fed by
 * orbitersdk_addon_load_state; char*& set to internal buffer (classic
 * 2024 signature), 0/NULL at EOF. NULL handle = empty stream. */
int oapiReadScenario_nextline(FILEHANDLE scn, char *&line);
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

/* T65 additions (HR1 aerodynamics surface; warn-stubs -> 0). Classic
 * signatures: induced drag from cl, wave drag from Mach + shape params. */
double oapiGetInducedDrag(double cl, double f, double dpdcl); /* warn-stub */
double oapiGetWaveDrag(double mach, double mstart, double mend, double mkink,
                       double dkdcl);                /* warn-stub */

/* T65: classic module-export vocabulary (Linux ovcInit-style addons).
 * Upstream: DLLCLBK marks the DLL entry points; MODULEHANDLE identifies
 * the loaded module (opaque here). */
typedef void *HINSTANCE;
typedef void *MODULEHANDLE;
#ifndef DLLCLBK
#define DLLCLBK extern "C"
#endif

/* buffered-key vocabulary (clbkConsumeBufferedKey args). Upstream 2016
 * form is function-like over the keystate array. */
#define KEYMOD_SHIFT(kstate)   ((kstate)[2] & 0x01)
#define KEYMOD_CONTROL(kstate) ((kstate)[2] & 0x02)
#define KEYMOD_ALT(kstate)     ((kstate)[2] & 0x04)
#define OAPI_KEY_0 0x30
#define OAPI_KEY_1 0x31
#define OAPI_KEY_2 0x32
#define OAPI_KEY_3 0x33
#define OAPI_KEY_4 0x34
#define OAPI_KEY_5 0x35
#define OAPI_KEY_6 0x36
#define OAPI_KEY_7 0x37
#define OAPI_KEY_8 0x38
#define OAPI_KEY_9 0x39
#define OAPI_KEY_A 0x41
#define OAPI_KEY_B 0x42
#define OAPI_KEY_C 0x43
#define OAPI_KEY_D 0x44
#define OAPI_KEY_E 0x45
#define OAPI_KEY_F 0x46
#define OAPI_KEY_G 0x47
#define OAPI_KEY_H 0x48
#define OAPI_KEY_I 0x49
#define OAPI_KEY_J 0x4A
#define OAPI_KEY_K 0x4B
#define OAPI_KEY_L 0x4C
#define OAPI_KEY_M 0x4D
#define OAPI_KEY_N 0x4E
#define OAPI_KEY_O 0x4F
#define OAPI_KEY_P 0x50
#define OAPI_KEY_Q 0x51
#define OAPI_KEY_R 0x52
#define OAPI_KEY_S 0x53
#define OAPI_KEY_T 0x54
#define OAPI_KEY_U 0x55
#define OAPI_KEY_V 0x56
#define OAPI_KEY_W 0x57
#define OAPI_KEY_X 0x58
#define OAPI_KEY_Y 0x59
#define OAPI_KEY_Z 0x5A
#define OAPI_KEY_NUMPAD0 0x60
#define OAPI_KEY_NUMPAD1 0x61
#define OAPI_KEY_NUMPAD2 0x62
#define OAPI_KEY_NUMPAD3 0x63
#define OAPI_KEY_NUMPAD4 0x64
#define OAPI_KEY_NUMPAD5 0x65
#define OAPI_KEY_NUMPAD6 0x66
#define OAPI_KEY_NUMPAD7 0x67
#define OAPI_KEY_NUMPAD8 0x68
#define OAPI_KEY_NUMPAD9 0x69
#define OAPI_KEY_DIVIDE 0x6F
#define OAPI_KEY_MULTIPLY 0x6A
/* T71: real VK scan codes (previous block aliased SUBTRACT/MINUS and
 * ADD/PERIOD, which turned Atlantis's key switch into duplicate cases).
 * VK_SUBTRACT=0x6C, VK_ADD=0x6B, VK_OEM_PERIOD=0xBE, VK_OEM_COMMA=0xBC. */
#define OAPI_KEY_SUBTRACT 0x6C
#define OAPI_KEY_ADD 0x6B
#define OAPI_KEY_PERIOD 0xBE
#define OAPI_KEY_LSHIFT 0xA0
#define OAPI_KEY_RSHIFT 0xA1
#define OAPI_KEY_LCONTROL 0xA2
#define OAPI_KEY_RCONTROL 0xA3
#define OAPI_KEY_LALT 0xA4
#define OAPI_KEY_RALT 0xA5
/* T70: arrow keys (Atlantis clbkConsumeBufferedKey) */
#define OAPI_KEY_LEFT  0x25
#define OAPI_KEY_UP    0x26
#define OAPI_KEY_RIGHT 0x27
#define OAPI_KEY_DOWN  0x28
#define OAPI_KEY_INSERT 0x2D
#define OAPI_KEY_DELETE 0x2E
#define OAPI_KEY_RETURN 0x0D
#define OAPI_KEY_BACK   0x08
#define OAPI_KEY_MINUS 0x6D
#define OAPI_KEY_COMMA  0xBC
#define OAPI_KEY_SEMICOLON 0xBA
/* T73: MDU keyboard walls (classic VK values; FN has no upstream VK — SSV
 * only stores/compares it, value is shim-internal) */
#define OAPI_KEY_ESCAPE 0x1B
#define OAPI_KEY_FN     0xFF
#define OAPI_KEY_SPACE  0x20
#define OAPI_KEY_F1  0x70
#define OAPI_KEY_F2  0x71
#define OAPI_KEY_F3  0x72
#define OAPI_KEY_F4  0x73
#define OAPI_KEY_F5  0x74
#define OAPI_KEY_F6  0x75
#define OAPI_KEY_F7  0x76
#define OAPI_KEY_F8  0x77
#define OAPI_KEY_F9  0x78
#define OAPI_KEY_F10 0x79
#define OAPI_KEY_F11 0x7A
#define OAPI_KEY_F12 0x7B
/* keystate array test (upstream macro: sc = OAPI_KEY_*, kstate[sc] & 0x80) */
#define KEYDOWN(k, sc) ((k)[sc] & 0x80)

/* T65: exhaust texture registration (SURFHANDLE = opaque, Vessel.h) */
SURFHANDLE oapiRegisterExhaustTexture(const char *fname); /* warn-stub */

/* T65: Pylon (2005-era) free-function walls. All warn-stubs; global-object
 * lookups have no host registry in v0 and return NULL/0. */
double oapiGetSimStep(void);                      /* warn-stub -> 0 */
double oapiTime2MJD(double t);                    /* warn-stub -> 0 */
OBJHANDLE oapiGetObjectByName(const char *name);  /* warn-stub -> NULL */
OBJHANDLE oapiGetVesselByName(const char *name);  /* warn-stub -> NULL */
OBJHANDLE oapiGetGbodyByName(const char *name);   /* warn-stub -> NULL */
OBJHANDLE oapiGetGbodyByIndex(unsigned int i);    /* warn-stub -> NULL */
void oapiSetFocusObject(OBJHANDLE hObj);          /* warn-stub */
void oapiDeleteVessel(OBJHANDLE hVessel);         /* warn-stub */
void oapiCameraSetCockpitDir(double rot, double pitch = 0.0); /* warn-stub */
double oapiCameraAperture(void);                  /* warn-stub -> 1 */
void oapiCameraSetAperture(double aperture);      /* warn-stub */
void SetAttachmentParams(ATTACHMENTHANDLE ah, VECTOR3 &pos, VECTOR3 &dir,
                         VECTOR3 &rot);           /* warn-stub (2005 global) */

/* T67 additions (SSV SRB/CT/OV/LC39 walls: 2010 texture + mesh-edit +
 * scenario-reader surface). All warn-stubs; the shim's mesh model is
 * name-handles so texture/group-edit ops have nothing to mutate. */
SURFHANDLE oapiLoadTexture(const char *fname);    /* warn-stub -> NULL */
SURFHANDLE oapiCreateTexture(void *dest, int w, int h, const char *fmt = NULL); /* warn-stub -> NULL */
void oapiReleaseTexture(SURFHANDLE tex);          /* warn-stub */
SURFHANDLE oapiRegisterParticleTexture(const char *fname); /* warn-stub -> NULL */
SURFHANDLE oapiGetTextureHandle(void *obj, int tex_id);   /* warn-stub -> NULL */
bool oapiSetTexture(DEVMESHHANDLE hMesh, unsigned int material,
                    SURFHANDLE tex);               /* warn-stub -> false */
void oapiEditMeshGroup(DEVMESHHANDLE hMesh, unsigned int group,
                       GROUPEDITSPEC *ges);        /* warn-stub */
bool oapiReadItem_bool(FILEHANDLE scn, const char *key,
                       bool &val);                 /* warn-stub -> false */
/* T69: remaining classic config-IO variants (SSV SSVOptions.h et al.) */
bool oapiReadItem_int(FILEHANDLE scn, const char *key,
                      int &val);                   /* warn-stub -> false */
bool oapiReadItem_uint(FILEHANDLE scn, const char *key,
                       unsigned int &val);         /* warn-stub -> false */
bool oapiReadItem_float(FILEHANDLE scn, const char *key,
                        float &val);               /* warn-stub -> false */
bool oapiReadItem_double(FILEHANDLE scn, const char *key,
                         double &val);             /* warn-stub -> false */
bool oapiReadItem_string(FILEHANDLE scn, const char *key,
                         char *val, const char *def = nullptr); /* warn-stub */
double oapiRand(void);                             /* warn-stub -> 0 */

/* T68 additions (SSV DrawAPI consumers + remaining module walls).
 * Sketchpad/pool factories: the shim has no 2-D renderer, so pools return
 * NULL — SSV guards its draw paths at runtime; compile surface is the goal. */
void *oapiCreatePen(int style, int width, DWORD col,
                    int nstipple = 0, const DWORD *stipple = 0); /* warn-stub -> NULL */
void *oapiCreateBrush(DWORD col, int nstipple = 0,
                      const DWORD *stipple = 0);    /* warn-stub -> NULL */
/* T72: 2016 spellings — create returns oapi::Font* (HUD.cpp stores it),
 * ReleaseFont is the classic destroyer (DeleteFont kept for older callers) */
oapi::Font *oapiCreateFont(int height, bool prop, const char *face,
                           int style = 0, int orientation = 0); /* warn-stub -> NULL */
oapi::Font *oapiCreateFontEx(int width, int height, int weight = 0,
                             bool italic = false, bool underline = false,
                             bool strikeout = false, const char *facename = 0,
                             int escapement = 0, int orientation = 0); /* warn-stub -> NULL */
void oapiDeletePen(void *pen);                      /* warn-stub */
void oapiDeleteBrush(void *brush);                  /* warn-stub */
void oapiDeleteFont(void *font);                    /* warn-stub */
void oapiReleaseFont(oapi::Font *font);             /* warn-stub */
/* T72: 2016 HUD control (OV/HUD.cpp) */
enum { HUD_SURFACE = 1, HUD_NONE = 0 };
void oapiSetHUDMode(int mode);                      /* warn-stub */
int oapiGetHUDMode();                               /* warn-stub -> 0 */
void oapiSetHUDIntensity(double intensity);         /* warn-stub */
/* T72: classic group fetch (CISS bellow animation); fills nothing in v0 */
void oapiGetMeshGroup(DEVMESHHANDLE hMesh, unsigned int group,
                      void *spec);                  /* warn-stub */
void *oapiGetSketchpad(SURFHANDLE hSurface);        /* warn-stub -> NULL */
void *oapiGetDC(SURFHANDLE hSurface);               /* warn-stub -> NULL (HDC) */
void oapiReleaseDC(SURFHANDLE hSurface, void *dc);  /* warn-stub */
} /* extern "C" — T73 pause: the batch below needs C++ linkage
     (overloads + templates are illegal in extern "C" blocks) */
/* ---- T73 free-function batch (SSV MDU/MDU_*_Display/pads/GNC) ---- */
/* frames of reference (2024 OrbiterAPI REFFRAME spellings; GNC + vector
 * getters take them) */
typedef enum {
    FRAME_GLOBAL,    /* global (ecliptic) frame */
    FRAME_LOCAL,     /* local object frame */
    FRAME_REFLOCAL,  /* local reference object frame */
    FRAME_HORIZON    /* local horizon frame */
} REFFRAME;
void oapiReleaseSketchpad(oapi::Sketchpad *skp);    /* warn-stub */
void oapiReleasePen(oapi::Pen *pen);                /* warn-stub */
void oapiReleaseBrush(oapi::Brush *brush);          /* warn-stub */
void oapiClearSurface(SURFHANDLE surf, DWORD col = 0); /* warn-stub */
oapi::Font *oapiCreateFontEx(int height, const char *face, int width = 0,
                             int weight = 400, FontStyle style = FONT_NORMAL,
                             float spacing = 0.0f); /* 2024 form; warn-stub -> NULL */
MESHHANDLE oapiLoadMesh(const char *fname);         /* SSV fork form; warn-stub -> NULL */
void oapiDeleteMesh(MESHHANDLE hMesh);              /* warn-stub */
double oapiGetSysTime(void);                        /* 2024 form; warn-stub -> 0 */
void oapiGetObjectName(OBJHANDLE hObj, char *name, int n); /* warn-stub */
void oapiWriteScenario_vec(FILEHANDLE scn, const char *key,
                           const VECTOR3 &vec);     /* warn-stub */
/* pad dialogs (2010 DlgCtrl-era free surface; LC39/SLC6/VAB). Callbacks
 * are `BOOL CALLBACK f(HWND,UINT,WPARAM,LPARAM)`; templates so the proc and
 * the template-name spellings (const char* AND int ids) bind without casts. */
#define DLG_CAPTIONCLOSE   0x0001
#define DLG_CAPTIONMIN     0x0002
#define DLG_CAPTIONMAX     0x0004
#define DLG_CAPTIONRESTORE 0x0008
#define DLG_NOTITLE        0x0010
#define DLG_MODAL          0x0100
void *oapiGetDialogContext(HWND hDlg);              /* warn-stub -> NULL */
bool oapiCloseDialog(HWND hDlg);                    /* warn-stub */
long long oapiDefDialogProc(HWND hDlg, UINT uMsg, WPARAM wp, LPARAM lp); /* -> 0 */
template <typename Tpl, typename Proc>
HWND oapiOpenDialogEx(void *hinst, Tpl tpl, Proc proc,
                      unsigned int caps, void *context) {
    (void)hinst; (void)tpl; (void)proc; (void)caps; (void)context; return 0;
}
void oapiRegisterCustomControls(void *hinst);       /* warn-stub (HINSTANCE) */
void oapiUnregisterCustomControls(void *hinst);     /* warn-stub */
/* T73: SSV fork two-arg MFD registration (id by ref + spec record) */
template <class Id, class Spec>
int oapiRegisterMFD(Id id, Spec *spec) { (void)id; (void)spec; return -1; }
/* classic docking plumbing free fn (SSV ODS; host has no dock rig) */
OBJHANDLE oapiGetDockOwner(DOCKHANDLE dock);        /* warn-stub -> NULL */
void oapiSetAutoCapture(DOCKHANDLE dock, bool enable); /* warn-stub (SSV ODS) */
extern "C" {
/* classic object-type query (XenonLights) */
#define OBJTP_STAR     1
#define OBJTP_PLANET   2
#define OBJTP_SHIP     3
#define OBJTP_BASE     4
#define OBJTP_DEBRIS   5
#define OBJTP_ATMFLD   6
#define OBJTP_NATURAL  7
/* classic panel-mouse vocabulary (clbkMouse / clbkConsumeDirectKey VCs) */
#define PANEL_MOUSE_IGNORE    0
#define PANEL_MOUSE_LBDOWN    1
#define PANEL_MOUSE_LBUP      2
#define PANEL_MOUSE_LBPRESSED 3
#define PANEL_MOUSE_RBDOWN    4
#define PANEL_MOUSE_RBUP      5
#define PANEL_MOUSE_RBPRESSED 6
/* T71b: SDK-owned panel flags SSV passes through oapiVCRegisterArea */
#define PANEL_REDRAW_USER     4
#define PANEL_REDRAW_MOUSE    8
#define PANEL_REDRAW_NEVER    1
#define PANEL_REDRAW_ALWAYS   2
#define PANEL_MAP_NONE        2
int oapiGetObjectType(OBJHANDLE hObj);              /* warn-stub -> 0 */
void oapiWriteScenario_int(FILEHANDLE scn, const char *label, int val);    /* warn-stub */
void oapiWriteScenario_double(FILEHANDLE scn, const char *label, double val); /* warn-stub */
void oapiWriteScenario_uint(FILEHANDLE scn, const char *label, unsigned int val); /* warn-stub */

#ifdef __cplusplus
} /* extern "C" */

/* ==== T70: 2016 VC/HUD/annotation surface (Atlantis wall) ==============
 * Declared C++-side: HUDPAINTSPEC/VCHUDSPEC/NoteHandle are class/struct
 * types. All behaviour is warn-stub or inert data — compile surface is the
 * goal; the v0 host has no HUD painter, annotation overlay or VC canvas. */

/* classic HUD paint spec (clbkDrawHUD payload; 2010 VesselAPI.h) */
struct HUDPAINTSPEC {
    int mode;                     /* HUD mode id */
    int W, H;                     /* HUD surface size [px] */
    int CX, CY;                   /* HUD centre [px] */
    double FOV;                   /* field of view [rad] */
    double Scale;                 /* px per degree */
};

/* classic virtual-cockpit HUD spec (clbkVCSetNeighbours-era AddHUD;
 * SSV 2016 writes ngroup/nmesh/hudcnt/size) */
struct VCHUDSPEC {
    VECTOR3 hudcnt;               /* HUD centre in VC space */
    float size;                   /* HUD physical size [m] */
    int nmesh;                    /* VC mesh group carrying the HUD quads */
    int ngroup;                   /* mesh group id for HUD geometry */
};

/* classic annotation handle (NOTEHANDLE opaque typedef already in
 * Vessel.h; v0 overlay ops warn-stub nothing — no annotation layer) */
inline NOTEHANDLE oapiCreateAnnotation(bool defvis = false, double fontsize = 1.0,
                                       const VECTOR3 *color = NULL) {
    (void)defvis; (void)fontsize; (void)color; return NULL;
}
/* T71: Atlantis passes the colour by value (classic by-value spelling) */
inline NOTEHANDLE oapiCreateAnnotation(bool defvis, double fontsize,
                                       const VECTOR3 &color) {
    (void)color; return oapiCreateAnnotation(defvis, fontsize, (const VECTOR3 *)NULL);
}
inline void oapiDeleteAnnotation(NOTEHANDLE nh) { (void)nh; }
inline void oapiAnnotationSetPos(NOTEHANDLE nh, double x, double y,
                                 double w, double h) {
    (void)nh; (void)x; (void)y; (void)w; (void)h;
}
inline void oapiAnnotationSetText(NOTEHANDLE nh, const char *text) {
    (void)nh; (void)text;
}

/* T71 (Atlantis/MDU wall): classic MFD mode ids + VC MFD blit spec.
 * Values are the classic MFDAPI ids; the shim has no MFD host, so
 * oapiDisableMFDMode warns and does nothing. */
#define MFD_NONE      0
#define MFD_LANDING   10
#define MFD_ACHT      11
#define MFD_USER      12
#define MFD_MAXMODES  20
void oapiDisableMFDMode(int mode);           /* warn-stub */
#define MFD_SHOWMODELABELS 1                 /* classic blit flag */
struct EXTMFDSPEC {                          /* fields SSV MDU writes */
    int nmesh;
    int nbt1;
    int nbt2;
    int flag;
    int bt_yofs;
    int bt_ydist;
    int ngroup;
};

/* MHASSAUX/MATERIAL + oapiMeshMaterial/oapiSetMaterial now live in
 * Vessel.h (shim.cpp compiles them without Orbitersdk.h). */

/* surface create/destroy (v0: 1-byte malloc stand-ins so SSV's non-NULL
 * guards pass; oapiBlt/oapiGetSketchpad stay warn-stubs) */
inline SURFHANDLE oapiCreateSurface(unsigned int w, unsigned int h,
                                    const void *init = NULL) {
    (void)w; (void)h; (void)init; return (SURFHANDLE)malloc(1);
}
/* T71: Atlantis wraps an HBITMAP (from LOADBMP) — surface from bitmap */
inline SURFHANDLE oapiCreateSurface(HBITMAP bmp) {
    (void)bmp; return (SURFHANDLE)malloc(1);
}
inline SURFHANDLE oapiCreateEmptySurface(unsigned int w, unsigned int h,
                                         const void *init = NULL) {
    (void)w; (void)h; (void)init; return (SURFHANDLE)malloc(1);
}
/* T72: 2016 extended surface factory (MDU VC tapes); flag values internal */
enum { OAPISURFACE_TEXTURE = 0x1, OAPISURFACE_RENDERTARGET = 0x2,
       OAPISURFACE_NOMIPMAPS = 0x4, OAPISURFACE_RENDER3D = 0x8 };
inline SURFHANDLE oapiCreateSurfaceEx(unsigned int w, unsigned int h,
                                      unsigned int options) {
    (void)w; (void)h; (void)options; return (SURFHANDLE)malloc(1);
}
inline void oapiDestroySurface(SURFHANDLE h) { free(h); }

/* misc 2016 free functions (Atlantis clbkPreStep/clbkRender paths) */
inline double oapiGetTimeAcceleration() { return 1.0; } /* warn-stub value */
inline double oapiGetMass(OBJHANDLE h) { (void)h; return 0.0; }
inline bool oapiCameraInternal() { return false; }
inline bool oapiCameraExternal() { return true; }
inline bool oapiCameraCockpitView() { return false; }
inline OBJHANDLE oapiCameraGetActiveVessel() { return NULL; }
/* VC HUD registration + neighbour cameras (VC navigation mesh) */
inline void oapiVCSetNeighbours(int id, int l, int f, int r) {
    (void)id; (void)l; (void)f; (void)r;
}
inline void oapiVCRegisterHUD(const VCHUDSPEC *spec) { (void)spec; }
/* T71b: VC hotspots (2016 OrbiterAPI spellings; SSV ground pads/CT panels).
 * RECT-carrying overload mirrors classic VCREGISTERAREA hotspot form. */
inline void oapiVCRegisterArea(int id, int redraw, int mouse) {
    (void)id; (void)redraw; (void)mouse;
}
inline void oapiVCRegisterArea(int id, const RECT &rect, int redraw,
                               int mouse, int texfilter, HTEXTURE tex) {
    (void)id; (void)rect; (void)redraw; (void)mouse; (void)texfilter; (void)tex;
}
inline void oapiVCSetAreaClickmode_Quadrilateral(int id, const VECTOR3 &v1,
                                                 const VECTOR3 &v2,
                                                 const VECTOR3 &v3,
                                                 const VECTOR3 &v4) {
    (void)id; (void)v1; (void)v2; (void)v3; (void)v4;
}
/* T71b: extended mesh-group access (Crawler panel UV scrolling). Loose
 * record: only the fields SSV reads (nVtx, Vtx[].tu/.tv) are declared. */
struct MESHVERTEX { float x, y, z, tu, tv, nx, ny, nz; };
struct MESHGROUPEX { void *msh; unsigned int nVtx; MESHVERTEX *Vtx; };
inline MESHGROUPEX *oapiMeshGroupEx(MESHHANDLE mesh, unsigned int grp) {
    (void)mesh; (void)grp; return NULL;
}
/* T71b: global env/position shortcuts (SSV pads + light animators) */
inline int oapiGetGbodyCount() { return 0; }
inline void oapiGetGlobalPos(OBJHANDLE obj, VECTOR3 *pos) {
    (void)obj; if (pos) { pos->x = pos->y = pos->z = 0; }
}
inline void oapiGetEquPos(OBJHANDLE obj, double *lat, double *lon, double *r) {
    (void)obj; if (lat) *lat = 0; if (lon) *lon = 0; if (r) *r = 0;
}
inline void oapiGetHeading(OBJHANDLE obj, double *psi, double *dot = NULL) {
    (void)obj; if (psi) *psi = 0; if (dot) *dot = 0;
}
inline void oapiSetTimeAcceleration(double accel) { (void)accel; }
inline void oapiSetShowGrapplePoints(bool show) { (void)show; }
inline void oapiBlt(SURFHANDLE dst, SURFHANDLE src, int dx, int dy,
                    int sx = 0, int sy = 0, int sw = 0, int sh = 0) {
    (void)dst; (void)src; (void)dx; (void)dy;
    (void)sx; (void)sy; (void)sw; (void)sh;
}
/* vector distance helper (SSV pads) */
inline double dist(const VECTOR3 &a, const VECTOR3 &b) {
    double dx = a.x-b.x, dy = a.y-b.y, dz = a.z-b.z;
    return (double)__builtin_sqrt(dx*dx + dy*dy + dz*dz);
}
/* focus-object shortcuts (Atlantis clbkConsumeBufferedKey/PreStep paths) */
inline VESSEL4 *oapiGetFocusInterface() { return NULL; }
/* T71: SSV SSVOptions reads doubles through oapiReadItem_float (SSVOptions.h
 * dRHCRate/dRPTARate/dBrakeRate). C++-linkage overload of the extern "C"
 * float& sink above ([dcl.link] permits mixed-linkage overloads). */
inline bool oapiReadItem_float(FILEHANDLE scn, const char *key, double &val) {
    float f = 0.0f;
    bool ok = oapiReadItem_float(scn, key, f);
    if (ok) val = (double)f;
    return ok;
}
inline void oapiGetFocusObjectPos(VECTOR3 *pos) { if (pos) *pos = _V(0, 0, 0); }
/* propellant resource deletion (classic global form) */
inline void DelPropellantResource(PROPELLANT_HANDLE h) { (void)h; }

/* classic keystate reset macros (Atlantis RESETKEY in clbkConsumeBufferedKey) */
#define RESETKEY(k, sc) ((k)[sc] = 0)
#define RESETSCANCEL(k) /* clears ESC/ENTER state in classic; inert here */

/* classic no-arg debug-buffer form; C++ linkage so it can overload the
 * extern "C" sink above ([dcl.link] allows one C-linkage + C++ overloads). */
char *oapiDebugString(void);

/* ==== T70: MFD-addon base class (third-party MFDAPI re-declaration) ====
 * MFDAPI.h is NOT vendored and its framework is NOT reimplemented: MFD2
 * carries ONLY the virtual surface SSV's CRT/MDU override (all default
 * no-op). Behaviourless by design — see coverage table in src/lib.rs. */
/* T73: MFDBUTTONMENU completed (SSV MFD modules brace-initialise static
 * tables of it — an opaque record made every `mnu[][]` an incomplete-type
 * error). Field shapes re-declared from SSV initialisers: {"label", id,
 * 'K'} = {label, id, flag} with context defaulted, classic 4-field record. */
struct MFDBUTTONMENU {
    const char *label; /* item text */
    int id;            /* item identifier (addon-internal) */
    int flag;          /* display flag (classic char 'U'/'1'... spellings) */
    int context;       /* context id (0 default) */
};
/* T73: classic MFD framework messages (SSV clbkMsg switches on these;
 * values are shim-internal, only distinctness matters) */
enum {
    OAPI_MSG_MFD_OPENED = 0x5000,
    OAPI_MSG_MFD_CLOSED,
    OAPI_MSG_MFD_SIZECHANGED,
    OAPI_MSG_MFD_REDRAW,
    OAPI_MSG_MFD_MODESELECTED
};
class MFDBASEMODE {
public:
    virtual ~MFDBASEMODE() {}
    virtual char *ButtonLabel(int bt) { (void)bt; return NULL; }
    virtual int ButtonMenu(const MFDBUTTONMENU **menu) const { (void)menu; return 0; }
    virtual bool ConsumeKeyBuffered(DWORD key) { (void)key; return false; }
    virtual bool ConsumeButton(int bt, int event) { (void)bt; (void)event; return false; }
    virtual bool Update(oapi::Sketchpad *skp) { (void)skp; return false; }
};
class MFD2 : public MFDBASEMODE {
public:
    DWORD mx, my;
    /* T73: classic MFD2 drawing surface SSV uses directly: W/H dimensions
     * (aliases of mx/my) + Title/Clear/InvalidateDisplay helpers. */
    DWORD W, H;
    VESSEL4 *vessel;
    OBJHANDLE pV; /* T73: classic MFDAPI sugar SSV CRT uses for the vessel */
    MFD2(DWORD _w, DWORD _h, VESSEL4 *v)
        : mx(_w), my(_h), W(_w), H(_h), vessel(v), pV(v) {}
    virtual ~MFD2() {}
    void Title(oapi::Sketchpad *skp, const char *text) { (void)skp; (void)text; }
    void Clear(oapi::Sketchpad *skp) { (void)skp; }
    void Frame(oapi::Sketchpad *skp) { (void)skp; }
    void InvalidateDisplay() {}
};
/* T73: MFD free-function surface (SSV CRT/MDU inter-module plumbing;
 * no MFD framework behind them — warn-stub model). */
int oapiRegisterMFD(const char *mfddesc);              /* warn-stub -> -1 */
void oapiOpenMFD(int mode, int mfd);                   /* SSV 2-arg form */
void oapiCloseMFD(int mfd);                            /* warn-stub */
int oapiGetMFDMode(int mfd);                           /* warn-stub -> 0 */
void oapiSendMFDKey(int mfd, DWORD key);               /* warn-stub */
bool oapiProcessMFDButton(int mfd, int button, int event); /* warn-stub -> false */
/* T73: SSV OrbitDAP fork types (declared from usage — the only reads are
 * param.T and pass-through into VESSEL4::GetElements warn-stub). */
struct ELEMENTS {
    double a, e, i, raan, argp, mn; /* classic keplerian set (unused fields) */
};
struct ORBITPARAM {
    double T = 0.0; /* orbital period [s] */
};
#endif

#endif // ORBITERSDK_SHIM_ORBITERSDK_H
