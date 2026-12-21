// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T20b flight/camera controls — pure state, zero winit/wgpu, like
//! [`crate::camera`]: `app.rs` maps winit keys to [`KeyAction`]s and wheel /
//! motion to [`Event`]s; [`classify`] turns an event into an [`Effect`];
//! [`Controls::apply`] folds the flight-state effects (throttle, warp) and
//! returns a [`Command`] for everything the app loop must act on (camera
//! event, attitude set, focus cycle, quit). All clamping lives here, so the
//! binding semantics are unit-tested headless (tests/controls.rs).

use crate::camera;

/// Throttle step per T/G press (Orbiter convention).
pub const THROTTLE_STEP: f64 = 0.25;
/// T45 (issue #1): full-deflection pad throttle-axis ramp rate
/// (fraction of full throttle per second of held deflection).
pub const PAD_THROTTLE_RATE: f64 = 0.5;
/// Time-warp limits: 1x (real time) .. 1000x.
pub const WARP_MIN: f64 = 1.0;
pub const WARP_MAX: f64 = 1000.0;
/// Per-press warp multiplier (`]`) and its inverse (`[`).
pub const WARP_FACTOR: f64 = 2.0;
/// Issue #38: rate presets offered by the time panel (Orbiter's F1-F4
/// 0.1/0.2/0.5 plus the classic decades, up to 10000x). The panel can set
/// any preset forward OR reverse (negated); the keyboard `[`/`]` stepping
/// keeps its own 1..1000 band above.
pub const WARP_PRESETS: &[f64] = &[0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 100.0, 1000.0, 10000.0];
/// Issue #38: clamp band for panel-picked rates (magnitude).
pub const PANEL_WARP_MIN: f64 = 0.1;
pub const PANEL_WARP_MAX: f64 = 10000.0;

/// Pilot/Look input mode (Pilot is the default: WASD/arrows fly the focus
/// vessel through the SAME RCS torque latch as the gamepad; Look is the
/// classic free orbit camera). C toggles (`KeyAction::PilotToggle`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Pilot,
    Look,
}

impl Default for Mode {
    fn default() -> Self {
        Mode::Pilot
    }
}

/// Logical key press (winit-free; `app.rs::key_action` maps physical keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    // camera (arrows + WASD, Q/E zoom) — in Pilot mode these same keys fly
    // the vessel (attitude torque), see `classify`
    YawLeft,
    YawRight,
    PitchUp,
    PitchDown,
    ZoomIn,
    ZoomOut,
    /// Pilot-mode roll on body +Z (RCS torque axis; Look mode: no-op).
    RollLeft,
    RollRight,
    /// C: toggle Pilot/Look input mode.
    PilotToggle,
    // flight
    ThrottleUp,
    ThrottleDown,
    Cutoff,
    AttitudePrograde,
    AttitudeRetrograde,
    AttitudeHold,
    WarpSlower,
    WarpFaster,
    FocusNext,
    /// T43 (issue #3): cycle the DG autopilot mode set on the focus
    /// vessel (`N`; upstream's A/E/S/D/Q/W AP zone is fully taken here
    /// by the camera WASD + Q-quit + E-zoom, so one cycle key stands in
    /// — see `app::key_action` docs).
    ApCycle,
    /// T43: toggle the parking brake (`B`; upstream DG binds `B` to the
    /// airbrake, unimplemented in this physics, so the key is free).
    BrakeToggle,
    /// T27: persist the live sim to a `.scn` (F9).
    Save,
    /// T44 (issue #5): toggle the docking debug draw (hardpoint frames +
    /// capture cones) — the diagnostic stand-in for upstream PR 743's
    /// collider visuals (`K`).
    DockDebugToggle,
    /// T44: undock the focus vessel (`U`; upstream default is Ctrl+D,
    /// Keymap.cpp:184 — D is the camera yaw key here, so U).
    UndockFocus,
    /// T48 (issue #8): toggle exterior light emitters (`L`). Upstream 2024
    /// core Keymap.cpp has NO light key (DG toggles lights from the VC
    /// panel, LightSubsys.cpp:435), so L is ours and was free here.
    LightsToggle,
    /// Issue #38: toggle the Orbiter-style time modulation panel (`O` —
    /// free in the `app::key_action` table). Upstream drives time from the
    /// MFD/keyboard (comma/period + F1-F4); here the presets live in the
    /// panel, so one free key toggles it.
    TimePanelToggle,
    Quit,
}

