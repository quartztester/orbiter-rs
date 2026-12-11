// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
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
