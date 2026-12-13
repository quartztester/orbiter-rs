// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T75 SSV-addon link stubs (scripts/build_ssv_addon.sh only — never part of
// the shim or the HR1/Luna3 builds). Orbitersdk.h DECLARES the full classic
// surface with /* warn-stub */ notes, but shim.cpp v0 defines only what the
// v0 addons called; the staged SSV OV module calls 24 more (sketchpad/pool
// factories, MFD plumbing, mesh load, scenario write, XRSound). A dlopen
// under RTLD_NOW needs every symbol real, so the SSV build links these:
// each one warns ONCE through oapiWriteLogV (lands on the host log — same
// "no silent lies" doctrine as shim.cpp) and returns the documented header
// default (NULL / 0 / false). Behaviour wall, reported honestly: see the
// warn lines the SSV spawn test asserts on.
// ---------------------------------------------------------------------------
#include <Orbitersdk.h>

#include <set>
#include <string>

static void ssv_stub_warn(const char *sym)
{
    static std::set<std::string> warned;
    if (warned.insert(sym).second)
        oapiWriteLogV("(ssv-addon-stub) %s not implemented — returning default", sym);
}

// ---- extern "C" block (Orbitersdk.h T68/T72/T73 classic section) ----
extern "C" {
// T78: draw factories return REAL shim objects (identity, no raster —
// DrawAPI classes are virtual no-ops). SSV abort()s on a NULL tool
// (MDU.cpp "CreateSolidBrush() failed" pattern), exactly as the classic
// host always handed out valid handles.
void *oapiCreatePen(int style, int width, DWORD col, int nstipple, const DWORD *stipple)
{ (void)style; (void)width; (void)col; (void)nstipple; (void)stipple;
  return new oapi::Pen(); }
void *oapiCreateBrush(DWORD col, int nstipple, const DWORD *stipple)
{ (void)col; (void)nstipple; (void)stipple;
  return new oapi::Brush(); }
oapi::Font *oapiCreateFont(int height, bool prop, const char *face, int style, int orientation)
{ (void)height; (void)prop; (void)face; (void)style; (void)orientation;
  return new oapi::Font(); }
void oapiReleaseFont(oapi::Font *font) { (void)font; ssv_stub_warn("oapiReleaseFont"); }
void oapiSetHUDMode(int mode) { (void)mode; ssv_stub_warn("oapiSetHUDMode"); }
void oapiSetHUDIntensity(double intensity) { (void)intensity; ssv_stub_warn("oapiSetHUDIntensity"); }
void oapiGetMeshGroup(DEVMESHHANDLE hMesh, unsigned int group, void *spec)
{ (void)hMesh; (void)group; (void)spec; ssv_stub_warn("oapiGetMeshGroup"); }
void *oapiGetSketchpad(SURFHANDLE hSurface)
{ (void)hSurface;
  // one virtual-noop sketchpad for every surface: identity is all SSV
  // needs to keep its VC panel paths alive; nothing rasterises.
  static oapi::Sketchpad *skp = new oapi::Sketchpad();
  return skp; }
void oapiWriteScenario_int(FILEHANDLE scn, const char *label, int val)
{ (void)scn; (void)label; (void)val; ssv_stub_warn("oapiWriteScenario_int"); }
}

// ---- C++-linkage section (Orbitersdk.h T73 batch) ----
void oapiReleaseSketchpad(oapi::Sketchpad *skp) { (void)skp; ssv_stub_warn("oapiReleaseSketchpad"); }
void oapiReleasePen(oapi::Pen *pen) { (void)pen; ssv_stub_warn("oapiReleasePen"); }
void oapiReleaseBrush(oapi::Brush *brush) { (void)brush; ssv_stub_warn("oapiReleaseBrush"); }
void oapiClearSurface(SURFHANDLE surf, DWORD col) { (void)surf; (void)col; ssv_stub_warn("oapiClearSurface"); }
oapi::Font *oapiCreateFontEx(int height, const char *face, int width, int weight,
                             FontStyle style, float spacing)
{ (void)height; (void)face; (void)width; (void)weight; (void)style; (void)spacing;
  return new oapi::Font(); }
MESHHANDLE oapiLoadMesh(const char *fname)
{ (void)fname; ssv_stub_warn("oapiLoadMesh"); return nullptr; }
void oapiDeleteMesh(MESHHANDLE hMesh) { (void)hMesh; ssv_stub_warn("oapiDeleteMesh"); }
double oapiGetSysTime(void) { ssv_stub_warn("oapiGetSysTime"); return 0.0; }
void oapiWriteScenario_vec(FILEHANDLE scn, const char *key, const VECTOR3 &vec)
{ (void)scn; (void)key; (void)vec; ssv_stub_warn("oapiWriteScenario_vec"); }
void oapiOpenMFD(int mode, int mfd) { (void)mode; (void)mfd; ssv_stub_warn("oapiOpenMFD"); }
int oapiGetMFDMode(int mfd) { (void)mfd; ssv_stub_warn("oapiGetMFDMode"); return 0; }
void oapiSendMFDKey(int mfd, DWORD key) { (void)mfd; (void)key; ssv_stub_warn("oapiSendMFDKey"); }
bool oapiProcessMFDButton(int mfd, int button, int event)
{ (void)mfd; (void)button; (void)event; ssv_stub_warn("oapiProcessMFDButton"); return false; }
void oapiSetAutoCapture(DOCKHANDLE dock, bool enable)
{ (void)dock; (void)enable; ssv_stub_warn("oapiSetAutoCapture"); }

// ---- XRSound: forward-declared by SSV headers only; no sound backend ----
// SSV dereferences the CreateInstance() result unconditionally
// (Atlantis.cpp SetupSound), so a NULL return is a crash, not an absent
// feature. The vendored XRSound.h interface gets a real no-op backend:
// every call answers "no sound" (IsPresent=false, PlayWav=false) — the
// same answers a headless classic host's XRSound gives when no device
// exists. Honest identity, silent output.
#include <XRSound.h>
namespace {
class NoopXRSound : public XRSound {
public:
    bool IsPresent() const override { return false; }
    float GetVersion() const override { return 0.0f; }
    bool LoadWav(const int, const char *, const PlaybackType) override { return false; }
    bool PlayWav(const int, const bool, const float) override { return false; }
    bool StopWav(const int) override { return false; }
    bool IsWavPlaying(const int) const override { return false; }
    bool SetPaused(const int, const bool) override { return false; }
    bool IsPaused(const int) const override { return false; }
    bool SetDefaultSoundEnabled(const DefaultSoundID, const bool) override { return false; }
    bool GetDefaultSoundEnabled(const DefaultSoundID) const override { return false; }
    bool SetDefaultSoundGroupFolder(const DefaultSoundID, const char *) override { return false; }
    const char *GetDefaultSoundGroupFolder(const DefaultSoundID) const override { return ""; }
    bool SetPan(const int, const float) override { return false; }
    float GetPan(const int) override { return 0.0f; }
    bool SetPlaybackSpeed(const int, const float) override { return false; }
    float GetPlaybackSpeed(const int) override { return 1.0f; }
    bool SetPlayPosition(const int, const unsigned int) override { return false; }
    int GetPlayPosition(const int) override { return 0; }
};
} // namespace
XRSound *XRSound::CreateInstance(VESSEL *pVessel)
{ (void)pVessel; static NoopXRSound snd; return &snd; }