/// One input event in plain data (camera events pass through untouched).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Key(KeyAction),
    /// Key release (only the Pilot-mode attitude keys consume it).
    KeyRelease(KeyAction),
    MouseDelta {
        dx: f64,
        dy: f64,
    },
    /// Scroll wheel step (positive = zoom in), line or pixel-normalised.
    Scroll(f64),
    /// T45 (issue #1): mapped + deadzone/sensitivity-processed analog
    /// gamepad axis, produced by [`crate::pad_registry::PadRegistry::axis`]
    /// — the raw axis number and value never reach classification, so the
    /// mapping maths lives in that pure module and this stays a passthrough.
    PadAxis {
        axis: crate::pad_registry::PadAxis,
        level: f64,
    },
    /// T45: gamepad button press (edge — `PadRegistry::button` emits only
    /// on a new press), already resolved to its keyboard-parity action.
    PadButton(crate::pad_registry::PadButton),
    /// T45: gamepad Start — routed to the Esc-menu transition in `app.rs`
    /// (same table as the keyboard Escape), never a flight effect.
    PadMenu,
}

/// RCS attitude target chosen by P/R/H (`Hold` latches the current attitude
/// at apply time in `app.rs`, which is why it stays an intent, not a quat).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attitude {
    Prograde,
    Retrograde,
    Hold,
}

/// What an input event wants to happen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    /// Throttle delta (T +0.25 / G -0.25), clamped 0..1 by [`Controls::apply`].
    Throttle(f64),
    /// X: engine cutoff — throttle to exactly 0.
    Cutoff,
    /// P/R/H attitude target.
    Attitude(Attitude),
    /// Warp multiplier to fold in (`[` = 1/2, `]` = 2), clamped to
    /// WARP_MIN..WARP_MAX by [`Controls::apply`].
    Warp(f64),
    /// F: cycle camera focus to the next scenario vessel.
    Focus,
    /// N: cycle the focus vessel's autopilot mode (T43).
    ApCycle,
    /// B: toggle the focus vessel's parking brake (T43).
    BrakeToggle,
    /// F9: save the live scenario (T27).
    Save,
    /// K: toggle the docking debug draw (T44).
    DockDebug,
    /// U: undock the focus vessel (T44).
    Undock,
    /// L: toggle exterior light emitters (T48, issue #8).
    Lights,
    /// O: toggle the time modulation panel (issue #38; app-local state —
    /// like DockDebug/Lights the panel is scene chrome, not flight state).
    TimePanel,
    /// C: toggle Pilot/Look input mode (folded by [`Controls::apply`]).
    ModeToggle,
    /// T45: gamepad analog axis, level already deadzone/sensitivity-curved.
    /// Roll/Pitch/Yaw feed the focus vessel's RCS torque bits; Throttle is
    /// a signed per-frame ramp rate the app folds with dt.
    PadAxis {
        axis: crate::pad_registry::PadAxis,
        level: f64,
    },
    /// T45: gamepad Start — the Esc-menu transition (app-side, same table
    /// as keyboard Escape).
    PadMenu,
    /// q/ESC: leave the event loop.
    Quit,
    /// Everything the orbit/fly camera consumes, verbatim.
    Camera(camera::InputEvent),
}

