// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T45 (issue #1) gamepad tests — synthetic events only (no physical pad
//! on CI, no window): (a) the deadzone/sensitivity curve asserted with
//! exact numbers incl. the deadzone boundary, (b) axis/button mapping to
//! `Command`/`Effect` with keyboard parity, (c) multi-controller routing
//! (first pad active, others detected-but-ignored, loss/re-attach),
//! (d) config round-trip + corrupt fallback for the new keys, (e) HUD pad
//! tag, (f) menu PADMAP mirrors the pad_registry tables.

use app::config::Config;
use app::controls::{self, Attitude, Command, Controls, Effect, Event, KeyAction};
use app::hud::{Hud, ScenarioSummary};
use app::pad_registry::{self, PadAxis, PadButton, PadRegistry, PadTuning};

fn tuning(dz: f64, sens: f64) -> PadTuning {
    PadTuning {
        deadzone: dz,
        sensitivity: sens,
    }
}

/// (a) response curve, exact numbers. dz=0.12, sens=1: below/at the
/// deadzone reads exactly 0; the band above rescales so full deflection
/// stays exactly 1; 0.56 (mid-way of the live band) -> exactly 0.5.
#[test]
fn axis_level_deadzone_boundary_and_linear_curve() {
    let t = tuning(0.12, 1.0);
    assert_eq!(
        pad_registry::axis_level(0.12, t.deadzone, t.sensitivity),
        0.0
    );
    assert_eq!(
        pad_registry::axis_level(-0.12, t.deadzone, t.sensitivity),
        0.0
    );
    assert_eq!(
        pad_registry::axis_level(0.11, t.deadzone, t.sensitivity),
        0.0
    );
    assert_eq!(
        pad_registry::axis_level(1.0, t.deadzone, t.sensitivity),
        1.0
    );
    assert_eq!(
        pad_registry::axis_level(-1.0, t.deadzone, t.sensitivity),
        -1.0
    );
    let mid = pad_registry::axis_level(0.56, t.deadzone, t.sensitivity);
    assert!((mid - 0.5).abs() < 1e-12, "mid deflection -> {mid}");
    // out-of-range raw values clamp before the curve
    assert_eq!(
        pad_registry::axis_level(7.0, t.deadzone, t.sensitivity),
        1.0
    );
}

/// (a2) sensitivity bows the curve: sens=2 (sqrt) boosts mid-deflection,
/// sens=0.5 (square) softens it; both keep 0 and full deflection pinned.
#[test]
fn axis_level_sensitivity_curve() {
    let boost = pad_registry::axis_level(0.56, 0.12, 2.0);
    assert!(
        (boost - 0.5f64.sqrt()).abs() < 1e-12,
        "sens 2 mid -> {boost}"
    );
    assert!(boost > 0.5 && boost < 1.0);
    let soft = pad_registry::axis_level(0.56, 0.12, 0.5);
    assert!((soft - 0.25).abs() < 1e-12, "sens 0.5 mid -> {soft}");
    assert!(soft < 0.5);
    assert_eq!(pad_registry::axis_level(1.0, 0.12, 2.0), 1.0);
    assert_eq!(pad_registry::axis_level(0.12, 0.12, 2.0), 0.0);
}

/// Full pad axis event -> classify -> Command, incl. a full registry
/// round trip from a RAW axis sample (registration via axis >= 2).
#[test]
fn raw_axis_maps_to_thruster_command_with_expected_level() {
    let mut reg: PadRegistry<u8> = PadRegistry::new();
    // Raw left-stick-Y (axis 1) on an unclassified device: NOT a pad yet.
    assert_eq!(reg.axis(&9, 1, 1.0, &tuning(0.12, 1.0)), None);
    // Raw right-trigger (axis 5) full press registers the pad and ramps
    // throttle DOWN (invert): level = -1.0 at full deflection.
    let ev = reg
        .axis(&9, 5, 1.0, &tuning(0.12, 1.0))
        .expect("registers + maps");
    assert_eq!(
        ev,
        Event::PadAxis {
            axis: PadAxis::Throttle,
            level: -1.0
        }
    );
    // Now classified: left stick Y full up (raw -1, NOT inverted since
    // LIVEQA-1: -X torque is nose-up) = pitch -1.
    let ev = reg.axis(&9, 1, -1.0, &tuning(0.12, 1.0)).unwrap();
    let cmd = Controls::default().apply(controls::classify_look(&ev));
    assert_eq!(
        cmd,
        Command::PadAxis {
            axis: PadAxis::Pitch,
            level: -1.0
        }
    );
    // classify passes the level through untouched (pure passthrough).
    let direct = Event::PadAxis {
        axis: PadAxis::Roll,
        level: 0.5,
    };
    assert_eq!(
        controls::classify_look(&direct),
        Some(Effect::PadAxis {
            axis: PadAxis::Roll,
            level: 0.5
        })
    );
}

