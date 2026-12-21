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
#include <deque>
#include <set>
#include <string>
#include <vector>

#ifdef __linux__
#include <dlfcn.h> // dladdr (input-host fallback; _GNU_SOURCE comes from the host compile line)
#endif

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
    // Once per IMAGE: a re-dlopen of an already-loaded path shares the
    // image, and a second InitModule would re-register MFD modes (CI
    // double-scan duplicated "MFD Template" — issue #28 regression).
    extern void InitModule(HINSTANCE) __attribute__((weak));
    static bool s_init_ran = false;
    if (InitModule && !s_init_ran)
    {
        s_init_ran = true;
        InitModule(nullptr);
    }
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
    oapi::Pen *SetPen(oapi::Pen *pen) override { (void)pen; return nullptr; }
    oapi::Brush *SetBrush(oapi::Brush *brush) override { (void)brush; return nullptr; }
    // Every base virtual that assert(false)s gets a recorder-safe override:
    // geometry ops record, everything else is an honest no-op default.
    DWORD SetBackgroundColor(DWORD col) override { (void)col; return 0; }
    void SetBackgroundMode(BkgMode mode) override { (void)mode; }
    DWORD GetCharSize() override { return 8; }
    DWORD GetTextWidth(const char *str, int len = 0) override
    {
        return (DWORD)(8 * (len > 0 ? len : (str ? (int)strlen(str) : 0)));
    }
    void SetOrigin(int x, int y) override { (void)x; (void)y; }
    void GetOrigin(int *x, int *y) const override
    {
        if (x) *x = 0;
        if (y) *y = 0;
    }
    void Pixel(int x, int y, DWORD col) override { (void)x; (void)y; (void)col; }
    void MoveTo(int x, int y) override { pen_x = x; pen_y = y; }
    void LineTo(int x, int y) override
    {
        (void)x; (void)y;
        ops.push_back({3, "line"});
    }
    void Ellipse(int x0, int y0, int x1, int y1) override
    {
        (void)x0; (void)y0; (void)x1; (void)y1;
        ops.push_back({4, "ellipse"});
    }
    void Polygon(const oapi::IVECTOR2 *pt, int npt) override { (void)pt; (void)npt; ops.push_back({5, "polygon"}); }
    void Polyline(const oapi::IVECTOR2 *pt, int npt) override { (void)pt; (void)npt; ops.push_back({5, "polyline"}); }
    void GetRenderSurfaceSize(LPSIZE size) override
    {
        if (size) { size->cx = 512; size->cy = 384; }
    }
    void QuickPen(DWORD color, float width = 1.0f, DWORD style = 1) override { (void)color; (void)width; (void)style; }
    void QuickBrush(DWORD color) override { (void)color; }
    void SetGlobalLineScale(float width = 1.0f, float pattern = 1.0f) override { (void)width; (void)pattern; }
    void SetWorldTransform(const oapi::FMATRIX4 *pWT = nullptr) override { (void)pWT; }
    const oapi::FMATRIX4 *ViewMatrix() const override { return &id4; }
    const oapi::FMATRIX4 *ProjectionMatrix() const override { return &id4; }
    const oapi::FMATRIX4 *GetViewProjectionMatrix() const override { return &id4; }
    void SetViewMode(SkpView mode = SkpView::ORTHO) override { (void)mode; }
    void SetWorldTransform2D(float scale = 1.0f, float rot = 0.0f, const oapi::IVECTOR2 *ctr = nullptr,
                             const oapi::IVECTOR2 *trl = nullptr) override
    {
        (void)scale; (void)rot; (void)ctr; (void)trl;
    }
    void ClipRect(const LPRECT pClip = nullptr) override { (void)pClip; }
    void Clipper(int idx, const VECTOR3 *pPos = nullptr, double cos_angle = 0.0, double dist = 0.0) override
    {
        (void)idx; (void)pPos; (void)cos_angle; (void)dist;
    }
    void DepthEnable(bool bEnable) override { (void)bEnable; }
    int DrawMeshGroup(const MESHHANDLE hMesh, DWORD grp, MeshFlags flags = MeshFlags::SMOOTH_SHADE,
                      const SURFHANDLE hTex = nullptr) override
    {
        (void)hMesh; (void)grp; (void)flags; (void)hTex;
        return -2; // -2 = unsupported (header contract)
    }
    void CopyRect(const SURFHANDLE hSrc, const LPRECT src, int tx, int ty) override
    {
        (void)hSrc; (void)src; (void)tx; (void)ty;
    }
    void StretchRect(const SURFHANDLE hSrc, const LPRECT src = nullptr, const LPRECT tgt = nullptr) override
    {
        (void)hSrc; (void)src; (void)tgt;
    }
    void RotateRect(const SURFHANDLE hSrc, const LPRECT src, int cx, int cy, float angle = 0.0f,
                    float sw = 1.0f, float sh = 1.0f) override
    {
        (void)hSrc; (void)src; (void)cx; (void)cy; (void)angle; (void)sw; (void)sh;
    }
    void ColorKey(const SURFHANDLE hSrc, const LPRECT src, int tx, int ty) override
    {
        (void)hSrc; (void)src; (void)tx; (void)ty;
    }
    void TextEx(float x, float y, const char *str, float scale = 1.0f, float angle = 0.0f) override
    {
        (void)x; (void)y; (void)scale; (void)angle;
        ops.push_back({1, str ? std::string(str) : std::string()});
    }
    void DrawPoly(const HPOLY hPoly, DWORD flags = 0) override { (void)hPoly; (void)flags; ops.push_back({5, "poly"}); }
    void Lines(const oapi::FVECTOR2 *pt1, int nlines) override { (void)pt1; ops.push_back({3, std::to_string(nlines)}); }
    void SetViewMatrix(const oapi::FMATRIX4 *pV = nullptr) override { (void)pV; }
    void SetProjectionMatrix(const oapi::FMATRIX4 *pP = nullptr) override { (void)pP; }
    const oapi::FMATRIX4 *GetColorMatrix() override { return &id4; }
    void SetColorMatrix(const oapi::FMATRIX4 *pMatrix = nullptr) override { (void)pMatrix; }
    void SetBrightness(const oapi::FVECTOR4 *pBrightness = nullptr) override { (void)pBrightness; }
    oapi::FVECTOR4 GetRenderParam(RenderParam param) override { (void)param; return oapi::FVECTOR4(0, 0, 0, 0); }
    void SetRenderParam(RenderParam param, const oapi::FVECTOR4 *data = nullptr) override { (void)param; (void)data; }
    void SetBlendState(BlendState State = (BlendState)((int)BlendState::ALPHABLEND | (int)BlendState::FILTER_LINEAR)) override { (void)State; }
    void PushWorldTransform() override {}
    void PopWorldTransform() override {}
    void SetWorldScaleTransform2D(const oapi::FVECTOR2 *scl = nullptr, const oapi::IVECTOR2 *trl = nullptr) override
    {
        (void)scl; (void)trl;
    }
    void GradientFillRect(const LPRECT tgt, DWORD c1, DWORD c2, bool bVertical = false) override
    {
        (void)tgt; (void)c1; (void)c2; (void)bVertical;
        ops.push_back({2, "gradrect"});
    }
    void ColorFill(DWORD color, const LPRECT tgt) override { (void)color; (void)tgt; ops.push_back({2, "fill"}); }
    void StretchRegion(const skpRegion *rgn, const SURFHANDLE hSrc, const LPRECT out) override
    {
        (void)rgn; (void)hSrc; (void)out;
    }
    void CopyTetragon(const SURFHANDLE hSrc, const LPRECT sr, const oapi::FVECTOR2 pt[4]) override
    {
        (void)hSrc; (void)sr; (void)pt;
    }
    void FillTetragon(DWORD color, const oapi::FVECTOR2 pt[4]) override { (void)color; (void)pt; ops.push_back({5, "tetragon"}); }
    void ColorCompatibility(bool bEnable) override { (void)bEnable; }
    void Clear(DWORD color = 0, bool bColor = true, bool bDepth = true) override
    {
        (void)color; (void)bColor; (void)bDepth;
    }
    void SetClipDistance(float _near, float _far) override { (void)_near; (void)_far; }
    void SetWorldBillboard(const oapi::FVECTOR3 &wpos, float scl = 1.0f, bool bFixed = true,
                           const oapi::FVECTOR3 *index = nullptr) override
    {
        (void)wpos; (void)scl; (void)bFixed; (void)index;
    }
