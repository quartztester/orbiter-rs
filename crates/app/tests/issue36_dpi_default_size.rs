// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #36, headless (no window, no GPU): default boot window size is
//! ~75% of the primary monitor (physical px), with the precedence
//! explicit --width/--height > persisted config.resolution >
//! monitor-derived default > 1280x720 fallback.

use app::app::default_window_size;

#[test]
fn monitor_default_is_75_percent() {
    assert_eq!(
        default_window_size(None, None, Some((1920, 1080))),
        (1440, 810)
    );
    assert_eq!(
        default_window_size(None, None, Some((2560, 1440))),
        (1920, 1080)
    );
    // Odd widths floor to whole pixels.
    assert_eq!(
        default_window_size(None, None, Some((1366, 768))),
        (1024, 576)
    );
}

#[test]
fn monitor_default_on_4k_is_2880x1620() {
    assert_eq!(
        default_window_size(None, None, Some((3840, 2160))),
        (2880, 1620)
    );
}

#[test]
fn explicit_args_win_over_config_and_monitor() {
    assert_eq!(
        default_window_size(Some((800, 600)), Some((1024, 768)), Some((3840, 2160))),
        (800, 600)
    );
}

#[test]
fn config_wins_over_monitor() {
    assert_eq!(
        default_window_size(None, Some((1024, 768)), Some((3840, 2160))),
        (1024, 768)
    );
}

#[test]
fn no_monitor_falls_back_to_1280x720() {
    assert_eq!(default_window_size(None, None, None), (1280, 720));
}
