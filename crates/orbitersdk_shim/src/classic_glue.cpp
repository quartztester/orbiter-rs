// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T65 classic-module glue (issue #24 milestone 3): the Linux vessel-addon
// export shape (`DLLCLBK VESSEL *ovcInit(OBJHANDLE, int)` / `ovcExit`) —
// used by HR1, Luna3 and Pylon — re-exposed as OUR shim ABI class table.
// Compiled INTO the addon .so next to shim.cpp + unmodified addon sources;
// the addon itself never sees this file. Class name arrives via
// -DOSDK_GLUE_CLASS='"HR1"' (one vessel class per .so, the Linux convention).
// ---------------------------------------------------------------------------
#include <Orbitersdk.h>

#include "orbitersdk_shim_abi.h"

extern "C" {
/* classic exports of the addon TU (defined by the addon, not us) */
VESSEL *ovcInit(OBJHANDLE hvessel, int flightmodel);
void ovcExit(VESSEL *vessel);

const OsdkClassDesc *orbitersdk_addon_classes(unsigned *count_out)
{
    static const OsdkClassDesc desc[] = {
        {OSDK_GLUE_CLASS, +[]() -> void * { return (void *)ovcInit(NULL, 1); }},
    };
    *count_out = 1;
    return desc;
}
} // extern "C"