protected:
    static inline const oapi::FMATRIX4 id4{};
    int pen_x = 0, pen_y = 0;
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

// ============================================================================
// 2024 scenario world for TransX (issue #28; Keplerian propagation issue
// #31): Earth/Moon/Sun with REAL gravitational params + a driveable focus
// vessel in LEO. Body positions PROPAGATE: each built-in carries a
// classical Keplerian state (elements epoch MJD 51544.5 = J2000.0) solved
// from the live host sim MJD with the standard Kepler equation — a 1:1
// C++ port of crates/obcore/src/kepler.rs to_state_vector (same Newton
// iteration on M = E - e sin E, same perifocal state, same
// Rz(node)Rx(inc)Rz(argp) Vallado chain), so this host and the house
// propagator agree.
// Frame (documented shortcut): the served world is Earth-anchored —
// VESSEL::GetStatus hands rpos/rvel relative to Earth and the focus vessel
// lives in LEO around the origin — so Earth stays at the origin, the Sun
// propagates as its apparent geocentric orbit (the exact two-body mirror of
// Earth's heliocentric state: same a/e/i/node, argp+180deg), and the Moon
// as a geocentric Keplerian. Every consumer (TransX included) reads
// position DIFFERENCES (oapiGetRelativePos / oapiGetGlobalPos differences),
// which are translation-invariant, so long-horizon targeting sees the true
// ephemeris geometry. Upgrade when the host grows a full inertial frame:
// let Earth orbit the barycentre and anchor the vessel to it.
//
// Element sources (published values, NOT invented):
//   Earth/Sun pair: JPL (Standish) "Keplerian Elements for Approximate
//     Positions of the Major Planets", J2000.0 column: a=1.00000261 AU,
//     e=0.01671123, mean long. L=100.46457166deg, long. peri=
//     102.93768193deg, long. node=0deg (i~0 in the ecliptic frame);
//     M0 = L - long.peri.
//   Moon: mean elements at J2000 as published in the Explanatory
//     Supplement to the Astronomical Almanac (a=384400 km, e=0.0549,
//     i=5.145deg to the ecliptic, mean node 125.0446deg, mean longitude
//     of periapsis 83.3532deg, mean anomaly 134.963deg). Mean motion is
//     NOT tabulated here: n = sqrt(mu/a^3) via Kepler III inside the
//     two-body solve (13.186deg/day, ~0.07% from the published sidereal
//     13.176396deg/day — the two-body reading of the mean a).
// ============================================================================
struct ShimBody {
    const char *name;
    VECTOR3 pos;
    double gm, mass, size, period;
};
static ShimBody g_bodies[] = {
    // Earth params MUST match planetary::sol() (radius 6.37101e6,
    // rot 86164.10132) — addons read these via clbkGetPlanetParams and
    // flew on a 10 m-smaller, 0.1 s-faster Earth than the sim/draw used.
    {"Earth", {0.0, 0.0, 0.0}, 3.986004418e14, 5.9722e24, 6.37101e6, 86164.10132},
    {"Moon", {3.844e8, 0.0, 0.0}, 4.9048695e12, 7.346e22, 1.7374e6, 2.3606e6},
    {"Sun", {1.496e11, 0.0, 0.0}, 1.32712440018e20, 1.9885e30, 6.957e8, 3.1558e7},
};
#define SHIM_NGBODIES ((int)(sizeof(g_bodies) / sizeof(g_bodies[0])))

