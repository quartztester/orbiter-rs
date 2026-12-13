# TransX — upstream Orbiter 2024 shipped MFD addon (byte-identical vendor)

Source: `orbiter-ref` = upstream Orbiter 2024 tree @ `10e3067`,
`Src/Plugin/TransX/*.cpp` + `*.h` copied verbatim (no edits; `.rc`,
`CMakeLists.txt`, `Doc/` are build-system/doc-only and not needed by the
gcc build). Licence: X11/MIT, full text upstream (`Licence.txt`).

Provenance of the header surface it compiles against: see
`crates/orbitersdk_shim/include2024/README.md`. Built by
`scripts/build_sdk2024_addon.sh` into `Addon/ext2024/TransX.so`; driven by
the shim2024 MFD host (`src/shim2024.cpp`); exercised by
`crates/orbitersdk_shim/tests/sdk2024_transx.rs` (issue #28).

Purpose: proof that a REAL shipped 2024 addon with real orbital math
(StateVector/TransXFunction) compiles against the vendored include2024
surface and renders through the MFD host — not another toy fixture.
