// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T72 Orbitersdk shim — MFDAPI.h compatibility alias.
// SSV classic modules (Centaur, IUS_SRM2, LCC) include <MFDAPI.h> directly;
// the MFD2/MFDBUTTONMENU/MFDMODESPECEX re-declaration lives in
// Orbitersdk.h (T70: minimal surface, framework NOT reimplemented). Upstream
// MFDAPI.h is NOT vendored (see LICENSE-PROVENANCE.md).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_MFDAPI_H
#define ORBITERSDK_SHIM_MFDAPI_H
#include "Orbitersdk.h"
#endif // ORBITERSDK_SHIM_MFDAPI_H
