// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! app — M5 application shell (task T20). Module split:
//! - [`camera`]  : orbit-fly camera controller, pure state + plain input
//!   events, 100% headless-testable (tests/camera.rs).
//! - [`hud`]     : HUD state (fps EMA, focused vessel, scenario summary),
//!   pure, headless-testable (tests/hud.rs).
//! - [`app`]     : the ONLY winit/wgpu-facing module: event loop, window,
//!   surface renderer, scenario render loop, egui HUD overlay.
//! - [`controls`]: T20 flight controls (`Controls` -> `KeyAction` effects),
//!   pure, headless-testable (tests/controls.rs).
//! - [`pad_registry`]: T45 gamepad detection + analog mapping (pure,
//!   generic over the device id, headless-testable (tests/gamepad.rs)).
//! - [`ui_text`]  : single owner for user-facing strings (issue #20
//!   groundwork); all egui/menu/HUD chrome text lives there.
//! The binary (`main.rs`) adds the no-display probe (exit(2) before any
//! window call) around [`app::run`].

pub mod app;
pub mod applog;
pub mod camera;
pub mod config;
pub mod controls;
pub mod hud;
pub mod menu;
pub mod pad_registry;
pub mod paths;
pub mod ui_text;
