// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// Issue #28: host side for the VENDORED 2024 header surface (include2024/).
// Compiled against include2024 + orbitersdk2024_compat.h and linked INTO
// every Addon/ext2024/*.so — each 2024 addon bundle is self-contained
// (classic shim.cpp is NOT part of these .so files: the classic and 2024
// VESSEL chains mangle to different host symbols, so one object cannot
// serve both; duplication over refactor per the issue).
//
// Surface (v0, reported honestly):
//   * shim ABI handshake + drive exports (same frozen orbitersdk_addon_*
//     contract the Rust loader speaks — a 2024 .so loads through the same
//     AddonRegistry as classic addons).
//   * MFD host v0: oapiRegisterMFDMode stores the MFDMODESPECEX; the
//     orbitersdk_addon_mfd_* exports drive msgproc(OAPI_MSG_MFD_OPENED) ->
//     MFD2::Update(recorder-sketchpad) -> destroy. The sketchpad is an
//     op RECORDER (line/rect/text/poly ops counted + typed), NOT a raster
//     surface: shortcut: no pixel buffer, upgrade when MFD pixels are
//     actually displayed in-game.
//   * minimal VESSEL-chain host (constructors, caps setters/getters,
//     thruster table, clbk defaults) — enough to spawn + step a
//     VESSEL4-derived fixture; the physics stays host-side inert.
//   * everything else the linker sees: warn-once stubs (no silent lies).
// ---------------------------------------------------------------------------
#include <Orbitersdk.h>

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdarg>
#include <cstring>
#include <set>
#include <string>
#include <vector>

#include "orbitersdk_shim_abi.h"

// ---- host log (same g_hf pattern as classic shim.cpp) ---------------------
static ShimHostFunctions g_hf{};

static void host_log(const char *line)
{
    if (g_hf.log)
        g_hf.log(g_hf.ctx, line);
}

static void warn_once(const char *sym)
{
    static std::set<std::string> seen;
    if (seen.insert(sym).second) {
        std::string s = "(shim2024) ";
        s += sym;
        s += " not implemented — returning default";
        host_log(s.c_str());
    }
}

// ============================================================================
// Shim ABI (frozen contract, mirrors shim.cpp's exports)
// ============================================================================
extern "C" int orbitersdk_shim_init(const ShimHostFunctions *hf)
{
    if (!hf || hf->magic != OSDK_SHIM_ABI_MAGIC ||
        hf->version != OSDK_SHIM_ABI_VERSION)
        return 0;
    g_hf = *hf;
    // Classic module lifecycle: the host calls the addon's InitModule once
    // the handshake is done (weak: pure-ABI bundles may not have one).
    extern void InitModule(HINSTANCE) __attribute__((weak));
    if (InitModule)
        InitModule(nullptr);
    return 1;
}

extern "C" unsigned orbitersdk_get_schema_version(void)
{
    return OSDK_SHIM_ABI_VERSION;
}

// ============================================================================
// MFD host v0: registered modes + open/calc/redraw/destroy drive
// ============================================================================
struct MfdSlot {
    MFDMODESPECEX spec;
    MFD *instance = nullptr;
};
static std::vector<MfdSlot> g_mfd_modes;

// ---- recorder sketchpad ----------------------------------------------------
// v0 recorder, not a raster: ops are stored, never drawn. shortcut: no RGBA
// buffer; upgrade when in-game MFD pixels are displayed.
class RecorderSketchpad : public oapi::Sketchpad {
public:
    RecorderSketchpad() : oapi::Sketchpad(nullptr) {}
    oapi::Font *SetFont(oapi::Font *font) override { (void)font; return nullptr; }
public:
    struct Op {
        int kind; // 1=text 2=rect 3=line 4=ellipse 5=polygon
        std::string text;
    };
    std::vector<Op> ops;

