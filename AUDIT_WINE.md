# AUDIT_WINE — rootless Wine unblocks the legacy_*_probe tests (issue #29/#32/#33 gates)

Date: 2026-12-21. Host: Ubuntu 24.04 rootless container, no sudo, no apt repos,
no docker, no mount namespaces. HEAD at run time: `345780c` (no repo files
modified; this file is the only repo artifact).

## VERDICT: GO — the wine-gated probes now actually run (were SKIP-only before)

Definitive run (`ORBITER_LEGACY_PROBE=1 cargo test -p orbitersdk_shim --test
legacy_broker_probe --test legacy_class_probe --test legacy_win32_probe --
--test-threads=1 --nocapture`), full log `/tmp/legacy_final_nc.log`:

```
test broker_round_trip_live_host ... ok          <- LIVE: see BROKER lines below
test pylon_initmodule_survives_brokered_exe ... SKIP: Pylon binary fixtures absent under /root/workspace/addon_candidates/Pylon
test result: ok. 2 passed; 0 failed; ... finished in 4.66s

test fake_mfd2_vtable_slot_sweep ... ok
test getmass_rpc_roundtrip_host_handle_table ... ok
test pylonmfd_deeper_call_slot_survival ... SKIP: Pylon binary fixtures absent ...
test pylonmfd_reverse_open_measurement ... SKIP: Pylon binary fixtures absent ...
test pylonmfd_update_pixels ... SKIP: Pylon binary fixtures absent ...
test reverse_call_msgproc_open_roundtrip ... ok
test s3_reverse_draw_capture ... ok
test thiscall_fixture_local_vtable_pattern ... ok
test result: ok. 8 passed; 0 failed; ... finished in 35.69s

test mkstub_emits_lld_lookup_aliases ... ok
test stub_def_exports_the_measured_surface ... ok
test t_legacy_t1_own_classic_dll_loads ... ok
test t_legacy_t2_oapi_round_trip_magic ... ok
test t_legacy_t3_pylon_dlls_load ... SKIP: Pylon binary fixtures absent ...
test t_legacy_t4_pylon_initmodule_runs ... SKIP: Pylon binary fixtures absent ...
test result: ok. 6 passed; 0 failed; ... finished in 4.95s
```

10 probes genuinely executed under wine and passed; the 6 Pylon-binary tests
still skip-print honestly (fixtures are machine-local, root-owned and absent —
never committed, per test headers). `ok` for those means "gate not met,
returned", not "ran" — the SKIP lines above are the proof.

Measured proof lines (same run):

```
BROKER version=20168
BROKER simtime0=20000.000051196464
BROKER simtime1=20000.000051199146        <- live clock advancing through broker
BROKER focus=1
BROKER name=ISS
CALL_OK broker_entry ret=0
THISCALL m0=325 m1=750                    <- MSVC thiscall vtable pattern
CALL_OK class_entry ret=7
CALL_OK vessel_entry ret=7
CALL_OK mfd_slot_entry ret=7
CALL_OK rev_entry ret=7
CALL_OK draw_entry ret=7
VESSELRT h=1 mass=5671000.0000 empty=4200000.0000 cls=ISS empty2=777.2500
BROKER_CLASS 0x10157 this=1 mass=5671000   <- GetMass RPC across the socket
BROKER_CLASS 0x10246 SetEmptyMass this=1 v=777.25
BROKER_CLASS 0x1012a this=1 mass=777.25
```

T2 magic round-trip witnessed in the hand-rehearsal (identical recipe the
test drives through the shim): `CALL_OK probe_entry ret=20160`.

## Working rootless-Wine recipe (reuse this)

Noble (24.04) wine 9.0 is a DEAD END here: every noble wine process aborts in
`__wine_main` (ntdll init) with `free(): invalid pointer` (SIGABRT 134) before
wineserver attaches — root cause never found (suspect the repack's ntdll
CPU-topology path; ddebs 404, gdb shows aborting `free@plt` at
ntdll.so+0x39c21). **Debian bookworm wine 8.0 works.**

