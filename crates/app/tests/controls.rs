// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T20b control-binding tests: (a) winit key -> KeyAction -> Effect mapping
//! incl. unknown-key no-op, (b) throttle/warp clamps + cutoff zeroing,
//! (c) focus-cycle wrap incl. empty-vessel scenario, plus the (e) `--shot`
//! integration run of the real binary (exit 0, PNG size/dims/non-black).
//! Tests NEVER open a window: only the pure control layer and the bin's
//! display-free `--shot` path are exercised.

use app::app::key_action;
use app::camera::{InputEvent, Key};
use app::controls::{
    self, Attitude, Command, Controls, Effect, Event, KeyAction, THROTTLE_STEP, WARP_MAX, WARP_MIN,
};
use winit::keyboard::{KeyCode, PhysicalKey};

fn code(c: KeyCode) -> PhysicalKey {
    PhysicalKey::Code(c)
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// (a) the full T20b binding table, and unbound keys are no-ops end to end.
#[test]
fn binding_table_maps_keys_to_effects_and_unknown_keys_noop() {
    let table = [
        (KeyCode::KeyA, KeyAction::YawLeft),
        (KeyCode::ArrowLeft, KeyAction::YawLeft),
        (KeyCode::KeyD, KeyAction::YawRight),
        (KeyCode::ArrowRight, KeyAction::YawRight),
        (KeyCode::KeyW, KeyAction::PitchUp),
        (KeyCode::ArrowUp, KeyAction::PitchUp),
        (KeyCode::KeyS, KeyAction::PitchDown),
        (KeyCode::ArrowDown, KeyAction::PitchDown),
        (KeyCode::KeyE, KeyAction::ZoomOut),
        // Q is zoom-IN now (it used to hard-quit mid-flight — retired by
        // user directive; quit lives only in the Esc menu).
        (KeyCode::KeyQ, KeyAction::ZoomIn),
        // Pilot-mode keys (C toggle, Z/V roll).
        (KeyCode::KeyC, KeyAction::PilotToggle),
        (KeyCode::KeyZ, KeyAction::RollLeft),
        (KeyCode::KeyV, KeyAction::RollRight),
        (KeyCode::KeyT, KeyAction::ThrottleUp),
        (KeyCode::KeyG, KeyAction::ThrottleDown),
        (KeyCode::KeyX, KeyAction::Cutoff),
        (KeyCode::KeyP, KeyAction::AttitudePrograde),
        (KeyCode::KeyR, KeyAction::AttitudeRetrograde),
        (KeyCode::KeyH, KeyAction::AttitudeHold),
        (KeyCode::BracketLeft, KeyAction::WarpSlower),
        (KeyCode::BracketRight, KeyAction::WarpFaster),
        (KeyCode::KeyF, KeyAction::FocusNext),
        // T44: undock + docking debug draw
        (KeyCode::KeyU, KeyAction::UndockFocus),
        (KeyCode::KeyK, KeyAction::DockDebugToggle),
        (KeyCode::F9, KeyAction::Save),
        // KeyQ -> ZoomIn is asserted above; Q->Quit is DEAD (user directive,
        // see no_physical_key_quits_the_game).
        // T36: Escape is no longer a Quit key — it opens/closes the overlay
        // menu (sim) or is a no-op (Launchpad), handled in app.rs directly.
    ];
    for (key, action) in table {
        assert_eq!(key_action(&code(key)), Some(action), "key {key:?}");
    }
    // unbound physical keys produce no action, no event, no effect
    for key in [
        KeyCode::F1,
        KeyCode::Digit5,
        KeyCode::Space,
        KeyCode::Escape,
    ] {
        let action = key_action(&code(key));
        assert_eq!(action, None, "{key:?} must be unbound");
        let event = action.map(Event::Key);
        assert!(event.and_then(|e| controls::classify_look(&e)).is_none());
    }
}

/// (a) classify: every Event -> the documented Effect (camera passthrough).
#[test]
fn classify_maps_events_to_effects() {
    use KeyAction::*;
    let cases = [
        (ThrottleUp, Effect::Throttle(THROTTLE_STEP)),
        (ThrottleDown, Effect::Throttle(-THROTTLE_STEP)),
        (Cutoff, Effect::Cutoff),
        (AttitudePrograde, Effect::Attitude(Attitude::Prograde)),
        (AttitudeRetrograde, Effect::Attitude(Attitude::Retrograde)),
        (AttitudeHold, Effect::Attitude(Attitude::Hold)),
        (WarpSlower, Effect::Warp(0.5)),
        (WarpFaster, Effect::Warp(2.0)),
        (FocusNext, Effect::Focus),
        (Save, Effect::Save),
        (DockDebugToggle, Effect::DockDebug),
        (UndockFocus, Effect::Undock),
        (Quit, Effect::Quit),
        (YawLeft, Effect::Camera(InputEvent::KeyPress(Key::YawLeft))),
        (
            PitchDown,
            Effect::Camera(InputEvent::KeyPress(Key::PitchDown)),
        ),
        (ZoomOut, Effect::Camera(InputEvent::KeyPress(Key::ZoomOut))),
    ];
    for (key, effect) in cases {
        assert_eq!(controls::classify_look(&Event::Key(key)), Some(effect));
    }
    assert_eq!(
        controls::classify_look(&Event::Scroll(1.5)),
        Some(Effect::Camera(InputEvent::Scroll(1.5)))
    );
    assert_eq!(
        controls::classify_look(&Event::MouseDelta { dx: 3.0, dy: -2.0 }),
        Some(Effect::Camera(InputEvent::MouseDelta { dx: 3.0, dy: -2.0 }))
    );
}

/// (b) throttle clamps 0..1 in 0.25 steps, cutoff zeroes, warp clamps
/// 1..1000 by /2 and x2 factors; flight-state effects return no Command.
#[test]
fn throttle_warp_clamps_and_cutoff_zeroes() {
    let mut c = Controls::default();
    assert_eq!((c.throttle, c.warp), (0.0, WARP_MIN));
    for _ in 0..5 {
        assert_eq!(
            c.apply(controls::classify_look(&Event::Key(KeyAction::ThrottleUp))),
            Command::None
        );
    }
    assert_eq!(c.throttle, 1.0, "T clamps at full after 4 steps");
    for _ in 0..8 {
        c.apply(controls::classify_look(&Event::Key(
            KeyAction::ThrottleDown,
        )));
    }
    assert_eq!(c.throttle, 0.0, "G clamps at zero");
    for _ in 0..3 {
        c.apply(controls::classify_look(&Event::Key(KeyAction::ThrottleUp)));
    }
    assert_eq!(c.throttle, 0.75);
    c.apply(controls::classify_look(&Event::Key(KeyAction::Cutoff)));
    assert_eq!(c.throttle, 0.0, "X = cutoff zeroes throttle");
    // warp: 1x -> 512x -> clamps 1000x; back down halves; never below 1x
    for _ in 0..10 {
        c.apply(controls::classify_look(&Event::Key(KeyAction::WarpFaster)));
    }
    assert_eq!(c.warp, WARP_MAX, "warp clamps at 1000 (2^10 = 1024)");
    for _ in 0..15 {
        c.apply(controls::classify_look(&Event::Key(KeyAction::WarpSlower)));
    }
    assert_eq!(c.warp, WARP_MIN, "warp clamps at 1x");
    // non-flight effects come back as Commands
    let mut d = Controls::default();
    assert_eq!(
        d.apply(controls::classify_look(&Event::Key(KeyAction::FocusNext))),
        Command::Focus
    );
    // T27: F9 press -> Save command (pure mapping, no window)
    assert_eq!(key_action(&code(KeyCode::F9)), Some(KeyAction::Save));
    assert_eq!(
        d.apply(controls::classify_look(&Event::Key(KeyAction::Save))),
        Command::Save
    );
    assert_eq!(
        d.apply(controls::classify_look(&Event::Key(
            KeyAction::AttitudeHold
        ))),
        Command::SetAttitude(Attitude::Hold)
    );
    assert_eq!(
        d.apply(controls::classify_look(&Event::Key(KeyAction::Quit))),
        Command::Quit
    );
    assert_eq!(
        d.apply(controls::classify_look(&Event::Scroll(-1.0))),
        Command::Camera(InputEvent::Scroll(-1.0))
    );
    assert_eq!(d.apply(None), Command::None, "no effect = no command");
}

/// (c) focus cycle wraps over the vessel list; empty scenarios stay `None`
/// (no panic, focus simply unavailable).
#[test]
fn focus_cycle_wraps_including_empty_vessel_list() {
    let vessels: Vec<String> = ["ISS", "Mir", "Shuttle"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(controls::next_focus(&vessels, None), Some(0));
    assert_eq!(controls::next_focus(&vessels, Some(0)), Some(1));
    assert_eq!(controls::next_focus(&vessels, Some(2)), Some(0), "wraps");
    let one = vec!["ISS".to_string()];
    assert_eq!(controls::next_focus(&one, Some(0)), Some(0));
    let empty: Vec<String> = Vec::new();
    assert_eq!(controls::next_focus(&empty, None), None);
    assert_eq!(controls::next_focus(&empty, Some(7)), None, "no panic");
}

/// `--shot OUT.png` parses into Args (and defaults to None otherwise).
#[test]
fn shot_flag_parses() {
    let a = app::app::parse_args(&[
        "x.scn".into(),
        "--shot".into(),
        "out.png".into(),
        "--width".into(),
        "1280".into(),
        "--height".into(),
        "720".into(),
    ])
    .expect("parses");
    assert_eq!(a.shot, Some(std::path::PathBuf::from("out.png")));
    assert_eq!((a.width, a.height), (1280, 720));
    let b = app::app::parse_args(&["x.scn".into()]).expect("parses");
    assert_eq!(b.shot, None);
    assert_eq!((b.width, b.height), (1280, 720), "default shot frame");
}

/// T22: `--frames N` / `--capture PATH` parse into Args; defaults are None;
/// `--capture` alone implies `--frames 1`; bad numbers are usage errors.
#[test]
fn frames_and_capture_flags_parse() {
    let a = app::app::parse_args(&[
        "s.scn".into(),
        "--frames".into(),
        "90".into(),
        "--capture".into(),
        "/tmp/t.png".into(),
    ])
    .expect("parses");
    assert_eq!(a.frames, Some(90));
    assert_eq!(a.capture, Some(std::path::PathBuf::from("/tmp/t.png")));
    assert_eq!(a.shot, None, "capture is not shot");
    let d = app::app::parse_args(&["s.scn".into()]).expect("defaults");
    assert_eq!(d.frames, None);
    assert_eq!(d.capture, None);
    let c = app::app::parse_args(&["--capture".into(), "c.png".into()]).expect("capture alone");
    assert_eq!(c.frames, Some(1), "capture alone captures frame 1");
    assert!(
        app::app::parse_args(&["--frames".into(), "x".into()]).is_err(),
        "bad number"
    );
    assert!(
        app::app::parse_args(&["--frames".into()]).is_err(),
        "missing value"
    );
}

/// T27: `--save-dir DIR` parses into Args, defaults to None, missing value
/// is a usage error.
#[test]
fn save_dir_flag_parses() {
    let a =
        app::app::parse_args(&["s.scn".into(), "--save-dir".into(), "out".into()]).expect("parses");
    assert_eq!(a.save_dir, Some(std::path::PathBuf::from("out")));
    let d = app::app::parse_args(&["s.scn".into()]).expect("defaults");
    assert_eq!(d.save_dir, None);
    assert!(
        app::app::parse_args(&["--save-dir".into()]).is_err(),
        "missing value"
    );
}

/// (e) integration: run the real bin with the ISS fixture + `--shot` with
/// DISPLAY/WAYLAND_DISPLAY removed (proves the flag needs no display).
/// Assert exit 0, file >= 100 KB, IHDR dims 1280x720 read straight from the
/// bytes, then decode through `renderer::load_rgba` (the renderer's existing
/// PNG loader — no new deps) and count > 10k non-black pixels. Skips (like
/// the renderer GPU tests) when no adapter exists on this leg.
#[test]
fn shot_bin_writes_nonblack_png_without_display() {
    if let Err(e) = renderer::Renderer::headless(8, 8) {
        eprintln!("SKIP: no GPU adapter on this leg: {e}");
        return;
    }
    let out = std::env::temp_dir().join(format!("orbiter-app-shot-{}.png", std::process::id()));
    let _ = std::fs::remove_file(&out);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_orbiter-app"))
        .arg(fixture("upstream_iss.scn"))
        .arg("--shot")
        .arg(&out)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("orbiter-app bin runs");
    assert!(
        output.status.success(),
        "exit {:?}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&out).expect("PNG written");
    assert!(
        bytes.len() >= 100_000,
        "shot PNG must be >= 100 KB, got {} B",
        bytes.len()
    );
    // IHDR straight from the bytes: signature + length + "IHDR" + BE dims
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    assert_eq!(&bytes[12..16], b"IHDR");
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert_eq!((w, h), (1280, 720), "IHDR frame size");
    let img = renderer::load_rgba(&out).expect("decodes through renderer");
    assert_eq!((img.width(), img.height()), (1280, 720));
    let nonblack = img
        .pixels()
        .filter(|p| (p.0[0] as u32 + p.0[1] as u32 + p.0[2] as u32) > 24)
        .count();
    eprintln!("shot: {} B, nonblack pixels: {nonblack}", bytes.len());
    assert!(
        nonblack > 10_000,
        "frame must show real content, {nonblack} lit px"
    );
    let _ = std::fs::remove_file(&out);
}

/// T43 (issue #3): the AP-cycle and parking-brake bindings classify to
/// their effects and reach the app loop as Commands.
#[test]
fn ap_and_brake_bindings_classify() {
    let ev = |k| controls::classify_look(&Event::Key(k));
    assert_eq!(ev(KeyAction::ApCycle), Some(Effect::ApCycle));
    assert_eq!(ev(KeyAction::BrakeToggle), Some(Effect::BrakeToggle));
    // physical keys (must mirror app::key_action / KEY_HELP, T36 rule)
    assert_eq!(key_action(&code(KeyCode::KeyN)), Some(KeyAction::ApCycle));
    assert_eq!(
        key_action(&code(KeyCode::KeyB)),
        Some(KeyAction::BrakeToggle)
    );
    // folding must not touch throttle/warp, only emit the command
    let mut c = Controls {
        throttle: 0.4,
        warp: 8.0,
        ..Default::default()
    };
    assert_eq!(c.apply(ev(KeyAction::ApCycle)), Command::ApCycle);
    assert_eq!(c.apply(ev(KeyAction::BrakeToggle)), Command::BrakeToggle);
    assert_eq!(c.throttle, 0.4);
    assert_eq!(c.warp, 8.0);
}

/// T48 (issue #8): the L exterior-lights binding classifies and folds to
/// Command::Lights without touching throttle/warp (L was free: upstream
/// 2024 Keymap.cpp has no light key; DG uses the VC panel switch).
#[test]
fn lights_toggle_classifies() {
    let ev = |k| controls::classify_look(&Event::Key(k));
    assert_eq!(ev(KeyAction::LightsToggle), Some(Effect::Lights));
    assert_eq!(
        key_action(&code(KeyCode::KeyL)),
        Some(KeyAction::LightsToggle)
    );
    let mut c = Controls {
        throttle: 0.4,
        warp: 8.0,
        ..Default::default()
    };
    assert_eq!(c.apply(ev(KeyAction::LightsToggle)), Command::Lights);
    assert_eq!(c.throttle, 0.4);
    assert_eq!(c.warp, 8.0);
}

/// Issue #18 keymap half: the F key must reach `Command::Focus` AND the
/// resulting camera transition (next_focus + retarget — exactly what
/// `app.rs` does) must leave the orbit state untouched. Keymap and camera
/// persistence pinned in one headless test.
#[test]
fn f_focus_command_preserves_camera_orbit_state() {
    use app::camera::{CameraTarget, InputEvent, Key, OrbitCamera};
    let mut ctrl = Controls::default();
    let cmd = ctrl.apply(controls::classify_look(&Event::Key(
        key_action(&code(KeyCode::KeyF)).expect("F is bound"),
    )));
    assert_eq!(cmd, Command::Focus, "F key -> focus command");

    let vessels = vec!["Ares".to_string(), "ISS".to_string()];
    let mut cam = OrbitCamera::new(CameraTarget::Body("Earth".into()));
    cam.apply(&InputEvent::KeyPress(Key::YawLeft));
    cam.apply(&InputEvent::Scroll(2.0));
    cam.update(1.0 / 60.0);
    let (yaw, pitch, dist, zoom, level_yaw) =
        (cam.yaw, cam.pitch, cam.distance, cam.zoom, cam.level_yaw);
    assert!(
        level_yaw != 0.0 && dist != 1.0e7,
        "preset state is non-default"
    );

    // The exact app.rs Command::Focus transition.
    let i = controls::next_focus(&vessels, None).unwrap();
    cam.retarget(CameraTarget::Vessel(vessels[i].clone()));

    assert_eq!(cam.target, CameraTarget::Vessel("Ares".into()));
    assert_eq!(
        (cam.yaw, cam.pitch, cam.distance, cam.zoom, cam.level_yaw),
        (yaw, pitch, dist, zoom, level_yaw),
        "orbit state reset by focus transition"
    );
}

// ---------------------------------------------------------------------------
// Pilot mode (WASD flies the focus vessel; C toggles; no key quits)
// ---------------------------------------------------------------------------

use app::controls::Mode;
use app::pad_registry::PadAxis;

/// PILOT (default): WASD/arrows classify to RCS PadAxis effects — the SAME
/// actuation events the gamepad emits — press = full level, release = 0,
/// routed by `app::latch_rcs_axis` into the focus vessel's RCS bits via
/// `RcsInput::from_levels` (asserted bit-for-bit here, no sim needed).
#[test]
fn pilot_wasd_produces_attitude_torque_routed_to_rcs_bits() {
    // binding -> effect per key, press + release
    let press = |k: KeyCode| {
        let a = key_action(&code(k)).expect("bound");
        controls::classify(&Event::Key(a), Mode::Pilot).expect("pilot effect")
    };
    let release = |k: KeyCode| {
        let a = key_action(&code(k)).expect("bound");
        controls::classify(&Event::KeyRelease(a), Mode::Pilot).expect("pilot release")
    };
    use Effect::PadAxis as PA;
    // LIVEQA-1 signs: levels are signed body torques, so nose-up/bank-left
    // press at -1 (see the note in `controls::classify`).
    assert_eq!(
        press(KeyCode::KeyW),
        PA {
            axis: PadAxis::Pitch,
            level: -1.0
        }
    );
    assert_eq!(
        press(KeyCode::ArrowDown),
        PA {
            axis: PadAxis::Pitch,
            level: 1.0
        }
    );
    assert_eq!(
        press(KeyCode::KeyA),
        PA {
            axis: PadAxis::Yaw,
            level: 1.0
        }
    );
    assert_eq!(
        press(KeyCode::KeyD),
        PA {
            axis: PadAxis::Yaw,
            level: -1.0
        }
    );
    assert_eq!(
        press(KeyCode::KeyZ),
        PA {
            axis: PadAxis::Roll,
            level: -1.0
        }
    );
    assert_eq!(
        press(KeyCode::KeyV),
        PA {
            axis: PadAxis::Roll,
            level: 1.0
        }
    );
    assert_eq!(
        release(KeyCode::KeyW),
        PA {
            axis: PadAxis::Pitch,
            level: 0.0
        }
    );

    // Command routing + latch -> focus-vessel RCS bits (exact draw_frame
    // fold: from_levels(Vec3(pitch, yaw, roll))).
    let mut c = Controls::default();
    let mut latch = [0.0f64; 3];
    let cmd = c.apply(controls::classify(
        &Event::Key(KeyAction::PitchUp),
        Mode::Pilot,
    ));
    match cmd {
        Command::PadAxis { axis, level } => {
            assert_eq!(axis, PadAxis::Pitch);
            app::app::latch_rcs_axis(&mut latch, axis, level);
        }
        other => panic!("expected PadAxis command, got {other:?}"),
    }
    let bits = physics::RcsInput::from_levels(obcore::Vec3::new(latch[1], latch[2], latch[0]));
    assert_eq!(
        bits,
        physics::RcsInput(physics::RcsInput::BACK),
        "W press = pitch -X bit (nose-up, LIVEQA-1)"
    );
    // release zeroes the latch bit again
    let cmd = c.apply(controls::classify(
        &Event::KeyRelease(KeyAction::PitchUp),
        Mode::Pilot,
    ));
    if let Command::PadAxis { axis, level } = cmd {
        app::app::latch_rcs_axis(&mut latch, axis, level);
    }
    let bits = physics::RcsInput::from_levels(obcore::Vec3::new(latch[1], latch[2], latch[0]));
    assert_eq!(bits.0, 0, "release must silence the RCS bits");
}

/// Default mode is Pilot (scenario boot is flyable); C toggles both ways;
/// in LOOK the same WASD keys produce Camera events (the classic mapping).
#[test]
fn c_toggles_pilot_look_and_wasd_follows_mode() {
    let mut c = Controls::default();
    assert_eq!(c.mode, Mode::Pilot);
    let cmd = c.apply(controls::classify(
        &Event::Key(KeyAction::PilotToggle),
        Mode::Pilot,
    ));
    assert_eq!(cmd, Command::ModeChanged(Mode::Look));
    assert_eq!(c.mode, Mode::Look);
    assert_eq!(
        controls::classify(&Event::Key(KeyAction::PitchUp), Mode::Look),
        Some(Effect::Camera(app::camera::InputEvent::KeyPress(
            app::camera::Key::PitchUp
        )))
    );
    // roll keys are pilot-only no-ops in Look. Look rotation-key
    // releases DO route (F6 level latch zeroes on release).
    assert_eq!(
        controls::classify(&Event::Key(KeyAction::RollLeft), Mode::Look),
        None
    );
    assert_eq!(
        controls::classify(&Event::KeyRelease(KeyAction::PitchUp), Mode::Look),
        Some(Effect::Camera(app::camera::InputEvent::KeyRelease(
            app::camera::Key::PitchUp
        )))
    );
    // toggle back
    let cmd = c.apply(controls::classify(
        &Event::Key(KeyAction::PilotToggle),
        Mode::Look,
    ));
    assert_eq!(cmd, Command::ModeChanged(Mode::Pilot));
    assert_eq!(c.mode, Mode::Pilot);
}

/// Q-QUIT MUST DIE (user directive): walking the physical-key map, NO key
/// produces Quit in either mode, in either press phase; Q itself is ZoomIn.
#[test]
fn no_physical_key_quits_the_game() {
    let letters = "abcdefghijklmnopqrstuvwxyz".chars();
    let mut codes: Vec<KeyCode> = letters
        .map(|c| match c {
            'a' => KeyCode::KeyA,
            'b' => KeyCode::KeyB,
            'c' => KeyCode::KeyC,
            'd' => KeyCode::KeyD,
            'e' => KeyCode::KeyE,
            'f' => KeyCode::KeyF,
            'g' => KeyCode::KeyG,
            'h' => KeyCode::KeyH,
            'i' => KeyCode::KeyI,
            'j' => KeyCode::KeyJ,
            'k' => KeyCode::KeyK,
            'l' => KeyCode::KeyL,
            'm' => KeyCode::KeyM,
            'n' => KeyCode::KeyN,
            'o' => KeyCode::KeyO,
            'p' => KeyCode::KeyP,
            'q' => KeyCode::KeyQ,
            'r' => KeyCode::KeyR,
            's' => KeyCode::KeyS,
            't' => KeyCode::KeyT,
            'u' => KeyCode::KeyU,
            'v' => KeyCode::KeyV,
            'w' => KeyCode::KeyW,
            'x' => KeyCode::KeyX,
            'y' => KeyCode::KeyY,
            'z' => KeyCode::KeyZ,
            _ => unreachable!(),
        })
        .collect();
    codes.extend([
        KeyCode::ArrowUp,
        KeyCode::ArrowDown,
        KeyCode::ArrowLeft,
        KeyCode::ArrowRight,
        KeyCode::Space,
        KeyCode::Tab,
        KeyCode::Enter,
        KeyCode::Escape,
        KeyCode::Backspace,
        KeyCode::BracketLeft,
        KeyCode::BracketRight,
        KeyCode::Comma,
        KeyCode::Period,
        KeyCode::Slash,
        KeyCode::Semicolon,
        KeyCode::Minus,
        KeyCode::Equal,
        KeyCode::Quote,
        KeyCode::Backslash,
        KeyCode::Backquote,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Insert,
        KeyCode::Delete,
        KeyCode::F1,
        KeyCode::F2,
        KeyCode::F3,
        KeyCode::F4,
        KeyCode::F5,
        KeyCode::F6,
        KeyCode::F7,
        KeyCode::F8,
        KeyCode::F9,
        KeyCode::F10,
        KeyCode::F11,
        KeyCode::F12,
        KeyCode::Digit0,
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ]);
    assert_eq!(key_action(&code(KeyCode::KeyQ)), Some(KeyAction::ZoomIn));
    for kc in codes {
        let Some(action) = key_action(&code(kc)) else {
            continue;
        };
        assert_ne!(action, KeyAction::Quit, "{kc:?} must not map to Quit");
        for mode in [Mode::Look, Mode::Pilot] {
            for ev in [Event::Key(action), Event::KeyRelease(action)] {
                let mut c = Controls::default();
                let cmd = c.apply(controls::classify(&ev, mode));
                assert_ne!(cmd, Command::Quit, "{kc:?} {ev:?} {mode:?} must not quit");
            }
        }
    }
}

/// `--input-script` parsing: press/release, names, errors.
#[test]
fn input_script_parses_press_release_and_rejects_junk() {
    use app::app::parse_script;
    assert_eq!(
        parse_script("30:W+300:^W").unwrap(),
        vec![
            (30, KeyAction::PitchUp, true),
            (300, KeyAction::PitchUp, false),
        ]
    );
    assert_eq!(
        parse_script("20:T+21:T").unwrap(),
        vec![
            (20, KeyAction::ThrottleUp, true),
            (21, KeyAction::ThrottleUp, true)
        ]
    );
    assert_eq!(
        parse_script("5:Up").unwrap(),
        vec![(5, KeyAction::PitchUp, true)]
    );
    assert!(parse_script("20W").is_err()); // no colon
    assert!(parse_script("x:W").is_err()); // bad frame
    assert!(parse_script("1:§").is_err()); // unknown key
    assert!(parse_script("1:F2").is_err()); // bound? F2 unbound -> error
    assert_eq!(parse_script("").unwrap(), vec![]);
}
