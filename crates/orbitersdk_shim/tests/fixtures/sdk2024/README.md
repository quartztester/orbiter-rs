# sdk2024 test fixtures

* `MFDTemplate/` — `MFDTemplate.cpp` + `MFDTemplate.h`, BYTE-IDENTICAL copies
  of `Orbitersdk/samples/MFDTemplate/` from the Orbiter 2024 source tree
  (`/root/workspace/orbiter-ref` @
  `10e30674a3999eea2a6862954f7df0d75349fdc1`), MIT (Martin Schweiger).
  They are compiled UNMODIFIED against `include2024/` — do not edit them;
  compat lives in `include/orbitersdk2024_compat.h` + the build script.
* `T28Probe.cpp` — our own VESSEL4 fixture (AGPL-3.0-or-later, orbiter-rs
  contributors), written in 2024-SDK style. Not upstream code.
