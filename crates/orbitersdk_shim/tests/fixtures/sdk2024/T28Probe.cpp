// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// Issue #28 proof fixture: a VESSEL4-deriving vessel written in 2024-SDK
// style (include2024 surface, CreateThruster-era API), linked through the
// shim2024 host and spawned via the existing orbitersdk_addon_* spawn path.
// NOT upstream code — our fixture (stated honestly in the issue report).
// ---------------------------------------------------------------------------
#define ORBITER_MODULE
#include <windows.h>
#include <stdio.h>
#include "orbitersdk.h"

#include "orbitersdk_shim_abi.h"

class T28Probe : public VESSEL4 {
public:
    T28Probe(OBJHANDLE h, int fm) : VESSEL4(h, fm) { SetClass(); }

    void clbkSetClassCaps(FILEHANDLE cfg) override;
    void clbkPreStep(double simt, double simdt, double mjd) override
    {
        (void)simt;
        (void)simdt;
        (void)mjd;
        m_steps++;
    }
    int steps() const { return m_steps; }

private:
    void SetClass();
    int m_steps = 0;
};

void T28Probe::SetClass() {}

void T28Probe::clbkSetClassCaps(FILEHANDLE)
{
    SetSize(10.0);
    SetEmptyMass(12345.0);
    CreateThruster(VECTOR3{-4.0, -1.5, 0.0}, VECTOR3{0.0, 0.0, 1.0}, 1.0e5);
    CreateThruster(VECTOR3{4.0, -1.5, 0.0}, VECTOR3{0.0, 0.0, 1.0}, 1.0e5);
}

extern "C" const OsdkClassDesc *orbitersdk_addon_classes(unsigned *count_out)
{
    static const OsdkClassDesc desc[] = {
        {"T28Probe", +[]() -> void * { return (void *)new T28Probe(NULL, 1); }},
    };
    *count_out = 1;
    return desc;
}

DLLCLBK void InitModule(HINSTANCE /*hDLL*/) {}
DLLCLBK void ExitModule(HINSTANCE /*hDLL*/) {}
