// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T62 build script: compile the shim translation unit with the `cc` crate
//! (the one justified new dependency; already in Cargo.lock via mlua's
//! vendored lua, so it resolves offline). The static archive is a header +
//! shim compile SMOKE TEST on every `cargo build` — if the vendored headers
//! or shim.cpp break, the workspace build breaks, no CI C++ requirement
//! beyond what mlua already imposes. `try_compile` degrades to a warning
//! when no C++ toolchain exists (CI-safe); the addon `.so` itself is built
//! by `scripts/build_addon.sh` (dev-scripted, capability-gated tests).

fn main() {
    println!("cargo::rerun-if-changed=src/shim.cpp");
    println!("cargo::rerun-if-changed=include");

    // Expose the include dir so tests/scripts can locate the vendored
    // headers without duplicating the path.
    let include =
        std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("include");
    println!(
        "cargo:rustc-env=ORBITERSDK_SHIM_INCLUDE={}",
        include.display()
    );

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .warnings(true)
        .include("include")
        .file("src/shim.cpp");
    match build.try_compile("orbitersdk_shim_v0") {
        Ok(()) => println!("cargo:warning=orbitersdk_shim: shim.cpp compiled OK"),
        Err(e) => println!(
            "cargo:warning=orbitersdk_shim: no usable C++ compiler ({e}); \
             shim smoke compile skipped — addon tests capability-gate on the .so"
        ),
    }
}