// ---- Keplerian states (issue #31) ------------------------------------------
struct KeplerState {
    double a, e, inc, node, argp, m0; // angles rad, a m, m0 = mean anomaly at epoch
    double mu;                        // parent GM [m^3/s^2]
    int parent;                       // g_bodies index, -1 = fixed at origin
};
static const double MJD_J2000 = 51544.5;
static const double SHIM_AU_M = 1.495978707e11;
#define SHIM_DEG (3.14159265358979323846 / 180.0)
static const KeplerState g_kep[SHIM_NGBODIES] = {
    // Earth: origin of the Earth-anchored world (see frame note above).
    {0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1},
    // Moon about Earth: argp = long.peri - node.
    {3.844e8,
     0.0549,
     5.145 * SHIM_DEG,
     125.0446 * SHIM_DEG,
     (83.3532 - 125.0446) * SHIM_DEG,
     134.963 * SHIM_DEG,
     3.986004418e14,
     0},
    // Sun: geocentric apparent orbit = mirror of Earth's J2000 heliocentric
    // state (argp+180deg keeps i, node, a, e and the M(t) phase).
    {1.00000261 * SHIM_AU_M,
     0.01671123,
     0.0,
     0.0,
     (102.93768193 + 180.0) * SHIM_DEG,
     (100.46457166 - 102.93768193) * SHIM_DEG,
     1.32712440018e20,
     0},
};
static double g_body_vel[SHIM_NGBODIES][3];

// Standard Kepler solve, port of obcore KeplerElements::to_state_vector
// (Vallado "Fundamental Elements" Eqs. 1-5/1-11): out = [x y z vx vy vz] of
// the state RELATIVE TO THE PARENT at dt seconds past the element epoch.
static void kepler_posvel(const KeplerState &k, double dt, double out[6])
{
    const double n = sqrt(k.mu / (k.a * k.a * k.a));
    const double m = k.m0 + n * dt;
    double ea = m; // Newton on f(E) = E - e sin E - M (same 50x/1e-14 loop)
    for (int i = 0; i < 50; ++i) {
        const double dx = (ea - k.e * sin(ea) - m) / (1.0 - k.e * cos(ea));
        ea -= dx;
        if (fabs(dx) < 1e-14)
            break;
    }
    const double b = k.a * sqrt(1.0 - k.e * k.e);
    const double r = k.a * (1.0 - k.e * cos(ea));
    const double edot = n * k.a / r;
    const double px = k.a * (cos(ea) - k.e), py = b * sin(ea);
    const double vx = -edot * k.a * sin(ea), vy = edot * b * cos(ea);
    // perifocal -> frame: Rz(node) Rx(inc) Rz(argp)
    const double cn = cos(k.node), sn = sin(k.node);
    const double ci = cos(k.inc), si = sin(k.inc);
    const double ca = cos(k.argp), sa = sin(k.argp);
    const double a11 = cn * ca - sn * sa * ci, a12 = -cn * sa - sn * ca * ci;
    const double a21 = sn * ca + cn * sa * ci, a22 = -sn * sa + cn * ca * ci;
    const double a31 = sa * si, a32 = ca * si;
    out[0] = a11 * px + a12 * py;
    out[1] = a21 * px + a22 * py;
    out[2] = a31 * px + a32 * py;
    out[3] = a11 * vx + a12 * vy;
    out[4] = a21 * vx + a22 * vy;
    out[5] = a31 * vx + a32 * vy;
}

