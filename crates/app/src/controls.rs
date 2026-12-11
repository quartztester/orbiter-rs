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
/// Time-warp limits: 1x (real time) .. 1000x.
pub const WARP_MIN: f64 = 1.0;
pub const WARP_MAX: f64 = 1000.0;
/// Per-press warp multiplier (`]`) and its inverse (`[`).
pub const WARP_FACTOR: f64 = 2.0;

/// Logical key press (winit-free; `app.rs::key_action` maps physical keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    // camera (arrows + WASD, Q/E zoom)
    YawLeft,
    YawRight,
    PitchUp,
    PitchDown,
    ZoomIn,
    ZoomOut,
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
    /// T27: persist the live sim to a `.scn` (F9).
    Save,
    Quit,
}

/// One input event in plain data (camera events pass through untouched).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Key(KeyAction),
    MouseDelta {
        dx: f64,
        dy: f64,
    },
    /// Scroll wheel step (positive = zoom in), line or pixel-normalised.
    Scroll(f64),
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
    /// F9: save the live scenario (T27).
    Save,
    /// q/ESC: leave the event loop.
    Quit,
    /// Everything the orbit/fly camera consumes, verbatim.
    Camera(camera::InputEvent),
}

/// Map one input event to its effect (`None` = unhandled, e.g. an unknown
/// key never produces an event — this arm is the no-op backstop).
pub fn classify(ev: &Event) -> Option<Effect> {
    Some(match *ev {
        Event::Key(k) => match k {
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
            KeyAction::ThrottleUp => Effect::Throttle(THROTTLE_STEP),
            KeyAction::ThrottleDown => Effect::Throttle(-THROTTLE_STEP),
            KeyAction::Cutoff => Effect::Cutoff,
            KeyAction::AttitudePrograde => Effect::Attitude(Attitude::Prograde),
            KeyAction::AttitudeRetrograde => Effect::Attitude(Attitude::Retrograde),
            KeyAction::AttitudeHold => Effect::Attitude(Attitude::Hold),
            KeyAction::WarpSlower => Effect::Warp(1.0 / WARP_FACTOR),
            KeyAction::WarpFaster => Effect::Warp(WARP_FACTOR),
            KeyAction::FocusNext => Effect::Focus,
            KeyAction::Save => Effect::Save,
            KeyAction::Quit => Effect::Quit,
        },
        Event::MouseDelta { dx, dy } => Effect::Camera(camera::InputEvent::MouseDelta { dx, dy }),
        Event::Scroll(amount) => Effect::Camera(camera::InputEvent::Scroll(amount)),
    })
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
    /// Write the live sim to a `.scn` (F9, T27).
    Save,
    /// Exit the event loop.
    Quit,
}

/// Flight-state controls: throttle (0..1) + time-warp factor (1..1000).
#[derive(Clone, Debug, PartialEq)]
pub struct Controls {
    /// Main-engine throttle, 0..1.
    pub throttle: f64,
    /// Time-warp factor (sim seconds per real second).
    pub warp: f64,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            throttle: 0.0,
            warp: WARP_MIN,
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
            Some(Effect::Save) => Command::Save,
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
