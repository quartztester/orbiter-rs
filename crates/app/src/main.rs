// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// Issue #35: release builds on Windows are GUI-subsystem (no console window).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! orbiter-app — M5 shell binary: `cargo run -p app -- [scn] [--vessel NAME]`.
//!
//! Headless guard (task rule): before ANY window/EventLoop call, probe for a
//! display. On linux the probe is env-only (X11 `DISPLAY` / Wayland
//! `WAYLAND_DISPLAY`); macOS/Windows always pass (no portable cheap probe;
//! winit's own EventLoop::new error is reported there). No display =>
//! `no display available` on stderr + exit(2).

use std::process::exit;

#[cfg(windows)]
mod elevate {
    // Admin-by-default (issue #35). The linker route (build.rs
    // /MANIFEST:EMBED) is silently ignored by rust-lld — proven absent in the
    // shipped exe — so elevate at runtime like most games do: if this process
    // is not elevated, re-exec self with the `runas` verb (UAC prompt) and
    // exit. If the user denies, we continue unelevated rather than lock out.
    // DPI is separately handled at runtime: winit calls
    // SetProcessDpiAwarenessContext(Per-Monitor V2) itself.
    use std::ffi::c_void;
    type HANDLE = *mut c_void;
    type BOOL = i32;

    #[repr(C)]
    struct TOKEN_ELEVATION {
        token_is_elevated: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> HANDLE;
        fn OpenProcessToken(proc: HANDLE, access: u32, out: *mut HANDLE) -> BOOL;
        fn CloseHandle(h: HANDLE) -> BOOL;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn GetTokenInformation(
            tok: HANDLE,
            class: u32,
            buf: *mut c_void,
            len: u32,
            ret: *mut u32,
        ) -> BOOL;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            op: *const u16,
            file: *const u16,
            params: *const u16,
            dir: *const u16,
            show: i32,
        ) -> *mut c_void;
    }

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20; // TokenElevation

    fn elevated() -> bool {
        unsafe {
            let mut tok: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
                return true; // can't tell: never risk a re-exec loop
            }
            let mut el = TOKEN_ELEVATION {
                token_is_elevated: 0,
            };
            let mut ret = 0u32;
            let ok = GetTokenInformation(
                tok,
                TOKEN_ELEVATION_CLASS,
                &mut el as *mut _ as *mut c_void,
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret,
            );
            CloseHandle(tok);
            ok != 0 && el.token_is_elevated != 0
        }
    }

    fn w(s: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn ensure() {
        if elevated() {
            return;
        }
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut cmd = String::new();
        for a in std::env::args().skip(1) {
            cmd.push(' ');
            if a.contains(' ') || a.contains('"') {
                cmd.push('"');
                cmd.push_str(&a.replace('"', "\\\""));
                cmd.push('"');
            } else {
                cmd.push_str(&a);
            }
        }
        let h = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                w("runas").as_ptr(),
                w(&exe).as_ptr(),
                w(&cmd).as_ptr(),
                std::ptr::null(),
                1, // SW_SHOWNORMAL
            )
        };
        // ShellExecuteW: > 32 on success (value is error code otherwise).
        if h as usize > 32 {
            std::process::exit(0); // elevated child owns the session now
        }
        // Denied or failed: continue unelevated — playable beats blocked.
    }
}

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
    // Issue #35: admin-by-default via runtime self-elevation (see elevate).
    #[cfg(windows)]
    elevate::ensure();
    // Issue #35: double-click support — point ORBITER_{ASSETS,MESH_ROOT,
    // ADDON_DIR} at the dirs next to the exe when unset (env keeps winning).
    app::paths::apply_defaults();
    // Windows GUI build has no console: the file log + panic hook are the
    // only user-facing error channels before the window/Diagnostics tab
    // exist, so install them before anything can fail.
    app::applog::init_file_log();
    app::applog::install_panic_hook();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match app::app::parse_args(&argv) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!(
                "usage: orbiter-app [file.scn] [--vessel NAME] [--width N] [--height N] [--shot OUT.png] [--frames N] [--capture OUT.png] [--input-script FRAME:KEY[+...]] [--save-dir DIR] [--scenario-dir DIR]"
            );
            app::applog::error(format!("args: {msg}"));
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
