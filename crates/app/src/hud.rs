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
pub fn summarize(name: &str, scenario: &scn::Scenario, eph: &ephem::Ephemeris) -> ScenarioSummary {
    ScenarioSummary {
        name: name.to_string(),
        vessels: scenario.vessels.iter().map(|v| v.name.clone()).collect(),
        focus: scenario.focus.as_ref().and_then(|f| f.ship.clone()),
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
}

impl Hud {
    pub fn new(summary: ScenarioSummary) -> Self {
        let focused = summary.focus.clone();
        Hud {
            fps: 0.0,
            summary,
            focused,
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
        vec![
            format!(
                "{} | focus {} | fps {:.0}",
                s.name,
                self.focused.as_deref().unwrap_or("-"),
                self.fps
            ),
            format!(
                "bodies {} | vessels [{}]",
                s.body_count,
                s.vessels.join(", ")
            ),
        ]
    }
}
