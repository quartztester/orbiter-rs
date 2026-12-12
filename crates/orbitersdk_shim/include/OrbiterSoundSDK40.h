// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// OrbiterSoundSDK40.h compat stub (T65). Third-party vessels (Pylon) pull in
// the optional OrbiterSound 4.0 SDK for cockpit audio. We vendored nothing
// from it: this header exists so those TUs compile; every entry is a
// warn-once no-op (sound is not modelled by the shim host). If an addon
// actually depends on audible behaviour this must grow into a real host
// bridge — compile-wise the surface below is the observed need.
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_ORBITERSOUNDSDK40_H
#define ORBITERSDK_SHIM_ORBITERSOUNDSDK40_H

#include "Orbitersdk.h"

#ifdef __cplusplus
extern "C" {
#endif

/* OrbiterSound 4.x global entry points (shapes follow the public SDK).
 * v0 coverage: warn-once no-ops (shim.cpp, T65 block). */
int PlaySound(const char *fnsound, int state, double x, double y, double z,
              int mode);
void EndOrbiterSound(void);

/* OrbiterSound 4.0 per-vessel wave API (Pylon sequence engine). Modes per
 * the public SDK. v0 coverage: warn-once no-ops (shim.cpp). */
enum OSPlayMode { NOLOOP = 0, LOOP = 1, EXTENDDOWNLOAD = 2, ROLLING = 4,
                  SLIDING = 8 };
#define EXTENDEDPLAY(n) ((2) | ((n) << 8))
int RequestLoadVesselWave(int vesselSoundId, int waveIndex, const char *fname,
                          int mode);
int PlayVesselWave(int vesselSoundId, int waveIndex, int mode, int volume);
int IsPlaying(int vesselSoundId, int waveIndex);
void StopVesselWave(int vesselSoundId, int waveIndex);
void ReplaceStockSound(int vesselSoundId, const char *path, int mode);
/* module connect handshake (Pylon clbkPostCreation) */
int ConnectToOrbiterSoundDLL(OBJHANDLE hVessel);

#ifdef __cplusplus
}
#endif

#endif // ORBITERSDK_SHIM_ORBITERSOUNDSDK40_H
