// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Single owner for localizable strings (issue #20 groundwork). New
//! user-facing text MUST land here; keep classic Launchpad wording per the
//! UI-fidelity directive (Run stays Run).
//!
//! Scope: fixed chrome rendered by the egui pass (app.rs), the key/gamepad
//! help-table actions (menu.rs `KEYMAP`/`PADMAP`), the HUD key-help line
//! (`hud::KEY_HELP`) and the window title. NOT here, on purpose:
//! - per-scenario data sentinels in menu.rs (`"(unreadable scenario)"`,
//!   `"—"`): file-content placeholders pinned as data by tests/menu.rs;
//! - telemetry format scaffolds in hud.rs (`"alt {} km | …"`): classic
//!   Launchpad HUD notation, pinned by the lines[0..3] index tests;
//! - selectable *values* parsed back into config (resolutions `1280x720`…,
//!   present modes `vsync`…): ids, not prose;
//! - egui id salts, log lines, eprintln text.
//!
//! `{}`-scaffold constants are substituted with `str::replace` at the call
//! site (`format!` requires a literal format string); output is identical.

// ---- Launchpad (main menu) ---------------------------------------------

/// Heading of the main menu (classic Launchpad wording — pinned by test).
pub const LAUNCHPAD_HEADER: &str = "Launchpad";
/// Label in front of the scenario filter box.
pub const FILTER_LABEL: &str = "filter";
/// Placeholder inside the scenario filter box.
pub const FILTER_HINT: &str = "filter scenarios";
/// Shown when the scenario directory has no `.scn` files at all.
pub const NO_SCENARIOS: &str = "(no scenarios found)";
/// Shown when scenarios exist but the filter box matches none (issue #37
/// — the blank list previously gave no clue the filter was the cause).
pub const NO_FILTER_MATCH: &str = "(no scenarios match the filter)";
/// Boot the selected scenario (classic Launchpad wording — stays "Run").
pub const RUN_BUTTON: &str = "Run";
/// Open the settings page (same label from menu and Esc overlay).
pub const SETTINGS_BUTTON: &str = "Settings";
/// Leave the application (Launchpad footer button).
pub const QUIT_BUTTON: &str = "Quit";
/// Open the Modules (addon enable) dialog — the classic Launchpad button
/// word; doubles as the dialog heading (like SETTINGS_BUTTON/SETTINGS_HEADER).
pub const MODULES_BUTTON: &str = "Modules";
/// Keyboard hints row under the Launchpad buttons (issue #35 slice 3:
/// Tab cycles the panel's Missions/Settings/Modules tabs, arrows also
/// fold/unfold folders with Left/Right).
pub const MENU_KEY_HINTS: &str =
    "Up/Down select | Left/Right fold | Enter = Run | Tab screens | M modules | Q quit";
/// Missions tab label (Settings/Modules tabs reuse SETTINGS_BUTTON /
/// MODULES_BUTTON verbatim — same words, same roles).
pub const TAB_MISSIONS: &str = "Missions";
/// Pinned first row of the Missions tab when a last flight exists.
pub const RESUME_LAST_BUTTON: &str = "Resume last flight";
/// Empty-state line: where to drop scenario files (scaffold = dir list).
pub const SCENARIOS_DROP_HINT: &str =
    "drop .scn files into {} and restart (or pass --scenario-dir)";
/// UI scale row label (the +/- buttons and % value are chrome, not text).
pub const UI_SCALE_LABEL: &str = "UI scale";
/// Settings tab: reset every persisted key to its default.
pub const RESET_SETTINGS_BUTTON: &str = "Reset settings to defaults";
/// One-time how-to line painted over the sim until the Esc overlay is
/// opened once (config `first_run_help`). MUST contain the word "Menu"
/// — it names the panel the key opens (pinned by tests/menu.rs).
pub const FIRST_RUN_HINT: &str = "Press Esc for the Menu — missions, settings, modules";
/// Section header above the keyboard binding table.
pub const KEYS_HEADER: &str = "keys";
/// Section header above the gamepad binding table.
pub const GAMEPAD_HEADER: &str = "gamepad";
/// Gamepad line when no controller is connected.
pub const NO_PAD_DETECTED: &str = "no pad detected";
/// Gamepad line scaffold: detected pad names + active-pad rule.
pub const PADS_LINE: &str = "pads: {} (first = active)";