// Refresh g_bodies[].pos / g_body_vel[] from the live host sim MJD (cheap
// recompute guard: bodies only move when the clock moves).
static void propagate_bodies()
{
    static double last_mjd = 1e308;
    const double mjd = g_hf.sim_mjd ? g_hf.sim_mjd(g_hf.ctx) : MJD_J2000;
    if (mjd == last_mjd)
        return;
    last_mjd = mjd;
    const double dt = (mjd - MJD_J2000) * 86400.0;
    for (int i = 0; i < SHIM_NGBODIES; ++i) {
        const KeplerState &k = g_kep[i];
        if (k.parent < 0) {
            g_bodies[i].pos.x = g_bodies[i].pos.y = g_bodies[i].pos.z = 0.0;
            g_body_vel[i][0] = g_body_vel[i][1] = g_body_vel[i][2] = 0.0;
            continue;
        }
        // parents (Earth, index 0) precede children in g_bodies by table order
        double s[6];
        kepler_posvel(k, dt, s);
        const ShimBody &par = g_bodies[k.parent];
        g_bodies[i].pos.x = par.pos.x + s[0];
        g_bodies[i].pos.y = par.pos.y + s[1];
        g_bodies[i].pos.z = par.pos.z + s[2];
        g_body_vel[i][0] = g_body_vel[k.parent][0] + s[3];
        g_body_vel[i][1] = g_body_vel[k.parent][1] + s[4];
        g_body_vel[i][2] = g_body_vel[k.parent][2] + s[5];
    }
}

struct FocusState {
    VECTOR3 pos{{6.671e6, 0.0, 0.0}};                 // ~300 km circular LEO
    VECTOR3 vel{{0.0, 7729.6, 0.0}};                  // sqrt(GM_E/r)
    double mass = 98000.0, size = 30.0;               // shuttle-scale defaults
};
static FocusState g_focus;
static int g_focus_marker; // distinct OBJHANDLE for the focus vessel
static struct ShimFocusVessel *focus_vessel(); // fwd (defined with VESSEL host below)

static bool is_focus(OBJHANDLE h) { return h == (OBJHANDLE)&g_focus_marker; }
static ShimBody *as_body(OBJHANDLE h)
{
    for (int i = 0; i < SHIM_NGBODIES; ++i)
        if (h == (OBJHANDLE)&g_bodies[i])
            return &g_bodies[i];
    return nullptr;
}
static void obj_pos(OBJHANDLE h, VECTOR3 &p)
{
    propagate_bodies(); // issue #31: built-in bodies follow Kepler from sim MJD
    p = is_focus(h) ? g_focus.pos : (as_body(h) ? as_body(h)->pos : VECTOR3{{0, 0, 0}});
}
static void obj_vel(OBJHANDLE h, VECTOR3 &v)
{
    propagate_bodies();
    if (is_focus(h)) {
        v = g_focus.vel;
        return;
    }
    ShimBody *b = as_body(h);
    if (!b) {
        v.x = v.y = v.z = 0.0;
        return;
    }
    const int i = (int)(b - g_bodies);
    v.x = g_body_vel[i][0];
    v.y = g_body_vel[i][1];
    v.z = g_body_vel[i][2];
}

OBJHANDLE oapiGetFocusObject() { return (OBJHANDLE)&g_focus_marker; }
VESSEL *oapiGetFocusInterface() { return (VESSEL *)focus_vessel(); }
VESSEL *oapiGetVesselInterface(OBJHANDLE h) { return is_focus(h) ? (VESSEL *)focus_vessel() : nullptr; }
OBJHANDLE oapiGetVesselByName(char *name)
{
    return name && !strcmp(name, "Shuttle") ? (OBJHANDLE)&g_focus_marker : nullptr;
}
OBJHANDLE oapiGetObjectByName(char *name)
{
    if (!name)
        return nullptr;
    if (!strcmp(name, "Shuttle"))
        return (OBJHANDLE)&g_focus_marker;
    for (int i = 0; i < SHIM_NGBODIES; ++i)
        if (!strcmp(name, g_bodies[i].name))
            return (OBJHANDLE)&g_bodies[i];
    return nullptr;
}
DWORD oapiGetGbodyCount() { return SHIM_NGBODIES; }
OBJHANDLE oapiGetGbodyByIndex(int index)
{
    return (index >= 0 && index < SHIM_NGBODIES) ? (OBJHANDLE)&g_bodies[index] : nullptr;
}
OBJHANDLE oapiGetGbodyByName(char *name) { return oapiGetObjectByName(name); }