1. Extract wine 8.0 + i386 + mingw (already on disk — `~/.local/wine8`):
   `APTMIRROR=https://deb.debian.org/debian APTREL=bookworm APTSECTIONS=main
   APTARCH=binary-i386 DEST=$HOME/.local/wine8 python3 ~/.local/bin/rootless-apt32.py wine wine32 wine64 wine-common`
   (amd64 pass first, then the i386 pass; `APTSECTIONS=main` matters — Debian
   has no universe and the script used to 404).
2. patchelf the i386 loader + server (bookworm ld-linux lives in `$W8/lib`):
   `patchelf --set-interpreter $W8/lib/ld-linux.so.2 --set-rpath
   $W8/lib/i386-linux-gnu:$W8/usr/lib/i386-linux-gnu $W8/usr/lib/wine/{wine,wineserver32}`
3. `~/.local/winebin8/{wine,wineserver}` wrappers (paths sed-fixed to $W8).
4. **zlib1.dll pitfall (this is why fresh prefixes die at err=126):**
   Debian/Ubuntu repacked wine dlls (`user32 user32 imports zlib1.dll`; also
   `cabinet dbghelp opcservices windowscodeps wininet`) — no wine deb ships a
   zlib1.dll. Fix: copy mingw-w64's real `$W8/usr/{i686,x86_64}-w64-mingw32/lib/zlib1.dll`
   into `$W8/usr/lib/*/wine/*-windows/` AND into the prefix
   (`drive_c/windows/system32` i386 + `syswow64` x64). The docker shim
   (`~/.local/usr/bin/docker`, 2.5 KB, see below) seeds prefixes automatically.
5. `~/.local/usr/bin/docker` is a CLI **shim** (not a container): answers
   `image inspect wine32mgw:probe`, and `run -e/-v --network host <img> <script>`
   executes the script locally with the wine8 env + bind translated. The
   legacy probes only need that argv surface; no isolation is involved.
6. Env (what the shim exports; hand-repro needs it too):
   `WINEPREFIX=/tmp/wine8-prefix` (never under `$HOME` — `/home/coder` is
   root-owned here, wine refuses), `WINESERVER=$W8/usr/lib/wine/wineserver64`,
   `WINEDEBUG=-all`, `PATH=$HOME/.local/winebin8:$HOME/.local/usr/bin:...`
   (mingw `i686-w64-mingw32-gcc` is a bare-name symlink to `-posix`),
   `LD_LIBRARY_PATH=$W8/usr/lib/i386-linux-gnu:$W8/lib/i386-linux-gnu:$W8/usr/lib/x86_64-linux-gnu`,
   and `unset LD_PRELOAD LD_AUDIT` (host `/etc/ld.so.preload` vgpu junk).
7. Run: `source ~/orbiter-env.sh; ORBITER_LEGACY_PROBE=1 CARGO_BUILD_JOBS=2
   cargo test -p orbitersdk_shim --test legacy_broker_probe --test
   legacy_class_probe --test legacy_win32_probe -- --test-threads=1 --nocapture`

Useful trivia: wine 8.0 logs `system supports 96 logical cores, but only 32
supported!` on this box — benign fixme spam; PE32 smoke check
`wine /tmp/xa/hello32.exe` → exit 42; a stale/foreign `WINEPREFIX`/`WINESERVER`
left in the shell produces confusing `user32.dll.CreateDialogParamW
unimplemented` — scrub env before debugging.

## What still cannot run here
- The 6 Pylon-binary tests: need `$ORBITER_PYLON_DIR` Windows-built
  `PylonMFD.dll`/`pylon3.dll` (default `/root/workspace/addon_candidates/Pylon`
  — root-owned, unreadable). Toolchain is ready; drop the DLLs anywhere and
  `ORBITER_PYLON_DIR=... cargo test ...` runs T3/T4 (and pylonmfd_*) for real.
- Noble wine 9.0 root cause (deliberately not chased further — 8.0 works).