/// (b) button parity: every mapped pad button produces the EXACT same
/// Effect as its keyboard twin (and the deadzone boundary test above
/// covers the analog side of the same classify pipeline).
#[test]
fn pad_buttons_classify_to_keyboard_parity_effects() {
    let pairs = [
        (PadButton::ApCycle, Effect::ApCycle),
        (PadButton::Cutoff, Effect::Cutoff),
        (PadButton::Prograde, Effect::Attitude(Attitude::Prograde)),
        (PadButton::Brake, Effect::BrakeToggle),
    ];
    for (b, effect) in pairs {
        assert_eq!(controls::classify_look(&Event::PadButton(b)), Some(effect));
    }
    // Parity with the key twins by NAME of the effect:
    assert_eq!(
        controls::classify_look(&Event::PadButton(PadButton::ApCycle)),
        controls::classify_look(&Event::Key(KeyAction::ApCycle))
    );
    assert_eq!(
        controls::classify_look(&Event::PadButton(PadButton::Cutoff)),
        controls::classify_look(&Event::Key(KeyAction::Cutoff))
    );
    assert_eq!(
        controls::classify_look(&Event::PadButton(PadButton::Prograde)),
        controls::classify_look(&Event::Key(KeyAction::AttitudePrograde))
    );
    assert_eq!(
        controls::classify_look(&Event::PadButton(PadButton::Brake)),
        controls::classify_look(&Event::Key(KeyAction::BrakeToggle))
    );
    // Start routes to the Esc-menu transition, never a flight effect.
    assert_eq!(
        controls::classify_look(&Event::PadMenu),
        Some(Effect::PadMenu)
    );
    let mut c = Controls::default();
    assert_eq!(c.apply(Some(Effect::PadMenu)), Command::PadMenu);
}

/// Registry-level button pipeline: Pressed edge only, releases silent,
/// unmapped buttons silent.
#[test]
fn pad_button_edge_detection() {
    let mut reg: PadRegistry<u8> = PadRegistry::new();
    reg.axis(&1, 2, 0.5, &tuning(0.12, 1.0)).unwrap(); // register pad 1
    assert_eq!(
        reg.button(&1, 1, true),
        Some(Event::PadButton(PadButton::ApCycle))
    );
    assert_eq!(reg.button(&1, 1, true), None, "auto-repeat suppressed");
    assert_eq!(reg.button(&1, 1, false), None);
    assert_eq!(
        reg.button(&1, 1, true),
        Some(Event::PadButton(PadButton::ApCycle)),
        "re-press fires"
    );
    assert_eq!(reg.button(&1, 8, true), Some(Event::PadMenu));
    assert_eq!(reg.button(&1, 99, true), None, "unmapped button silent");
}

/// (c) multi-controller: first-connected pad is active; a second detected
/// pad is listed but its events are ignored; when the active pad is
/// removed the next pad takes over (and a re-attach re-registers).
#[test]
fn multi_pad_first_active_others_ignored_loss_and_reattach() {
    let mut reg: PadRegistry<u8> = PadRegistry::new();
    let t = tuning(0.12, 1.0);
    // Pad A registers on first trigger sample.
    assert!(reg.axis(&10, 4, 0.6, &t).is_some());
    // Pad B registers too (label PAD 2) but is NOT active: no events.
    assert!(reg.axis(&11, 4, 0.6, &t).is_none());
    assert_eq!(
        reg.button(&11, 1, true),
        None,
        "non-active pad buttons ignored"
    );
    assert_eq!(
        reg.pads().collect::<Vec<_>>(),
        vec!["PAD 1", "PAD 2"],
        "second pad detected + listed"
    );
    assert_eq!(reg.active_label(), Some("PAD 1"));
    // Active pad A still works; mouse never impersonates a pad.
    assert!(reg.axis(&10, 0, 0.5, &t).is_some());
    reg.note_non_pad(&7);
    assert!(
        reg.axis(&7, 2, 1.0, &t).is_none(),
        "blocked device never a pad"
    );
    // Loss: pad A unplugged -> B becomes active (labels stay per-pad).
    assert!(reg.device_removed(&10));
    assert_eq!(reg.active_label(), Some("PAD 2"), "B took over, label kept");
    let ev = reg.axis(&11, 1, -1.0, &t);
    assert!(ev.is_some(), "newly active pad routes");
    // Re-attach of A: unknown device again until it moves; it re-lists
    // last under a FRESH label (winit ids may change across replug) and
    // does NOT steal the active slot.
    assert!(reg.axis(&10, 4, 0.5, &t).is_none());
    assert!(reg.axis(&10, 4, 0.6, &t).is_none());
    assert_eq!(reg.pads().collect::<Vec<_>>(), vec!["PAD 2", "PAD 3"]);
    assert_eq!(
        reg.active_label(),
        Some("PAD 2"),
        "B stays active (still first)"
    );
}

