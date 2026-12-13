/* Legacy Win32 addon probe for wine (issue #29 spike).
 * Usage: loadprobe32.exe <dll> [call <ExportName>]
 * Loads the DLL against a stub Orbiter.exe (ret-0 exports per orbiter.def),
 * prints LOAD result + key exports, optionally calls a cdecl export under SEH.
 * Build IN the wine32mgw container (no host mingw):
 *   i686-w64-mingw32-gcc -static -o loadprobe32.exe loadprobe.c
 */
#include <windows.h>
#include <stdio.h>
typedef int (__cdecl *PFN)();

int main(int argc, char **argv)
{
    HMODULE m;
    const char *names[] = {"clbkMFDFunc", "clbkInstall", "clbkNewAddon",
                           "InitModule", "DllMain", "InitExternalMFD",
                           "ovcInit", "ovcExit"};
    unsigned i;
    if (argc < 2) { printf("usage: %s <dll> [call <ExportName>]\n", argv[0]); return 2; }
    m = LoadLibraryA(argv[1]);
    if (!m) { printf("LOAD_FAIL err=%lu\n", GetLastError()); return 1; }
    printf("LOAD_OK module=0x%08lx\n", (unsigned long)m);
    for (i = 0; i < 8; i++)
        printf("export %s -> 0x%08lx\n", names[i], (unsigned long)GetProcAddress(m, names[i]));
    if (argc >= 4 && strcmp(argv[2], "call") == 0) {
        PFN fn = (PFN) GetProcAddress(m, argv[3]);
        int r;
        if (!fn) { printf("CALL target %s not found\n", argv[3]); return 3; }
        /* shortcut: posix-threads mingw has no SEH (__try); a crashing call
         * just kills the probe with a signal exit and CALL_OK prints stale —
         * the harness reads exit code + CALL_* line together. Upgrade when a
         * win32-threads mingw is in the image. */
        fflush(stdout);
        r = fn(NULL);
        printf("CALL_OK %s ret=%d\n", argv[3], r);
    }
    return 0;
}