void oapiGetObjectName(OBJHANDLE hObj, char *name, int n)
{
    if (!name || n <= 0)
        return;
    const char *s = is_focus(hObj) ? "Shuttle" : (as_body(hObj) ? as_body(hObj)->name : "");
    snprintf(name, n, "%s", s);
}
double oapiGetSize(OBJHANDLE h) { return is_focus(h) ? g_focus.size : (as_body(h) ? as_body(h)->size : 0.0); }
double oapiGetMass(OBJHANDLE h) { return is_focus(h) ? g_focus.mass : (as_body(h) ? as_body(h)->mass : 0.0); }
void oapiGetGlobalPos(OBJHANDLE h, VECTOR3 *pos) { obj_pos(h, *pos); }
void oapiGetGlobalVel(OBJHANDLE h, VECTOR3 *vel) { obj_vel(h, *vel); }
void oapiGetRelativePos(OBJHANDLE a, OBJHANDLE b, VECTOR3 *p)
{
    VECTOR3 pa, pb;
    obj_pos(a, pa);
    obj_pos(b, pb);
    p->x = pa.x - pb.x; p->y = pa.y - pb.y; p->z = pa.z - pb.z;
}
void oapiGetRelativeVel(OBJHANDLE a, OBJHANDLE b, VECTOR3 *p)
{
    VECTOR3 pa, pb;
    obj_vel(a, pa);
    obj_vel(b, pb);
    p->x = pa.x - pb.x; p->y = pa.y - pb.y; p->z = pa.z - pb.z;
}
void oapiGetFocusRelativePos(OBJHANDLE hRef, VECTOR3 *p) { oapiGetRelativePos((OBJHANDLE)&g_focus_marker, hRef, p); }
void oapiGetFocusRelativeVel(OBJHANDLE hRef, VECTOR3 *p) { oapiGetRelativeVel((OBJHANDLE)&g_focus_marker, hRef, p); }
void oapiGetRotationMatrix(OBJHANDLE, MATRIX3 *m)
{
    memset(m->data, 0, sizeof(m->data));
    m->data[0] = m->data[4] = m->data[8] = 1.0; // identity: static frame
}
void oapiGetPlanetObliquityMatrix(OBJHANDLE, MATRIX3 *m) { oapiGetRotationMatrix(nullptr, m); }
double oapiGetPlanetPeriod(OBJHANDLE h) { return as_body(h) ? as_body(h)->period : 0.0; }
bool oapiPlanetHasAtmosphere(OBJHANDLE) { return false; }
static const ATMCONST g_no_atm{};
const ATMCONST *oapiGetPlanetAtmConstants(OBJHANDLE) { return &g_no_atm; }
void oapiGetPlanetAtmParams(OBJHANDLE, double, double, double, ATMPARAM *prm) { memset(prm, 0, sizeof(*prm)); }
BOOL oapiGetFocusShipAirspeedVector(VECTOR3 *v)
{
    v->x = v->y = v->z = 0.0; // vacuum: no atmosphere hosted
    return TRUE;
}
BOOL oapiGetFocusEquPos(double *lon, double *lat, double *radius)
{
    double r = sqrt(g_focus.pos.x * g_focus.pos.x + g_focus.pos.y * g_focus.pos.y + g_focus.pos.z * g_focus.pos.z);
    if (lat)
        *lat = asin(g_focus.pos.z / r);
    if (lon)
        *lon = atan2(g_focus.pos.y, g_focus.pos.x);
    if (radius)
        *radius = r;
    return TRUE;
}
double oapiTime2MJD(double simt)
{
    // Anchor on the live sim clock so dates agree with oapiGetSimMJD.
    double now_t = g_hf.sim_time ? g_hf.sim_time(g_hf.ctx) : 0.0;
    double now_mjd = g_hf.sim_mjd ? g_hf.sim_mjd(g_hf.ctx) : 54000.0;
    return now_mjd + (simt - now_t) / 86400.0;
}

// GDI-free pens/brushes (2024 device-independent objects, host-constructed).
struct ShimPen : oapi::Pen { ShimPen(int s, int w, DWORD c) : Pen(s, w, c) {} };
struct ShimBrush : oapi::Brush { ShimBrush(DWORD c) : Brush(c) {} };
oapi::Pen *oapiCreatePen(int style, int width, DWORD col) { return new ShimPen(style, width, col); }
void oapiReleasePen(oapi::Pen *pen) { delete pen; }
oapi::Brush *oapiCreateBrush(DWORD col) { return new ShimBrush(col); }
void oapiReleaseBrush(oapi::Brush *brush) { delete brush; }
oapi::Pen *MFD2::GetDefaultPen(DWORD colidx, DWORD intens, DWORD style) const
{
    static ShimPen pen(1, 1, 0xFFFFFF); // recorder: colours are not recorded
    (void)colidx; (void)intens; (void)style;
    return &pen;
}

