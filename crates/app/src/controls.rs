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
/// [`physics::RcsInput`] torque-axis convention (pitch +X, yaw +Y, roll +Z):
/// W/A/Z press = +1, S/D/V press = -1, release = 0. Zoom (wheel, Q/E) and
/// mouse remain camera events in BOTH modes — `app.rs::run_command` keeps
/// only the distance ones live during Pilot (they drive chase distance).
pub fn classify(ev: &Event, mode: Mode) -> Option<Effect> {
    // Pilot-mode attitude keys: the six flight axes, press = full level,
    // release = zero (the app latches levels like the pad axes do).
    let attitude = |k: KeyAction, pressed: bool| -> Option<Effect> {
        use crate::pad_registry::PadAxis as A;
        let (axis, sign) = match k {
            KeyAction::PitchUp => (A::Pitch, 1.0),
            KeyAction::PitchDown => (A::Pitch, -1.0),
            KeyAction::YawLeft => (A::Yaw, 1.0),
            KeyAction::YawRight => (A::Yaw, -1.0),
            KeyAction::RollLeft => (A::Roll, 1.0),
            KeyAction::RollRight => (A::Roll, -1.0),
            _ => return None,
        };
        Some(Effect::PadAxis {
            axis,
            level: if pressed { sign } else { 0.0 },
        })
    };
    Some(match *ev {
        Event::Key(k) => match k {
            k if mode == Mode::Pilot && attitude(k, true).is_some() => {
                return attitude(k, true)
            }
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
            KeyAction::Quit => Effect::Quit,
        },
        Event::MouseDelta { dx, dy } => Effect::Camera(camera::InputEvent::MouseDelta { dx, dy }),
        Event::Scroll(amount) => Effect::Camera(camera::InputEvent::Scroll(amount)),
        // Releases only zero a latched Pilot attitude key; every other
        // release is unhandled (press-time semantics elsewhere).
        Event::KeyRelease(k) => {
            return if mode == Mode::Pilot {
                attitude(k, false)
            } else {
                None
            }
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

/// Flight-state controls: throttle (0..1) + time-warp factor (1..1000) +
/// Pilot/Look input mode (Pilot by default, so a scenario boot is flyable).
#[derive(Clone, Debug, PartialEq)]
pub struct Controls {
    /// Main-engine throttle, 0..1.
    pub throttle: f64,
    /// Time-warp factor (sim seconds per real second).
    pub warp: f64,
    /// Pilot/Look input mode (C toggles).
    pub mode: Mode,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            throttle: 0.0,
            warp: WARP_MIN,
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
                self.warp = (self.warp * f).clamp(WARP_MIN, WARP_MAX);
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
            Some(Effect::Quit) => Command::Quit,
        }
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