/// Map one input event to its effect (`None` = unhandled, e.g. an unknown
/// key never produces an event — this arm is the no-op backstop).
///
/// `mode` selects the WASD/arrows semantics: `Mode::Look` keeps the classic
/// camera mapping; `Mode::Pilot` (default) routes the four attitude keys plus
/// Z/V roll to the SAME RCS torque latch as the gamepad, reusing
/// [`Effect::PadAxis`] verbatim — keyboard becomes just another PadAxis
/// source, one actuation path, no physics fork. Levels follow the
/// [`physics::RcsInput`] torque-axis convention (pitch +X = nose-down,
/// yaw +Y = nose-left, roll +Z = bank-right — see the LIVEQA-1 note in
/// `classify`): pitch/roll press -1 for up/left (+1 down/right), yaw keeps
/// left = +1, release = 0. Zoom (wheel, Q/E) and
/// mouse remain camera events in BOTH modes — `app.rs::run_command` keeps
/// only the distance ones live during Pilot (they drive chase distance).
pub fn classify(ev: &Event, mode: Mode) -> Option<Effect> {
    // Pilot-mode attitude keys: the six flight axes, press = full level,
    // release = zero (the app latches levels like the pad axes do).
    let attitude = |k: KeyAction, pressed: bool| -> Option<Effect> {
        use crate::pad_registry::PadAxis as A;
        // LIVEQA-1: the level IS the signed body torque (`physics::rcs_torque`
        // applies it verbatim) and the body frame is (left, up, forward), so
        // by the right-hand rule +X pitches the nose DOWN and +Z banks RIGHT.
        // Nose-up / bank-left are therefore the NEGATIVE levels; the old
        // +1-for-Up/+1-for-RollLeft table pitched straight into the runway.
        // Yaw +Y = nose-left is already correct and unchanged.
        let (axis, sign) = match k {
            KeyAction::PitchUp => (A::Pitch, -1.0),
            KeyAction::PitchDown => (A::Pitch, 1.0),
            KeyAction::YawLeft => (A::Yaw, 1.0),
            KeyAction::YawRight => (A::Yaw, -1.0),
            KeyAction::RollLeft => (A::Roll, -1.0),
            KeyAction::RollRight => (A::Roll, 1.0),
            _ => return None,
        };
        Some(Effect::PadAxis {
            axis,
            level: if pressed { sign } else { 0.0 },
        })
    };
    Some(match *ev {
        Event::Key(k) => match k {
            k if mode == Mode::Pilot && attitude(k, true).is_some() => return attitude(k, true),
            KeyAction::YawLeft => {
                Effect::Camera(camera::InputEvent::KeyPress(camera::Key::YawLeft))
            }
            KeyAction::YawRight => {
                Effect::Camera(camera::InputEvent::KeyPress(camera::Key::YawRight))
            }
            KeyAction::PitchUp => {
                Effect::Camera(camera::InputEvent::KeyPress(camera::Key::PitchUp))
            }
            KeyAction::PitchDown => {
                Effect::Camera(camera::InputEvent::KeyPress(camera::Key::PitchDown))
            }
            KeyAction::ZoomIn => Effect::Camera(camera::InputEvent::KeyPress(camera::Key::ZoomIn)),
            KeyAction::ZoomOut => {
                Effect::Camera(camera::InputEvent::KeyPress(camera::Key::ZoomOut))
            }
            // Pilot-only keys: Look mode has no roll binding and the mode
            // toggle is the same event in both modes.
            KeyAction::RollLeft | KeyAction::RollRight => return None,
            KeyAction::PilotToggle => Effect::ModeToggle,
            KeyAction::ThrottleUp => Effect::Throttle(THROTTLE_STEP),
            KeyAction::ThrottleDown => Effect::Throttle(-THROTTLE_STEP),
            KeyAction::Cutoff => Effect::Cutoff,
            KeyAction::AttitudePrograde => Effect::Attitude(Attitude::Prograde),
            KeyAction::AttitudeRetrograde => Effect::Attitude(Attitude::Retrograde),
            KeyAction::AttitudeHold => Effect::Attitude(Attitude::Hold),
            KeyAction::WarpSlower => Effect::Warp(1.0 / WARP_FACTOR),
            KeyAction::WarpFaster => Effect::Warp(WARP_FACTOR),
            KeyAction::FocusNext => Effect::Focus,
            KeyAction::ApCycle => Effect::ApCycle,
            KeyAction::BrakeToggle => Effect::BrakeToggle,
            KeyAction::Save => Effect::Save,
            KeyAction::DockDebugToggle => Effect::DockDebug,
            KeyAction::UndockFocus => Effect::Undock,
            KeyAction::LightsToggle => Effect::Lights,
            KeyAction::TimePanelToggle => Effect::TimePanel,
            KeyAction::Quit => Effect::Quit,
        },
        Event::MouseDelta { dx, dy } => Effect::Camera(camera::InputEvent::MouseDelta { dx, dy }),
        Event::Scroll(amount) => Effect::Camera(camera::InputEvent::Scroll(amount)),
        // Releases zero latched state: Pilot attitude levels, and (F6) the
        // Look-mode camera rotation levels.
        Event::KeyRelease(k) => {
            if mode == Mode::Pilot {
                return attitude(k, false);
            }
            use camera::Key as CK;
            return match k {
                KeyAction::YawLeft => {
                    Some(Effect::Camera(camera::InputEvent::KeyRelease(CK::YawLeft)))
                }
                KeyAction::YawRight => {
                    Some(Effect::Camera(camera::InputEvent::KeyRelease(CK::YawRight)))
                }
                KeyAction::PitchUp => {
                    Some(Effect::Camera(camera::InputEvent::KeyRelease(CK::PitchUp)))
                }
                KeyAction::PitchDown => Some(Effect::Camera(camera::InputEvent::KeyRelease(
                    CK::PitchDown,
                ))),
                _ => None,
            };
        }
        // T45: pad axes/buttons arrive pre-mapped and pre-curved (see
        // `crate::pad_registry`); button effects are the SAME Effect
        // values as their keyboard twins (parity asserted in
        // tests/gamepad.rs).
        Event::PadAxis { axis, level } => Effect::PadAxis { axis, level },
        Event::PadButton(b) => match b {
            crate::pad_registry::PadButton::ApCycle => Effect::ApCycle,
            crate::pad_registry::PadButton::Cutoff => Effect::Cutoff,
            crate::pad_registry::PadButton::Prograde => Effect::Attitude(Attitude::Prograde),
            crate::pad_registry::PadButton::Brake => Effect::BrakeToggle,
        },
        Event::PadMenu => Effect::PadMenu,
    })
}

