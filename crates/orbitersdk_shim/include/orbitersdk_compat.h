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
// T78: SSV calls sscanf_s with MSVC's per-%s/%[ buffer-size arguments
// (LandingSite.cpp:117 `str1, 32, str2, 32, ...`). A macro to plain sscanf
// keeps those `32`s in the vararg list and glibc sscanf uses the INTEGER
// as a write target -> SIGSEGV through 0x20. Under glibc we let calls
// bind to a REAL interposing sscanf_s exported from the shim .so
// (shim.cpp: drops the size words, dispatches to __isoc99_sscanf). Other
// libc (macOS libSystem) has no such layout and no __isoc99_sscanf
// symbol — keep the plain rename there (SSV addon builds are glibc-side;
// Windows addon builds come later with their own CRT story).
#ifdef __GLIBC__
extern "C" int sscanf_s(const char *s, const char *fmt, ...);
#else
#define sscanf_s sscanf
#endif
#define sprintf_s     snprintf
#define _snprintf_s(buf, n, fmt, ...) snprintf(buf, n, fmt, __VA_ARGS__)
/* T73: MSVC secure-str macros could not carry the template overloads SSV
 * compiles against (char[N] dests, (d,s,c) MSVC form). Replace with the
 * overload set; semantics stay 1:1 with the old macros for the arities the
 * tree actually calls (bounds are not enforced — compile-compat only).
 * Windows targets (mingw-w64 >= current, MSVC): the CRT itself declares
 * strcpy_s/strncpy_s/strcat_s/fopen_s; re-declaring collides with the real
 * ones ("ambiguating new declaration"). Let those bind to the CRT there. */
#ifdef _WIN32
/* CRT provides the secure API; nothing to shim. */
#else
template <size_t N>
inline char *strcpy_s(char (&dst)[N], const char *src) { return strcpy(dst, src); }
template <size_t N>
inline char *strcpy_s(char (&dst)[N], size_t cnt, const char *src) {
    (void)cnt; return strcpy(dst, src);
}
inline char *strcpy_s(char *dst, size_t cnt, const char *src) {
    size_t i = 0;
    for (; i + 1 < cnt && src[i]; ++i) dst[i] = src[i];
    dst[i] = 0;
    return dst;
}
template <size_t N>
inline char *strncpy_s(char (&dst)[N], const char *src, size_t cnt) {
    strncpy(dst, src, cnt);
    dst[N - 1] = 0;
    return dst;
}
inline char *strncpy_s(char *dst, size_t cnt, const char *src) {
    return strncpy(dst, src, cnt);
}
template <class D, class S, class C>
inline char *strncpy_s(D &&dst, size_t n, S &&src, C cnt) {
    (void)n; return strncpy(dst, src, cnt); /* legacy macro arity (n unused) */
}
/* T73: MSVC _tfopen_s used by OV/dps/EIU.cpp */
inline int fopen_s(FILE **f, const char *name, const char *mode) {
    *f = fopen(name, mode);
    return *f ? 0 : 1;
}
/* T72: MSVC strcat_s has 2- and 3-arg forms; variadic macro dispatches. */
inline char *orbitersdk_strcat_s(char *d, const char *s) { return strcat(d, s); }
inline char *orbitersdk_strcat_s(char *d, size_t n, const char *s) { return strncat(d, s, n); }
#define strcat_s(...) orbitersdk_strcat_s(__VA_ARGS__)
#endif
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
/* T71b: MSVC truth is a MACRO — class members named max/min (CT gauges)
 * shadow the templates but not the macro. Defined AFTER the templates and
 * AFTER a comprehensive stdlib pre-include (superset of the exception-macro
 * shield): any stdlib header parsed later would choke on the min/max
 * tokens (observed: <unordered_map>'s hashtable with Atlantis), so every
 * likely stdlib header is parsed macro-free here; later includes no-op on
 * the guard. */
#include <algorithm>
#include <array>
#include <atomic>
#include <bitset>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <filesystem>
#include <fstream>
#include <functional>
#include <iomanip>
#include <iostream>
#include <limits>
#include <list>
#include <map>
#include <memory>
#include <mutex>
#include <numeric>
#include <optional>
#include <queue>
#include <set>
#include <sstream>
#include <stdexcept>
#include <streambuf>
#include <string>
#include <string_view>
#include <thread>
#include <tuple>
#include <type_traits>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <valarray>
#include <variant>
#include <vector>
#undef max
#ifdef ORBITERSDK_MSVC_MINMAX
/* T71c: the MSVC-faithful MACRO is opt-in. std::max(x,y) written in any
 * header parsed AFTER this point macro-expands to std::((x)>(y)?...) and
 * breaks — HR1/Luna3 (Linux-native code) hit exactly that (were 0 errors,
 * went red). SSV-side builds (class members named max/min) compile with
 * -DORBITERSDK_MSVC_MINMAX; everyone else keeps the templates above. */
#define max(a, b) (((a) > (b)) ? (a) : (b))
#endif
#undef min
#ifdef ORBITERSDK_MSVC_MINMAX
#define min(a, b) (((a) < (b)) ? (a) : (b))
#endif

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

// --- SSV mps/SSME.h MSVC-ism (T71) ------------------------------------------
// MSVC lets a class declared only by a `friend class X;` inside a class be
// USED as a member type within that same class; gcc (correctly) injects the
// name into the enclosing namespace only, so SSME.h's
// `SSMEController* Controller;` aborts the TU. No compile flag rescues it
// (-fpermissive/-fms-extensions tested). The compat header is force-included
// before the addon TU, so pre-declaring the two names in namespace mps
// reproduces what MSVC effectively sees. Harmless for other addons (an
// unused fwd decl); SSV's own `class SSMEController {...}` definitions match.
namespace mps {
class SSMEController;
class PneumaticControlAssembly;
class SSME;   /* T73: OV/mps/PneumaticControlAssembly.h ctor param (same
               * MSVC-PCH include-order ism as the rest of this block) */
class HeSysEng; /* T73: same, ctor 2nd param */
class SimpleGPCSystem; /* T73: target of the WriteCOMPOOL_VD rvalue shim */
/* T72: OV/mps/DigitalComputerUnit.h (and SSMEController.h) use these names
 * unqualified inside namespace mps without including their headers — MSVC
 * built them via a forced precompiled include. Forward-declare the set;
 * defining headers merely re-declare. */
class DigitalComputerUnit;
class ComputerInterfaceElectronics;
class ComputerInterfaceElectronics_BLOCK_II;
class SSMEControllerSW;
class SSMEControllerSW_AD08;
class VehicleInterfaceElectronics;
class OutputElectronics;
class PowerSupplyElectronics;
} // namespace mps

/* T73: SLC6.cpp calls its friend-declared dialog proc before the
 * definition; gcc does not inject friend names into ordinary lookup
 * (MSVC /permissive legacy). Pre-declare at global scope — types match the
 * later `BOOL CALLBACK SLC6_DlgProc(HWND,UINT,WPARAM,LPARAM)` definition
 * exactly: BOOL=int, HWND=void*, UINT=unsigned int, WPARAM=unsigned long
 * long, LPARAM=long long (our windows.h stand-in's resolutions). Harmless
 * in other TUs. */
extern int SLC6_DlgProc(void *, unsigned int, unsigned long long, long long);

#endif // ORBITERSDK_SHIM_COMPAT_H
