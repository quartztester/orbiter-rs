# AUDIT_INPUTRUN — live-window verification of the 66deed2 / e9a1fcb input fixes

HEAD `8a52d77`, 2026-12-21. All runs: `cargo -j2` debug build (`/tmp/opencode/build/debug/orbiter-app`),
Xvfb + lavapipe (`source ~/orbiter-env.sh`), tests `RUST_TEST_THREADS=1`. Live checks drove the real
binary via `--input-script` (keys) **and python-xlib XTEST fake input** (real pointer motion + wheel
ButtonPress/Release 4/5 → real `WindowEvent::MouseWheel` through winit), asserting on `probe frame=N`
lines only (never pixels). Harness: `/tmp/verify_input.py` (cases A–F).

## 0. Environment findings (affects every windowed number below)

- The "working X env" was NOT working at session start: `libXi/libXcursor/libXrender/libXinerama`
  were missing from `~/.local/usr/lib/x86_64-linux-gnu` (winit "Failed to load one of xlib's shared
  libraries"), and Xvfb aborts with `Failed to activate virtual core keyboard` unless given
  `-xkbdir $HOME/.local/usr/share/X11/xkb`. The libs appeared mid-session (parallel provisioning) and
  the local `xvfb-run` wrapper now passes `-xkbdir`; suite results below are from after that fix.
- The box is shared and hammered by parallel `python3 -c "while True: pass"` hogs
  (load avg 28–36 on 96 cores). Windowed runs flake: first suite pass showed 7/8 + 6/10 bogus
  failures (`binary must exit 0`, RC=101 under GPU contention, and the pre-fix env misses);
  reruns green. Every FAIL below was reproduced ≥2× before being reported.
- Harness pitfalls found (worth a test-harness skill, not app bugs): the probe pipe back-pressures
  the app at ~90 frames (drain thread required), and XTEST fakes ButtonPress **and** Release as one
  wheel step each (3 clicks = 6 `LineDelta` steps — e^±1.5, matches every measurement below).

## 1. Suites

| suite | result |
|---|---|
| `tests/controls.rs` | **15/15 pass** |
| `tests/gamepad.rs` | **11/11 pass** |
| `tests/camera.rs` | **7/7 pass** |
| `tests/issue38_time_panel.rs` | **12/12 pass** |
| `tests/playtest.rs` (windowed) | **8/8 pass** (after env fix; first run 7 FAILED were the env) |
| `tests/playability.rs` (windowed) | **9/10** — `pilot_q_e_zoom_changes_chase_distance` FAILS **reproducibly** (§2 item 4); `focus_cycles_...` flaked once under load, green on two reruns |

## 2. The 8 behavioral checks

### (1) Key press moves vessel / camera — VERIFIED
Mechanism: PILOT arrows latch `pad_rcs` → `RcsInput::from_levels` every frame
(`app.rs:2857`, `app.rs:3137`); LOOK arrows latch camera levels (`controls.rs:221-230` →
`camera.rs:217-231`), integrated at `camera.rs:247-248`.
Evidence (case A, script `10:Up+40:^Up+50:T+55:T+60:X`):
`pilot_up_quat_rad_frames11_40 = 0.09086` (vessel moved), probe `mode=PILOT` throughout.
Camera half: case B `mode@20: LOOK`, yaw moved on every held frame (§6); suite `playtest_look_arrows_move_camera` ok.

### (2) Throttle T ramps — VERIFIED
Mechanism: `KeyAction::ThrottleUp => Effect::Throttle(THROTTLE_STEP)`, `THROTTLE_STEP = 0.25`
(`controls.rs:14,240`); repeats survive the F4 filter only for throttle (`app.rs:2824`):
```rust
if *repeat && !matches!(action, KeyAction::ThrottleUp | KeyAction::ThrottleDown)
```
Evidence (case A): `thr@49=0.0 → thr@55=0.5` (two T presses at frames 50/55) `→ X@60: thr=0.0`.
Suites `playtest_throttle_t_raises_throttle` + `throttle_t_actually_accelerates_the_dg` ok.

### (3) Wheel zooms camera in Look mode — VERIFIED
Mechanism (`app.rs:2787-2796`):
```rust
WindowEvent::MouseWheel { delta, .. }
    if !self.mods.state().control_key()
        && self.ui == UiState::Sim
        && !self.egui_ctx.egui_wants_pointer_input() =>
{ ... self.route_event(CEvent::Scroll(d)); }
```
→ `camera.rs:214-216` `set_distance(distance * (-amount*SCROLL_GAIN).exp())`.
Evidence (case D, real XTEST wheel at window center, `mode=LOOK`):
`dist 2480015.2 →(3×wheel-up) 553366.2 (= ×e⁻¹·⁵) →(3×wheel-down) 2480015.2` — exact e±0.25 per step.
Keyboard path agrees: `5:C+10:Q+20:Q` → `dist 2480015.2→1931437.8→1504205.3`.

### (4) Pilot Q/E zoom changes chase distance — VERIFIED; committed test FAILS
Mechanism (`app.rs:2909-2916`, the F8 fix):
```rust
camera::InputEvent::KeyPress(camera::Key::ZoomIn)  => Some(camera_speed),
camera::InputEvent::KeyPress(camera::Key::ZoomOut) => Some(-camera_speed),
...
scene.chase_dist = (scene.chase_dist * (-a * camera::SCROLL_GAIN).exp()).clamp(CHASE_MIN, CHASE_MAX);
```
Evidence (case C, script `10:Q+12:Q+30:^Q+40:E+50:E+60:^E`, `mode=PILOT`):
`chase 150.0 →Q 116.8 →Q 91.0 (held 29: 91.0) →E 116.8 →E 150.0` — both directions, e^±0.25 steps, inside clamp.

**FAIL** `playability::pilot_q_e_zoom_changes_chase_distance` (reproduced 2×):
`E must push the chase cam back out: 91 -> 116.8 -> 116.8` (`playability.rs:590`).
Root cause: **test expectation, not the fix.** Q/E are edge-triggered (one step per *press*;
`camera.rs:230` `KeyPress(ZoomIn|ZoomOut) => {}` on release, no level) and the F4 repeat filter
(`app.rs:2824`) now intentionally drops auto-repeat for non-throttle actions — so *holding* E can
never ramp. The test presses E once (frame 40) and asserts growth at frame 60 with no second press;
it was committed in 66deed2 while X was broken and never ran green.
Minimal fix (test side): add a second press — script `"10:Q+12:Q+30:^Q+40:E+50:E+60:^E"` — keeping
the `e2.chase > e1.chase` assert. (Alternative, product side: level-latch zoom like F6 — bigger
change, changes tap semantics; not needed by the audit.)

### (5) Wheel over the open time panel (O) does NOT zoom the camera — VERIFIED
Mechanism: the `egui_wants_pointer_input` arm of the F5 gate above; egui 0.38
`context.rs:3508`: `egui_is_using_pointer() || (is_pointer_over_egui() && !any_down())`.
Evidence (case E on :77, A/B/A at the SAME viewport point (560,190), the panel's preset-list
rectangle, script `5:C+50:O+115:O`, full dist timeline):
- A  panel **closed** (`panel=0`), wheel after frame 12: `dist 2480015.2 → 553366.2` (delivery proof — the wheel reaches the camera at this exact pixel when the panel is absent).
- B  panel **open** (`panel@52=1`), wheel after frame 59: **zero dist changes** through frame 117 — the wheel scrolled the list, not the camera.
- A' panel **closed again** (`panel@117=0`), wheel after frame 120: `dist 553366.2 → 123472.7` — gate releases.

### (6) Held Look arrow rotates at a constant level-driven rate (F6) — VERIFIED
Mechanism (`camera.rs:217-231, 243-248`):
```rust
Key::YawLeft => self.level_yaw = 1.0,          // press latches
KeyRelease(Key::YawLeft | Key::YawRight) => self.level_yaw = 0.0,   // release zeroes
...
self.yaw += (self.vel_yaw + self.level_yaw * KEY_GAIN) * dt;        // rate = 0.5 rad/s, dt.min(0.25) (app.rs:3110)
```
Evidence (case B, script `5:C+10:Left+50:^Left`, wall-clock timed):
first frame after press already rotates at **0.507 rad/s** (= KEY_GAIN, no 500 ms repeat delay),
motion in 32/38 hold frames (the 6 gaps are sub-ms drain-read artifacts, zero per-sim-time
movement), late-hold samples steady at 0.47–0.53 rad/s, and **0.0 yaw delta after release**.
Pre-fix signature (single burst then dead frames until OS repeat, which scripts never emit) is
impossible here. Note: `Up` (pitch) clamps at the orbit pole mid-hold (`PITCH_LIMIT`, `camera.rs:249`) —
measured that way first; `Left` was used to measure the un-clamped axis.
The old impulse path `vel_yaw += KEY_GAIN` per press no longer exists for keys.

### (7) Mode switch clears camera levels — VERIFIED
Mechanism (`app.rs:3022-3027`):
```rust
controls::Command::ModeChanged(_) => {
    scene.chase = None;
    // F6: the release of a held Look key routes through Pilot classify
    // (Pilot attitude) and never reaches the camera — drop the levels on mode switch so they can't stick.
    scene.camera.level_yaw = 0.0;
    scene.camera.level_pitch = 0.0;
}
```
plus `*pad_rcs = [0.0; 3]` (`app.rs:2559, 2859`), `apply_ui` clears latches on every state change
(`app.rs:2306-2307`), and blur clears both latch sets (`app.rs:4295-4300`, F1 — present in tree).
Evidence (case F, script `5:C+10:Up+30:C+45:^Up+50:C`, Up physically held across both switches):
LOOK pitch gain while held `0.2513 rad/5f`; C at frame 30 → PILOT: camera stops AND vessel stays
frozen (`quat Δ 31→44 = 2e-05` — pad latch also cleared, F3 behavior); C back to LOOK at 50 with the
key already released: `dyaw=0.00000, dpitch=0.00000` over frames 52–58. A stuck level would show
≈0.5 rad/s (≈1.7 rad over that window).

### (8) Gamepad registration path — VERIFIED headless only (live pad impossible here: say so)
This box has **no `/dev/input`, no `/dev/uinput`, no physical pad** — a live device-event check
against the running binary is not possible (stated per task). The registration path was instead
exercised exactly as `App::on_device_event` feeds it (`pads.axis/note_non_pad`, DeviceEvent-equivalent
calls through `PadRegistry`): `tests/gamepad.rs` **11/11 pass**, including the F2-critical cases:
- `raw_axis_maps_to_thruster_command_with_expected_level` (gamepad.rs:78): axis 1 on an unclassified
  device → `None` (axis<2 gate, `pad_registry.rs:131`), axis 5 registers the pad + maps throttle.
- `pointer_device_cannot_register_as_pad` (gamepad.rs:229): `reg.note_non_pad(&3); assert!(reg.axis(&3,5,1.0,..).is_none())`.
- `multi_pad_first_active_others_ignored_loss_and_reattach` (unplug clears `blocked`, `pad_registry.rs:177`).

The X11 self-block root cause is fixed in code and consistent with those tests: `DE::MouseMotion`
no longer blocks the device (the `note_non_pad` call was removed, `app.rs:2487-2499` comment keeps
the rationale); only `DE::MouseWheel | DE::Key` block (`app.rs:2516`) and a registered pad is
excluded from the mouse-camera path to avoid X11 double-feed (`app.rs:2500`). Remaining gap
(documented in the source as a shortcut): true cross-platform pads need gilrs; X11 pads still only
register on first `axis>=2` motion.

## 3. Verdict

7 of 8 behaviors verified live in a real window (keys, throttle, wheel zoom, Q/E chase steps,
panel wheel-gate A/B/A, level-driven held rotation with OS-repeat independence, mode-switch level
clear). 1 committed test fails (`pilot_q_e_zoom_changes_chase_distance`): its hold-ramp expectation
contradicts the shipped edge-triggered Q/E semantics + F4 repeat filter; one-line script fix given
above. No product bug found in the 8 audited paths; all fix code is present at HEAD as quoted.

Not covered: live gamepad hardware (impossible in this env), Wayland/Windows/macOS pad claims,
F1 alt-tab blur verified by code inspection only (no WM to steal focus under Xvfb).
