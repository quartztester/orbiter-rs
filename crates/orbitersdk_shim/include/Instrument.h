// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// Minimal Instrument.h — upstream (Orbitersdk/include/Instrument.h, MIT,
// "Copyright (c) Martin Schweiger") declares the MFD/instrument framework
// (MFDscreenDevice, ScreenArea, GenericInstrument, HUDModeBase...).
//
// Shim coverage: VESSEL-only addons (HR1, Luna3) include this header but
// reference NOTHING from it in the vessel TU — an empty TU-visible surface
// is therefore sufficient and honest: the moment an addon references an
// instrument symbol this file must grow (warn-stub discipline as usual).
// The one exception below keeps compile-fail informative for the commonest
// legacy request.
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_INSTRUMENT_H
#define ORBITERSDK_SHIM_INSTRUMENT_H

#include "Orbitersdk.h"

/* classic constant that legacy vessel TUs occasionally reference */
#ifndef MENUDEFS_H // harmless if the addon brings its own
#define INSTR_INVALID   -1
#endif

#endif // ORBITERSDK_SHIM_INSTRUMENT_H
