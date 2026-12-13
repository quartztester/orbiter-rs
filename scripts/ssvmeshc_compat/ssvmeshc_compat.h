// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// -include compat for compiling SSV utils/ssvmeshc/ssvmeshc.cpp UNMODIFIED
// with g++. Load order matters: every std header ssvmeshc.cpp will include
// must be fully preprocessed BEFORE the `open` rewrite macro below exists,
// otherwise the macro mangles libstdc++ internals.
//
// Two MSVC-isms fixed:
//  * bare `stoi`            -> MSVC leaks std::stoi into global namespace.
//  * fstream open(wchar_t*) -> MSVC accepts wide paths; libstdc++ does not.
//    Both .open() call sites in ssvmeshc.cpp pass wstring::c_str(); the
//    macro routes them through a lossy wide->narrow conversion (mesh/output
//    paths we pass are ASCII).
#pragma once
#include <stdio.h>
#include <iostream>
#include <fstream>
#include <string>
#include <vector>
#include <cctype>
#include <set>
#include <iomanip>
#include <wchar.h>
using std::stoi;

inline std::string orbiter_rs_w2s(const wchar_t* w) {
    std::string s;
    for (const wchar_t* p = w; p && *p; ++p)
        s += (*p == L'\\') ? '/' : static_cast<char>(*p);  // MSVC-style paths -> POSIX
    return s;
}
#define open(x) open(orbiter_rs_w2s(x).c_str())

//  * MSVC text-mode ifstream translates CRLF->LF on read; libstdc++ does
//    not, so every LABEL/MATERIAL/TEXTURE name kept a trailing '\r' which
//    the sanitizer emitted as '_' (GRP_LEFT_SBTC__VC vs upstream
//    GRP_LEFT_SBTC_VC). The compat driver (driver.cpp) pre-normalizes the
//    .msh input to LF in a temp copy — no edit to the GPL source.
