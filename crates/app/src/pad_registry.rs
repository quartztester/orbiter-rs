// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T45 (issue #1) gamepad mapping — pure state, zero winit/wgpu, like
//! [`crate::controls`]: `app.rs` feeds raw winit `DeviceEvent`
//! (`Motion { axis, value }` / `Button { button, state }`) plus
//! `DeviceEvent::{Added, Removed}` for every `device_id` into
//! [`PadRegistry`]; the registry detects pads, applies the configured
//! deadzone/sensitivity and emits [`crate::controls::Event`]s that the
//! existing classify pipeline consumes. All device ids are generic `D:
//! Eq` (winit `DeviceId` in the app, plain integers in tests), so the
//! whole backend is unit-tested headless with synthetic events
//! (tests/gamepad.rs).
//!
//! Platform reality check (winit 0.30.13 vendored source): there is NO
//! gamepad module or `Gamepad` struct any more — gamepads arrive ONLY as
//! generic `DeviceEvent::Motion`/`Button` on the same channel the mouse
//! camera drag already uses (X11 x11/event_processor.rs:1423,1463;
//! device loss/add via `DeviceEvent::Added/Removed`,
//! x11/event_processor.rs:1529,1534 and windows/event_loop.rs:2514).
//! Device NAMES are not exposed by winit 0.30, so pads get stable
//! `PAD <n>` labels in detection order. Axis/button numbering is
//! backend-native; the table below follows the 1-based XInput-style
//! order X11's joystick driver reports (documented guess, adjust per
//! hardware) — see [`axis_role`] / [`button_action`] docs.

use crate::controls::Event;

/// What an analog pad axis drives after mapping. The default scheme keeps
/// the three RCS torque axes of `physics::RcsInput` under the sticks and
/// the one continuous control (main throttle) under the remaining axis:
/// right stick Y and the triggers share the throttle because this physics
/// has no translational thrusters (RcsInput is torque-only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadAxis {
    /// Left stick X -> roll thrusters (torque about body +Z).
    Roll,
    /// Left stick Y -> pitch thrusters (torque about body +X).
    Pitch,
    /// Right stick X -> yaw thrusters (torque about body +Y).
    Yaw,
    /// Right stick Y / triggers -> main throttle rate, signed
    /// (positive = throttle up).
    Throttle,
}

/// Mapped gamepad face buttons; each press has the EXACT keyboard-parity
/// effect asserted in tests/gamepad.rs (same `Effect` as the key twin).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadButton {
    /// A: cycle the focus vessel's autopilot (keyboard `N`).
    ApCycle,
    /// B: engine cutoff (keyboard `X`).
    Cutoff,
    /// X: prograde attitude (keyboard `P`).
    Prograde,
    /// Y: toggle the parking brake (keyboard `B`).
    Brake,
}

/// A button press resolved to either a flight action or the menu key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadButtonAction {
    Flight(PadButton),
    /// Start: the Esc-menu transition (app routes it through
    /// [`crate::menu::press_escape`], same table as the keyboard Escape).
    Menu,
}

/// Default-axis table: XInput-style axis order (0 = left stick X .. 5 =
/// right trigger). Joystick axes arrive normalised -1..1 (triggers on X11
/// as one or two axes); the returned flag negates the raw value. Pitch is
/// NOT inverted: stick-up raw is already negative, and -X torque is nose-up
/// in the (left, up, forward) body frame (LIVEQA-1 note in
/// [`crate::controls::classify`]), so "stick up = nose up" holds bare.
pub fn axis_role(axis: u32) -> Option<(PadAxis, bool)> {
    match axis {
        0 => Some((PadAxis::Roll, false)),
        1 => Some((PadAxis::Pitch, false)),
        2 => Some((PadAxis::Yaw, false)),
        3 => Some((PadAxis::Throttle, true)),
        4 => Some((PadAxis::Throttle, false)), // LT (0..1 pressed)
        5 => Some((PadAxis::Throttle, true)),  // RT (0..1 pressed, up = down-throttle)
        _ => None,
    }
}

/// Default-button table (1-based XInput-style ids as the X11 joystick
/// driver reports them): A/B/X/Y + Start.
pub fn button_action(button: u32) -> Option<PadButtonAction> {
    match button {
        1 => Some(PadButtonAction::Flight(PadButton::ApCycle)), // A
        2 => Some(PadButtonAction::Flight(PadButton::Cutoff)),  // B
        3 => Some(PadButtonAction::Flight(PadButton::Prograde)), // X
        4 => Some(PadButtonAction::Flight(PadButton::Brake)),   // Y
        8 => Some(PadButtonAction::Menu),                       // Start
        _ => None,
    }
}

/// Deadzone + sensitivity response curve for one raw axis value.
/// `|raw| <= deadzone` -> exactly 0; above it the deflection is rescaled
/// to 0..1 and bowed by `sensitivity` (1.0 = linear, >1 = more response
/// near centre, <1 = softer centre):
/// `level = sign * ((|raw| - dz) / (1 - dz)) ^ (1 / sens)`.
/// Result is clamped to -1..1. This is the whole analog shaping the
/// pad -> thruster path applies (the discrete `RcsInput` then engages a
/// thruster bit for any nonzero level; the throttle level is genuinely
/// analog and is ramped per frame by the app).
pub fn axis_level(raw: f64, deadzone: f64, sensitivity: f64) -> f64 {
    let v = raw.clamp(-1.0, 1.0);
    let a = v.abs();
    if a <= deadzone {
        return 0.0;
    }
    let scaled = (a - deadzone) / (1.0 - deadzone);
    let curved = scaled.powf(1.0 / sensitivity.max(0.05)).clamp(0.0, 1.0);
    curved * v.signum()
}

