// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// A1 (AUDIT_TODOS) regression fixture: a classic VESSEL4 addon with real
// per-vessel mutable state that round-trips ONLY through
// clbkSaveState/clbkLoadStateEx — the exact seam F9 save/reload must keep
// alive. clbkPreStep ticks a counter (live simulation mutates it);
// clbkSaveState writes it via oapiWriteLine (captured by the shim's
// orbitersdk_addon_save_state stream); clbkLoadStateEx parses it back and
// logs "saveprobe: restored counter=N" through the host log, which the
// Rust test reads with AddonRegistry::take_log().
//
// Compiled directly by crates/app/tests/save_reload_persistence.rs with
// the same recipe as scripts/build_addon.sh (capability-gated on a C++
// compiler). Class name: SaveProbe.
// ---------------------------------------------------------------------------
#include <Orbitersdk.h>
#include <stdio.h>
#include <string.h>

class SaveProbe : public VESSEL4 {
public:
    SaveProbe(void *ctx, const std::string &name) : VESSEL4(ctx, name) {}

    void clbkSetClassCaps(FILEHANDLE cfg)
    {
        (void)cfg;
        SetEmptyMass(12000.0);
        SetSize(8.0);
    }

    void clbkPreStep(double simt, double simdt)
    {
        (void)simt;
        (void)simdt;
        counter++; // the mutated per-vessel state under test
    }

    void clbkSaveState(FILEHANDLE scn)
    {
        char line[64];
        snprintf(line, sizeof(line), "PROBE_COUNTER %d", counter);
        oapiWriteLine(scn, line);
    }

    void clbkLoadStateEx(FILEHANDLE scn, void *status)
    {
        (void)status;
        char *line;
        while (oapiReadScenario_nextline(scn, line)) {
            int n = -1;
            if (sscanf(line, "PROBE_COUNTER %d", &n) == 1) {
                counter = n;
                char msg[96];
                snprintf(msg, sizeof(msg), "saveprobe: restored counter=%d", counter);
                oapiDebugString(msg);
            }
        }
    }

private:
    int counter = 0;
};

static const OsdkClassDesc g_classes[] = {
    {"SaveProbe", +[]() -> void * { return new SaveProbe(NULL, "SaveProbe"); }},
};

extern "C" {

const OsdkClassDesc *orbitersdk_addon_classes(unsigned *count_out)
{
    *count_out = sizeof(g_classes) / sizeof(g_classes[0]);
    return g_classes;
}

int clbkLoadModule(const char *arguments)
{
    (void)arguments;
    return 1;
}
unsigned GetSchemaVersion(void) { return orbitersdk_get_schema_version(); }

} // extern "C"
