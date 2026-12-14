// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// Issue #35: release builds on Windows are GUI-subsystem (no console window;
// the manifest in app.manifest is embedded by build.rs on windows-msvc).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! orbiter-app — M5 shell binary: `cargo run -p app -- [scn] [--vessel NAME]`.
//!
//! Headless guard (task rule): before ANY window/EventLoop call, probe for a
//! display. On linux the probe is env-only (X11 `DISPLAY` / Wayland
//! `WAYLAND_DISPLAY`); macOS/Windows always pass (no portable cheap probe;
//! winit's own EventLoop::new error is reported there). No display =>
//! `no display available` on stderr + exit(2).

use std::process::exit;

fn display_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .any(|v| std::env::var(v).map(|s| !s.is_empty()).unwrap_or(false))
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

fn main() {
    // Issue #35: double-click support — point ORBITER_{ASSETS,MESH_ROOT,
    // ADDON_DIR} at the dirs next to the exe when unset (env keeps winning).
    app::paths::apply_defaults();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match app::app::parse_args(&argv) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!(
                "usage: orbiter-app [file.scn] [--vessel NAME] [--width N] [--height N] [--shot OUT.png] [--frames N] [--capture OUT.png] [--save-dir DIR] [--scenario-dir DIR]"
            );
            eprintln!("error: {msg}");
            exit(2);
        }
    };
    // Packaged double-click (no .bat, no args): boot the bundled STS-61G
    // scenario when the zip layout sits next to the exe. Windows-only and
    // file-gated, so dev checkouts and headless tests keep old behavior.
    #[cfg(windows)]
    let args = match argv.is_empty() {
        true => match app::paths::exe_dir().and_then(|b| app::paths::packaged_default_scenario(&b))
        {
            Some(scn) => app::app::Args {
                scenario: Some(scn),
                ..args
            },
            None => args,
        },
        false => args,
    };
    // --shot is the display-free path: one headless scenario_items frame.
    if args.shot.is_some() {
        if let Err(e) = app::app::shot(&args) {
            eprintln!("error: {e}");
            exit(1);
        }
        exit(0);
    }
    if !display_available() {
        eprintln!("no display available (set DISPLAY or WAYLAND_DISPLAY)");
        exit(2);
    }
    if let Err(e) = app::app::run(args) {
        eprintln!("error: {e}");
        exit(1);
    }
}
