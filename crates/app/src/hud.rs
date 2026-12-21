// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! M5 HUD state — pure data, no rendering: a [`ScenarioSummary`] derived
//! from a parsed scenario plus the body registry, an fps EMA, and the
//! text lines the overlay paints. Headless-testable by construction
//! (tests/hud.rs pins exact names/counts on the upstream ISS fixture).

/// Exponential-moving-average weight per frame (fps readout smoothing).
pub const FPS_ALPHA: f64 = 0.1;

/// Static facts about the loaded scenario (names + counts, verbatim).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioSummary {
    /// Display name (usually the scenario file stem).
    pub name: String,
    /// Vessel names in scenario order.
    pub vessels: Vec<String>,
    /// Focus ship name, if the scenario has one.
    pub focus: Option<String>,
    /// Bodies in the ephemeris registry.
    pub body_count: usize,
}

/// Summarise a scenario against the Sol registry.
///
/// Issue #4 null-focus guard: a `FOCUS Ship` naming a vessel that is not in
/// the scenario is dropped here (focus = None). Upstream Orbiter 14 crashes
/// on such a scenario (fix PR 761 refuses the save with a message); OUR
/// decision is to treat a dangling focus as unfocused: the HUD shows the
/// no-vessel state and saves omit the FOCUS block entirely. All downstream
/// consumers (startup camera, F9 save focus, HUD) read focus only through
/// here, so this single filter makes every boot path null-focus-safe.
pub fn summarize(name: &str, scenario: &scn::Scenario, eph: &ephem::Ephemeris) -> ScenarioSummary {
    ScenarioSummary {
        name: name.to_string(),
        vessels: scenario.vessels.iter().map(|v| v.name.clone()).collect(),
        focus: scenario
            .focus
            .as_ref()
            .and_then(|f| f.ship.as_deref())
            .filter(|ship| scenario.vessels.iter().any(|v| v.name == *ship))
            .map(str::to_string),
        body_count: eph.system.bodies.len(),
    }
}

/// Live HUD state: smoothed fps + the focused vessel + the scenario summary.
#[derive(Clone, Debug)]
pub struct Hud {
    /// Exponential moving average of instantaneous fps (1/dt).
    pub fps: f64,
    pub summary: ScenarioSummary,
    pub focused: Option<String>,
    /// Focus altitude above its primary's surface [km] (None = no vessel).
    pub alt_km: Option<f64>,
    /// Focus speed relative to its primary [km/s]; surface-relative while
    /// the focus sim is at surface altitude (LIVEQA-5, see
    /// `app::hud_speed_km_s`).
    pub speed_km_s: Option<f64>,
    /// Secondary inertial speed [km/s], painted next to `speed_km_s` only
    /// while that one is surface-relative (LIVEQA-5). None = orbital
    /// regime / no vessel (line 2 renders exactly as before).
    pub ins_km_s: Option<f64>,
    /// Time-warp factor (sim s per real s), 1..1000.
    pub warp: f64,
    /// Focus-vessel flight telemetry from `VesselSim` (T20; None = no sim).
    pub flight: Option<FlightReadout>,
    /// T43 (issue #3) AP readout: the focused vessel's autopilot label
    /// (e.g. `"ALT HOLD tgt 2000 m"`), painted as one `AP …` line in the
    /// classic NAV vocabulary. `None` = AP off (line omitted).
    pub ap: Option<String>,
    /// T25 orbit readout: classical elements of the focus vessel's state
    /// around its primary (`physics::orbital::kepler_elements`, mu/radius
    /// from `VesselSim::primary` — bridge-seeded from the planetary
    /// registry). None = no vessel / unbound state.
    pub orbit: Option<physics::orbital::OrbitalElements>,
    /// T44 (issue #5): one-shot status line (docking capture/reject/
    /// undock events). `None` = line omitted; the app replaces it only on
    /// event transitions, so a steady reject does not spam.
    pub notice: Option<String>,
    /// T45 (issue #1): active gamepad label (e.g. `"PAD 1"`), painted as a
    /// `PAD <name>` line in the classic neutral vocabulary. `None` = no
    /// pad connected (line omitted, pinned lines[0..3] never shift).
    pub pad: Option<String>,
    /// Pilot/Look input mode tag appended to the top status line (`[PILOT]`
    /// / `[LOOK]`); mirrors `controls::Controls::mode` every frame.
    pub pilot: bool,
    /// Startup key-hint line, painted above `KEY_HELP` until the first key
    /// press dismisses it (issue: launch UX — the bindings must be visible
    /// before the first flight). `false` default: `Hud::new` stays inert
    /// (headless tests pin the line set); `build_scene` opts the game in.
    pub hint: bool,
    /// PILOT-only attitude readout (pitch, heading [deg], primary-local
    /// frame): numeric feedback for the attitude arrows, which the chase
    /// cam otherwise hides (the whole frame rotates with the hull).
    pub att_deg: Option<(f64, f64)>,
}

/// Keybinding help line painted verbatim — must mirror `app::key_action`
/// exactly (T36 rule: never show bindings the code does not implement).
/// Value owned by [`crate::ui_text`] (issue #20 string table); re-exported
/// here because the HUD overlay is its rendering site.
pub const KEY_HELP: &str = crate::ui_text::KEY_HELP;

/// Live flight telemetry for the focus vessel (T20; filled by
/// `input::readout`, painted by [`Hud::lines`]).
#[derive(Clone, Debug, PartialEq)]
pub struct FlightReadout {
    /// Altitude above the primary body surface [m].
    pub alt_m: f64,
    /// Speed in the primary frame [m/s].
    pub vel_ms: f64,
    /// Main-engine throttle, percent.
    pub throttle_pct: f64,
    /// Attitude mode label (PROGRADE / RCS-MANUAL / ...).
    pub mode: String,
    /// Current time-warp step [s/step].
    pub warp_dt: f64,
    /// Mission clock, MJD.
    pub mjd: f64,
}