// Focus vessel instance: only a vtable host — TransX drives it through the
// VESSEL methods implemented against g_focus below.
struct ShimFocusVessel : VESSEL4 { ShimFocusVessel() : VESSEL4(nullptr, 0) {} };
static ShimFocusVessel *focus_vessel()
{
    static ShimFocusVessel v;
    return &v;
}
void VESSEL::GetStatus(VESSELSTATUS &st) const
{
    memset(&st, 0, sizeof(st));
    st.rpos = g_focus.pos; // relative to rbody (Earth at origin)
    st.rvel = g_focus.vel;
    st.rbody = (OBJHANDLE)&g_bodies[0];
}
void VESSEL::GetStatusEx(void *st) const { (void)st; warn_once("VESSEL::GetStatusEx(VESSELSTATUS2*)"); }
UINT VESSEL::DockCount() const { return 0; }
DOCKHANDLE VESSEL::GetDockHandle(UINT) const { return nullptr; }
OBJHANDLE VESSEL::GetDockStatus(DOCKHANDLE) const { return nullptr; }
const OBJHANDLE VESSEL::GetSurfaceRef() const { return (OBJHANDLE)&g_bodies[0]; }
DWORD VESSEL::GetGroupThrusterCount(THGROUP_TYPE) const { return 1; }
THRUSTER_HANDLE VESSEL::GetGroupThruster(THGROUP_TYPE, DWORD idx) const { return (THRUSTER_HANDLE)(size_t)(idx + 1); }
double VESSEL::GetThrusterMax0(THRUSTER_HANDLE) const { return 3.0e5; }  // shuttle OMS-scale
double VESSEL::GetThrusterIsp0(THRUSTER_HANDLE) const { return 316.0; }  // OMS Isp

// ============================================================================
// Input-box host (issue #30): scripted input injection — a headless app has
// no interactive dialog, so answers come from a FIFO queue file:
//   1. $ORBITER2024_INPUT_FILE when set, else
//   2. <bundle dir>/../state/ext2024/<bundle>.input  (dladdr self-locates
//      this .so, e.g. Addon/ext2024/TransX.so -> Addon/state/ext2024/TransX.input)
// Format: one line per input-box request, consumed FIFO. Per the 2024
// header contract the callback runs ONLY on "Enter"; when the queue is
// exhausted that models ESC -> callback is NOT called (addons survive:
// enter_variable() simply changes nothing). A rejected answer (callback
// returns false = box stays open in the real host) consumes the next
// queued line, modelling the user retyping.
// ============================================================================
static std::deque<std::string> g_input_queue;
static bool g_input_loaded = false;

static void load_input_queue()
{
    g_input_loaded = true;
    std::string path;
    if (const char *e = getenv("ORBITER2024_INPUT_FILE"))
        path = e;
#ifdef __linux__
    else {
        // per-bundle fallback: <dir of this .so>/../state/ext2024/<stem>.input
        Dl_info info{};
        if (dladdr((const void *)&load_input_queue, &info) && info.dli_fname) {
            std::string so = info.dli_fname;
            size_t slash = so.find_last_of('/');
            std::string dir = slash == std::string::npos ? std::string(".") : so.substr(0, slash);
            std::string stem = slash == std::string::npos ? so : so.substr(slash + 1);
            size_t dot = stem.find_last_of('.');
            if (dot != std::string::npos)
                stem = stem.substr(0, dot);
            path = dir + "/../state/ext2024/" + stem + ".input";
        }
    }
#endif
    if (path.empty())
        return;
    FILE *f = fopen(path.c_str(), "r");
    char hdr[600];
    if (!f) {
        snprintf(hdr, sizeof(hdr), "(shim2024) input queue: none at %s", path.c_str());
        host_log(hdr);
        return;
    }
    char buf[1024];
    while (fgets(buf, sizeof(buf), f)) {
        size_t n = strlen(buf);
        while (n && (buf[n - 1] == '\n' || buf[n - 1] == '\r'))
            buf[--n] = '\0';
        g_input_queue.emplace_back(buf, n);
    }
    fclose(f);
    snprintf(hdr, sizeof(hdr), "(shim2024) input queue: %zu line(s) from %s",
             g_input_queue.size(), path.c_str());
    host_log(hdr);
}

void oapiOpenInputBox(char *title, bool (*Clbk)(void *, char *, void *), char *buf, int /*vislen*/, void *usrdata)
{
    if (!g_input_loaded)
        load_input_queue();
    char hdr[512];
    snprintf(hdr, sizeof(hdr), "(shim2024) oapiOpenInputBox title=\"%.60s\" initial=\"%s\"",
             title ? title : "", buf ? buf : "");
    host_log(hdr);
    while (!g_input_queue.empty()) {
        std::string ans = g_input_queue.front();
        g_input_queue.pop_front();
        snprintf(hdr, sizeof(hdr), "(shim2024) oapiOpenInputBox: inject answer \"%s\"", ans.c_str());
        host_log(hdr);
        // id = box identity (TransX ignores it; usrdata carries the target).
        if (!Clbk || Clbk(nullptr, const_cast<char *>(ans.c_str()), usrdata))
            return; // Enter accepted (or no callback to reject it)
        snprintf(hdr, sizeof(hdr),
                 "(shim2024) oapiOpenInputBox: callback rejected \"%s\" — box stays open", ans.c_str());
        host_log(hdr);
    }
    host_log("(shim2024) oapiOpenInputBox: queue exhausted -> ESC (callback not called, 2024 header contract)");
}

