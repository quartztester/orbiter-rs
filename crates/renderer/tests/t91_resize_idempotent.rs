// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! t91 (AUDIT_SURFACE_FIX): resize events that duplicate the current
//! extent (WM dupes / hiDPI jitter) must never reconfigure the swapchain.
//! The real `SurfaceState` cannot exist headless (tests never open windows,
//! see surface_capture.rs), so the guard predicate that `resize_surface`
//! short-circuits on is pinned directly, plus the headless inertness of the
//! seam itself.

use renderer::{surface::needs_reconfigure, Renderer};

#[test]
fn same_extent_resize_never_reconfigures() {
    // The suspected livelock: 1000 duplicate Resized events at the current
    // size -> 0 reconfigures. (Short-circuit predates t91; this is the guard
    // that keeps it from being "optimised" away.)
    for _ in 0..1000 {
        assert!(
            !needs_reconfigure((1280, 720), (1280, 720)),
            "same extent must short-circuit"
        );
    }
    // Minimized / zero-size events are also skipped (configure(0) panics).
    assert!(!needs_reconfigure((1280, 720), (0, 720)));
    assert!(!needs_reconfigure((1280, 720), (1280, 0)));
    // Real changes must still pass (single-pixel resize included).
    assert!(needs_reconfigure((1280, 720), (1281, 720)));
    assert!(needs_reconfigure((1280, 720), (1280, 719)));
    assert!(needs_reconfigure((0, 0), (640, 480)));
}

#[test]
fn resize_surface_is_inert_without_a_swapchain() {
    let Some(mut r) = Renderer::headless(64, 48).ok() else {
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    for _ in 0..50 {
        r.resize_surface(64, 48);
        r.resize_surface(0, 0);
        r.resize_surface(128, 96);
    }
    // Headless: the seam early-returns and must not touch the offscreen extent.
    assert_eq!(r.extent(), (64, 48));
}
