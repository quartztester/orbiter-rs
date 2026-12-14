// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T36 user settings — pure key=value persistence, zero deps: the file
//! lives in the XDG config dir (`$XDG_CONFIG_HOME`, else `$HOME/.config`,
//! else none => settings are in-memory only) under `orbiter-rs/config.ini`.
//! Format: `key=value` per line, `#` comments and blank lines skipped,
//! unknown keys ignored (forward-compat), a structurally broken line or a
//! bad value for a known key makes the WHOLE file corrupt: callers get
//! `Err` and fall back to defaults (with one `eprintln` at load time).
//! All logic here is headless-testable (tests/config.rs).

use std::path::{Path, PathBuf};

/// Swapchain presentation choice persisted in `present_mode` (T36 graphics
/// settings). App maps: Vsync -> AutoVsync, Immediate -> Immediate,
/// Mailbox -> Mailbox (renderer falls back to AutoVsync when unsupported).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PresentChoice {
    #[default]
    Vsync,
    Immediate,
    Mailbox,
}

/// Persisted settings; defaults match the pre-T36 hard-coded behaviour.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// F9/overlay save target (None = directory of the loaded scenario).
    pub save_dir: Option<PathBuf>,
    /// Camera input multiplier (mouse-drag, wheel, key rotation).
    pub camera_speed: f64,
    /// Paint the top HUD strip + bottom-left MFD during the sim.
    pub show_hud: bool,
    /// T36 graphics: window size (None = CLI flag or 1280x720 default).
    pub resolution: Option<(u32, u32)>,
    /// T36 graphics: borderless fullscreen window.
    pub fullscreen: bool,
    /// T36 graphics: swapchain present mode (applied at renderer creation;
    /// the settings page labels it "takes effect after restart").
    pub present: PresentChoice,
    /// T45 (issue #1): raw pad deflections with |value| <= this read as 0
    /// (validated 0..1; see `pad_registry::axis_level`).
    pub gamepad_deadzone: f64,
    /// T45: response-curve exponent, 1.0 = linear, >1 sharper near centre
    /// (validated > 0; see `pad_registry::axis_level`).
    pub gamepad_sensitivity: f64,
    /// Issue #35 slice 2: egui UI zoom multiplier on top of the OS scale
    /// factor (Ctrl+MouseWheel adjusts live, persisted). Validated to
    /// egui's own clamp range 0.25..=4.0 so a wheel-set value never
    /// round-trips as corrupt.
    pub ui_zoom: f64,
    /// Issue #35 slice 3: last scenario successfully loaded (menu Run,
    /// Resume or CLI boot). "Resume last flight" pins it on the Launchpad.
    pub last_scenario: Option<PathBuf>,
    /// Issue #35 slice 3: show the "Esc = Menu" how-to line in the sim
    /// until the user opens the Esc overlay once (then persisted false).
    pub first_run_help: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            save_dir: None,
            camera_speed: 1.0,
            show_hud: true,
            resolution: None,
            fullscreen: false,
            present: PresentChoice::default(),
            gamepad_deadzone: 0.12,
            gamepad_sensitivity: 1.0,
            ui_zoom: 1.0,
            last_scenario: None,
            first_run_help: true,
        }
    }
}

impl Config {
    /// Reset every setting to its default, EXCEPT `first_run_help`: a
    /// user who already saw the first-run hint is not a first-timer
    /// again (Launchpad "Reset settings to defaults" button).
    pub fn reset(&mut self) {
        let help = self.first_run_help;
        *self = Config::default();
        self.first_run_help = help;
    }
}