// ---- Keybinding help table actions (menu::KEYMAP) ----------------------

pub const CAM_PITCH_ACTION: &str = "camera pitch up/down";
/// Pilot/Look mode toggle (C) — Pilot is the default at scenario load.
pub const PILOT_TOGGLE_ACTION: &str = "pilot / look mode";
pub const FLY_PITCH_ACTION: &str = "fly: pitch (pilot) / camera pitch (look)";
pub const FLY_YAW_ACTION: &str = "fly: yaw (pilot) / camera yaw (look)";
pub const FLY_ROLL_ACTION: &str = "fly: roll (pilot)";
pub const CAM_ORBIT_KEYS_ACTION: &str = "orbit camera keys (look mode)";
pub const CAM_YAW_ACTION: &str = "camera yaw left/right";
pub const CAM_ZOOM_OUT_ACTION: &str = "camera zoom out";
pub const CAM_ZOOM_WHEEL_ACTION: &str = "camera zoom in/out";
pub const CAM_ORBIT_ACTION: &str = "orbit camera";
/// Shared by the T/G key row and the LT/RT pad row (same classic wording).
pub const THROTTLE_UP_DOWN: &str = "throttle up / down";
pub const ENGINE_CUTOFF_ACTION: &str = "engine cutoff";
pub const PRO_RET_HOLD_ACTION: &str = "prograde / retrograde / hold attitude";
pub const WARP_SLOWER_FASTER: &str = "warp slower / faster";
/// Issue #38: time panel toggle (O).
pub const TIME_PANEL_ACTION: &str = "time panel on/off";
pub const FOCUS_NEXT_ACTION: &str = "focus next vessel";
pub const SAVE_SCENARIO_ACTION: &str = "save scenario";
pub const MENU_OVERLAY_ACTION: &str = "menu overlay on/off (no-op at launchpad)";
/// Open the Modules dialog (KEYMAP row, T64).
pub const MODULES_ACTION: &str = "modules (addon enable/disable)";
pub const QUIT_ACTION: &str = "quit";

// ---- Gamepad help table actions (menu::PADMAP) -------------------------

pub const PAD_ROLL_ACTION: &str = "roll thrusters";
pub const PAD_PITCH_ACTION: &str = "pitch thrusters";
pub const PAD_YAW_ACTION: &str = "yaw thrusters";
pub const PAD_THROTTLE_ANALOG_ACTION: &str = "throttle up/down (analog)";
pub const PAD_AP_CYCLE_ACTION: &str = "cycle autopilot (= N)";
pub const PAD_CUTOFF_ACTION: &str = "engine cutoff (= X)";
pub const PAD_PROGRADE_ACTION: &str = "prograde attitude (= P)";
pub const PAD_BRAKE_ACTION: &str = "parking brake (= B)";
pub const PAD_MENU_ACTION: &str = "menu overlay (= Esc)";

// ---- Esc overlay menu ---------------------------------------------------

pub const ESC_MENU_HEADER: &str = "Menu";
pub const RESUME_BUTTON: &str = "Resume";
pub const SAVE_SCENARIO_BUTTON: &str = "Save scenario";
pub const BACK_TO_MENU_BUTTON: &str = "Back to main menu";
pub const ESC_KEY_HINTS: &str = "Esc = resume | Quit = the button below";

// ---- Settings page ------------------------------------------------------

