// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T63 Orbitersdk shim — minimal <windows.h> stand-in.
//
// Some 2010-era addon sources (e.g. SSV SSVlib Stopwatch.h) include the
// platform header directly. Only the handful of typedefs + the performance
// counter pair are provided; the query functions map onto CLOCK_MONOTONIC so
// Stopwatch measures real wall time. Deliberately NOT a general Win32
// emulation: anything beyond this is a compile error by design (coverage
// discipline — undeclared = implement here or in Orbitersdk.h, never lie).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_WINDOWS_H
#define ORBITERSDK_SHIM_WINDOWS_H

#include <time.h>

typedef unsigned int DWORD;
typedef int BOOL;
typedef unsigned char BYTE;
typedef unsigned short WORD;
typedef long LONG;
typedef long long LONGLONG;
typedef void *HANDLE;
typedef void *HWND;

typedef union LARGE_INTEGER {
    struct { DWORD LowPart; LONG HighPart; };
    LONGLONG QuadPart;
} LARGE_INTEGER;

static inline BOOL QueryPerformanceFrequency(LARGE_INTEGER *f)
{
    f->QuadPart = 1000000000LL; /* clock_gettime resolution we report */
    return 1;
}

static inline BOOL QueryPerformanceCounter(LARGE_INTEGER *c)
{
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    c->QuadPart = (LONGLONG)ts.tv_sec * 1000000000LL + ts.tv_nsec;
    return 1;
}

#endif // ORBITERSDK_SHIM_WINDOWS_H