/// Registry state for one detected pad.
struct Pad<D> {
    dev: D,
    /// Stable display label assigned at detection ("PAD 1", "PAD 2", ...).
    label: String,
    /// Currently-down mapped button ids (edge detection for presses).
    pressed: Vec<u32>,
}

/// Detection + routing for gamepads appearing as winit `DeviceEvent`s.
/// The FIRST pad detected is active; later pads stay listed but their
/// events are ignored until they become first (active pad unplugged).
/// A device is classified a pad on its first `Motion` event with
/// `axis >= 2` (mouse motion only ever uses axes 0/1, and any device that
/// produced `MouseMotion`/`MouseWheel`/`Key` is permanently excluded), so
/// mice and keyboards can never impersonate a pad.
/// shortcut: detection needs one axis>=2 sample; devices that only ever
/// send axes 0/1 are invisible — upgrade path is a gilrs backend if that
/// ever matters.
pub struct PadRegistry<D: Eq> {
    pads: Vec<Pad<D>>,
    /// Devices proven to be mouse/keyboard (never pad candidates).
    blocked: Vec<D>,
    next_label: u32,
}

impl<D: Eq + Clone> Default for PadRegistry<D> {
    fn default() -> Self {
        PadRegistry {
            pads: Vec::new(),
            blocked: Vec::new(),
            next_label: 1,
        }
    }
}

impl<D: Eq + Clone> PadRegistry<D> {
    pub fn new() -> Self {
        Self::default()
    }

    /// A device produced pointer or keyboard raw events: never a pad.
    pub fn note_non_pad(&mut self, dev: &D) {
        if !self.blocked.iter().any(|d| d == dev) && !self.pads.iter().any(|p| &p.dev == dev) {
            self.blocked.push(dev.clone());
        }
    }

    /// True when this device already registered as a pad. X11 winit mirrors
    /// pad axes as MouseMotion too, so the MouseMotion router must not
    /// double-feed the camera from a registered pad.
    pub fn is_pad(&self, dev: &D) -> bool {
        self.pads.iter().any(|p| &p.dev == dev)
    }

    /// `DeviceEvent::Removed`: drops the device from every list; if the
    /// ACTIVE pad went away the next listed pad takes over. Returns true
    /// when a pad list changed (HUD tag refresh).
    pub fn device_removed(&mut self, dev: &D) -> bool {
        self.blocked.retain(|d| d != dev);
        let before = self.pads.len();
        self.pads.retain(|p| &p.dev != dev);
        self.pads.len() != before
    }

    /// Connected pad labels, detection order (first = active).
    pub fn pads(&self) -> impl Iterator<Item = &str> {
        self.pads.iter().map(|p| p.label.as_str())
    }

    /// Label of the active (first) pad, for the HUD tag.
    pub fn active_label(&self) -> Option<&str> {
        self.pads.first().map(|p| p.label.as_str())
    }

    fn find_pad_mut(&mut self, dev: &D) -> Option<&mut Pad<D>> {
        self.pads.iter_mut().find(|p| &p.dev == dev)
    }

    fn register(&mut self, dev: &D) {
        if self.blocked.iter().any(|d| d == dev) {
            return;
        }
        if self.pads.iter().any(|p| &p.dev == dev) {
            return;
        }
        self.next_label += 1;
        self.pads.push(Pad {
            dev: dev.clone(),
            label: format!("PAD {}", self.next_label - 1),
            pressed: Vec::new(),
        });
    }

    fn is_active(&self, dev: &D) -> bool {
        self.pads.first().is_some_and(|p| &p.dev == dev)
    }

    /// Route one raw `DeviceEvent::Motion`. Returns the mapped controls
    /// event only for the ACTIVE pad; axes >= 2 on an unclassified device
    /// first register it as a pad.
    pub fn axis(&mut self, dev: &D, axis: u32, value: f64, tuning: &PadTuning) -> Option<Event> {
        if !self.pads.iter().any(|p| &p.dev == dev) {
            if axis < 2 {
                return None; // axes 0/1 alone never identify a pad (mouse)
            }
            self.register(dev);
        }
        if !self.is_active(dev) {
            return None; // listed but not the active controller
        }
        let (role, invert) = axis_role(axis)?;
        let v = if invert { -value } else { value };
        Some(Event::PadAxis {
            axis: role,
            level: axis_level(v, tuning.deadzone, tuning.sensitivity),
        })
    }

    /// Route one raw `DeviceEvent::Button` (`down` = ElementState::Pressed).
    /// Emits only on a NEW press of a mapped button on the active pad.
    pub fn button(&mut self, dev: &D, button: u32, down: bool) -> Option<Event> {
        let pad = self.find_pad_mut(dev)?;
        let was = pad.pressed.contains(&button);
        if down {
            if !was {
                pad.pressed.push(button);
            }
        } else {
            pad.pressed.retain(|b| *b != button);
        }
        if !was && self.is_active(dev) {
            match button_action(button)? {
                PadButtonAction::Flight(b) => Some(Event::PadButton(b)),
                PadButtonAction::Menu => Some(Event::PadMenu),
            }
        } else {
            None
        }
    }
}

/// Deadzone + sensitivity taken verbatim from [`crate::config::Config`]
/// (validated there: 0 <= dz < 1, sens > 0).
#[derive(Clone, Copy, Debug)]
pub struct PadTuning {
    pub deadzone: f64,
    pub sensitivity: f64,
}