pub const SETTINGS_HEADER: &str = "Settings";
pub const SHOW_HUD_CHECK: &str = "show HUD";
pub const CAMERA_SPEED_PREFIX: &str = "camera speed ";
pub const CAMERA_SPEED_SUFFIX: &str = " x";
pub const SAVE_DIR_LABEL: &str = "save dir (empty = scenario dir):";
pub const SAVE_DIR_HINT: &str = "scenario directory";
pub const CLOSE_SETTINGS_BUTTON: &str = "Close (Esc)";

// ---- Modules dialog (T64) ------------------------------------------------

/// Keys row in the Modules dialog.
pub const MODULES_KEY_HINTS: &str = "Up/Down select | Enter/Space toggle | Esc close";
/// Shown when the Addon dir holds no modules at all.
pub const MODULES_EMPTY: &str = "(no addon modules found)";
/// Honest note: disabling drops a module from class resolution now, but a
/// loaded lib is never dlclose'd (hot-unload of C++ addons is unsafe) — it
/// stays mapped until restart and is skipped by the next startup scan.
pub const MODULES_DISABLE_NOTE: &str = "disable applies to new loads; loaded libs unmap at restart";
pub const GRAPHICS_HEADER: &str = "Graphics";
pub const FULLSCREEN_CHECK: &str = "fullscreen (borderless)";
pub const PRESENT_MODE_NOTE: &str = "present mode takes effect after restart";
/// Scaffold: config file path where edits persist on change.
pub const SAVED_ON_CHANGE: &str = "saved on change: {}";

// ---- Diagnostics (user-facing log: ring tab + orbiter-app.log) ----------

/// Launchpad tab label (counts appended by `menu::tab_label` when > 0);
/// doubles as the Esc-overlay button label (shared const by design).
pub const TAB_DIAGNOSTICS: &str = "Diagnostics";
/// Copy-all button: the exact tab text goes to the clipboard.
pub const COPY_LOG_BUTTON: &str = "Copy all";
/// Clears the in-memory ring (the file log keeps history).
pub const CLEAR_LOG_BUTTON: &str = "Clear";
/// Bottom note on the Diagnostics page (names the file so users can attach it).
pub const LOG_FILE_NOTE: &str = "also written to orbiter-app.log (config dir)";

// ---- Time panel (issue #38) ---------------------------------------------

/// Heading of the in-sim time modulation panel.
pub const TIME_PANEL_HEADER: &str = "time";
/// Pause/resume toggle button (pressed state shows the pause is active).
pub const TIME_PAUSE_BUTTON: &str = "pause";
/// Mission-clock row labels (MJD date line + MET since scenario load).
pub const TIME_MJD_LABEL: &str = "MJD";
pub const TIME_MET_LABEL: &str = "MET";
/// Footer hint of the time panel.
pub const TIME_PANEL_HINT: &str = "O closes | rate presets set direction";

// ---- HUD overlay + window ------------------------------------------------

/// Keybinding help line painted verbatim in the HUD (classic vocabulary;
/// re-exported as `hud::KEY_HELP`).
pub const KEY_HELP: &str = "T/G thr +/- | X cut | P/R/H pro/ret/hold | N ap cycle | B brake \
                            | U undock | K dock debug | L lights | [ ] warp | O time panel \
                            | F focus | F9 save \
                            | C pilot/look | WASD/arrows fly (pilot) cam (look) \
                            | Z/V roll (pilot) | Q/E zoom | wheel zoom \
                            | drag orbit (look) | Esc menu (quit here)";

/// OS window title.
pub const WINDOW_TITLE: &str = "orbiter-rs";

/// One-time startup hint painted in the HUD until the first key press
/// (launch UX: the four bindings a cold start actually needs).
pub const STARTUP_HINT: &str = "T/G thrust - arrows pitch (PILOT) - C camera mode - [ ] warp";

#[cfg(test)]
mod tests {
    use super::*;