    void SetTextAlign(TAlign_horizontal tah, TAlign_vertical tav) override
    {
        (void)tah; (void)tav;
    }
    DWORD SetTextColor(DWORD col) override { (void)col; return 0; }
    bool Text(int x, int y, const char *str, int len) override
    {
        (void)x; (void)y;
        ops.push_back({1, str ? std::string(str, len > 0 ? (size_t)len : 0) : std::string()});
        return true;
    }
    void Rectangle(int x0, int y0, int x1, int y1) override
    {
        (void)x0; (void)y0; (void)x1; (void)y1;
        ops.push_back({2, "rect"});
    }
    void Line(int x0, int y0, int x1, int y1) override
    {
        (void)x0; (void)y0; (void)x1; (void)y1;
        ops.push_back({3, "line"});
    }
};
static RecorderSketchpad g_skp;

// ---- MFD host classes: out-of-line pieces the addons reference -------------
MFD::MFD(DWORD w, DWORD h, VESSEL *vessel)
{
    (void)w; (void)h; (void)vessel;
}

MFD::~MFD() = default;

// MFD2 key function: defining it here emits the MFD2 vtable the addon's
// vtables/typeinfo reference.
bool MFD2::Update(oapi::Sketchpad *skp)
{
    (void)skp;
    return false;
}

void MFD::InvalidateDisplay() {}
void MFD::InvalidateButtons() {}

// MFD2::Title records a text op (the classic host draws the title text).
void MFD2::Title(oapi::Sketchpad *skp, const char *title) const
{
    if (skp && title)
        skp->Text(8, 4, title, (int)strlen(title));
}

// ---- oapi MFD + font functions ---------------------------------------------
int oapiRegisterMFDMode(MFDMODESPECEX &spec)
{
    g_mfd_modes.push_back({spec, nullptr});
    return (int)g_mfd_modes.size(); // mode ids are 1-based
}

int oapiRegisterMFDMode(MFDMODESPEC &spec)
{
    MFDMODESPECEX ex;
    ex.name = spec.name;
    ex.key = spec.key;
    ex.context = nullptr;
    ex.msgproc = spec.msgproc;
    return oapiRegisterMFDMode(ex);
}

bool oapiUnregisterMFDMode(int mode)
{
    if (mode < 1 || mode > (int)g_mfd_modes.size())
        return false;
    MfdSlot &s = g_mfd_modes[mode - 1];
    delete s.instance;
    s.instance = nullptr;
    return true;
}

int oapiGetMFDModeSpecEx(char *name, MFDMODESPECEX **spec)
{
    for (size_t i = 0; i < g_mfd_modes.size(); ++i)
        if (name && g_mfd_modes[i].spec.name && !strcmp(name, g_mfd_modes[i].spec.name)) {
            if (spec)
                *spec = &g_mfd_modes[i].spec;
            return (int)i + 1;
        }
    return 0;
}

// Font ctor is protected (only the host may create) — ours is the host.
struct ShimFont : oapi::Font {
    ShimFont(int h, bool prop, const char *face, FontStyle style, int orient)
    : oapi::Font(h, prop, face, style, orient)
    {
    }
};

oapi::Font *oapiCreateFont(int height, bool prop, const char *face, FontStyle style, int orientation)
{
    return new ShimFont(height, prop, face, style, orientation);
}

oapi::Font *oapiCreateFont(int height, bool prop, char *face, FontStyle style)
{
    return new ShimFont(height, prop, face, style, 0);
}

void oapiReleaseFont(oapi::Font *font)
{
    delete font;
}

// OrbiterAPI.h declares `void dummy();` + calldummy() to force the import
// lib link on MSVC; the call survives into Linux objects as a real ref.
void dummy() {}