// ============================================================================
// Scenario stream host (issue #30): file-backed, no fakes. The host opens
// the scenario file (via the orbitersdk_addon_mfd_write_status /
// _read_status drive exports) and hands the addon a ScnStream* as the
// opaque FILEHANDLE; every oapiWrite*/oapiReadScenario_nextline call
// operates on that FILE* directly. nextline strips CR/LF and returns a
// pointer into the stream's line buffer, valid until the next call — the
// same contract the real host gives (TransX relies on it in
// MFDvarhandler::loadallvariables, which strcmp's raw lines).
// ============================================================================
struct ScnStream {
    FILE *f = nullptr;
    std::string line; // nextline payload; stable until next nextline
};

// A1 (AUDIT_TODOS): clbkSaveState capture sink. The save_state drive below
// hands the addon this string's address as FILEHANDLE; the oapiWrite*
// hosts recognise it and append instead of hitting the file/warn paths.
// shortcut: ONE global pending-capture slot; hosts drive probe->read
// back-to-back (single-thread host contract). Upgrade if saves ever
// run concurrently.
static std::string g_save_capture;

bool oapiReadScenario_nextline(FILEHANDLE scn, char *&line)
{
    line = nullptr;
    ScnStream *s = (ScnStream *)scn;
    if (!s || !s->f)
        return false;
    char buf[1024];
    if (!fgets(buf, sizeof(buf), s->f))
        return false;
    size_t n = strlen(buf);
    while (n && (buf[n - 1] == '\n' || buf[n - 1] == '\r'))
        buf[--n] = '\0';
    s->line.assign(buf, n);
    line = &s->line[0];
    return true;
}
void oapiWriteLine(FILEHANDLE scn, char *line)
{
    if ((void *)&g_save_capture == (void *)scn) { // A1 capture stream
        g_save_capture += line ? line : "";
        g_save_capture += '\n';
        return;
    }
    if (ScnStream *s = (ScnStream *)scn) {
        if (s->f) {
            fprintf(s->f, "%s\n", line ? line : "");
            fflush(s->f);
        }
        return;
    }
    host_log(line); // honest: no scenario stream -> log the line
}
void oapiWriteScenario_string(FILEHANDLE scn, char *item, char *s)
{
    if ((void *)&g_save_capture == (void *)scn) { // A1 capture stream
        g_save_capture += item ? item : "";
        g_save_capture += ' ';
        g_save_capture += s ? s : "";
        g_save_capture += '\n';
        return;
    }
    ScnStream *st = (ScnStream *)scn;
    if (!st || !st->f) {
        warn_once("oapiWriteScenario_string(no scenario stream)");
        return;
    }
    fprintf(st->f, "%s %s\n", item ? item : "", s ? s : "");
    fflush(st->f);
}
void oapiWriteScenario_int(FILEHANDLE scn, char *item, int i)
{
    if ((void *)&g_save_capture == (void *)scn) { // A1 capture stream
        char rec[320];
        snprintf(rec, sizeof(rec), "%s %i\n", item ? item : "", i);
        g_save_capture += rec;
        return;
    }
    ScnStream *st = (ScnStream *)scn;
    if (!st || !st->f) {
        warn_once("oapiWriteScenario_int(no scenario stream)");
        return;
    }
    fprintf(st->f, "%s %i\n", item ? item : "", i);
    fflush(st->f);
}
void oapiWriteLog(char *line) { host_log(line); } // non-const overload the 2024 header declares

// ---- MFD drive exports (registry-side: presence = this is an MFD addon) ----
// Plugin DLLCLBK pumps, weak within the bundle: a real MFD plugin like
// TransX runs its staged work (solar-system init, calc passes) off these;
// MFDTemplate/vessel bundles export neither, so the null checks skip.
extern "C" {
void opcOpenRenderViewport(HWND, DWORD, DWORD, BOOL) __attribute__((weak));
void opcPostStep(double, double, double) __attribute__((weak));
}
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
    // Plugin-level DLLCLBK pumps (weak: vessel/MFDTemplate bundles lack
    // them). Real Orbiter opens the render viewport before any MFD opens;
    // TransX uses opcOpenRenderViewport to kick off its solar-system init.
    if (opcOpenRenderViewport)
        opcOpenRenderViewport(nullptr, w, h, TRUE);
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
    // One pump per redraw: v0 treats a redraw as a frame boundary (real
    // Orbiter pumps opcPostStep every frame regardless of the MFD).
    if (opcPostStep)
        opcPostStep(oapiGetSimTime(), 0.1, oapiGetSimMJD());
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

