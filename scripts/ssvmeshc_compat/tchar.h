// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// Build-compat stand-in for <tchar.h> so SSV's utils/ssvmeshc/ssvmeshc.cpp
// (GPL-2.0-or-later, UNMODIFIED, read-only submodule) compiles with g++ on
// Linux. Never shipped to addons; only the generator host build sees it.
//
// SSV's tree is never edited; every MSVC-ism is mapped from here:
//   _TCHAR          -> wchar_t            (Unicode build, _UNICODE)
//   _tmain          -> ssvmeshc_main      (driver.cpp adapts char* argv)
#pragma once
#include <wchar.h>
typedef wchar_t _TCHAR;
#define _tmain ssvmeshc_main
