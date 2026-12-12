// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T63 Orbitersdk shim — include-name alias.
//
// Upstream split (2010+: OrbiterAPI.h = API surface, Orbitersdk.h = math +
// umbrella). Addons mix both include names within one tree (SSVlib does).
// The shim's umbrella already carries the whole declared surface, so both
// names land on it; no function-pointer OrbiterAPI struct is provided
// (2016-era OrbiterAPI.Fxxx call style stays out of scope, see Orbitersdk.h
// header note).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_ORBITERAPI_H
#define ORBITERSDK_SHIM_ORBITERAPI_H

#include "Orbitersdk.h"

#endif // ORBITERSDK_SHIM_ORBITERAPI_H
