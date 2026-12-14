// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T36 settings file: hand-rolled key=value parse/serialize round-trip,
//! unknown-key tolerance, corrupt-file fallback, and save/load through an
//! explicit path (XDG resolution itself is `Config::path`, environment-only
//! sugar). Temp dirs are PID-suffixed.

use app::config::Config;
use std::path::PathBuf;

fn temp_scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orbiter-app-cfg-{}-{}", tag, std::process::id()));
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

#[test]
fn roundtrip_preserves_every_field() {
    let c = Config {
        save_dir: Some(PathBuf::from("/tmp/saves-here")),
        camera_speed: 2.5,
        show_hud: false,
        resolution: Some((1920, 1080)),
        fullscreen: true,
        present: app::config::PresentChoice::Mailbox,
        gamepad_deadzone: 0.2,
        gamepad_sensitivity: 1.75,
        ui_zoom: 1.25,
        last_scenario: Some(PathBuf::from("/tmp/last flight.scn")),
        first_run_help: false,
    };
    let back = Config::parse(&c.to_text()).expect("own output parses");
    assert_eq!(back, c);
    // None save_dir round-trips as None (key simply absent)
    let d = Config {
        save_dir: None,
        ..Default::default()
    };
    assert_eq!(Config::parse(&d.to_text()).unwrap(), d);
}

#[test]
fn unknown_keys_and_comments_are_ignored() {
    let text = "# T36 test\nvolume=11\nshow_hud=false\n# trailing comment\n";
    let c = Config::parse(text).expect("unknown key never corrupt");
    assert!(!c.show_hud);
    assert_eq!(c.camera_speed, 1.0);
}

