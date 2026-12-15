// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #37 (Launchpad UX polish), headless pins: the resolution combo
//! list built from real adapter video modes, the viewport-fitted panel
//! heights that make the Launchpad layout follow pixels_per_point, the
//! filter browsing behaviour (folder names match, blank resets, no-match
//! feedback premise) and the Settings-page persistence contract. No
//! window, no GPU. Temp dirs PID-suffixed.

use app::app::{fit_panel_height, unique_modes};
use app::config::Config;
use app::menu::{filter_entries, MenuEntry};
use std::path::PathBuf;

fn temp_scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orbiter-app-i37-{}-{}", tag, std::process::id()));
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

fn entry(name: &str) -> MenuEntry {
    MenuEntry {
        name: name.to_string(),
        path: PathBuf::from(format!("/scn/{name}.scn")),
        description: String::new(),
        date: "—".to_string(),
    }
}

// ---- resolution combo: unique_modes -------------------------------------

#[test]
fn unique_modes_sorts_by_area_and_dedups() {
    let modes = vec![
        (1280, 720),
        (1920, 1080),
        (1280, 720), // second monitor clone -> deduped
        (800, 600),
    ];
    assert_eq!(
        unique_modes(modes),
        vec![(1920, 1080), (1280, 720), (800, 600)]
    );
}

#[test]
fn unique_modes_caps_at_twelve_entries() {
    // 13 distinct areas: only the 12 largest survive.
    let modes: Vec<(u32, u32)> = (1..=13u32).map(|i| (i as u32 * 100, 100)).collect();
    let out = unique_modes(modes);
    assert_eq!(out.len(), 12);
    assert_eq!(out[0], (1300, 100));
    assert_eq!(out[11], (200, 100));
}

#[test]
fn unique_modes_empty_probe_falls_back_to_classic_list() {
    assert_eq!(
        unique_modes(vec![]),
        vec![(1920, 1080), (1600, 900), (1280, 720)]
    );
}

// ---- scale-aware layout: fit_panel_height -------------------------------

#[test]
fn fit_panel_height_never_grows_beyond_preferred() {
    // Roomy screen: the preferred size stands (no visual change at 1x).
    assert_eq!(fit_panel_height(300.0, 720.0), 300.0);
    assert_eq!(fit_panel_height(420.0, 1012.0), 420.0);
}

#[test]
fn fit_panel_height_shrinks_when_zoom_leaves_little_room() {
    // 720-px window at 220% scale+zoom -> 327 pt of screen height.
    let screen = 720.0 / 2.2;
    let h = fit_panel_height(300.0, screen);
    assert!(h < 300.0, "must shrink: {h}");
    // 55% of the point-space height, so header/tabs/Run row stay visible.
    assert!(
        (h - screen * 0.55).abs() < 0.01,
        "got {h}, want ~{}",
        screen * 0.55
    );
}

#[test]
fn fit_panel_height_floors_and_clamps_degenerate_screens() {
    // Tiny but real screen: 96 pt floor applies, never above the screen.
    assert_eq!(fit_panel_height(300.0, 150.0), 96.0);
    assert_eq!(fit_panel_height(300.0, 80.0), 80.0);
    // Broken probe (zero/NaN from a headless driver): preferred stands.
    assert_eq!(fit_panel_height(300.0, 0.0), 300.0);
    assert_eq!(fit_panel_height(300.0, f32::NAN), 300.0);
    assert_eq!(fit_panel_height(300.0, -10.0), 300.0);
}

// ---- scenario browsing / filter ------------------------------------------

fn nested_list() -> Vec<MenuEntry> {
    vec![
        entry("dg_launch"),
        entry("Challenges / Challenge 1 / cg_glide"),
        entry("Challenges / Challenge 2 / cg_rendezvous"),
        entry("Space Shuttle Vessel / Theoretical missions / sts61g"),
    ]
}

#[test]
fn filter_matches_folder_names_and_blanking_resets() {
    let list = nested_list();
    // Folder names are part of the display name, so browsing by folder works
    // without expanding the tree first; matching stays case-insensitive.
    let names: Vec<&str> = filter_entries(&list, "CHALLENGE")
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "Challenges / Challenge 1 / cg_glide",
            "Challenges / Challenge 2 / cg_rendezvous"
        ]
    );
    let names: Vec<&str> = filter_entries(&list, "theoretical")
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["Space Shuttle Vessel / Theoretical missions / sts61g"]
    );
    // Blank / whitespace query = everything, order preserved (premise of the
    // clear-the-box-to-rebrowse flow and of the no-match label branch).
    assert_eq!(filter_entries(&list, "   ").len(), list.len());
    assert_eq!(filter_entries(&list, "zzz-no-such-scenario").len(), 0);
}

// ---- Settings persistence contract ---------------------------------------

#[test]
fn settings_display_edits_persist_round_trip() {
    // The exact field trio the Settings tab writes on a live edit
    // (resolution combo pick, fullscreen checkbox, UI scale +/-): all
    // three must survive a save/load round trip so the next boot reuses
    // them (resolution -> default_window_size, fullscreen -> set_fullscreen).
    let dir = temp_scratch("persist");
    let path = dir.join("nested").join("config.ini");
    let mut c = Config::default();
    c.resolution = Some((2560, 1440));
    c.fullscreen = true;
    c.ui_zoom = 2.2;
    c.save_to(&path).expect("save");
    let back = Config::load_from(&path);
    assert_eq!(back.resolution, Some((2560, 1440)));
    assert!(back.fullscreen);
    assert!((back.ui_zoom - 2.2).abs() < 1e-3);
    let _ = std::fs::remove_dir_all(&dir);
}
