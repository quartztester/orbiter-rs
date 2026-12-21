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
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h> /* strcasecmp (mesh key normalisation) */
#include <ctype.h>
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
    // T76: host-set cfg seam. The classic host opens the vessel's cfg
    // (Config/Vessels/<class>.cfg) before clbkSetClassCaps; the Rust host
    // controls that file via ORBITER_VESSEL_CFG (same test-seam spirit as
    // ORBITER_ADDON_DIR/ORBITER_CONFIG_DIR, T64). Unset/missing = NULL,
    // exactly the classic "vessel created with no cfg" path.
    const char *path = getenv("ORBITER_VESSEL_CFG");
    FILE *cfg = (path && *path) ? fopen(path, "rb") : NULL;
    if (path && *path) {
        char line[512];
        snprintf(line, sizeof(line), "(shim-cfg) %s %s",
                 cfg ? "opened" : "ORBITER_VESSEL_CFG set but unreadable:",
                 path);
        shim_log(line);
    }
    static_cast<VESSEL4 *>(v)->clbkSetClassCaps((FILEHANDLE)cfg);
    if (cfg)
        fclose(cfg);
}

// T77: classic host lifecycle. The real host (Vessel.cpp: VESSEL2::SetState
// under oapiCreateVesselEx / scenario load) delivers the vessel state via
// clbkSetStateEx after clbkSetClassCaps + clbkLoadStateEx, and again on
// every status change. OPTIONAL export (same rule as mesh_count): older
// .so without it are simply not driven. SSV CAVEAT (measured T77): its
// clbkSetStateEx requires subsystems created by clbkLoadStateEx's scenario
// MISSION= line — driving this first for SSV-class vessels needs a grounded
// scenario stream or it crashes in DefineAttachments.
extern "C" void orbitersdk_addon_set_state(void *v, double mjd,
                                           const double *pos, const double *vel,
                                           int status)
{
    VESSELSTATUS2 st;
    memset(&st, 0, sizeof(st));
    st.version = 2; // superset record shape declared by our Vessel.h
    st.mjd = mjd;
    st.status = status; // 0 = free flight (classic default for a fresh vessel
                        // with no scenario state; pos/vel NULL = zero)
    if (pos) { st.pos.x = pos[0]; st.pos.y = pos[1]; st.pos.z = pos[2]; }
    if (vel) { st.vel.x = vel[0]; st.vel.y = vel[1]; st.vel.z = vel[2]; }
    char line[160];
    snprintf(line, sizeof(line),
             "(shim-state) clbkSetStateEx mjd=%.1f status=%d", mjd, status);
    shim_log(line);
    static_cast<VESSEL4 *>(v)->clbkSetStateEx(&st);
}

// T78: grounded scenario-stream feed. The classic host feeds a vessel's
// scenario block (the lines between `Name:Class` and its `END`, terminators
// consumed by the host itself) into clbkLoadStateEx through
// oapiReadScenario_nextline — 2024 Orbiter Vessel.cpp Vessel::Read():
// LoadStateEx(stream) then SetStateEx(vs). SSV creates its ENTIRE subsystem
// tree there, on a MISSION= line (Atlantis.cpp:1048). The Rust host passes
// the block text through this OPTIONAL export (older .so without it: the
// load step is simply skipped); the shim splits it into a line queue handed
// to clbkLoadStateEx as FILEHANDLE, consumed by the nextline reader below.
struct ScnQueue {
    std::vector<std::string> lines;
    size_t idx;
    std::string cur; // nextline's classic "internal buffer, valid until
                     // next call" — char*& points into this
};

extern "C" int orbitersdk_addon_load_state(void *v, const char *block)
{
    ScnQueue q;
    q.idx = 0;
    if (block) {
        const char *p = block;
        while (*p) {
            const char *e = strchr(p, '\n');
            size_t len = e ? (size_t)(e - p) : strlen(p);
            while (len && p[len - 1] == '\r')
                len--; // CRLF scenario files
            size_t s = 0;
            while (s < len && isspace((unsigned char)p[s]))
                s++; // classic trim_string: leading+trailing whitespace
            while (len > s && isspace((unsigned char)p[len - 1]))
                len--;
            if (len > s)
                q.lines.push_back(std::string(p + s, len - s)); // blanks skipped
            if (!e)
                break;
            p = e + 1;
        }
    }
    VESSELSTATUS2 st;
    memset(&st, 0, sizeof(st));
    st.version = 2; // superset record (our Vessel.h), as classic Vessel::Read
    char note[128];
    snprintf(note, sizeof(note), "(shim-state) clbkLoadStateEx: %zu scenario lines",
             q.lines.size());
    shim_log(note);
    static_cast<VESSEL4 *>(v)->clbkLoadStateEx((FILEHANDLE)&q, &st);
    return (int)q.lines.size();
}

// A1 (AUDIT_TODOS): clbkSaveState drive — the mirror of
// orbitersdk_addon_load_state. The virtual clbkSaveState runs against a
// CAPTURE stream: the oapiWrite* hosts below append the addon's scenario
// writes to g_save_capture instead of warn-dropping them. OPTIONAL export;
// protocol (frozen with the Rust loader): (1) call (v, NULL, 0) to drive
// the capture and get the byte count, (2) call (v, buf, len) with
// len > count to copy + NUL-terminate the pending capture, returns count.
// shortcut: ONE global pending-capture slot; hosts drive probe->read
// back-to-back (same single-thread invariant as the app's EnvSeam).
// Upgrade to per-vessel slots if saves ever run concurrently.
static std::string g_save_capture;

extern "C" int orbitersdk_addon_save_state(void *v, char *buf, int buflen)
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

extern "C" void orbitersdk_addon_pre_step(void *v, double simt, double simdt)
{
    static_cast<VESSEL4 *>(v)->DrivePreStep(simt, simdt);
}

/* T78 OPTIONAL: classic frames end with clbkPostStep — SSV consumes its
 * firstStep flag (UpdateMassAndCoG -> SetEmptyMass) exactly there. */
extern "C" void orbitersdk_addon_post_step(void *v, double simt, double simdt,
                                          double ast)
{
    static_cast<VESSEL4 *>(v)->DrivePostStep(simt, simdt, ast);
}

/* T78 OPTIONAL: classic spawn tail — Vessel::ModulePostCreation() runs
 * clbkPostCreation after the scenario Read (LoadStateEx + SetStateEx);
 * SSV wires subsystem cross-references there (RealizeAll). */
