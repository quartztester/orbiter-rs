// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T63 Orbitersdk shim — MSVC/CRT-ism compat, force-included (-include) in
// every shim-compiled addon translation unit (scripts/build_ssvlib.sh,
// tests/ssvlib_compat_sweep.rs).
//
// Why force-include instead of a normal #include: some 2010-era addon TUs
// (e.g. SSVlib FlipFlopD.cpp) never include ANY Orbiter header — on MSVC
// they get sscanf_s etc. from the CRT automatically. On glibc those names
// do not exist, so the compat layer must be injected the way the CRT
// provides them on the target platform.
//
// MSVC-isms mapped here (complete list needed by SSVlib):
//   sscanf_s(buf,fmt,...)  -> sscanf   (numeric-format usage only; identical
//                             semantics there. A %s target would need the
//                             _s buffer-size arg — that case stays a
//                             compile/runtime error by design.)
//   sprintf_s(buf,n,fmt,..)-> snprintf
//   _strnicmp              -> strncasecmp
//   uint / UINT / DWORD    -> typedefs MSVC's SDK leaks into global scope
//   max(a,b)/min(a,b)      -> MSVC <windows.h> function macros; provided
//                             via templates under real names (std::max is
//                             unaffected in SSVlib: zero std::max usage)
//   std::exception("msg")  -> ctor MSVC allows but the standard forbids;
//                             routed to std::runtime_error (what MSVC
//                             effectively builds). SSVlib never catches by
//                             exact type, so behaviour is preserved.
// To keep the `exception`/`max` macros from corrupting standard headers
// included *later* by addon code, every stdlib header SSVlib uses is
// included here FIRST (include guards then make the later includes no-ops).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_COMPAT_H
#define ORBITERSDK_SHIM_COMPAT_H

// --- stdlib pre-include (must precede the macros below) -------------------
#include <cassert>
#include <cmath>
#include <exception>
#include <fstream>
#include <iomanip>
#include <iostream>
#include <istream>
#include <map>
#include <queue>
#include <set>
#include <sstream>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <stdexcept>
#include <string>
#include <string.h>
#include <strings.h>
#include <vector>

// --- CRT / SDK typedef leaks ----------------------------------------------
#ifndef ORBITERSDK_COMPAT_INT_TYPES
#define ORBITERSDK_COMPAT_INT_TYPES
typedef unsigned int uint;
typedef unsigned int UINT;
typedef unsigned int DWORD;
typedef int INT;
typedef short SHORT;
#endif

// --- MSVC secure-CRT + case-insensitive helpers ----------------------------
#define sscanf_s      sscanf
#define sprintf_s     snprintf
#define _snprintf_s(buf, n, fmt, ...) snprintf(buf, n, fmt, __VA_ARGS__)
#define strncpy_s(dst, n, src, cnt) strncpy(dst, src, cnt)
#define _strnicmp strncasecmp
#define _stricmp strcasecmp

// --- MSVC <windows.h> max/min ----------------------------------------------
// Provided as GLOBAL TEMPLATES (not macros): <windows.h> defines them as
// macros, but a macro would break std::max/`std::random` internals in
// headers included later; unqualified max(a,b) calls resolve here instead.
template <class T1, class T2>
inline auto max(T1 a, T2 b) -> decltype(a > b ? a : b)
{
    return a > b ? a : b;
}
template <class T1, class T2>
inline auto min(T1 a, T2 b) -> decltype(a < b ? a : b)
{
    return a < b ? a : b;
}

// --- std::exception("literal") (MSVC extension) -----------------------------
namespace std
{
class shim_msvc_exception : public ::std::runtime_error
{
public:
    explicit shim_msvc_exception(const char *msg) : ::std::runtime_error(msg)
    {
    }
};
} // namespace std
#define exception shim_msvc_exception

#endif // ORBITERSDK_SHIM_COMPAT_H