#[test]
fn corrupt_files_reject_and_load_to_defaults() {
    for bad in [
        "show_hud",
        "camera_speed=fast",
        "show_hud=maybe",
        "=orphan",
        "resolution=wide",
        "resolution=1920x0",
        "present_mode=tear",
        "fullscreen=yes",
    ] {
        assert!(Config::parse(bad).is_err(), "must reject {bad:?}");
    }
    let dir = temp_scratch("corrupt");
    let p = dir.join("config.ini");
    std::fs::write(&p, "camera_speed=1\nthis line has no equals\n").unwrap();
    // corrupt file => defaults (and one warning eprintln from load_from)
    assert_eq!(Config::load_from(&p), Config::default());
    // missing file => plain defaults
    assert_eq!(
        Config::load_from(&dir.join("absent.ini")),
        Config::default()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_to_creates_parents_and_reloads() {
    let dir = temp_scratch("save");
    let p = dir.join("nested/deeper/orbiter-rs/config.ini");
    let c = Config {
        save_dir: Some(dir.clone()),
        camera_speed: 0.5,
        show_hud: true,
        ..Default::default()
    };
    c.save_to(&p).expect("save ok");
    assert_eq!(Config::load_from(&p), c);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ui_zoom_key_round_trips_and_validates() {
    let c = Config::parse("ui_zoom=1.250\n").expect("ui_zoom parses");
    assert_eq!(c.ui_zoom, 1.25);
    assert_eq!(Config::parse(&c.to_text()).unwrap(), c);
    for bad in [
        "ui_zoom=0",
        "ui_zoom=4.5",
        "ui_zoom=abc",
        "ui_zoom=nan",
        "ui_zoom=-1",
    ] {
        assert!(Config::parse(bad).is_err(), "must reject {bad:?}");
    }
    assert_eq!(Config::default().ui_zoom, 1.0);
}

#[test]
fn graphics_keys_round_trip_and_parse() {
    let c = Config::parse("resolution=1600x900\nfullscreen=true\npresent_mode=immediate\n")
        .expect("graphics keys");
    assert_eq!(c.resolution, Some((1600, 900)));
    assert!(c.fullscreen);
    assert_eq!(c.present, app::config::PresentChoice::Immediate);
    assert_eq!(Config::parse(&c.to_text()).unwrap(), c);
}

#[test]
fn xdg_path_prefers_env_var() {
    // Config::path honours XDG_CONFIG_HOME when set non-empty. Shares the
    // env_guard with the Windows-home tests (process-wide env, parallel
    // threads).
    let _g = env_guard::LOCK.lock().unwrap();
    std::env::set_var("XDG_CONFIG_HOME", "/xdg-probe-root");
    let p = Config::path().expect("path");
    assert_eq!(p, PathBuf::from("/xdg-probe-root/orbiter-rs/config.ini"));
    std::env::remove_var("XDG_CONFIG_HOME");
}

// ---- Issue #35 slice 3: last flight / first-run hint / reset ------------

#[test]
fn last_scenario_and_first_run_help_round_trip() {
    let c = Config::parse("last_scenario=/s/STS 61G/Atlantis.scn\nfirst_run_help=false\n")
        .expect("slice 3 keys");
    assert_eq!(
        c.last_scenario,
        Some(PathBuf::from("/s/STS 61G/Atlantis.scn"))
    );
    assert!(!c.first_run_help);
    assert_eq!(Config::parse(&c.to_text()).unwrap(), c);
    // Empty value = no last flight (None), key simply means "nothing yet".
    let d = Config::parse("last_scenario=\n").unwrap();
    assert_eq!(d.last_scenario, None);
    assert!(
        Config::default().first_run_help,
        "hint shows on a fresh install"
    );
    assert!(
        Config::parse("first_run_help=yes").is_err(),
        "bool is strict"
    );
}

#[test]
fn reset_restores_defaults_but_keeps_seen_hint() {
    let mut c = Config {
        save_dir: Some(PathBuf::from("/tmp/saves")),
        camera_speed: 3.0,
        show_hud: false,
        resolution: Some((3840, 2160)),
        fullscreen: true,
        present: app::config::PresentChoice::Immediate,
        gamepad_deadzone: 0.4,
        gamepad_sensitivity: 2.5,
        ui_zoom: 2.0,
        last_scenario: Some(PathBuf::from("/s/last.scn")),
        first_run_help: false,
    };
    c.reset();
    assert_eq!(
        c,
        Config {
            first_run_help: false,
            ..Config::default()
        }
    );
    // A user who has not seen the hint yet still gets it after a reset.
    let mut d = Config::default();
    d.camera_speed = 9.0;
    d.reset();
    assert!(d.first_run_help);
    assert_eq!(d, Config::default());
}

// ---- Issue #35: "settings don't persist" (Windows double-click) ----------

/// Serialize the tests that mutate the process-wide config-home env vars
/// (cargo runs tests in one process on many threads).
#[cfg(test)]
mod env_guard {
    use std::sync::Mutex;
    pub static LOCK: Mutex<()> = Mutex::new(());
}

#[test]
fn windows_double_click_home_fallback() {
    // Double-clicked orbiter-app.exe has NO XDG_CONFIG_HOME and NO HOME;
    // old Config::path() then returned None and save() silently skipped
    // writing -> every setting reloaded as default. %APPDATA% is the
    // Windows convention and must be honoured (USERPROFILE as backstop).
    let _g = env_guard::LOCK.lock().unwrap();
    let dir = temp_scratch("win-home");
    let old = [
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("APPDATA"),
        std::env::var_os("USERPROFILE"),
    ];
    std::env::remove_var("XDG_CONFIG_HOME");
    std::env::set_var("APPDATA", &dir);
    std::env::remove_var("USERPROFILE");
    let p = Config::path().expect("APPDATA-based path");
    assert_eq!(p, dir.join("orbiter-rs").join("config.ini"));
    std::env::remove_var("APPDATA");
    std::env::set_var("USERPROFILE", &dir);
    let p2 = Config::path().expect("USERPROFILE-based path");
    assert_eq!(
        p2,
        dir.join("AppData")
            .join("Roaming")
            .join("orbiter-rs")
            .join("config.ini")
    );
    for k in ["XDG_CONFIG_HOME", "APPDATA", "USERPROFILE"] {
        std::env::remove_var(k);
    }
    for (k, v) in [
        ("XDG_CONFIG_HOME", &old[0]),
        ("APPDATA", &old[1]),
        ("USERPROFILE", &old[2]),
    ] {
        if let Some(v) = v {
            std::env::set_var(k, v);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ui_button_edits_persist_through_config_home_paths() {
    // The exact persistence chain of the Settings-tab widgets and the
    // +/- / Reset buttons: mutate the live Config -> dirty-mirror `save()`
    // -> next boot `Config::load()` sees the values (issue #35 "settings
    // don't save").
    let _g = env_guard::LOCK.lock().unwrap();
    let dir = temp_scratch("ui-path");
    let old_xdg = std::env::var_os("XDG_CONFIG_HOME");
    std::env::set_var("XDG_CONFIG_HOME", &dir);
    // +/- button -> zoom mirror -> save
    let mut c = Config::load();
    c.ui_zoom = 1.35;
    c.show_hud = false;
    c.camera_speed = 2.25;
    c.last_scenario = Some(dir.join("Scenarios/Missions/demo.scn"));
    c.save().expect("save via Config::path");
    let file = dir.join("orbiter-rs").join("config.ini");
    assert!(file.is_file(), "config.ini must land in the config home");
    let back = Config::load();
    assert_eq!(back, c, "boot reload must see every button edit");
    // Reset button: reset() + save() persists defaults.
    let mut c = Config::load();
    c.reset();
    c.save().unwrap();
    let back = Config::load();
    assert_eq!(back.ui_zoom, 1.0);
    assert!(back.last_scenario.is_none());
    assert!(back.show_hud);
    if let Some(v) = old_xdg {
        std::env::set_var("XDG_CONFIG_HOME", v);
    } else {
        std::env::remove_var("XDG_CONFIG_HOME");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