extern "C" void orbitersdk_addon_post_creation(void *v)
{
    static_cast<VESSEL4 *>(v)->DrivePostCreation();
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

/* ---- T66 OPTIONAL mesh readback (see orbitersdk_shim_abi.h) ---- */
extern "C" int orbitersdk_addon_mesh_count(void *v)
{
    return v ? (int)static_cast<VESSEL4 *>(v)->MeshNames().size() : 0;
}
extern "C" int orbitersdk_addon_mesh_name(void *v, int idx, char *buf, int buflen)
{
    if (!v || !buf || buflen <= 0)
        return 0;
    const std::vector<std::string> &names = static_cast<VESSEL4 *>(v)->MeshNames();
    if (idx < 0 || idx >= (int)names.size())
        return 0;
    snprintf(buf, (size_t)buflen, "%s", names[(size_t)idx].c_str());
    return 1;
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

// ---- T66: real mesh-name registry (issue #24 milestone 4) ----------------
// Upstream oapiLoadMeshGlobal resolves a mesh file into the global mesh
// library; the shim resolves it into the VENDORED addon mesh table (same
// keys + normalisation as renderer/src/addon_meshes.rs — HR1.cpp:283
// AddMesh("HR1"), Luna3.cpp:93 AddMesh("Luna3")). A known key returns a
// real (stable, library-lived) DeclMESH* whose name is the registry key;
// the host reads the per-vessel mesh list back through the OPTIONAL
// orbitersdk_addon_mesh_count/_mesh_name exports below. Unknown names
// (e.g. HR1_VC, an interior mesh we do not vendor) still warn once and
// return NULL — honest unimplemented, same rule as everywhere else.
static std::string shim_mesh_key(const char *fname)
{
    // strip leading dirs, strip .msh, lowercase (mirrors normalize_mesh_key).
    std::string s = fname ? fname : "";
    size_t slash = s.find_last_of("/\\");
    if (slash != std::string::npos)
        s = s.substr(slash + 1);
    if (s.size() > 4 && strcasecmp(s.c_str() + s.size() - 4, ".msh") == 0)
        s.erase(s.size() - 4);
    for (char &c : s)
        c = (char)tolower((unsigned char)c);
    return s;
}

// T79 dynamic registry: names resolved from the mesh search roots, keyed by
// the EXACT requested string (deque = stable element addresses; the addon
// keeps the returned DeclMESH* and later calls AddMesh with the same name).
#include <deque>
#include <dirent.h>
#include <sys/stat.h>
static std::deque<std::string> g_dyn_names;
static std::deque<DeclMESH> g_dyn_meshes;

// mesh-key -> vendored file (provenance: renderer/assets/addons/README.md).
static const DeclMESH *shim_mesh_lookup(const char *fname)
{
    static const DeclMESH lib[] = {
        {"hr1", NULL},   // renderer/assets/addons/HR1/HR1.msh
        {"luna3", NULL}, // renderer/assets/addons/Luna3/Luna3.msh
    };
    std::string key = shim_mesh_key(fname);
    for (const DeclMESH &m : lib)
        if (key == m.name)
            return &m;
    // T79: dynamically resolved names (exact requested string as key — the
    // addon later calls AddMesh with that SAME string, so record_mesh must
    // hit this table).
    for (const DeclMESH &m : g_dyn_meshes)
        if (strcmp(m.name, fname ? fname : "") == 0)
            return &m;
    return NULL;
}

// T79 (issue #26): classic mesh search path. Roots = $ORBITER_MESH_ROOT
// (if set) then <repo>/SSV/Meshes (compile-time default from
// build_ssv_addon.sh). Match rule (mirrors renderer::host_meshes
// exactly): per root, the requested name with backslashes converted +
// ".msh" (case-sensitive stat); if no root hits, case-insensitive recursive
// search for "<stem>.msh" under each root in order. The shim never parses
// mesh bytes (name-handle model, Mesh.h) — the host parses the same path
// through the msh crate.
#ifndef SSV_MESH_ROOT_DEFAULT
#define SSV_MESH_ROOT_DEFAULT ""
#endif

#ifdef _WIN32
/* mingw CRT has no realpath; _fullpath + _access cover our use
   (canonicalize + existence; caller stats for the dir check). */
#include <stdlib.h>
#include <io.h>
static char *realpath(const char *p, char *buf)
{
    char full[4096];
    if (!_fullpath(full, p, sizeof full)) return NULL;
    if (_access(full, 0) != 0) return NULL;
    size_t len = strlen(full);
    while (len > 3 && full[len - 1] == '\\') full[--len] = 0;
    char *out = buf ? buf : (char *)malloc(len + 1);
    if (!out) return NULL;
    memcpy(out, full, len + 1);
    return out;
}
#endif

static bool mesh_root_exists(const std::string &root)
{
    if (root.empty())
        return false;
    char *r = realpath(root.c_str(), NULL); // also resolves a cwd-relative env value
    if (!r)
        return false;
    bool ok = false;
    struct stat st;
    ok = stat(r, &st) == 0 && S_ISDIR(st.st_mode);
    free(r);
    return ok;
}

static bool mesh_exact_file(const std::string &root, const char *fname, std::string *out)
{
    std::string rel(fname);
    for (char &c : rel)
        if (c == '\\')
            c = '/';
    if (rel.size() <= 4 || strcasecmp(rel.c_str() + rel.size() - 4, ".msh") != 0)
        rel += ".msh";
    std::string p = root + "/" + rel;
    struct stat st;
    if (stat(p.c_str(), &st) != 0 || !S_ISREG(st.st_mode))
        return false;
    *out = p;
    return true;
}

static bool mesh_stem_walk(const std::string &dir, const std::string &stem,
                           int depth, std::string *out)
{
    if (depth > 6) // shortcut: classic mesh trees are shallow; hard bound
        return false;
    DIR *d = opendir(dir.c_str());
    if (!d)
        return false;
    bool found = false;
    struct dirent *e;
    while ((e = readdir(d)) != NULL)
    {
        std::string n = e->d_name;
        if (n == "." || n == "..")
            continue;
        std::string p = dir + "/" + n;
        struct stat st;
        if (stat(p.c_str(), &st) != 0)
            continue;
        if (S_ISDIR(st.st_mode))
        {
            if (mesh_stem_walk(p, stem, depth + 1, out))
            {
                found = true;
                break;
            }
        }
        else if (n.size() > 4 && strcasecmp(n.c_str() + n.size() - 4, ".msh") == 0 &&
                 strcasecmp(n.substr(0, n.size() - 4).c_str(), stem.c_str()) == 0)
        {
            *out = p;
            found = true;
            break;
        }
    }
    closedir(d);
    return found;
}

static bool mesh_search_file(const char *fname, std::string *out)
{
    if (!fname || !*fname)
        return false;
    std::string roots[2];
    roots[0] = getenv("ORBITER_MESH_ROOT") ? getenv("ORBITER_MESH_ROOT") : "";
    roots[1] = SSV_MESH_ROOT_DEFAULT;
    for (const std::string &r : roots)
        if (mesh_root_exists(r) && mesh_exact_file(r, fname, out))
            return true;
    std::string stem = fname;
    size_t bs = stem.find_last_of("\\/");
    if (bs != std::string::npos)
        stem = stem.substr(bs + 1);
    if (stem.size() > 4 && strcasecmp(stem.c_str() + stem.size() - 4, ".msh") == 0)
        stem.erase(stem.size() - 4);
    for (const std::string &r : roots)
        if (mesh_root_exists(r) && mesh_stem_walk(r, stem, 0, out))
            return true;
    return false;
}

extern "C" DeclMESH *oapiLoadMeshGlobal(const char *fname)
{
    const DeclMESH *m = shim_mesh_lookup(fname);
    if (!m)
    {
        std::string path;
        if (mesh_search_file(fname, &path))
        {
            // register under the EXACT requested name: the addon keeps this
            // handle and later calls AddMesh with the same string.
            g_dyn_names.push_back(fname);
            g_dyn_meshes.push_back(DeclMESH{g_dyn_names.back().c_str(), NULL});
            m = &g_dyn_meshes.back();
            char hit[512];
            snprintf(hit, sizeof(hit), "mesh: oapiLoadMeshGlobal(\"%s\") -> file \"%s\"",
                     fname, path.c_str());
            shim_log(hit);
        }
    }
    if (!m)
    {
        char w[256];
        snprintf(w, sizeof(w), "oapiLoadMeshGlobal(unknown mesh: \"%s\")", fname ? fname : "");
        warn_once(w);
        return NULL;
    }
    return const_cast<DeclMESH *>(m);
}

extern "C" void *oapiCreateVesselEx(const char *clsname, const char *name,
                                    void *ctx, int model)
{
    (void)clsname; (void)name; (void)ctx; (void)model;
    warn_once("oapiCreateVesselEx"); // host-side spawn path only in v0
    return NULL;
}

// ---- T63: SSVlib-surface free functions ----------------------------------
static char g_debug_buf[512];

char *oapiDebugString(void) // C++ overload of the extern "C" sink above
{
    return g_debug_buf;
}

extern "C" void oapiWriteLog(const char *text)
{
    shim_log(text ? text : "");
}

extern "C" void oapiWriteLogV(const char *fmt, ...)
{
    char buf[1024];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf, sizeof(buf), fmt ? fmt : "", ap);
    va_end(ap);
    shim_log(buf);
}

extern "C" void oapiWriteLine(FILEHANDLE scn, const char *line)
{
    if (scn == &g_save_capture) { // A1 capture stream (save_state drive)
        g_save_capture += line ? line : "";
        g_save_capture += '\n';
        return;
    }
    warn_once("oapiWriteLine"); // scenario-stream writer: not host-backed yet
}

// T69: AnimState scenario-IO helpers. Classic C++ linkage — MUST match the
// Vessel.h declarations exactly (extern "C" here would leave the C++ symbol
// undefined for consumers; see T68 link-proof lesson).
void WriteScenario_state(FILEHANDLE scn, char *tag, const AnimState &s)
{
    (void)scn; (void)tag; (void)s;
    warn_once("WriteScenario_state"); // scenario-stream writer: not host-backed yet
}

void sscan_state(char *str, AnimState &s)
{
    (void)str;
    s.Set(AnimState::STOPPED, 0.0);
    warn_once("sscan_state"); // no host scenario stream in v0
}

// T78: grounded scenario reader — FILEHANDLE is a shim ScnQueue filled by
// orbitersdk_addon_load_state. Classic contract (2024 Vessel.cpp):
// line (char*&) is set to an internal buffer valid until the next call,
// NULL/false at EOF. A NULL handle (live-created vessel, no scenario) is
// the classic empty-stream case: immediate EOF, no warn.
extern "C" int oapiReadScenario_nextline(FILEHANDLE scn, char *&line)
{
    ScnQueue *q = (ScnQueue *)scn;
    if (!q || q->idx >= q->lines.size()) {
        line = NULL;
        return 0; /* end of stream */
    }
    q->cur = q->lines[q->idx++];
    line = &q->cur[0];
    return 1;
}

extern "C" void oapiWriteScenario_string(FILEHANDLE scn, const char *label,
                                         const char *val)
{
    if (scn == &g_save_capture) { // A1 capture stream
        g_save_capture += label ? label : "";
        g_save_capture += ' ';
        g_save_capture += val ? val : "";
        g_save_capture += '\n';
        return;
    }
    warn_once("oapiWriteScenario_string");
}

extern "C" void oapiWriteScenario_float(FILEHANDLE scn, const char *label,
                                        double val)
{
    if (scn == &g_save_capture) { // A1 capture stream
        char rec[576];
        snprintf(rec, sizeof(rec), "%s %.15g\n", label ? label : "", val);
        g_save_capture += rec;
        return;
    }
    warn_once("oapiWriteScenario_float");
}

extern "C" unsigned int oapiGetVesselCount(void)
{
    warn_once("oapiGetVesselCount"); // host vessel list not exposed in v0
    return 0;
}

extern "C" OBJHANDLE oapiGetVesselByIndex(unsigned int i)
{
    (void)i;
    warn_once("oapiGetVesselByIndex");
    return NULL;
}

extern "C" VESSEL4 *oapiGetVesselInterface(OBJHANDLE hV)
{
    return hV; // v0 collapse: OBJHANDLE *is* the vessel pointer (Vessel.h)
}

extern "C" double oapiGetSize(OBJHANDLE hObj)
{
    warn_once("oapiGetSize");
    (void)hObj;
    return 0.0;
}

extern "C" double oapiSurfaceElevation(OBJHANDLE hBody, double lng, double lat)
{
    warn_once("oapiSurfaceElevation"); // no terrain mesh in v0
    (void)hBody; (void)lng; (void)lat;
    return 0.0;
}

extern "C" void oapiGetRotationMatrix(OBJHANDLE hObj, MATRIX3 *m)
{
    warn_once("oapiGetRotationMatrix");
    (void)hObj;
    if (m)
        *m = identity();
}

extern "C" void oapiGetPlanetObliquityMatrix(OBJHANDLE hPlanet, MATRIX3 *m,
                                             int orbitref)
{
    warn_once("oapiGetPlanetObliquityMatrix");
    (void)hPlanet; (void)orbitref;
    if (m)
        *m = identity();
}

extern "C" double oapiGetPlanetPeriod(OBJHANDLE hPlanet)
{
    warn_once("oapiGetPlanetPeriod");
    (void)hPlanet;
    return 0.0;
}

extern "C" void oapiGlobalToLocal(OBJHANDLE hObj, const VECTOR3 *r,
                                  VECTOR3 *loc)
{
    warn_once("oapiGlobalToLocal"); // frame rotation needs host body state
    (void)hObj;
    if (r && loc)
        *loc = *r;
}

extern "C" void oapiLocalToGlobal(OBJHANDLE hObj, const VECTOR3 *loc,
                                  VECTOR3 *r)
{
    warn_once("oapiLocalToGlobal");
    (void)hObj;
    if (loc && r)
        *r = *loc;
}

extern "C" void oapiEquToLocal(OBJHANDLE hPlanet, double lng, double lat,
                               double rad, VECTOR3 *V)
{
    warn_once("oapiEquToLocal");
    (void)hPlanet; (void)lng; (void)lat; (void)rad;
    if (V)
        *V = _V(0.0, 0.0, 0.0);
}

extern "C" void oapiVCTriggerRedrawArea(oapiVCRef vcr, int i)
{
    warn_once("oapiVCTriggerRedrawArea"); // no VC canvas in v0
    (void)vcr; (void)i;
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
void VESSEL4::clbkSetStateExt(VESSELSTATUS2 *) {}
int VESSEL4::clbkGetStateExt(VESSELSTATUS2 *) { return 0; }
// T68: 2010 extended-state + focus callbacks (declared in Vessel.h;
// no-op defaults — addons overriding them drive their own state).
void VESSEL4::clbkSetStateEx(const void *) {}
void VESSEL4::clbkFocusChanged(bool, OBJHANDLE, OBJHANDLE) {}

// ---- T63 vessel-query surface (declarations + per-line coverage in
// include/Vessel.h; warn-stubs use the same warn_once channel) ----
OBJHANDLE VESSEL4::GetHandle() { return this; }
double VESSEL4::GetMass() const { return empty_mass; }

void VESSEL4::GetRelativePos(OBJHANDLE hObj, VECTOR3 &rpos) const
{
    warn_once("VESSEL4::GetRelativePos");
    (void)hObj;
    rpos = _V(0.0, 0.0, 0.0);
}

void VESSEL4::GetGlobalPos(VECTOR3 &pos) const
{
    warn_once("VESSEL4::GetGlobalPos");
    pos = _V(0.0, 0.0, 0.0);
}

void VESSEL4::GetRelativeVel(OBJHANDLE hObj, VECTOR3 &rvel) const
{
    warn_once("VESSEL4::GetRelativeVel");
    (void)hObj;
    rvel = _V(0.0, 0.0, 0.0);
}

void VESSEL4::GetRotationMatrix(MATRIX3 &m) const
{
    warn_once("VESSEL4::GetRotationMatrix");
    m = identity();
}

OBJHANDLE VESSEL4::GetSurfaceRef()
{
    warn_once("VESSEL4::GetSurfaceRef");
    return this; // v0: "surface body" resolves to self -> elevation stub 0
}

void VESSEL4::GetStatusEx(VESSELSTATUS2 *status) const
{
    warn_once("VESSEL4::GetStatusEx");
    if (status) {
        memset(status, 0, sizeof(*status));
        status->version = 2;
    }
}

void VESSEL4::DefSetStateEx(const VESSELSTATUS2 *)
{
    warn_once("VESSEL4::DefSetStateEx");
}

unsigned int VESSEL4::AttachmentCount(bool excludeExternal) const
{
    (void)excludeExternal;
    warn_once("VESSEL4::AttachmentCount"); // docking tree not host-backed v0
    return 0;
}

ATTACHMENTHANDLE VESSEL4::GetAttachmentHandle(bool excludeExternal,
                                              unsigned int idx) const
{
    (void)excludeExternal; (void)idx;
    warn_once("VESSEL4::GetAttachmentHandle");
    return NULL;
}

OBJHANDLE VESSEL4::GetAttachmentStatus(ATTACHMENTHANDLE ah) const
{
    (void)ah;
    warn_once("VESSEL4::GetAttachmentStatus");
    return NULL;
}

unsigned int VESSEL4::GetThrusterCount() const
{
    return (unsigned int)thrusters.size();
}

THRUSTER_HANDLE VESSEL4::GetThrusterHandleByIndex(unsigned int idx) const
{
    // v0 handle = index+1 (NULL reserved for out-of-range, classic style).
    if (idx >= thrusters.size())
        return NULL;
    return (THRUSTER_HANDLE)(uintptr_t)(idx + 1);
}

static int th_idx(THRUSTER_HANDLE h, unsigned int n)
{
    uintptr_t raw = (uintptr_t)h;
    return (raw >= 1 && raw <= n) ? (int)(raw - 1) : -1;
}

bool VESSEL4::GetThrusterDir(THRUSTER_HANDLE h, VECTOR3 &dir) const
{
    int i = th_idx(h, (unsigned int)thrusters.size());
    if (i < 0)
        return false;
    dir = thrusters[i].dir;
    return true;
}

bool VESSEL4::GetThrusterRef(THRUSTER_HANDLE h, VECTOR3 &ref) const
{
    int i = th_idx(h, (unsigned int)thrusters.size());
    if (i < 0)
        return false;
    ref = thrusters[i].pos;
    return true;
}

bool VESSEL4::GetThrusterLevel(THRUSTER_HANDLE h, double &level) const
{
    if (th_idx(h, (unsigned int)thrusters.size()) < 0)
        return false;
    level = GetThrusterLevel(); // v0: single host throttle drives all groups
    return true;
}

double VESSEL4::GetThrusterLevel(THRUSTER_HANDLE h) const
{
    double level = 0.0;
    GetThrusterLevel(h, level); // 2010 scalar form over the bool record form
    return level;
}

double VESSEL4::GetThrusterMax(THRUSTER_HANDLE h) const
{
    int i = th_idx(h, (unsigned int)thrusters.size());
    return i < 0 ? 0.0 : thrusters[i].maxthrust;
}

double VESSEL4::GetThrusterIsp(THRUSTER_HANDLE h) const
{
    (void)h;
    warn_once("VESSEL4::GetThrusterIsp"); // no ISP model in v0
    return 0.0;
}

void VESSEL4::Local2Global(const VECTOR3 &l, VECTOR3 &g) const
{
    warn_once("VESSEL4::Local2Global"); // attitude not host-backed v0
    g = l;
}

void VESSEL4::Global2Local(const VECTOR3 &g, VECTOR3 &l) const
{
    warn_once("VESSEL4::Global2Local");
    l = g;
}

void VESSEL4::LocalRot(const VECTOR3 &l, VECTOR3 &g) const
{
    warn_once("VESSEL4::LocalRot");
    g = l;
}

void VESSEL4::GlobalRot(const VECTOR3 &g, VECTOR3 &l) const
{
    warn_once("VESSEL4::GlobalRot");
    l = g;
}

int VESSEL4::CreateAnimation(double t0)
{
    (void)t0;
    warn_once("VESSEL4::CreateAnimation"); // animation rig not modelled v0
    return -1;
}

ANIMATIONCOMPONENT_HANDLE VESSEL4::AddAnimationComponent(
    int anim, double t0, double t1, MGROUP_TRANSFORM *transf,
    ANIMATIONCOMPONENT_HANDLE parent)
{
    (void)anim; (void)t0; (void)t1; (void)transf; (void)parent;
    warn_once("VESSEL4::AddAnimationComponent");
    return NULL;
}

void VESSEL4::SetAnimation(int anim, double t)
{
    (void)anim; (void)t;
    warn_once("VESSEL4::SetAnimation");
}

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
    record_mesh(fname);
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

// ---------------------------------------------------------------------------
// T65 third-party addon surface (declared in Vessel.h/Orbitersdk.h).
// Coverage: warn-once stubs except CreateThruster (records like AddThruster)
// and the classic ctor (stores ctx). Mesh/anim/exhaust rigs land later.
// ---------------------------------------------------------------------------
VESSEL4::VESSEL4(OBJHANDLE hVessel, int flightmodel)
    : vesselctx((void *)hVessel), empty_mass(0.0), size(0.0)
{
    (void)flightmodel;
}

int VESSEL4::AddMesh(const char *fname, const MATRIX3 *, const VECTOR3 *, int)
{
    return record_mesh(fname);
}
int VESSEL4::AddMesh(const char *fname, const VECTOR3 *, int)
{
    return record_mesh(fname);
}
// T66: record the normalised mesh key this vessel asked for, returning the
// upstream-style mesh index; a key with no vendored host mesh warns once
// and returns -1 (upstream's "mesh not loaded" return value).
int VESSEL4::record_mesh(const char *fname)
{
    const DeclMESH *m = shim_mesh_lookup(fname);
    if (!m) {
        warn_once("mesh name not in vendored addon mesh table");
        return -1;
    }
    meshnames.push_back(m->name);
    char buf[128];
    snprintf(buf, sizeof(buf), "caps: mesh[%d] \"%s\"", (int)meshnames.size() - 1, m->name);
    shim_log(buf);
    return (int)meshnames.size() - 1;
}
PROPELLANT_HANDLE VESSEL4::CreatePropellantResource(double)
{
    warn_once("CreatePropellantResource");
    return (PROPELLANT_HANDLE)(uintptr_t)1; // one opaque "available" resource
}
THRUSTER_HANDLE VESSEL4::CreateThruster(const VECTOR3 &pos, const VECTOR3 &dir,
                                        double maxthrust, PROPELLANT_HANDLE,
                                        double)
{
    warn_once("CreateThruster");
    Thruster t;
    t.pos = pos;
    t.dir = dir;
    t.maxthrust = maxthrust;
    thrusters.push_back(t);
    return GetThrusterHandleByIndex((unsigned int)thrusters.size() - 1);
}
THGROUP_HANDLE VESSEL4::CreateThrusterGroup(const THRUSTER_HANDLE *, int, int)
{
    warn_once("CreateThrusterGroup");
    return (THGROUP_HANDLE)(uintptr_t)1;
}
void VESSEL4::AddExhaust(THRUSTER_HANDLE, double, double, const VECTOR3 &,
                         const VECTOR3 &, const void *)
{
    warn_once("AddExhaust");
}
double VESSEL4::GetEmptyMass() const { return empty_mass; }
double VESSEL4::GetPropellantMass(PROPELLANT_HANDLE) const
{
    warn_once("GetPropellantMass");
    return 0.0;
}
double VESSEL4::GetPropellantMaxMass(PROPELLANT_HANDLE) const
{
    warn_once("GetPropellantMaxMass");
    return 0.0;
}
unsigned int VESSEL4::GetPropellantCount() const
{
    warn_once("GetPropellantCount");
    return 0;
}
PROPELLANT_HANDLE VESSEL4::GetPropellantHandleByIndex(unsigned int) const
{
    warn_once("GetPropellantHandleByIndex");
    return 0;
}
double VESSEL4::GetThrusterGroupLevel(int) const
{
    warn_once("GetThrusterGroupLevel");
    return GetThrusterLevel(); // v0: single host throttle = all groups
}
bool VESSEL4::SetThrusterLevel(THRUSTER_HANDLE, double level)
{
    warn_once("SetThrusterLevel(handle)");
    SetThrusterLevel(level);
    return true;
}
bool VESSEL4::SendBufferedKey(int, bool, char *)
{
    warn_once("SendBufferedKey");
    return false;
}
void VESSEL4::GetAttachmentParams(ATTACHMENTHANDLE, VECTOR3 &pos, VECTOR3 &dir,
                                  VECTOR3 &rot) const
{
    warn_once("GetAttachmentParams");
    pos = dir = rot = _V(0, 0, 0);
}
void VESSEL4::AddParticleStream(PARTICLESTREAMSPEC *, const VECTOR3 &,
                                const VECTOR3 &, const double *, int)
{
    warn_once("AddParticleStream");
}
AIRFOILHANDLE VESSEL4::CreateAirfoil3(int, const VECTOR3 &, AirfoilDataFn,
                                      double, double, double, double)
{
    warn_once("CreateAirfoil3");
    return NULL;
}
void VESSEL4::SetMeshVisibilityMode(int meshgrp, int vismode)
{
    (void)meshgrp; (void)vismode; /* v0: no mesh registry to hide */
}
CTRLSURFHANDLE VESSEL4::CreateControlSurface3(int, double, double,
                                              const VECTOR3 &, int, double)
{
    warn_once("CreateControlSurface3");
    return NULL;
}
double VESSEL4::GetAirspeed() const { warn_once("GetAirspeed"); return 0.0; }
double VESSEL4::GetMachNumber() const { warn_once("GetMachNumber"); return 0.0; }
void VESSEL4::SetCameraOffset(const VECTOR3 &) { warn_once("SetCameraOffset"); }
void VESSEL4::SetCameraDefaultDirection(const VECTOR3 &, double)
{
    warn_once("SetCameraDefaultDirection");
}
void VESSEL4::SetCameraRotationRange(double, double, double, double)
{
    warn_once("SetCameraRotationRange");
}
int VESSEL4::AddMesh(MESHHANDLE mh, const VECTOR3 *, int)
{
    const DeclMESH *m = (const DeclMESH *)mh; // oapiLoadMeshGlobal result (or NULL)
    return record_mesh(m ? m->name : NULL);
}
extern "C" SURFHANDLE oapiRegisterExhaustTexture(const char *)
{
    warn_once("oapiRegisterExhaustTexture");
    return NULL;
}
bool VESSEL4::SetThrusterGroupLevel(int, double level)
{
    warn_once("SetThrusterGroupLevel");
    SetThrusterLevel(level);
    return true;
}
void VESSEL4::SetPropellantMass(PROPELLANT_HANDLE, double)
{
    warn_once("SetPropellantMass");
}
void VESSEL4::SetThrusterRef(THRUSTER_HANDLE, const VECTOR3 &)
{
    warn_once("SetThrusterRef");
}
void VESSEL4::ClearMeshes(int) { meshnames.clear(); }
int VESSEL4::GetAttitudeMode() const { warn_once("GetAttitudeMode"); return 0; }
void VESSEL4::SetAttitudeMode(int) { warn_once("SetAttitudeMode"); }
bool VESSEL4::ActivateNavmode(int m)
{
    warn_once("ActivateNavmode");
    SetNavMode(m);
    return true;
}
bool VESSEL4::DeactivateNavmode(int)
{
    warn_once("DeactivateNavmode");
    SetNavMode(0);
    return true;
}
char *VESSEL4::GetClassName()
{
    warn_once("GetClassName");
    static char cls[] = "ShimVessel";
    return cls;
}
bool VESSEL4::AttachChild(OBJHANDLE, ATTACHMENTHANDLE &, ATTACHMENTHANDLE &)
{
    warn_once("AttachChild");
    return false;
}
bool VESSEL4::DetachChild(ATTACHMENTHANDLE &, double)
{
    warn_once("DetachChild");
    return false;
}
void VESSEL4::AddForce(const VECTOR3 &, const VECTOR3 &)
{
    warn_once("AddForce");
}
int VESSEL4::InsertMesh(const char *fname, int, const VECTOR3 *)
{
    return record_mesh(fname);
}
void VESSEL4::SetEnableFocus(bool) { warn_once("SetEnableFocus"); }

// T67: this whole T65 free-function block is declared extern "C" in
// Orbitersdk.h — definitions must match linkage or TUs that call them get
// undefined-symbol link errors against the C++-mangled definitions here.
extern "C" {
double oapiGetSimStep(void) { warn_once("oapiGetSimStep"); return 0.0; }
double oapiTime2MJD(double) { warn_once("oapiTime2MJD"); return 0.0; }
OBJHANDLE oapiGetObjectByName(const char *)
{
    warn_once("oapiGetObjectByName");
    return NULL;
}
OBJHANDLE oapiGetVesselByName(const char *)
{
    warn_once("oapiGetVesselByName");
    return NULL;
}
OBJHANDLE oapiGetGbodyByName(const char *)
{
    warn_once("oapiGetGbodyByName");
    return NULL;
}
OBJHANDLE oapiGetGbodyByIndex(unsigned int)
{
    warn_once("oapiGetGbodyByIndex");
    return NULL;
}
void oapiSetFocusObject(OBJHANDLE) { warn_once("oapiSetFocusObject"); }
extern "C" void oapiDeleteVessel(OBJHANDLE) { warn_once("oapiDeleteVessel"); }
void oapiCameraSetCockpitDir(double, double)
{
    warn_once("oapiCameraSetCockpitDir");
}
double oapiCameraAperture(void) { warn_once("oapiCameraAperture"); return 1.0; }
void oapiCameraSetAperture(double) { warn_once("oapiCameraSetAperture"); }
void SetAttachmentParams(ATTACHMENTHANDLE, VECTOR3 &, VECTOR3 &, VECTOR3 &)
{
    warn_once("SetAttachmentParams");
}
} // extern "C" (T65 free-function block, T67 linkage fix)
void VESSEL4::SetTouchdownPoints(const TOUCHDOWNVTX *, int, int)
{
    warn_once("SetTouchdownPoints");
}
void VESSEL4::SetDockParams(const VECTOR3 &, const VECTOR3 &, const VECTOR3 &)
{
    warn_once("SetDockParams");
}
void VESSEL4::ParseScenarioLineEx(const char *, void *)
{
    warn_once("ParseScenarioLineEx");
}
void VESSEL4::SaveDefaultState(FILEHANDLE)
{
    warn_once("SaveDefaultState");
}
void VESSEL4::clbkLoadStateEx(FILEHANDLE, void *) {}
void VESSEL4::clbkSaveState(FILEHANDLE) {}
int VESSEL4::clbkConsumeBufferedKey(int, bool, char *) { return 0; }
bool VESSEL4::clbkLoadVC(int) { return true; }

// ---- T67 classic surface (SSV SRB/OTS/IUS_SRM1 walls) ----
void VESSEL4::clbkPreStep(double, double, double) {}
void VESSEL4::clbkPostCreation() {}
void VESSEL4::clbkVisualCreated(VISHANDLE, int) {}
void VESSEL4::clbkVisualDestroyed(VISHANDLE, int) {}
int VESSEL4::clbkConsumeBufferedKey(DWORD, bool, char *) { return 0; }
// Null-object emitter: SRB derefs the AddPointLight result unconditionally
// (SRBLight->Activate(false)); returning NULL would crash at clbkSetClassCaps.
static LightEmitter g_null_light;
void LightEmitter::Activate(bool) { warn_once("LightEmitter::Activate"); }
DEVMESHHANDLE VESSEL4::GetDevMesh(VISHANDLE, unsigned int)
{
    warn_once("GetDevMesh");
    return NULL; // SRB: NULL => SetTexture/SetMeshGroup early-return
}
LightEmitter *VESSEL4::AddPointLight(const VECTOR3 &, double, double, double,
                                     double, const COLOUR4 &, const COLOUR4 &,
                                     const COLOUR4 &)
{
    warn_once("AddPointLight");
    return &g_null_light;
}
ATTACHMENTHANDLE VESSEL4::CreateAttachment(bool, const VECTOR3 &,
                                           const VECTOR3 &, const VECTOR3 &,
                                           const std::string &)
{
    warn_once("CreateAttachment");
    return NULL;
}
double VESSEL4::GetAltitude() const
{
    warn_once("GetAltitude");
    return 0.0;
}
void VESSEL4::SetCW(double, double, double, double) { warn_once("SetCW"); }
int VESSEL4::CreateThruster(const VECTOR3 &pos, const VECTOR3 &dir, double maxthrust,
                            PROPELLANT_HANDLE, double, double)
{
    // T77: registers like the 5-arg form; the (isp0,isp1) pair stays
    // v0-ignored (warn keeps that honest) — but the thruster is real,
    // matching the classic host's behaviour of always handing back a handle.
    warn_once("CreateThruster(isp0,isp1): isp values ignored (v0)");
    Thruster t;
    t.pos = pos;
    t.dir = dir;
    t.maxthrust = maxthrust;
    thrusters.push_back(t);
    return GetThrusterHandleByIndex((unsigned int)thrusters.size() - 1);
}
void VESSEL4::SetRotDrag(const VECTOR3 &) { warn_once("SetRotDrag"); }
void VESSEL4::SetPMI(const VECTOR3 &) { warn_once("SetPMI"); }
void VESSEL4::SetCrossSections(const VECTOR3 &) { warn_once("SetCrossSections"); }
void VESSEL4::SetLiftCoeffFunc(LIFTFUNCTION, void *)
{
    warn_once("SetLiftCoeffFunc");
}
/* T70: 2016 exhaust/particle + vessel surface (Atlantis wall). Warn-stub
 * definitions; return values documented in Vessel.h (NULL/0/false). */
UINT VESSEL4::AddExhaust(THRUSTER_HANDLE, double, double, double,
                         SURFHANDLE)
{
    warn_once("AddExhaust(2010)");
    return 0;  // T71: UINT index-like slot (SSV ex_main[]/vExRCS)
}
PARTICULATEHANDLE VESSEL4::AddExhaustStream(THRUSTER_HANDLE,
                                            const PARTICLESTREAMSPEC *)
{
    warn_once("AddExhaustStream");
    return NULL;  // T71: returns the stream handle (Atlantis stores it)
}
PARTICULATEHANDLE VESSEL4::AddExhaustStream(THRUSTER_HANDLE, const VECTOR3 &,
                                            const PARTICLESTREAMSPEC *)
{
    warn_once("AddExhaustStream(pos)");
    return NULL;
}
void VESSEL4::DelExhaustStream(PARTICULATEHANDLE) { warn_once("DelExhaustStream"); }
void VESSEL4::DelExhaust(PARTICULATEHANDLE) { warn_once("DelExhaust"); }
void VESSEL4::AddExhaust(THRUSTER_HANDLE, double, double, double)
{
    warn_once("AddExhaust(4-arg)");
}
UINT VESSEL4::AddExhaust(THRUSTER_HANDLE, double, double,
                         const VECTOR3 &, const VECTOR3 &,
                         SURFHANDLE)
{
    warn_once("AddExhaust(6-arg)");
    return 0;
}
void VESSEL4::SetThrusterResource(THRUSTER_HANDLE, PROPELLANT_HANDLE)
{
    warn_once("SetThrusterResource");
}
void VESSEL4::SetThrusterMax0(THRUSTER_HANDLE, double) { warn_once("SetThrusterMax0"); }
void VESSEL4::SetThrusterMax(THRUSTER_HANDLE, double) { warn_once("SetThrusterMax"); }
void VESSEL4::SetThrusterIsp(THRUSTER_HANDLE, double, double) { warn_once("SetThrusterIsp"); }
void VESSEL4::ShiftCG(const VECTOR3 &) { warn_once("ShiftCG"); }
void VESSEL4::SetGravityGradientDamping(double) { warn_once("SetGravityGradientDamping"); }
void VESSEL4::SetGravityGradientCoefficient(const VECTOR3 &)
{
    warn_once("SetGravityGradientCoefficient");
}
void VESSEL4::ClearVariableDragElements() { warn_once("ClearVariableDragElements"); }
double VESSEL4::GetManualControlLevel(int, int, int)
{
    warn_once("GetManualControlLevel");
    return 0.0;
}
bool VESSEL4::DetachChild(ATTACHMENTHANDLE)
{
    warn_once("DetachChild(ah)");
    return false;
}
bool VESSEL4::DetachChild(OBJHANDLE)
{
    warn_once("DetachChild(child)");
    return false;
}
bool VESSEL4::clbkPlaybackEvent(double, double, const char *, const char *) { return false; }
void VESSEL4::clbkAnimate(double) {}
int VESSEL4::clbkConsumeDirectKey(char *) { return 0; }
bool VESSEL4::clbkLoadGenericCockpit() { return true; }
bool VESSEL2::clbkVCMouseEvent(int, int, VECTOR3 &) { return false; }
bool VESSEL4::clbkVCMouseEvent(int, int, VECTOR3 &) { return false; }
bool VESSEL4::clbkVCRedrawEvent(int, int, SURFHANDLE) { return false; }
bool VESSEL4::clbkDrawHUD(int, const HUDPAINTSPEC *, oapi::Sketchpad *) { return false; }
int VESSEL4::clbkGeneric(int, int, void *) { return 0; }
void VESSEL4::SetPropellantMaxMass(PROPELLANT_HANDLE, double) { warn_once("SetPropellantMaxMass"); }
void VESSEL4::SetClipRadius(double) { warn_once("SetClipRadius"); }
void VESSEL4::ClearAirfoilDefinitions() { warn_once("ClearAirfoilDefinitions"); }

/* T71 (Atlantis surface; warn-stubs, signatures in Vessel.h) */
double VESSEL4::GetAltitude(int) const { warn_once("GetAltitude(mode)"); return 0; }
double VESSEL4::GetGroundspeed() const { warn_once("GetGroundspeed"); return 0; }
double VESSEL4::GetAtmPressure(double) { return 0; }
double VESSEL4::GetAtmDensity(double) { return 0; }
double VESSEL4::GetAtmTemperature(double) { return 0; }
bool VESSEL4::GroundContact() const { warn_once("GroundContact"); return false; }
bool VESSEL4::GetTouchdownPoints(VECTOR3 &, VECTOR3 &, VECTOR3 &) const
{
    warn_once("GetTouchdownPoints(3vec)");
    return false;
}
void VESSEL4::SetTouchdownPoints(const VECTOR3 &, const VECTOR3 &,
                                 const VECTOR3 &)
{
    warn_once("SetTouchdownPoints(3vec)");
}
void VESSEL4::ClearThrusterDefinitions() { warn_once("ClearThrusterDefinitions"); }
void VESSEL4::DelThruster(THRUSTER_HANDLE) { warn_once("DelThruster"); }
bool VESSEL4::GetThrusterMoment(THRUSTER_HANDLE, VECTOR3 &, VECTOR3 &) const
{
    warn_once("GetThrusterMoment");
    return false;
}
bool VESSEL4::GetThrusterDirection(THRUSTER_HANDLE, VECTOR3 &) const
{
    warn_once("GetThrusterDirection");
    return false;
}
bool VESSEL4::GetThrusterParams(THRUSTER_HANDLE, VECTOR3 &, VECTOR3 &, double &,
                                PROPELLANT_HANDLE &, double &, double &) const
{
    warn_once("GetThrusterParams");
    return false;
}
bool VESSEL4::SetAttachmentParams(ATTACHMENTHANDLE, const VECTOR3 &,
                                  const VECTOR3 &, const VECTOR3 &)
{
    warn_once("SetAttachmentParams");
    return false;
}
bool VESSEL4::SetCameraMovement(const VECTOR3 &, double, double, const VECTOR3 &,
                                double, double, const VECTOR3 &, double, double)
{
    warn_once("SetCameraMovement");
    return false;
}
/* T71b: groundpad/CT/Xenon vocabulary warn-stubs */
LightEmitter *VESSEL4::AddSpotLight(const VECTOR3 &, const VECTOR3 &, double,
                                    double, double, double, double, double,
                                    const COLOUR4 &, const COLOUR4 &,
                                    const COLOUR4 &)
{
    warn_once("AddSpotLight");
    return NULL;
}
LightEmitter *VESSEL4::AddBeacon(const BEACONLIGHTSPEC *)
{
    warn_once("AddBeacon");
    return NULL;
}
const char *VESSEL4::GetAttachmentId(ATTACHMENTHANDLE) const
{
    warn_once("GetAttachmentId");
    return "";
}
int VESSEL4::GetFlightStatus() const
{
    warn_once("GetFlightStatus");
    return 0;
}
char *VESSEL4::GetClassNameA() const
{
    warn_once("GetClassNameA");
    return const_cast<char *>("");
}
double VESSEL4::GetYaw() const
{
    warn_once("GetYaw");
    return 0;
}
OBJHANDLE VESSEL4::GetGravityRef() const
{
    warn_once("GetGravityRef");
    return NULL;
}
void VESSEL4::SetCameraShiftRange(const VECTOR3 &, const VECTOR3 &,
                                  const VECTOR3 &)
{
    warn_once("SetCameraShiftRange");
}
void VESSEL4::SetYawMomentScale(double) { warn_once("SetYawMomentScale"); }
void VESSEL4::SetPitchMomentScale(double) { warn_once("SetPitchMomentScale"); }
MESHHANDLE VESSEL4::GetMeshTemplate(MESHHANDLE proto)
{
    warn_once("GetMeshTemplate");
    return proto;
}
PARTICULATEHANDLE VESSEL4::AddReentryStream(const PARTICLESTREAMSPEC *)
{
    warn_once("AddReentryStream");
    return NULL;
}
AIRFOILHANDLE VESSEL4::CreateAirfoil2(int, const VECTOR3 &, LIFTFUNCTION,
                                      double, double, double)
{
    warn_once("CreateAirfoil2");
    return NULL;
}
double VESSEL4::GetDynPressure() const { warn_once("GetDynPressure"); return 0; }
void VESSEL4::EditAirfoil(AIRFOILHANDLE, int, const VECTOR3 &, LIFTFUNCTION,
                          double, double, double)
{
    warn_once("EditAirfoil");
}
void oapiDisableMFDMode(int) { warn_once("oapiDisableMFDMode"); }
bool oapiMeshMaterial(DEVMESHHANDLE, unsigned int, MATERIAL *)
{
    warn_once("oapiMeshMaterial");
    return false;
}
bool oapiSetMaterial(DEVMESHHANDLE, unsigned int, MATERIAL *)
{
    warn_once("oapiSetMaterial");
    return false;
}
void VESSEL4::SetADCtrlMode(int) { warn_once("SetADCtrlMode"); }
int VESSEL4::RegisterMFDMode(const MFDMODESPECEX &)
{
    warn_once("RegisterMFDMode");
    return 0;
}
void VESSEL4::UnregisterMFDMode(int) { warn_once("UnregisterMFDMode"); }
extern "C" {
SURFHANDLE oapiLoadTexture(const char *)
{
    warn_once("oapiLoadTexture");
    return NULL;
}
SURFHANDLE oapiCreateTexture(void *, int, int, const char *)
{
    warn_once("oapiCreateTexture");
    return NULL;
}
void oapiReleaseTexture(SURFHANDLE) { warn_once("oapiReleaseTexture"); }
SURFHANDLE oapiRegisterParticleTexture(const char *)
{
    warn_once("oapiRegisterParticleTexture");
    return NULL;
}
SURFHANDLE oapiGetTextureHandle(void *, int)
{
    warn_once("oapiGetTextureHandle");
    return NULL;
}
bool oapiSetTexture(DEVMESHHANDLE, unsigned int, SURFHANDLE)
{
    warn_once("oapiSetTexture");
    return false;
}
void oapiEditMeshGroup(DEVMESHHANDLE, unsigned int, GROUPEDITSPEC *)
{
    warn_once("oapiEditMeshGroup");
}
// ---- T76: grounded vessel-cfg reader (FILEHANDLE = classic FILE*) ----
// Classic oapiReadItem_* semantics, file-backed and minimal: scan lines
// from the top, `Key <value>` match (case-sensitive key, '#' comment
// lines, '<Block>' lines skipped), value parsed per type; false when the
// key is absent or the handle is NULL (classic "no cfg" path). NOT the
// full classic state-machine (no per-block position tracking) — the SSV
// caps path (SSVOptions::Parse) reads flat top-level keys only; if a
// future addon needs block-scoped reads, upgrade then.
// shortcut: flat-key scan from top per read (O(lines) per call, tiny cfgs)
static bool cfg_copy_token(char *val, size_t n, const char *s, size_t len)
{
    if (!val || len == 0 || len >= n)
        return false;
    memcpy(val, s, len);
    val[len] = '\0';
    return true;
}
static bool cfg_find_value(FILE *f, const char *key, char *val, size_t n)
{
    if (!f || !key)
        return false;
    char line[512];
    size_t klen = strlen(key);
    rewind(f);
    while (fgets(line, sizeof(line), f)) {
        char *s = line;
        while (isspace((unsigned char)*s))
            s++;
        if (*s == '#' || *s == '<' || strncmp(s, key, klen) != 0)
            continue;
        char *c = s + klen;
        while (isspace((unsigned char)*c))
            c++;
        if (c == s + klen && (*c != '\0' && *c != '\n' && *c != '\r'))
            continue; /* "Keyfoo" must not match "Key" */
        char *e = c;
        while (*e && *e != '\n' && *e != '\r' && *e != '#')
            e++;
        while (e > c && isspace((unsigned char)e[-1]))
            e--;
        if (!cfg_copy_token(val, n, c, (size_t)(e - c)))
            return false;
        return true;
    }
    return false;
}
bool oapiReadItem_bool(FILEHANDLE fh, const char *key, bool &val)
{
    char tok[128];
    if (!cfg_find_value((FILE *)fh, key, tok, sizeof(tok)))
        return false;
    if (!strcmp(tok, "TRUE")) { val = true;  return true; }
    if (!strcmp(tok, "FALSE")) { val = false; return true; }
    return false;
}
bool oapiReadItem_int(FILEHANDLE fh, const char *key, int &val)
{
    char tok[128];
    if (!cfg_find_value((FILE *)fh, key, tok, sizeof(tok)))
        return false;
    char *end = NULL;
    long v = strtol(tok, &end, 10);
    if (!end || *end != '\0')
        return false;
    val = (int)v;
    return true;
}
bool oapiReadItem_uint(FILEHANDLE, const char *, unsigned int &)
{
    warn_once("oapiReadItem_uint");
    return false;
}
bool oapiReadItem_float(FILEHANDLE fh, const char *key, float &val)
{
    char tok[128];
    if (!cfg_find_value((FILE *)fh, key, tok, sizeof(tok)))
        return false;
    char *end = NULL;
    double v = strtod(tok, &end);
    if (!end || *end != '\0')
        return false;
    val = (float)v;
    return true;
}
bool oapiReadItem_double(FILEHANDLE, const char *, double &)
{
    warn_once("oapiReadItem_double");
    return false;
}
bool oapiReadItem_string(FILEHANDLE, const char *, char *val, const char *def)
{
    warn_once("oapiReadItem_string");
    if (val && def) {
        char *d = val;
        while (*d++ = *def++)
            ;
    }
    return false;
}
double oapiRand(void)
{
    warn_once("oapiRand");
    return 0.0;
}
} // extern "C"

extern "C" {
double oapiGetInducedDrag(double, double, double)
{
    warn_once("oapiGetInducedDrag");
    return 0.0;
}
double oapiGetWaveDrag(double, double, double, double, double)
{
    warn_once("oapiGetWaveDrag");
    return 0.0;
}

// OrbiterSoundSDK40.h compat stub entries (warn-once no-ops, see header).
int PlaySound(const char *, int, double, double, double, int)
{
    warn_once("OrbiterSound:PlaySound");
    return 0;
}
void EndOrbiterSound(void) { warn_once("OrbiterSound:EndOrbiterSound"); }
int ConnectToOrbiterSoundDLL(OBJHANDLE)
{
    warn_once("OrbiterSound:ConnectToOrbiterSoundDLL");
    return 0;
}
int RequestLoadVesselWave(int, int, const char *, int)
{
    warn_once("OrbiterSound:RequestLoadVesselWave");
    return 0;
}
int PlayVesselWave(int, int, int, int)
{
    warn_once("OrbiterSound:PlayVesselWave");
    return 0;
}
int IsPlaying(int, int)
{
    warn_once("OrbiterSound:IsPlaying");
    return 0;
}
void StopVesselWave(int, int) { warn_once("OrbiterSound:StopVesselWave"); }
void ReplaceStockSound(int, const char *, int)
{
    warn_once("OrbiterSound:ReplaceStockSound");
}
} // extern "C" (T65 free functions)

// ---------------------------------------------------------------------------
// T78: sscanf_s interpose. SSV's MSVC-era calls carry the secure-CRT
// per-%s/%[ buffer-size words (buf, 32, buf2, 32, ...). MSVC IGNORES those
// sizes for %s-family targets — the program's semantics are plain sscanf on
// the pointer-only list. The old compat macro (`sscanf_s -> sscanf`) kept
// the size integers in the vararg list, so glibc sscanf consumed the
// integer 32 as a write target and SIGSEGV'd through address 0x20
// (LandingSite.cpp:117 at Atlantis spawn). Correct emulation therefore
// DROPS exactly the size words glibc's own sscanf_s layout places after
// each %s / %[ / %[] / %c target, then dispatches to __isoc99_vsscanf.
// The .so exports this symbol, so addon TUs' calls bind here before libc.
//
// Pointer-only assumption: orbiter/SSV formats never use %n or float-
// in-variadic (varargs promote floats; nobody scans %f targets here). A
// stray non-pointer arg simply behaves as it would on the broken macro —
// no worse than the platform being emulated.
#ifdef __GLIBC__
extern "C" int __isoc99_sscanf(const char *s, const char *fmt, ...);
extern "C" int sscanf_s(const char *s, const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    void *args[64];
    size_t n = 0;
    for (const char *f = fmt; *f && n < 64; ++f) {
        if (*f != '%') continue;
        bool size_arg = false;
        for (++f; *f && strchr("-+ #0*", *f); ++f) {}
        while (*f >= '0' && *f <= '9') ++f;          // width
        if (*f == 'h' || *f == 'l' || *f == 'q' || *f == 'L' || *f == 'z' ||
            *f == 'j' || *f == 't')
            ++f;                                       // length modifier
        if (*f == '[') {                               // scanset
            ++f;
            if (*f == '^') ++f;
            if (*f == ']') ++f;
            while (*f && *f != ']') ++f;
            size_arg = true;
        } else if (*f == 's' || *f == 'c') {
            size_arg = true;
        }
        if (*f == '%') continue;                       // "%%": no argument
        if (n < 64) args[n++] = va_arg(ap, void *);    // the target pointer
        if (size_arg) (void)va_arg(ap, size_t);        // MSVC size word: drop
    }
    va_end(ap);
    // Dispatch with the pointer-only list. Arity <= 6 covers every observed
    // SSV format (max 5 targets seen; cap at 8 with stack spill for margin).
    switch (n) {
        case 0: return __isoc99_sscanf(s, fmt);
        case 1: return __isoc99_sscanf(s, fmt, args[0]);
        case 2: return __isoc99_sscanf(s, fmt, args[0], args[1]);
        case 3: return __isoc99_sscanf(s, fmt, args[0], args[1], args[2]);
        case 4:
            return __isoc99_sscanf(s, fmt, args[0], args[1], args[2], args[3]);
        case 5:
            return __isoc99_sscanf(s, fmt, args[0], args[1], args[2], args[3],
                                   args[4]);
        default:
            return __isoc99_sscanf(s, fmt, args[0], args[1], args[2], args[3],
                                   args[4], args[5], args[6], args[7]);
    }
}
#endif  // __GLIBC__ (sscanf_s interpose)