impl Config {
    /// Parse file text. `Err(reason)` = corrupt file (caller: defaults +
    /// one eprintln). Unknown keys are ignored, never corrupt.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut c = Config::default();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let corrupt = |why: &str| format!("line {}: {why}", i + 1);
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| corrupt("expected key=value"))?;
            if k.trim().is_empty() {
                return Err(corrupt("empty key name"));
            }
            match k.trim() {
                "save_dir" => {
                    let v = v.trim();
                    c.save_dir = (!v.is_empty()).then(|| PathBuf::from(v));
                }
                "camera_speed" => {
                    let f: f64 = v.trim().parse().map_err(|_| corrupt("bad camera_speed"))?;
                    if !(f.is_finite() && f > 0.0) {
                        return Err(corrupt("camera_speed must be > 0"));
                    }
                    c.camera_speed = f;
                }
                "show_hud" => {
                    c.show_hud = match v.trim().to_ascii_lowercase().as_str() {
                        "true" => true,
                        "false" => false,
                        _ => return Err(corrupt("show_hud must be true/false")),
                    };
                }
                "resolution" => {
                    let (w, h) = v
                        .trim()
                        .split_once(['x', 'X'])
                        .ok_or_else(|| corrupt("resolution must be WxH"))?;
                    let w: u32 = w
                        .trim()
                        .parse()
                        .map_err(|_| corrupt("bad resolution width"))?;
                    let h: u32 = h
                        .trim()
                        .parse()
                        .map_err(|_| corrupt("bad resolution height"))?;
                    if w == 0 || h == 0 {
                        return Err(corrupt("resolution must be > 0"));
                    }
                    c.resolution = Some((w, h));
                }
                "fullscreen" => {
                    c.fullscreen = match v.trim().to_ascii_lowercase().as_str() {
                        "true" => true,
                        "false" => false,
                        _ => return Err(corrupt("fullscreen must be true/false")),
                    };
                }
                "present_mode" => {
                    c.present = match v.trim().to_ascii_lowercase().as_str() {
                        "vsync" => PresentChoice::Vsync,
                        "immediate" => PresentChoice::Immediate,
                        "mailbox" => PresentChoice::Mailbox,
                        _ => return Err(corrupt("present_mode: vsync|immediate|mailbox")),
                    };
                }
                "gamepad_deadzone" => {
                    let f: f64 = v
                        .trim()
                        .parse()
                        .map_err(|_| corrupt("bad gamepad_deadzone"))?;
                    if !(f.is_finite() && (0.0..1.0).contains(&f)) {
                        return Err(corrupt("gamepad_deadzone must be in 0..1"));
                    }
                    c.gamepad_deadzone = f;
                }
                "gamepad_sensitivity" => {
                    let f: f64 = v
                        .trim()
                        .parse()
                        .map_err(|_| corrupt("bad gamepad_sensitivity"))?;
                    if !(f.is_finite() && f > 0.0) {
                        return Err(corrupt("gamepad_sensitivity must be > 0"));
                    }
                    c.gamepad_sensitivity = f;
                }
                "ui_zoom" => {
                    let f: f64 = v.trim().parse().map_err(|_| corrupt("bad ui_zoom"))?;
                    // Range mirrors egui::context MIN/MAX_ZOOM_FACTOR.
                    if !(f.is_finite() && (0.25..=4.0).contains(&f)) {
                        return Err(corrupt("ui_zoom must be in 0.25..=4"));
                    }
                    c.ui_zoom = f;
                }
                "last_scenario" => {
                    let v = v.trim();
                    c.last_scenario = (!v.is_empty()).then(|| PathBuf::from(v));
                }
                "first_run_help" => {
                    c.first_run_help = match v.trim().to_ascii_lowercase().as_str() {
                        "true" => true,
                        "false" => false,
                        _ => return Err(corrupt("first_run_help must be true/false")),
                    };
                }
                _ => (), // unknown key: ignored on purpose
            }
        }
        Ok(c)
    }

    /// Serialise back to file text (round-trips through [`Config::parse`]).
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        if let Some(d) = &self.save_dir {
            s.push_str(&format!("save_dir={}\n", d.display()));
        }
        s.push_str(&format!("camera_speed={}\n", self.camera_speed));
        s.push_str(&format!("show_hud={}\n", self.show_hud));
        if let Some((w, h)) = self.resolution {
            s.push_str(&format!("resolution={w}x{h}\n"));
        }
        s.push_str(&format!("fullscreen={}\n", self.fullscreen));
        s.push_str(&format!(
            "present_mode={}\n",
            match self.present {
                PresentChoice::Vsync => "vsync",
                PresentChoice::Immediate => "immediate",
                PresentChoice::Mailbox => "mailbox",
            }
        ));
        s.push_str(&format!("gamepad_deadzone={}\n", self.gamepad_deadzone));
        s.push_str(&format!(
            "gamepad_sensitivity={}\n",
            self.gamepad_sensitivity
        ));
        s.push_str(&format!("ui_zoom={:.3}\n", self.ui_zoom));
        if let Some(p) = &self.last_scenario {
            s.push_str(&format!("last_scenario={}\n", p.display()));
        }
        s.push_str(&format!("first_run_help={}\n", self.first_run_help));
        s
    }

    /// `<config home>/orbiter-rs/config.ini`, `None` when no config home.
    /// Order: `$XDG_CONFIG_HOME`, then Windows conventions (`%APPDATA%`,
    /// else `%USERPROFILE%\AppData\Roaming`) — a double-clicked Windows exe
    /// has NO `HOME` env, so the old HOME-only fallback made `path()` None:
    /// settings silently never saved and always reloaded defaults (issue
    /// #35 "settings don't persist").
    pub fn path() -> Option<PathBuf> {
        let root = match std::env::var_os("XDG_CONFIG_HOME") {
            Some(v) if !v.is_empty() => Some(PathBuf::from(v)),
            _ => std::env::var_os("APPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("USERPROFILE")
                        .filter(|v| !v.is_empty())
                        .map(|u| Path::new(&u).join("AppData").join("Roaming"))
                })
                .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config"))),
        }?;
        Some(root.join("orbiter-rs").join("config.ini"))
    }

    /// Load from `path`; corrupt/missing value parts never panic: a
    /// missing file is plain defaults, a corrupt file is defaults plus
    /// this one eprintln (task contract) + one AppLog entry.
    pub fn load_from(path: &Path) -> Config {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).unwrap_or_else(|e| {
                let msg = format!("bad config {}: {e}; using defaults", path.display());
                crate::applog::error(&msg);
                eprintln!("warning: {msg}");
                Config::default()
            }),
            Err(_) => Config::default(),
        }
    }

    /// Parse + write, creating the parent directory. `Err(msg)` = io error
    /// (also recorded in the AppLog — config errors must survive headless).
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let io = (|| -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, self.to_text())
        })();
        match io {
            Ok(()) => Ok(()),
            Err(e) => {
                let msg = format!("config save {}: {e}", path.display());
                crate::applog::error(&msg);
                Err(msg)
            }
        }
    }

    /// Convenience over [`Config::path`]: load (defaults when no path).
    pub fn load() -> Config {
        Self::path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    /// Convenience over [`Config::path`]: save (no-op Ok when no path).
    pub fn save(&self) -> Result<(), String> {
        match Self::path() {
            Some(p) => self.save_to(&p),
            None => Ok(()),
        }
    }
}