    /// Every constant in the table as (value, name) — the dedupe audit
    /// below reads this list; add new constants in BOTH places.
    const TABLE: &[(&str, &str)] = &[
        (LAUNCHPAD_HEADER, "LAUNCHPAD_HEADER"),
        (FILTER_LABEL, "FILTER_LABEL"),
        (FILTER_HINT, "FILTER_HINT"),
        (NO_SCENARIOS, "NO_SCENARIOS"),
        (RUN_BUTTON, "RUN_BUTTON"),
        (SETTINGS_BUTTON, "SETTINGS_BUTTON"),
        (QUIT_BUTTON, "QUIT_BUTTON"),
        (MODULES_BUTTON, "MODULES_BUTTON"),
        (MENU_KEY_HINTS, "MENU_KEY_HINTS"),
        (TAB_MISSIONS, "TAB_MISSIONS"),
        (RESUME_LAST_BUTTON, "RESUME_LAST_BUTTON"),
        (SCENARIOS_DROP_HINT, "SCENARIOS_DROP_HINT"),
        (UI_SCALE_LABEL, "UI_SCALE_LABEL"),
        (RESET_SETTINGS_BUTTON, "RESET_SETTINGS_BUTTON"),
        (FIRST_RUN_HINT, "FIRST_RUN_HINT"),
        (KEYS_HEADER, "KEYS_HEADER"),
        (GAMEPAD_HEADER, "GAMEPAD_HEADER"),
        (NO_PAD_DETECTED, "NO_PAD_DETECTED"),
        (PADS_LINE, "PADS_LINE"),
        (CAM_PITCH_ACTION, "CAM_PITCH_ACTION"),
        (CAM_YAW_ACTION, "CAM_YAW_ACTION"),
        (CAM_ZOOM_OUT_ACTION, "CAM_ZOOM_OUT_ACTION"),
        (CAM_ZOOM_WHEEL_ACTION, "CAM_ZOOM_WHEEL_ACTION"),
        (CAM_ORBIT_ACTION, "CAM_ORBIT_ACTION"),
        (THROTTLE_UP_DOWN, "THROTTLE_UP_DOWN"),
        (ENGINE_CUTOFF_ACTION, "ENGINE_CUTOFF_ACTION"),
        (PRO_RET_HOLD_ACTION, "PRO_RET_HOLD_ACTION"),
        (WARP_SLOWER_FASTER, "WARP_SLOWER_FASTER"),
        (TIME_PANEL_ACTION, "TIME_PANEL_ACTION"),
        (FOCUS_NEXT_ACTION, "FOCUS_NEXT_ACTION"),
        (SAVE_SCENARIO_ACTION, "SAVE_SCENARIO_ACTION"),
        (MENU_OVERLAY_ACTION, "MENU_OVERLAY_ACTION"),
        (MODULES_ACTION, "MODULES_ACTION"),
        (QUIT_ACTION, "QUIT_ACTION"),
        (PAD_ROLL_ACTION, "PAD_ROLL_ACTION"),
        (PAD_PITCH_ACTION, "PAD_PITCH_ACTION"),
        (PAD_YAW_ACTION, "PAD_YAW_ACTION"),
        (PAD_THROTTLE_ANALOG_ACTION, "PAD_THROTTLE_ANALOG_ACTION"),
        (PAD_AP_CYCLE_ACTION, "PAD_AP_CYCLE_ACTION"),
        (PAD_CUTOFF_ACTION, "PAD_CUTOFF_ACTION"),
        (PAD_PROGRADE_ACTION, "PAD_PROGRADE_ACTION"),
        (PAD_BRAKE_ACTION, "PAD_BRAKE_ACTION"),
        (PAD_MENU_ACTION, "PAD_MENU_ACTION"),
        (ESC_MENU_HEADER, "ESC_MENU_HEADER"),
        (RESUME_BUTTON, "RESUME_BUTTON"),
        (SAVE_SCENARIO_BUTTON, "SAVE_SCENARIO_BUTTON"),
        (BACK_TO_MENU_BUTTON, "BACK_TO_MENU_BUTTON"),
        (ESC_KEY_HINTS, "ESC_KEY_HINTS"),
        (SETTINGS_HEADER, "SETTINGS_HEADER"),
        (SHOW_HUD_CHECK, "SHOW_HUD_CHECK"),
        (CAMERA_SPEED_PREFIX, "CAMERA_SPEED_PREFIX"),
        (CAMERA_SPEED_SUFFIX, "CAMERA_SPEED_SUFFIX"),
        (SAVE_DIR_LABEL, "SAVE_DIR_LABEL"),
        (SAVE_DIR_HINT, "SAVE_DIR_HINT"),
        (CLOSE_SETTINGS_BUTTON, "CLOSE_SETTINGS_BUTTON"),
        (MODULES_KEY_HINTS, "MODULES_KEY_HINTS"),
        (MODULES_EMPTY, "MODULES_EMPTY"),
        (MODULES_DISABLE_NOTE, "MODULES_DISABLE_NOTE"),
        (GRAPHICS_HEADER, "GRAPHICS_HEADER"),
        (FULLSCREEN_CHECK, "FULLSCREEN_CHECK"),
        (PRESENT_MODE_NOTE, "PRESENT_MODE_NOTE"),
        (SAVED_ON_CHANGE, "SAVED_ON_CHANGE"),
        (TAB_DIAGNOSTICS, "TAB_DIAGNOSTICS"),
        (COPY_LOG_BUTTON, "COPY_LOG_BUTTON"),
        (CLEAR_LOG_BUTTON, "CLEAR_LOG_BUTTON"),
        (LOG_FILE_NOTE, "LOG_FILE_NOTE"),
        (TIME_PANEL_HEADER, "TIME_PANEL_HEADER"),
        (TIME_PAUSE_BUTTON, "TIME_PAUSE_BUTTON"),
        (TIME_MJD_LABEL, "TIME_MJD_LABEL"),
        (TIME_MET_LABEL, "TIME_MET_LABEL"),
        (TIME_PANEL_HINT, "TIME_PANEL_HINT"),
        (KEY_HELP, "KEY_HELP"),
        (STARTUP_HINT, "STARTUP_HINT"),
        (WINDOW_TITLE, "WINDOW_TITLE"),
    ];