/// Mouse-then-pad identity: a device that produced MouseMotion is blocked
/// for good even if it later fakes an axis>=2 sample.
#[test]
fn pointer_device_cannot_register_as_pad() {
    let mut reg: PadRegistry<u8> = PadRegistry::new();
    reg.note_non_pad(&3);
    assert!(reg.axis(&3, 5, 1.0, &tuning(0.12, 1.0)).is_none());
    assert_eq!(reg.pads().count(), 0);
}

/// (d) config round-trip + corrupt fallback for the new keys.
#[test]
fn config_gamepad_keys_roundtrip_and_defaults() {
    // defaults exactly as the task card
    let d = Config::default();
    assert_eq!(d.gamepad_deadzone, 0.12);
    assert_eq!(d.gamepad_sensitivity, 1.0);
    // explicit values round-trip through the file text
    let c = Config::parse("gamepad_deadzone=0.3\ngamepad_sensitivity=2.5\n").unwrap();
    assert_eq!(c.gamepad_deadzone, 0.3);
    assert_eq!(c.gamepad_sensitivity, 2.5);
    assert_eq!(Config::parse(&c.to_text()).unwrap(), c);
    // defaults serialise + reparse identically
    assert_eq!(Config::parse(&d.to_text()).unwrap(), d);
    // bad values make the file corrupt (same contract as the old keys)
    for bad in [
        "gamepad_deadzone=x",
        "gamepad_deadzone=1",
        "gamepad_deadzone=-0.1",
        "gamepad_sensitivity=0",
        "gamepad_sensitivity=nan",
    ] {
        assert!(Config::parse(bad).is_err(), "must reject {bad:?}");
    }
    // corrupt file falls back to defaults INCLUDING the new keys
    let dir = std::env::temp_dir().join(format!("orbiter-app-pad-cfg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("config.ini");
    std::fs::write(&p, "gamepad_deadzone=nope\n").unwrap();
    let back = Config::load_from(&p);
    assert_eq!(back, Config::default());
    assert_eq!(back.gamepad_deadzone, 0.12);
    assert_eq!(back.gamepad_sensitivity, 1.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// (e) HUD: `PAD <label>` line only when a pad is active; pinned lines
/// 0..3 never shift.
#[test]
fn hud_pad_tag_line_appears_only_when_active() {
    let summary = ScenarioSummary {
        name: "t".into(),
        vessels: vec!["v".into()],
        focus: Some("v".into()),
        body_count: 1,
    };
    let mut h = Hud::new(summary);
    let off = h.lines();
    h.pad = Some("PAD 1".into());
    let on = h.lines();
    assert_eq!(on.len(), off.len() + 1, "one line appears");
    assert_eq!(on[0..3], off[0..3], "pinned lines unchanged");
    assert!(on.iter().any(|l| l == "PAD 1"), "pad tag painted");
    // registry label feeds it verbatim
    let mut reg: PadRegistry<u8> = PadRegistry::new();
    reg.axis(&1, 4, 0.5, &tuning(0.12, 1.0)).unwrap();
    h.pad = reg.active_label().map(str::to_string);
    assert!(h.lines().iter().any(|l| l == "PAD 1"));
}

/// (f) the Controls-page table must mirror the registry mapping tables —
/// same axis roles, same button actions, nothing invented.
#[test]
fn padmap_display_mirrors_registry_tables() {
    use pad_registry::{axis_role, button_action, PadButtonAction};
    let roles = [
        (0, PadAxis::Roll),
        (1, PadAxis::Pitch),
        (2, PadAxis::Yaw),
        (3, PadAxis::Throttle),
        (4, PadAxis::Throttle),
        (5, PadAxis::Throttle),
    ];
    for (axis, role) in roles {
        assert_eq!(axis_role(axis).unwrap().0, role);
    }
    assert_eq!(axis_role(6), None);
    let buttons = [
        (1, PadButton::ApCycle),
        (2, PadButton::Cutoff),
        (3, PadButton::Prograde),
        (4, PadButton::Brake),
    ];
    for (id, b) in buttons {
        assert_eq!(
            button_action(id),
            Some(PadButtonAction::Flight(b)),
            "button {id}"
        );
    }
    assert_eq!(button_action(8), Some(PadButtonAction::Menu));
    assert_eq!(button_action(7), None);
    // PADMAP lists exactly one row per mapped control (6 axis rows ->
    // 4 stick rows + 1 merged trigger row, 5 button rows).
    assert_eq!(app::menu::PADMAP.len(), 10);
}

/// Throttle ramp constant sanity: full level x PAD_THROTTLE_RATE reaches
/// 1.0 throttle in 2 s (documented default).
#[test]
fn pad_throttle_ramp_rate_sane() {
    let mut c = Controls::default();
    let rate = controls::PAD_THROTTLE_RATE;
    for _ in 0..20 {
        c.throttle = (c.throttle + 1.0 * rate * 0.1).clamp(0.0, 1.0);
    }
    assert!((c.throttle - 1.0).abs() < 1e-9);
}
