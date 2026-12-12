// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// main() adapter for SSV ssvmeshc: its entry point is _tmain(int, _TCHAR**)
// (MSVC Unicode main). tchar.h maps _tmain -> ssvmeshc_main; we narrow-widen
// argv here so the GPL source stays untouched.
#include <cstdlib>
#include <cwchar>

int ssvmeshc_main(int argc, wchar_t** argv);

int main(int argc, char** argv) {
    wchar_t** w = static_cast<wchar_t**>(calloc(static_cast<size_t>(argc) + 1, sizeof(wchar_t*)));
    for (int i = 0; i < argc; i++) {
        size_t n = mbstowcs(nullptr, argv[i], 0) + 1;
        w[i] = static_cast<wchar_t*>(malloc(n * sizeof(wchar_t)));
        mbstowcs(w[i], argv[i], n);
    }
    w[argc] = nullptr;
    return ssvmeshc_main(argc, w);
}