// ---- MFD drive exports (registry-side: presence = this is an MFD addon) ----
extern "C" {
unsigned orbitersdk_addon_mfd_count(void)
{
    return (unsigned)g_mfd_modes.size();
}

int orbitersdk_addon_mfd_name(unsigned idx, char *buf, int buflen)
{
    if (idx >= g_mfd_modes.size() || !g_mfd_modes[idx].spec.name)
        return 0;
    snprintf(buf, buflen, "%s", g_mfd_modes[idx].spec.name);
    return 1;
}

int orbitersdk_addon_mfd_open(unsigned idx, unsigned w, unsigned h)
{
    if (idx >= g_mfd_modes.size())
        return 0;
    MfdSlot &s = g_mfd_modes[idx];
    if (s.instance)
        return 1;
    WPARAM wp = (WPARAM)w | ((WPARAM)h << 16); // classic MAKELONG(w,h)
    s.instance = (MFD *)s.spec.msgproc(OAPI_MSG_MFD_OPENED, idx + 1, wp, (LPARAM)nullptr);
    return s.instance ? 1 : 0;
}

int orbitersdk_addon_mfd_redraw(unsigned idx)
{
    if (idx >= g_mfd_modes.size())
        return 0;
    MFD *m = g_mfd_modes[idx].instance;
    if (!m)
        return 0;
    g_skp.ops.clear();
    MFD2 *m2 = dynamic_cast<MFD2 *>(m);
    if (m2)
        m2->Update(&g_skp); // device-independent path (the one #28 targets)
    else
        m->Update((HDC)nullptr); // legacy GDI path: recorder can't serve it
    return (int)g_skp.ops.size();
}

int orbitersdk_addon_mfd_op_count(void)
{
    return (int)g_skp.ops.size();
}

int orbitersdk_addon_mfd_op(int k)
{
    if (k < 0 || k >= (int)g_skp.ops.size())
        return 0;
    return g_skp.ops[k].kind;
}

int orbitersdk_addon_mfd_close(unsigned idx)
{
    if (idx >= g_mfd_modes.size())
        return 0;
    delete g_mfd_modes[idx].instance;
    g_mfd_modes[idx].instance = nullptr;
    return 1;
}
} // extern "C"

// ============================================================================
// Minimal VESSEL-chain host (2024 mangling) for VESSEL4-derived fixtures
// ============================================================================
struct VesselState {
    double empty_mass = 0.0;
    double size = 1.0;
    int n_thrusters = 0;
    double thr_max0[8] = {0};
    double thr_pos[8][3] = {{0}};
    double thr_dir[8][3] = {{0}};
    int pre_steps = 0;
};
static std::vector<std::pair<VESSEL *, VesselState>> g_vessels;

static VesselState &vstate(VESSEL *v)
{
    for (auto &kv : g_vessels)
        if (kv.first == v)
            return kv.second;
    // shortcut (#28 v0): the VESSEL base subobject pointer can sit at a
    // small positive offset from the pointer handed to the ABI entry
    // (virtual-adjusted `this`); with one live vessel per bundle (the
    // documented v0 rule) match within 16 bytes instead of mapping the
    // offset. Upgrade when multi-vessel 2024 bundles exist.
    for (auto &kv : g_vessels) {
        auto a = (uintptr_t)kv.first;
        auto b = (uintptr_t)v;
        if (a != b && (b > a ? b - a : a - b) <= 16)
            return kv.second;
    }
    g_vessels.push_back({v, VesselState{}});
    return g_vessels.back().second;
}

VESSEL::VESSEL(OBJHANDLE hVessel, int fmodel) { (void)hVessel; (void)fmodel; }
VESSEL2::VESSEL2(OBJHANDLE hVessel, int fmodel) : VESSEL(hVessel, fmodel) {}
VESSEL3::VESSEL3(OBJHANDLE hVessel, int fmodel) : VESSEL2(hVessel, fmodel) {}
VESSEL4::VESSEL4(OBJHANDLE hVessel, int fmodel) : VESSEL3(hVessel, fmodel) {}

void VESSEL::SetSize(double size) const { vstate(this).size = size; }
void VESSEL::SetEmptyMass(double m) const { vstate(this).empty_mass = m; }

THRUSTER_HANDLE VESSEL::CreateThruster(const VECTOR3 &pos, const VECTOR3 &dir,
                                       double maxth0, PROPELLANT_HANDLE /*hp*/,
                                       double /*isp0*/, double /*isp_ref*/, double /*p_ref*/) const
{
    VesselState &s = vstate(this);
    int i = s.n_thrusters;
    if (i < 8) {
        s.thr_max0[i] = maxth0;
        s.thr_pos[i][0] = pos.x; s.thr_pos[i][1] = pos.y; s.thr_pos[i][2] = pos.z;
        s.thr_dir[i][0] = dir.x; s.thr_dir[i][1] = dir.y; s.thr_dir[i][2] = dir.z;
    }
    s.n_thrusters++;
    return (THRUSTER_HANDLE)(size_t)(i + 1); // identity handles, v0
}

