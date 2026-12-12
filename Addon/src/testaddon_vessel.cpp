// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T62 test addon (issue #24): a hand-written C++ vessel addon that a real
// Orbiter module would look like — inherits VESSEL4, registers class caps,
// flies a box. Compiled by scripts/build_addon.sh against the vendored shim
// headers into Addon/testaddon_vessel.so.
// ---------------------------------------------------------------------------
#include <Orbitersdk.h>
#include <string.h>

class TestVessel : public VESSEL4 {
public:
    TestVessel(void *ctx, const std::string &name) : VESSEL4(ctx, name)
    {
        // 2010-era free-function call, exactly as SSV sources use it.
        oapiDebugString("testaddon: TestVessel constructed");
    }

    void clbkSetClassCaps(FILEHANDLE cfg)
    {
        (void)cfg;
        SetEmptyMass(12000.0);
        SetSize(8.0, 4.0, 16.0); // 3-arg upstream form
        // ONE thrust group: main engine at the aft, exhaust -Z, 30 kN.
        int idx = AddThruster(NA_MAIN, 0, _V(0.0, 0.0, -6.0), 30000.0);
        SetThrusterDir(idx, _V(0.0, 0.0, -1.0));
        oapiDebugString("testaddon: class caps set");
    }

    void clbkPreStep(double simt, double simdt)
    {
        (void)simt;
        (void)simdt;
        // Throttle from navmode: prograde -> full, everything else -> off.
        double lvl = (GetNavMode() == PROGRADE) ? 1.0 : 0.0;
        SetThrusterLevel(lvl);
    }

    int clbkMsg(int msg, const char *charparam)
    {
        (void)charparam;
        if (msg == MESG_DOCKSTATECHANGE)
            return 1; // no-op ack (upstream: 1 = message consumed)
        return 0;
    }
};

// ---------------------------------------------------------------------------
// Module entry points (OUR handshake — documented in orbitersdk_shim_abi.h):
// the host inits the shim with its function table, then reads the class
// table. clbkLoadModule/GetSchemaVersion keep the upstream module entry
// names; they are thin here because the shim object carries the machinery.
// ---------------------------------------------------------------------------
static const OsdkClassDesc g_classes[] = {
    {"TestVessel", +[]() -> void * { return new TestVessel(NULL, "TestVessel"); }},
};

extern "C" {

/* `orbitersdk_shim_init` and `orbitersdk_get_schema_version` come from the
 * shim translation unit linked into this .so; the host resolves them there. */
const OsdkClassDesc *orbitersdk_addon_classes(unsigned *count_out)
{
    *count_out = sizeof(g_classes) / sizeof(g_classes[0]);
    return g_classes;
}

/* upstream-flavoured entry names (informational in v0) */
int clbkLoadModule(const char *arguments)
{
    (void)arguments;
    return 1;
}
unsigned GetSchemaVersion(void) { return orbitersdk_get_schema_version(); }

} // extern "C"