    /// Deliberate value collisions (same translated string, distinct roles).
    const DELIBERATE_SHARED: &[&str] = &[
        // The Esc-overlay and Launchpad buttons literally say "Settings",
        // same as the settings page heading.
        "SETTINGS_BUTTON == SETTINGS_HEADER: \"Settings\"",
    ];

    #[test]
    fn table_nonempty_no_duplicate_values() {
        assert!(TABLE.len() >= 40, "ui_text table must not be empty");
        let mut dupes: Vec<String> = Vec::new();
        for i in 0..TABLE.len() {
            assert!(!TABLE[i].0.is_empty(), "{} is empty", TABLE[i].1);
            for j in i + 1..TABLE.len() {
                if TABLE[i].0 == TABLE[j].0 {
                    dupes.push(format!("{} == {}", TABLE[i].1, TABLE[j].1));
                }
            }
        }
        assert_eq!(
            dupes.len(),
            DELIBERATE_SHARED.len(),
            "unexpected duplicate VALUES (document in DELIBERATE_SHARED or share one const): {dupes:?}"
        );
    }

    /// Classic-wording pins (issue #20 rename-drift guard): these exact
    /// strings are the historic Launchpad UI-fidelity wording.
    #[test]
    fn classic_wording_pinned() {
        assert_eq!(LAUNCHPAD_HEADER, "Launchpad");
        assert_eq!(RUN_BUTTON, "Run");
        assert_eq!(QUIT_BUTTON, "Quit");
        // Q-quit removed by user directive (Q is zoom now); the overlay's
        // Quit button is the only keyboard-free path out — hint re-pinned.
        assert_eq!(ESC_KEY_HINTS, "Esc = resume | Quit = the button below");
    }
}