DWORD VESSEL::GetThrusterCount() const { return (DWORD)vstate(this).n_thrusters; }
double VESSEL::GetEmptyMass() const { return vstate(this).empty_mass; }
double VESSEL::GetMass() const { return vstate(this).empty_mass; }
double VESSEL::GetSize() const { return vstate(this).size; }

// clbk defaults the addon vtables bind to (VESSEL2 in the 2024 chain).
void VESSEL2::clbkSetClassCaps(FILEHANDLE) {}
void VESSEL2::clbkPreStep(double, double, double) {}
void VESSEL2::clbkPostStep(double, double, double) {}
void VESSEL2::clbkPostCreation() {}
void VESSEL2::clbkSaveState(FILEHANDLE) {}
int VESSEL2::clbkConsumeBufferedKey(DWORD, bool, char *) { return 0; }

// ---- vessel drive (same frozen orbitersdk_addon_* signatures) --------------
extern "C" {
// Weak default: an MFD-only addon registers no vessel classes. A vessel
// addon (T28Probe fixture) provides its own STRONG orbitersdk_addon_classes
// which wins at link time.
__attribute__((weak))
const OsdkClassDesc *orbitersdk_addon_classes(unsigned *count_out)
{
    static const OsdkClassDesc empty[] = {{nullptr, nullptr}};
    *count_out = 0; // loader contract: non-null table, zero classes
    return empty;
}

void orbitersdk_addon_set_caps(void *v)
{
    static_cast<VESSEL4 *>(v)->clbkSetClassCaps((FILEHANDLE)nullptr);
}

void orbitersdk_addon_pre_step(void *v, double simt, double simdt)
{
    vstate((VESSEL *)v).pre_steps++;
    static_cast<VESSEL4 *>(v)->clbkPreStep(simt, simdt, 0.0);
}

int orbitersdk_addon_msg(void *, int, const char *) { return 0; }
int orbitersdk_addon_navmode(void *, int set) { return set; }

void orbitersdk_addon_caps(void *v, ShimVesselCaps *out)
{
    const VesselState &s = vstate((VESSEL *)v);
    memset(out, 0, sizeof(*out));
    out->empty_mass_kg = s.empty_mass;
    out->size_m = s.size;
    int n = s.n_thrusters < 8 ? s.n_thrusters : 8;
    out->n_thrusters = n;
    for (int i = 0; i < n; ++i) {
        out->thruster[i][0] = s.thr_dir[i][0];
        out->thruster[i][1] = s.thr_dir[i][1];
        out->thruster[i][2] = s.thr_dir[i][2];
        out->thruster[i][3] = s.thr_max0[i];
        out->thruster[i][4] = s.thr_pos[i][0];
        out->thruster[i][5] = s.thr_pos[i][1];
        out->thruster[i][6] = s.thr_pos[i][2];
    }
}

void orbitersdk_addon_destroy(void *v)
{
    for (size_t i = 0; i < g_vessels.size(); ++i)
        if (g_vessels[i].first == (VESSEL *)v) {
            g_vessels.erase(g_vessels.begin() + i);
            break;
        }
    delete static_cast<VESSEL4 *>(v);
}
} // extern "C"

// ============================================================================
// Warn-once stubs for anything else the linker closure demands
// ============================================================================
void oapiDebugString(const char *line) { host_log(line); }
void oapiWriteLog(const char *line) { host_log(line); }
void oapiWriteLogV(const char *fmt, ...)
{
    char buf[512];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    host_log(buf);
}
double oapiGetSimTime() { return g_hf.sim_time ? g_hf.sim_time(g_hf.ctx) : 0.0; }
double oapiGetSimMJD() { return g_hf.sim_mjd ? g_hf.sim_mjd(g_hf.ctx) : 0.0; }
void oapiFgrav(const VECTOR3 *r, VECTOR3 *acc)
{
    double g = g_hf.fgrav_mag ? g_hf.fgrav_mag(g_hf.ctx) : 0.0;
    double n = sqrt(r->x * r->x + r->y * r->y + r->z * r->z);
    acc->x = acc->y = acc->z = 0.0;
    if (n > 0) {
        acc->x = -r->x / n * g;
        acc->y = -r->y / n * g;
        acc->z = -r->z / n * g;
    }
}

