// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// main() adapter for SSV ssvmeshc: its entry point is _tmain(int, _TCHAR**)
// (MSVC Unicode main). tchar.h maps _tmain -> ssvmeshc_main; we narrow-widen
// argv here so the GPL source stays untouched.
#include <cstdlib>
#include <cstring>
#include <cwchar>
#include <cstdio>
#include <unistd.h>

int ssvmeshc_main(int argc, wchar_t** argv);

// MSVC reads text mode: CRLF -> LF. The GPL parser keeps a trailing '\r'
// under libstdc++, which its sanitizer emits as '_' and corrupts every
// generated symbol (GRP_X__VC vs upstream GRP_X_VC). Normalize a CR-free
// copy of the mesh input into a per-PID temp dir and point argv at it.
// The basename is preserved (the include guard derives from it) together
// with the MSVC-style '<dir>\<name>' separator before the basename.
static void widen_into(wchar_t* dst, size_t cap, const char* src) {
    size_t n = mbstowcs(nullptr, src, 0) + 1;
    if (n > cap) n = cap;
    mbstowcs(dst, src, n);
}

static void normalize_input(wchar_t* arg) {
    char path[4096];
    wcstombs(path, arg, sizeof(path) - 1);
    path[sizeof(path) - 1] = 0;
    for (char* p = path; *p; ++p)
        if (*p == '\\') *p = '/';  // MSVC-style separators; fopen needs posix
    std::FILE* in = fopen(path, "rb");
    if (!in) return;
    const char* base = strrchr(path, '/');
    base = base ? base + 1 : path;
    char dir[4096], tmp[4096];
    snprintf(dir, sizeof(dir), "/tmp/ssvmeshc.%d", (int)getpid());
    snprintf(tmp, sizeof(tmp), "%s/%s", dir, base);
    char cmd[4200];
    snprintf(cmd, sizeof(cmd), "mkdir -p '%s'", dir);
    if (system(cmd) != 0) {
        fclose(in);
        return;
    }
    std::FILE* out = fopen(tmp, "wb");
    if (!out) {
        fclose(in);
        return;
    }
    int c;
    while ((c = fgetc(in)) != EOF)
        if (c != '\r') fputc(c, out);  // reproduce MSVC text-mode CRLF->LF
    fclose(in);
    fclose(out);
    // rebuild arg as '<dirmircr>\<base>' with a backslash separator
    char bs[4096];
    snprintf(bs, sizeof(bs), "%s\\%s", dir, base);
    widen_into(arg, 4096, bs);
}

int main(int argc, char** argv) {
    wchar_t** w = static_cast<wchar_t**>(calloc(static_cast<size_t>(argc) + 1, sizeof(wchar_t*)));
    for (int i = 0; i < argc; i++) {
        size_t n = mbstowcs(nullptr, argv[i], 0) + 1;
        w[i] = static_cast<wchar_t*>(malloc(n * sizeof(wchar_t)));
        mbstowcs(w[i], argv[i], n);
    }
    w[argc] = nullptr;
    // first non-flag argument is the mesh input
    for (int i = 1; i < argc; i++) {
        if (argv[i][0] != '-') {
            normalize_input(w[i]);
            break;
        }
    }
    return ssvmeshc_main(argc, w);
}