/// [`classify`] under the classic `Mode::Look` semantics (WASD = camera).
/// Kept for tests and callers that predate Pilot mode.
pub fn classify_look(ev: &Event) -> Option<Effect> {
    classify(ev, Mode::Look)
}

/// What the app loop must do beyond flight-state bookkeeping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// Nothing (flight state already folded into `Controls`).
    None,
    /// Feed the camera controller.
    Camera(camera::InputEvent),
    /// Set the focused vessel's RCS attitude mode (Hold = latch current).
    SetAttitude(Attitude),
    /// Advance the focus to the next vessel.
    Focus,
    /// Cycle the focused vessel's autopilot mode (T43).
    ApCycle,
    /// Toggle the focused vessel's parking brake (T43).
    BrakeToggle,
    /// Write the live sim to a `.scn` (F9, T27).
    Save,
    /// Toggle the docking debug draw (T44, K).
    DockDebug,
    /// Undock the focused vessel (T44, U).
    Undock,
    /// Toggle exterior light emitters (T48, issue #8, L).
    Lights,
    /// O: toggle the time modulation panel (issue #38).
    TimePanel,
    /// T45: apply one mapped gamepad axis level (RCS roll/pitch/yaw bits
    /// or a signed throttle ramp rate — see [`Effect::PadAxis`]).
    PadAxis {
        axis: crate::pad_registry::PadAxis,
        level: f64,
    },
    /// T45: gamepad Start — toggle the Esc menu (app-side).
    PadMenu,
    /// C: the Pilot/Look mode just toggled (app clears its attitude latch +
    /// re-snaps the chase cam; the new mode is `scene.controls.mode`).
    ModeChanged(Mode),
    /// Exit the event loop.
    Quit,
}

/// Flight-state controls: throttle (0..1) + time-warp rate (issue #38:
/// signed sim s per real s — `0` = paused, negative = reverse flow; the
/// `[`/`]` keys keep their 1..1000 magnitude band, the panel presets allow
/// 0.1..10000) + Pilot/Look input mode (Pilot by default, so a scenario
/// boot is flyable).
#[derive(Clone, Debug, PartialEq)]
pub struct Controls {
    /// Main-engine throttle, 0..1.
    pub throttle: f64,
    /// Time-warp factor (sim seconds per real second). 0 = paused,
    /// negative = reverse time flow (issue #38 time panel).
    pub warp: f64,
    /// Rate remembered across a pause so resume returns to it
    /// (issue #38 `toggle_pause`).
    pub pre_pause: f64,
    /// Pilot/Look input mode (C toggles).
    pub mode: Mode,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            throttle: 0.0,
            warp: WARP_MIN,
            pre_pause: WARP_MIN,
            mode: Mode::default(),
        }
    }
}

