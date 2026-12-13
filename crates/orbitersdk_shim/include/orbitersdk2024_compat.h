// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// Issue #28: compat layer for the VENDORED 2024 header surface
// (include2024/). Force-included (-include) in every 2024-side translation
// unit. Deliberately SEPARATE from orbitersdk_compat.h (classic path must
// stay byte-identical; duplication over refactor per issue).
//
// What it maps:
//   __declspec(x)        -> nothing. The 2024 headers define
//                           DLLEXPORT/DLLIMPORT/DLLCLBK with __declspec
//                           unconditionally; neutralising the keyword makes
//                           all three plain (dllexport/dllimport are no-ops
//                           for our dlopen bundle — gcc's default
//                           visibility exports everything, which is exactly
//                           what DLLCLBK wants: extern "C" + visible).
//   <windows.h> gaps     -> the classic stand-in (include/windows.h) lacks
//                           the handful of Win32 names only the 2024
//                           headers use; added here, not there.
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_2024_COMPAT_H
#define ORBITERSDK_SHIM_2024_COMPAT_H

#include <stddef.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>

// --- MSVC storage-class keywords -------------------------------------------
#ifndef __declspec
#define __declspec(x)
#endif
#ifndef __forceinline
#define __forceinline inline
#endif

// --- Win32 names the 2024 headers need beyond the classic stand-in ---------
// (classic windows.h is included via <windows.h> include-path fallback;
// these must come AFTER it, so pull it in explicitly first.)
#include <windows.h>
// 2024 OrbiterAPI.h defines `inline RECT _R(...)` itself (OrbiterAPI.h:7700)
// — the classic stand-in's _R MACRO would macro-expand that definition.
// 2024-side code uses the inline function, never the macro.
#ifdef _R
#undef _R
#endif
typedef long long INT_PTR;
typedef unsigned long long UINT_PTR;
typedef INT_PTR(CALLBACK *DLGPROC)(void *, unsigned int, WPARAM, LPARAM);
#ifndef _WIN64
#define _WIN64 // 2024 OrbiterAPI.h picks LRESULT-based OAPI_MSGTYPE per this
#endif
#ifndef CALLBACK
#define CALLBACK
#endif
typedef long long LRESULT;
typedef wchar_t WCHAR;
typedef WCHAR *LPWSTR;
typedef const WCHAR *LPCWSTR;
typedef void *HINSTANCE;
typedef void *HCURSOR;
typedef void *HICON;
typedef void *HMENU;
typedef unsigned short USHORT;
typedef unsigned char UCHAR;
typedef unsigned long ULONG;
typedef void VOID;
#ifndef TRUE
#define TRUE 1
#define FALSE 0
#endif

// --- Win32/MSVC runtime names shipped addons use beyond the stand-in -------
// (issue #28 TransX: ZeroMemory + the *_s secure-CRT family. gcc has no
// size-checking sprintf; these forward to the plain calls, arg order kept.)
#ifndef ZeroMemory
#define ZeroMemory(d, l) memset((d), 0, (l))
#endif
template <size_t N> int sprintf_s(char (&buf)[N], const char *fmt, ...)
    __attribute__((format(printf, 2, 3)));
template <size_t N> int sprintf_s(char (&buf)[N], const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    int r = vsnprintf(buf, N, fmt, ap);
    va_end(ap);
    return r;
}
template <size_t N> int sprintf_s(char (&buf)[N], size_t, const char *fmt, ...)
    __attribute__((format(printf, 3, 4)));
template <size_t N> int sprintf_s(char (&buf)[N], size_t, const char *fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    int r = vsnprintf(buf, N, fmt, ap);
    va_end(ap);
    return r;
}
template <size_t N> int strcpy_s(char (&dst)[N], const char *src)
{
    return strcpy(dst, src) ? 0 : 0;
}

#endif // ORBITERSDK_SHIM_2024_COMPAT_H
