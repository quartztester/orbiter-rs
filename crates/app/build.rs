// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #35: embed app.manifest (UAC + DPI + common controls v6) into the
//! Windows binary. Only the MSVC linker takes /MANIFEST link args; the GNU
//! ld frontend has no equivalent (a .res would need windres), and release CI
//! builds x86_64-pc-windows-msvc, so windows-gnu is deliberately skipped.
//! On any other target (incl. Linux) this emits nothing — no-op.

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=build.rs");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target == "x86_64-pc-windows-msvc" {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app.manifest");
        println!("cargo:rustc-link-arg-bin=orbiter-app=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=orbiter-app=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