impl Controls {
    /// Fold one effect; flight-state effects update `self` (clamped), the
    /// rest come back as a [`Command`]. `None` effects are pure no-ops.
    pub fn apply(&mut self, effect: Option<Effect>) -> Command {
        match effect {
            None => Command::None,
            Some(Effect::Throttle(d)) => {
                self.throttle = (self.throttle + d).clamp(0.0, 1.0);
                Command::None
            }
            Some(Effect::Cutoff) => {
                self.throttle = 0.0;
                Command::None
            }
            Some(Effect::Warp(f)) => {
                // Issue #38: the `[`/`]` fold scales the MAGNITUDE and keeps
                // the direction (reverse warp steps faster in reverse too).
                // Paused (warp 0) is left alone — only the panel resumes.
                // (NOTE `f64::signum(0.0) == 1.0`, so the guard tests 0.0
                // directly, not the signum.)
                if self.warp != 0.0 {
                    let s = self.warp.signum();
                    self.warp = s * (self.warp.abs() * f).clamp(WARP_MIN, WARP_MAX);
                }
                Command::None
            }
            Some(Effect::Camera(ev)) => Command::Camera(ev),
            Some(Effect::Attitude(m)) => Command::SetAttitude(m),
            Some(Effect::Focus) => Command::Focus,
            Some(Effect::ApCycle) => Command::ApCycle,
            Some(Effect::BrakeToggle) => Command::BrakeToggle,
            Some(Effect::Save) => Command::Save,
            Some(Effect::DockDebug) => Command::DockDebug,
            Some(Effect::Undock) => Command::Undock,
            Some(Effect::Lights) => Command::Lights,
            Some(Effect::ModeToggle) => {
                self.mode = match self.mode {
                    Mode::Pilot => Mode::Look,
                    Mode::Look => Mode::Pilot,
                };
                Command::ModeChanged(self.mode)
            }
            Some(Effect::PadAxis { axis, level }) => Command::PadAxis { axis, level },
            Some(Effect::PadMenu) => Command::PadMenu,
            Some(Effect::TimePanel) => Command::TimePanel,
            Some(Effect::Quit) => Command::Quit,
        }
    }

    /// Issue #38: set the signed time-flow rate directly (time panel
    /// presets). Magnitude clamps to `PANEL_WARP_MIN..PANEL_WARP_MAX`,
    /// sign = direction (negative = reverse flow); `rate == 0.0` pauses.
    /// Setting any rate from a paused state resumes at that rate (Orbiter
    /// behaviour: F1-F4 drop out of pause).
    pub fn set_rate(&mut self, rate: f64) {
        self.warp = if rate == 0.0 {
            0.0
        } else {
            rate.signum() * rate.abs().clamp(PANEL_WARP_MIN, PANEL_WARP_MAX)
        };
    }

    /// Issue #38: pause/resume. Pause is `warp = 0.0` — the ONE time source
    /// (`dt_sim = dt * warp`) simply steps 0 s, no second clock anywhere.
    /// Resume returns to the rate held before pausing (Orbiter semantics).
    pub fn toggle_pause(&mut self) {
        if self.warp == 0.0 {
            self.warp = self.pre_pause;
        } else {
            self.pre_pause = self.warp;
            self.warp = 0.0;
        }
    }
}

/// Issue #38: compact rate label for a preset (`x0.1`, `x1`, `x10000` —
/// decimals only where the preset has one). Pure; pinned by tests.
pub fn preset_label(rate: f64) -> String {
    if rate.fract() == 0.0 {
        format!("x{rate:.0}")
    } else {
        format!("x{rate}")
    }
}

/// Issue #38: HUD/state label for a signed warp rate — `PAUSED` at 0,
/// `REV x…` for reverse flow, `SLOW x…` for sub-1x forward (the top-line
/// `warp {:.0}x` scaffold rounds both of those to useless `0x`), `None`
/// for plain forward flow the existing line already describes. Pure.
pub fn warp_state_label(warp: f64) -> Option<String> {
    let tag = |w: f64| {
        if w.fract() == 0.0 {
            format!("x{w:.0}")
        } else {
            format!("x{w}")
        }
    };
    if warp == 0.0 {
        Some("TIME PAUSED".to_string())
    } else if warp < 0.0 {
        Some(format!("TIME REV {}", tag(-warp)))
    } else if warp < 1.0 {
        Some(format!("TIME SLOW {}", tag(warp)))
    } else {
        None
    }
}

/// Next focus index over `vessels` after `current` (wraps; `None` when the
/// scenario has no vessels — never panics).
pub fn next_focus(vessels: &[String], current: Option<usize>) -> Option<usize> {
    match vessels.len() {
        0 => None,
        n => Some(current.map(|i| (i + 1) % n).unwrap_or(0)),
    }
}