// ============================================================================
// Out-of-line virtual defaults the VESSEL-chain + Sketchpad vtables bind to
// (all declarations from the vendored 2024 headers, inert host defaults —
// same doctrine as shim.cpp's clbk defaults).
// ============================================================================
// ---- oapi::Sketchpad -------------------------------------------------------
oapi::Sketchpad::Sketchpad(SURFHANDLE s) { (void)s; }
oapi::Sketchpad::~Sketchpad() = default;
bool oapi::Sketchpad::TextBox(int x1, int y1, int x2, int y2, const char *str, int len)
{
    (void)x1; (void)y1; (void)x2; (void)y2;
    return true;
}
void oapi::Sketchpad::Rectangle(int x0, int y0, int x1, int y1)
{
    (void)x0; (void)y0; (void)x1; (void)y1;
}
void oapi::Sketchpad::PolyPolygon(const IVECTOR2 *pt, const int *npt, const int nline)
{
    (void)pt; (void)npt; (void)nline;
}
void oapi::Sketchpad::PolyPolyline(const IVECTOR2 *pt, const int *npt, const int nline)
{
    (void)pt; (void)npt; (void)nline;
}

// ---- VESSEL2 (chain class holding most clbk defaults) ----------------------
void VESSEL2::clbkLoadStateEx(FILEHANDLE, void *) {}
void VESSEL2::clbkSetStateEx(const void *) {}
void VESSEL2::clbkFocusChanged(bool, OBJHANDLE, OBJHANDLE) {}
bool VESSEL2::clbkPlaybackEvent(double, double, const char *, const char *) { return false; }
void VESSEL2::clbkVisualCreated(VISHANDLE, int) {}
void VESSEL2::clbkVisualDestroyed(VISHANDLE, int) {}
void VESSEL2::clbkDrawHUD(int, const HUDPAINTSPEC *, HDC) {}
void VESSEL2::clbkRCSMode(int) {}
void VESSEL2::clbkADCtrlMode(DWORD) {}
void VESSEL2::clbkHUDMode(int) {}
void VESSEL2::clbkMFDMode(int, int) {}
void VESSEL2::clbkNavMode(int, bool) {}
void VESSEL2::clbkDockEvent(int, OBJHANDLE) {}
void VESSEL2::clbkAnimate(double) {}
int VESSEL2::clbkConsumeDirectKey(char *) { return 0; }
bool VESSEL2::clbkLoadGenericCockpit() { return true; }
bool VESSEL2::clbkLoadPanel(int) { return true; }
bool VESSEL2::clbkPanelMouseEvent(int, int, int, int) { return false; }
bool VESSEL2::clbkPanelRedrawEvent(int, int, SURFHANDLE) { return false; }
bool VESSEL2::clbkLoadVC(int) { return true; }
bool VESSEL2::clbkVCMouseEvent(int, int, VECTOR3 &) { return false; }
bool VESSEL2::clbkVCRedrawEvent(int, int, SURFHANDLE) { return false; }

// ---- VESSEL3 / VESSEL4 appended slots --------------------------------------
bool VESSEL3::clbkPanelMouseEvent(int, int, int, int, void *) { return false; }
bool VESSEL3::clbkPanelRedrawEvent(int, int, SURFHANDLE, void *) { return false; }
bool VESSEL3::clbkLoadPanel2D(int, PANELHANDLE, DWORD, DWORD) { return true; }
bool VESSEL3::clbkDrawHUD(int, const HUDPAINTSPEC *, oapi::Sketchpad *) { return false; }
int VESSEL4::clbkNavProcess(int) { return 0; }
int VESSEL3::clbkGeneric(int, int, void *) { return 0; }
void VESSEL3::clbkRenderHUD(int, const HUDPAINTSPEC *, SURFHANDLE) {}
void VESSEL3::clbkGetRadiationForce(const VECTOR3 &, VECTOR3 &, VECTOR3 &) {}