impl Hud {
    pub fn new(summary: ScenarioSummary) -> Self {
        let focused = summary.focus.clone();
        Hud {
            fps: 0.0,
            summary,
            focused,
            alt_km: None,
            speed_km_s: None,
            ins_km_s: None,
            warp: 1.0,
            flight: None,
            hint: false,
            att_deg: None,
            ap: None,
            orbit: None,
            notice: None,
            pad: None,
            pilot: true,
        }
    }

    /// Fold one frame time into the fps EMA (`dt` in seconds; <=0 ignored).
    pub fn frame(&mut self, dt: f64) {
        if dt.is_finite() && dt > 0.0 {
            self.fps += FPS_ALPHA * (1.0 / dt - self.fps);
        }
    }

    /// Overlay text lines, top panel order.
    pub fn lines(&self) -> Vec<String> {
        let s = &self.summary;
        let mut v = vec![
            format!(
                "{} | focus {} | fps {:.0} | [{}]",
                s.name,
                self.focused.as_deref().unwrap_or("-"),
                self.fps,
                if self.pilot { "PILOT" } else { "LOOK" }
            ),
            format!(
                "bodies {} | vessels [{}]",
                s.body_count,
                s.vessels.join(", ")
            ),
            format!(
                "alt {} km | vel {} km/s{} | warp {:.0}x",
                self.alt_km.map_or("-".into(), |v| format!("{v:.1}")),
                self.speed_km_s.map_or("-".into(), |v| format!("{v:.3}")),
                // LIVEQA-5: inertial speed as secondary while the primary
                // readout is surface-relative (empty string elsewhere).
                self.ins_km_s
                    .map_or(String::new(), |v| format!(" (ins {v:.3})")),
                self.warp
            ),
        ];
        // T20: throttle/mode/warp-dt/mission-clock line + on-screen key map.
        if let Some(f) = &self.flight {
            v.push(format!(
                "thr {:.0}% | {} | warp {:.1} s/step | mjd {:.5}",
                f.throttle_pct, f.mode, f.warp_dt, f.mjd
            ));
        }
        // T43: one AP readout line, appended after the flight line so the
        // pinned lines[0..3] indices keep their meaning.
        if let Some(label) = &self.ap {
            v.push(format!("AP {label}"));
        }
        // T25: orbit apses + eccentricity (appended after the T20 lines so
        // the pinned lines[0..3] exact-match tests keep their indices).
        if let Some(o) = &self.orbit {
            v.push(format!(
                "apo {:.0} km / per {:.0} km  e {:.3}",
                o.apoapsis_alt / 1.0e3,
                o.periapsis_alt / 1.0e3,
                o.eccentricity
            ));
        }
        // T44: one-shot docking status (capture / reject reason / undock),
        // appended last so the pinned lines[0..3] keep their indices.
        if let Some(n) = &self.notice {
            v.push(n.clone());
        }
        // T45: active gamepad tag, appended after the pinned lines.
        if let Some(p) = &self.pad {
            v.push(p.clone());
        }
        // Issue #38: non-forward time-flow state (paused / reverse /
        // sub-1x) as its own line — appended here so the pinned
        // lines[0..3] keep their indices, and only when it says something
        // the `warp {:.0}x` scaffold in lines[2] cannot (it rounds those
        // rates to `0x`/`-0x`).
        if let Some(t) = crate::controls::warp_state_label(self.warp) {
            v.push(t);
        }
        // Launch-hint line: painted only while undismissed, directly above
        // the full key map so the two read as intro + reference.
        if self.hint {
            v.push(crate::ui_text::STARTUP_HINT.to_string());
        }
        v.push(KEY_HELP.to_string());
        v
    }

    /// T25 MFD v0 text block (bottom-left panel): full element set +
    /// attitude mode + warp. Pure strings, painted verbatim by app.rs.
    pub fn mfd_lines(&self) -> Vec<String> {
        let mode = self.flight.as_ref().map(|f| f.mode.as_str()).unwrap_or("-");
        let mut v = vec![format!(
            "MFD  focus {}  |  {}  |  warp {:.0}x",
            self.focused.as_deref().unwrap_or("-"),
            mode,
            self.warp
        )];
        // PILOT-only persistent attitude line (issue: the chase cam rotates
        // with the hull, so arrow presses look like "just the camera"; this
        // gives numeric vessel-rotation feedback). Inserted right after the
        // header so the orbit block keeps its relative order.
        if self.pilot {
            if let Some((pit, hdg)) = self.att_deg {
                v.insert(1, format!("att pit {pit:+.1}\u{b0} | hdg {hdg:05.1}\u{b0}"));
            }
        }
        match &self.orbit {
            Some(o) => {
                v.push(format!(
                    "a {:.0} km | e {:.4} | T {:.0} s",
                    o.semi_major_axis / 1.0e3,
                    o.eccentricity,
                    o.period
                ));
                v.push(format!(
                    "i {:.2}° | raan {:.2}° | argp {:.2}°",
                    o.inclination.to_degrees(),
                    o.raan.to_degrees(),
                    o.arg_periapsis.to_degrees()
                ));
                v.push(format!("nu {:.2}°", o.true_anomaly.to_degrees()));
                v.push(format!(
                    "apo {:.0} km | per {:.0} km",
                    o.apoapsis_alt / 1.0e3,
                    o.periapsis_alt / 1.0e3
                ));
                v.push(format!("eps {:.3e} J/kg", o.specific_energy));
            }
            None => v.push("orbit: -".to_string()),
        }
        v
    }
}
