// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// T78 fixture: reproduces SSV OV/dps/Software/GNC/LandingSite.cpp:117's
// exact sscanf_s call shape (MSVC secure-CRT buffer-size words after each
// %[^ target). Compiled with -include orbitersdk_compat.h like every SSV
// TU, so the call must bind to the shim's interposing sscanf_s — the one
// that DROPS the size words. Under the old `#define sscanf_s sscanf`
// macro this call SIGSEGVs (write through address 0x20), which is the
// spawn crash this pin exists to prevent from regressing.
#include <string.h>

extern "C" int t78_landing_row(const char *row, char *id, char *site,
                               char *rw, double *lat, double *lon,
                               double *amsl, double *hdg, unsigned short *lgt)
{
    char str1[32], str2[32], str3[32];
    struct { double Lat, Lon, AMSL, Hdg; unsigned short Lgt; } d;
    int n = sscanf_s(row, "%[^,],%[^,],%[^,],%lf,%lf,%lf,%lf,%hu",
                     str1, 32, str2, 32, str3, 32,
                     &d.Lat, &d.Lon, &d.AMSL, &d.Hdg, &d.Lgt);
    strcpy(id, str1);
    strcpy(site, str2);
    strcpy(rw, str3);
    *lat = d.Lat; *lon = d.Lon; *amsl = d.AMSL; *hdg = d.Hdg; *lgt = d.Lgt;
    return n;
}