// Text payload of op k (1 = text op copied into buf, 0 = other/none).
int orbitersdk_addon_mfd_op_text(int k, char *buf, int buflen)
{
    if (k < 0 || k >= (int)g_skp.ops.size() || g_skp.ops[k].kind != 1 || !buf || buflen <= 0)
        return 0;
    snprintf(buf, buflen, "%s", g_skp.ops[k].text.c_str());
    return 1;
}

// Feed the 2024 host world with an orbital focus state (issue #28: lets a
// test/host drive TransX's real orbital math with a known vessel state).
void orbitersdk_addon_mfd_set_focus(const double pos[3], const double vel[3], double mass_kg)
{
    g_focus.pos.x = pos[0]; g_focus.pos.y = pos[1]; g_focus.pos.z = pos[2];
    g_focus.vel.x = vel[0]; g_focus.vel.y = vel[1]; g_focus.vel.z = vel[2];
    if (mass_kg > 0.0)
        g_focus.mass = mass_kg;
}

// Body position probe (issue #31): relative position a-b in the propagated
// host world (same name resolution as oapiGetObjectByName). Returns 1 on
// hit, 0 on unknown name. Lets hosts/tests observe the ephemeris directly.
int orbitersdk_addon_body_relpos(const char *a, const char *b, double out[3])
{
    OBJHANDLE ha = oapiGetObjectByName((char *)a);
    OBJHANDLE hb = oapiGetObjectByName((char *)b);
    if (!ha || !hb)
        return 0;
    VECTOR3 p;
    oapiGetRelativePos(ha, hb, &p);
    out[0] = p.x;
    out[1] = p.y;
    out[2] = p.z;
    return 1;
}

int orbitersdk_addon_mfd_close(unsigned idx)
{
    if (idx >= g_mfd_modes.size())
        return 0;
    delete g_mfd_modes[idx].instance;
    g_mfd_modes[idx].instance = nullptr;
    return 1;
}

// ---- issue #30 drives: buffered key + scenario save/load -------------------
// Key injection: the real host routes MFD hotkeys through
// MFD::ConsumeKeyBuffered (no clbkEvent needed — TransX consumes keys, not
// raw events). Returns 1 when the MFD consumed the key.
int orbitersdk_addon_mfd_key(unsigned idx, unsigned key)
{
    if (idx >= g_mfd_modes.size())
        return 0;
    MFD *m = g_mfd_modes[idx].instance;
    return m && m->ConsumeKeyBuffered((DWORD)key) ? 1 : 0;
}

// Scenario save: open `path` (truncate) as a ScnStream, run the MFD's
// WriteStatus against it (TransX -> shipptrs::saveallships -> the real
// oapiWriteScenario_* host). Returns 1 on success.
int orbitersdk_addon_mfd_write_status(unsigned idx, const char *path)
{
    if (idx >= g_mfd_modes.size() || !path)
        return 0;
    MFD *m = g_mfd_modes[idx].instance;
    if (!m)
        return 0;
    ScnStream s;
    s.f = fopen(path, "w");
    if (!s.f) {
        char hdr[600];
        snprintf(hdr, sizeof(hdr), "(shim2024) write_status: cannot open %s", path);
        host_log(hdr);
        return 0;
    }
    m->WriteStatus((FILEHANDLE)&s);
    fclose(s.f);
    return 1;
}

// Scenario load: the reopen half — run ReadStatus over the file written by
// write_status (TransX -> shipptrs::restoreallships -> oapiReadScenario_
// nextline host, per-stream sequential cursor). Returns 1 on success.
int orbitersdk_addon_mfd_read_status(unsigned idx, const char *path)
{
    if (idx >= g_mfd_modes.size() || !path)
        return 0;
    MFD *m = g_mfd_modes[idx].instance;
    if (!m)
        return 0;
    ScnStream s;
    s.f = fopen(path, "r");
    if (!s.f) {
        char hdr[600];
        snprintf(hdr, sizeof(hdr), "(shim2024) read_status: cannot open %s", path);
        host_log(hdr);
        return 0;
    }
    m->ReadStatus((FILEHANDLE)&s);
    fclose(s.f);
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

// A1 (AUDIT_TODOS): clbkSaveState drive against the capture stream above.
// OPTIONAL export; protocol frozen with the Rust loader: (v, NULL, 0)
// drives the capture and returns the byte count, then (v, buf, len) with
// len > count copies + NUL-terminates and returns the count.
int orbitersdk_addon_save_state(void *v, char *buf, int buflen)
{
    if (!buf || buflen <= 0) {
        g_save_capture.clear();
        static_cast<VESSEL4 *>(v)->clbkSaveState((FILEHANDLE)&g_save_capture);
        return (int)g_save_capture.size();
    }
    if (buflen <= (int)g_save_capture.size())
        return (int)g_save_capture.size(); // caller retries with room
    memcpy(buf, g_save_capture.data(), g_save_capture.size());
    buf[g_save_capture.size()] = '\0';
    return (int)g_save_capture.size();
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
