// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Diagnostics (headless): the AppLog ring renders/copy-sources as text,
//! the file log opens next to `config.ini` (XDG override = temp dir) with
//! >1 MiB rotation, and the panic hook records the last panic. The clipboard
//! itself is NOT exercised here — the Copy-all button and the tab body
//! share `AppLog::text` (the copy-source), so pinning that string pins both.

use app::applog::{self, AppLog, Level, CAP};
use app::menu::{open_diagnostics, press_escape, tab_label, Tab, UiState};

fn line(level: Level, msg: &str) -> String {
    format!("[01-02 03:04:05] {} {msg}", level.tag())
}

#[test]
fn ring_renders_newest_last_and_evicts_oldest() {
    let mut log = AppLog::new();
    for i in 0..CAP + 5 {
        log.push(Level::Info, "01-02 03:04:05".into(), format!("entry {i}"));
    }
    assert_eq!(log.len(), CAP, "ring is capped");
    let text = log.text();
    assert!(!text.contains("entry 0\n"), "oldest evicted");
    assert!(text.contains("entry 5\n") && text.contains(&format!("entry {}", CAP + 4)));
    assert!(
        text.find("entry 5").unwrap() < text.find(&format!("entry {}", CAP + 4)).unwrap(),
        "newest last"
    );

    log.push(Level::Error, "01-02 03:04:05".into(), "boom".into());
    log.push(Level::Warn, "01-02 03:04:05".into(), "meh".into());
    // counts() scans the (capped) ring: the two fresh entries are in.
    let (err, warn) = log.counts();
    assert!(err >= 1 && warn >= 1);
    log.clear();
    assert!(log.is_empty() && log.text().is_empty());
}

#[test]
fn entry_line_format_is_the_single_render_and_copy_source() {
    let mut log = AppLog::new();
    log.push(
        Level::Warn,
        "01-02 03:04:05".into(),
        "texture missing".into(),
    );
    log.push(Level::Error, "01-02 03:04:05".into(), "panic: x".into());
    let text = log.text();
    assert_eq!(
        text,
        format!(
            "{}\n{}\n",
            line(Level::Warn, "texture missing"),
            line(Level::Error, "panic: x")
        ),
        "tab body == copy-all == file line format"
    );
    let (err, warn) = log.counts();
    assert_eq!((err, warn), (1, 1));
}

#[test]
fn tab_label_flags_nonzero_counts() {
    assert_eq!(tab_label("Diagnostics", 0, 0), "Diagnostics");
    assert_eq!(tab_label("Diagnostics", 1, 2), "Diagnostics (3)");
    assert_eq!(tab_label("Diagnostics", 0, 1), "Diagnostics (1)");
}

#[test]
fn diagnostics_states_route_through_the_esc_overlay() {
    // Esc overlay opens Diagnostics; Esc closes it back to the overlay.
    assert_eq!(
        open_diagnostics(UiState::SimEsc),
        (UiState::SimDiagnostics, UiState::SimEsc)
    );
    assert_eq!(
        press_escape(UiState::SimDiagnostics),
        (UiState::SimEsc, false)
    );
    assert!(UiState::SimDiagnostics.in_sim());
    // Tab strip order keeps Diagnostics last.
    assert_eq!(Tab::Diagnostics, app::menu::next_tab(Tab::Modules));
}

#[test]
fn now_utc_is_calendar_correct() {
    fn utc(y: u64, m: u32, d: u32, hh: u64, mm: u64, ss: u64) -> u64 {
        let days = (1970..y)
            .map(|yy| {
                if (yy % 4 == 0 && yy % 100 != 0) || yy % 400 == 0 {
                    366
                } else {
                    365
                }
            })
            .sum::<u64>();
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        let mdays = [
            31u64,
            if leap { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        let doy: u64 = mdays[..(m - 1) as usize].iter().sum();
        (days + doy + (d as u64 - 1)) * 86400 + hh * 3600 + mm * 60 + ss
    }
    assert_eq!(applog::now_utc(0), "01-01 00:00:00");
    // 2023-11-14 22:13:20 UTC (independent constant, cross-checked)
    assert_eq!(applog::now_utc(1_700_000_000), "11-14 22:13:20");
    // leap day 2024-02-29 12:00:00 UTC
    assert_eq!(
        applog::now_utc(utc(2024, 2, 29, 12, 0, 0)),
        "02-29 12:00:00"
    );
    // day/month boundary: 2024-03-01 00:00:00 UTC
    assert_eq!(applog::now_utc(utc(2024, 3, 1, 0, 0, 0)), "03-01 00:00:00");
}

#[test]
fn panic_helper_records_into_the_ring() {
    applog::record_panic("helper-boom-7", Some("app.rs:1:1".into()));
    let text = applog::text();
    assert!(
        text.contains("ERROR panic: helper-boom-7 at app.rs:1:1"),
        "panic entry missing: {text}"
    );
}

#[test]
fn panic_hook_captures_a_real_panic() {
    applog::install_panic_hook();
    let r = std::panic::catch_unwind(|| panic!("hook-boom-42"));
    assert!(r.is_err());
    let text = applog::text();
    assert!(
        text.contains("panic: hook-boom-42"),
        "hook entry missing: {text}"
    );
    assert!(text.contains("diagnostics.rs"), "location recorded: {text}");
}

/// One test owns the process env + global file so nothing races it:
/// XDG_CONFIG_HOME redirect, >1 MiB rotate-to-.1, header + per-line flush.
#[test]
fn file_log_rotates_and_appends_under_the_config_dir() {
    let dir = std::env::temp_dir().join(format!(
        "orbiter-diag-log-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let cfg = dir.join("orbiter-rs"); // Config::path()'s parent = log dir
    std::fs::create_dir_all(&cfg).unwrap();
    std::env::set_var("XDG_CONFIG_HOME", &dir);

    let log = cfg.join("orbiter-app.log");
    std::fs::write(&log, vec![b'x'; applog::MAX_LOG_BYTES as usize + 1]).unwrap();
    applog::init_file_log();
    assert!(
        cfg.join("orbiter-app.log.1").exists(),
        ">1 MiB log rotated to .1"
    );
    assert!(log.exists(), "fresh log opened");

    applog::error("file-log-marker-9");
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("orbiter-app v"), "boot header: {text}");
    assert!(text.contains("exe:"), "exe path in header: {text}");
    assert!(
        text.contains("ERROR file-log-marker-9"),
        "flushed per line: {text}"
    );
    drop(std::fs::remove_file(cfg.join("orbiter-app.log.1")));
    let _ = std::fs::remove_dir_all(&dir);
}
