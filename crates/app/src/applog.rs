// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! User-facing diagnostics: a capped in-memory ring ([`AppLog`]) + an
//! append-only file log (`orbiter-app.log` next to `config.ini`, exe-dir
//! fallback) + a panic hook that records the last panic into both.
//!
//! Why: the Windows release build is `windows_subsystem="windows"` — no
//! console, stderr invisible. Every routed error must therefore reach the
//! file AND the menu's Diagnostics tab (copy-to-clipboard there). This
//! module ADDS to the existing `eprintln!` channel, it never replaces it.
//!
//! The ring + file live in globals so the panic hook (any thread) reaches
//! them; the pure [`AppLog`] struct itself is headless-testable
//! (tests/diagnostics.rs).

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// Ring capacity (entries); oldest is dropped first.
pub const CAP: usize = 2000;
/// Rotate the file log to `<name>.1` when it exceeds this at open.
pub const MAX_LOG_BYTES: u64 = 1024 * 1024;
/// File name inside the config dir.
pub const LOG_FILE: &str = "orbiter-app.log";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn tag(self) -> &'static str {
        match self {
            Level::Info => "INFO ",
            Level::Warn => "WARN ",
            Level::Error => "ERROR",
        }
    }
}

/// One ring entry: wall-clock UTC "MM-DD HH:MM:SS" + level + message.
#[derive(Clone, Debug)]
pub struct Entry {
    pub level: Level,
    pub time: String,
    pub msg: String,
}

impl Entry {
    /// Rendered line, exactly the form the file and the tab text use.
    pub fn line(&self) -> String {
        format!("[{}] {} {}", self.time, self.level.tag(), self.msg)
    }
}

/// Pure ring buffer; the copy-source text assembly ([`AppLog::text`]) is a
/// pure function so the clipboard itself never must be exercised headless.
#[derive(Default)]
pub struct AppLog {
    entries: VecDeque<Entry>,
}

impl AppLog {
    pub const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub fn push(&mut self, level: Level, time: String, msg: String) {
        if self.entries.len() >= CAP {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry { level, time, msg });
    }

    /// Full log as one text block, newest last — the single source for
    /// both the Diagnostics tab body and the Copy-all clipboard payload.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for e in &self.entries {
            s.push_str(&e.line());
            s.push('\n');
        }
        s
    }

    /// (errors, warnings) — drives the "Diagnostics (N)" tab label.
    pub fn counts(&self) -> (usize, usize) {
        let mut err = 0;
        let mut warn = 0;
        for e in &self.entries {
            match e.level {
                Level::Error => err += 1,
                Level::Warn => warn += 1,
                Level::Info => (),
            }
        }
        (err, warn)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Drop every entry (Copy/Clear button; the file log is untouched).
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

static RING: Mutex<AppLog> = Mutex::new(AppLog::new());
static FILE: Mutex<Option<File>> = Mutex::new(None);

/// Seconds since the Unix epoch (0 when the clock is before 1970).
fn epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// UTC "MM-DD HH:MM:SS" (month/day 1-based; same civil_from_days math as
/// `menu::format_mjd_utc`, pinned by a test).
pub fn now_utc(secs: u64) -> String {
    let sod = secs % 86400;
    let z = (secs / 86400) as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let _ = y; // year omitted from the stamp (same-run logs never span it)
    format!(
        "{m:02}-{d:02} {:02}:{:02}:{:02}",
        sod / 3600,
        (sod % 3600) / 60,
        sod % 60
    )
}

/// Append one entry to the ring AND the file log (flush per line).
pub fn log(level: Level, msg: impl Into<String>) {
    let e = Entry {
        level,
        time: now_utc(epoch_secs()),
        msg: msg.into(),
    };
    let line = e.line();
    if let Ok(mut g) = RING.lock() {
        g.push(e.level, e.time.clone(), e.msg.clone());
    }
    if let Ok(mut f) = FILE.lock() {
        if let Some(file) = f.as_mut() {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
        }
    }
}

pub fn info(msg: impl Into<String>) {
    log(Level::Info, msg);
}
pub fn warn(msg: impl Into<String>) {
    log(Level::Warn, msg);
}
pub fn error(msg: impl Into<String>) {
    log(Level::Error, msg);
}

/// Copy-source: the full ring as text (Diagnostics tab + Copy-all share it).
pub fn text() -> String {
    RING.lock().map(|g| g.text()).unwrap_or_default()
}

pub fn counts() -> (usize, usize) {
    RING.lock().map(|g| g.counts()).unwrap_or((0, 0))
}

/// Clear the ring (Diagnostics tab Clear button; the file keeps history).
pub fn clear() {
    if let Ok(mut g) = RING.lock() {
        g.entries.clear();
    }
}

/// Log dir = config dir (`Config::path()`'s parent), exe dir as fallback
/// (issue #35 packaged layout). `None` = nowhere to write, file log off.
pub fn log_dir() -> Option<PathBuf> {
    crate::config::Config::path()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .or_else(crate::paths::exe_dir)
}

/// Rotate `path` to `<path>.1` when it exceeds [`MAX_LOG_BYTES`].
pub fn rotate_if_big(path: &std::path::Path) {
    if fs::metadata(path)
        .map(|m| m.len() > MAX_LOG_BYTES)
        .unwrap_or(false)
    {
        let rot = path.with_file_name(format!("{LOG_FILE}.1"));
        let _ = fs::remove_file(&rot);
        let _ = fs::rename(path, rot);
    }
}

/// Open (append to) `orbiter-app.log` in [`log_dir`], rotating a >1 MiB
/// file first, and write the boot header (version, exe, args). Safe to
/// call once at startup; io failures degrade to no file log, never panic.
pub fn init_file_log() {
    let Some(dir) = log_dir() else { return };
    let _ = fs::create_dir_all(&dir);
    let path = dir.join(LOG_FILE);
    rotate_if_big(&path);
    match OpenOptions::new().create(true).append(true).open(&path) {
        Ok(f) => {
            if let Ok(mut g) = FILE.lock() {
                *g = Some(f);
            }
            let args: Vec<String> = std::env::args().collect();
            let exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "?".into());
            info(format!(
                "orbiter-app v{} | exe: {exe} | args: {}",
                env!("CARGO_PKG_VERSION"),
                args.join(" ")
            ));
            info(format!("log file: {}", path.display()));
        }
        Err(e) => eprintln!("warning: cannot open {}: {e}", path.display()),
    }
}

/// Record one panic (shared by the hook and the tests).
pub fn record_panic(msg: &str, loc: Option<String>) {
    match loc {
        Some(l) => error(format!("panic: {msg} at {l}")),
        None => error(format!("panic: {msg}")),
    }
}

/// Route panics into the ring + file (the only channel on the GUI build).
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|pi| {
        let msg = pi
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| pi.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic payload".to_string());
        record_panic(&msg, pi.location().map(|l| l.to_string()));
    }));
}
