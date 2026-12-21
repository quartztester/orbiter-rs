# Orbiter-rs INPUT SYSTEM AUDIT

Scope: `crates/app` event loop, egui routing, key/mouse/pad state tracking,
InputEvent→camera/flight paths, per-UiState gating. All winit/egui claims
verified against the vendored crate sources
(`~/.cargo/registry/.../winit-0.30.13`, `egui-winit-0.38.0`). Line numbers are
from `crates/app/src/` unless noted.

Why tests stay green while play "feels broken": every synthetic harness
(`pump_script`→`route_key`, tests/camera.rs, tests/controls.rs, tests/gamepad.rs)
injects events *after* `on_window_event`, so none of the routing/gating/focus
bugs below are exercised. F9: the `--input-script` path also bypasses the
pressed/repeat split.

---

## F1 — HIGH: No focus-lost handling → stuck attitude/throttle keys after alt-tab

**Where:** `app.rs:4208-4219` (`window_event`), latches applied at
`app.rs:3065-3071` and `app.rs:3056-3060`; grep confirms `WindowEvent::Focused`
is never matched anywhere in `crates/`.

**Offending code:**
```rust
fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
    match event {
        WindowEvent::CloseRequested => event_loop.exit(),
        WindowEvent::Resized(size) => { ... }
        WindowEvent::RedrawRequested => self.draw_frame(),
        _ => self.on_window_event(&event),
    }
}
```

**Mechanism:** Pilot-mode attitude keys are level-latched in `App::pad_rcs`
(press = ±1, release = 0, `controls::classify` → `Event::KeyRelease`). On X11 and
Wayland the OS does **not** deliver key-releases for keys still held when the
window loses focus, and winit synthesizes none. Hold `W`, Alt-Tab, release `W`,
come back → `pad_rcs[1]` stays `1.0`; `draw_frame` re-applies it to the focus
sim's RCS **every frame** (`rcs_input = RcsInput::from_levels(...)`) → the vessel
spins forever with no key pressed. Same for a held gamepad throttle stick
(`pad_throttle` keeps ramping `controls.throttle`, app.rs:3056-3060).

**Fix (minimal):** one arm in `window_event` before the catch-all:
```rust
WindowEvent::Focused(false) => {
    self.pad_rcs = [0.0; 3];
    self.pad_throttle = 0.0;
    self.on_window_event(&event);
}
```

---

## F2 — HIGH: Gamepad is dead on every platform; on X11 it self-blocks as a mouse

**Where:** `app.rs:2454-2461` (MouseMotion → `note_non_pad`),
`pad_registry.rs:160-164` (`note_non_pad`), `pad_registry.rs:190-193`
(`register` refuses blocked devices), `pad_registry.rs:212-218`
(pad registration requires `axis >= 2`).

**Offending code (app.rs:2454-2459):**
```rust
DE::MouseMotion { delta } => {
    // T36: camera input only reaches the camera in the plain
    // sim state ...
    self.pads.note_non_pad(&device_id);
```
```rust
// pad_registry.rs:190-193
fn register(&mut self, dev: &D) {
    if self.blocked.iter().any(|d| d == dev) {
        return;
    }
```

**Mechanism (verified in vendored winit):**
- **X11:** winit's XInput2 handler emits `DeviceEvent::Motion` per valuator for
  *every* analog slave device and then `DeviceEvent::MouseMotion` — its own
  source comment says "We assume that every XInput2 device with analog axes is
  a pointing device" (`winit-0.30.13/src/platform_impl/linux/x11/event_processor.rs:1448-1473`).
  So a gamepad's left-stick movement (axes 0/1) fires `MouseMotion` →
  `note_non_pad` blocks the DeviceId **permanently** (`blocked` is only cleared
  on unplug); `axis()` also refuses registration for `axis < 2`. The pad works
  only if the user happens to move a `axis>=2` control *first* (right-stick X) —
  hence "unreliable". Note the code comment in pad_registry.rs ("Platform
  reality check ... device loss/add via windows/event_loop.rs") is wrong about
  Windows.
- **Windows:** winit registers raw input for **mouse and keyboard only**
  (`winit-0.30.13/src/platform_impl/windows/raw_input.rs:149-162`,
  `register_all_mice_and_keyboards_for_raw_input`); joystick RawInput is never
  delivered → `DE::Motion/Button` never fire. Gamepad cannot work at all.
- **Wayland:** the only `DeviceEvent::Motion`/`MouseMotion` source is the
  relative pointer (axes 0/1) — no gamepads. **macOS:** none either.

**Fix (minimal, unblocks X11):** drop `self.pads.note_non_pad(&device_id);`
from the `DE::MouseMotion` arm (a real mouse never sends `Motion axis>=2`;
keyboards are already excluded via the `DE::Key` arm). One line; update the
pad_registry doc block. Full cross-platform pads need a `gilrs` backend —
explicitly out of scope, the current "shortcut:" comment should say the X11
first-axis race, not "devices that only ever send axes 0/1".

---

## F3 — HIGH/MED: Pad latches keep driving the sim while overlays are open (ship spins / throttle runs away behind the Esc menu)

**Where:** `app.rs:2493-2496` and `app.rs:2539-2541` (pad event gate),
`app.rs:3043` (`ui.in_sim()` still steps the sim),
`app.rs:3056-3060` (throttle ramp), `app.rs:3065-3071` (RCS latch).

**Offending code (app.rs:2492-2496, `DE::Motion` path):**
```rust
let ev = self.pads.axis(&device_id, *axis, *value, &tuning);
if let Some(ev) = ev {
    if self.ui != UiState::Sim {
        return;
    }
```

**Mechanism:** with the Esc/settings overlay up (`SimEsc`/`SimSettings`/…) the
sim keeps stepping (`in_sim()` is true, `menu.rs:474-483`), and `draw_frame`
applies `pad_rcs`/`pad_throttle` every frame. But pad *axis events* are dropped
whenever `ui != Sim` — so the release/centering event never reaches the latch.
Pull the throttle trigger, press Esc, let go → `pad_throttle` stays nonzero and
throttle ramps to 100% while you're in the settings page; hold a stick, open the
overlay, recenter → the vessel keeps rotating. The keyboard path is *not* gated
(release is routed in all states, app.rs:2756-2770), so keyboard and pad behave
inconsistently. Related: `route_event` early-returns when `scene` is `None`
(app.rs:2789-2791), so "Back to menu" → release held keys → latches persist into
the *next* scenario.

**Fix (minimal):** clear the latches on every state transition in `apply_ui`
(app.rs:2274-2289):
```rust
fn apply_ui(&mut self, next: UiState) {
    self.pad_rcs = [0.0; 3];
    self.pad_throttle = 0.0;
    ...
```

---

## F4 — MED: OS key auto-repeat is not filtered in the Sim state → toggle keys thrash

**Where:** `app.rs:2422-2438` (`pressed_key` extracts `repeat`), Sim fall-through
`app.rs:2739-2743`, routing `app.rs:2756-2770`.

**Offending code (app.rs:2433-2434 + 2767-2769):**
```rust
Some((*code, *repeat))
...
let pressed = matches!(state, ElementState::Pressed);
self.route_key(action, pressed);
```
(the `repeat` flag is dropped on the floor in the `UiState::Sim` branch; Menu
does it right: `if repeat { return; } // no auto-repeat zoomies in the list`,
app.rs:2587-2589)

**Mechanism:** with OS auto-repeat (~30 Hz after the ~500 ms delay) a held `C`
fires `PilotToggle` ~30×/s → Pilot/Look flip-flops; each `ModeChanged` clears
`pad_rcs` and `scene.chase = None` (app.rs:2963, 2800) → camera snaps between
orbit and chase every 33 ms. Same for `O` (time panel flicker), `K`, `L`, `B`,
`N`, `F` (focus cycle + chase re-snap per repeat), `U`, `X`, `P/R/H`.

**Fix (minimal):** in the `WindowEvent::KeyboardInput` arm,
`if repeat && !matches!(action, KeyAction::ThrottleUp | KeyAction::ThrottleDown | camera/arrows keys) { skip press }` —
i.e. ignore repeats for all toggle/one-shot actions (keep them for throttle and
camera motion, see F6).

---

## F5 — MED: Mouse wheel is routed to the camera in every state and even while egui owns the pointer

**Where:** `app.rs:2746-2754`; `wants_pointer_input`/`wants_keyboard_input`
appear nowhere in `crates/` (grep), and the `bool` returned by
`st.on_window_event` (app.rs:2561) is discarded (`let _ =`).

**Offending code (app.rs:2749-2754):**
```rust
WindowEvent::MouseWheel { delta, .. } if !self.mods.state().control_key() => {
    let d = match delta {
        MouseScrollDelta::LineDelta(_, y) => *y as f64,
        MouseScrollDelta::PixelDelta(p) => p.y / 50.0,
    };
    self.route_event(CEvent::Scroll(d));
}
```

**Mechanism:** scrolling the time-panel preset list (painted *in* `UiState::Sim`,
app.rs:3429-3483) scrolls the list **and** zooms the camera every frame of the
scroll; scrolling the Esc-overlay / SimSettings content zooms the hidden camera
behind the panel. (In `Menu` a scene isn't loaded, so it's inert there.) Only
Ctrl+wheel is excluded. The egui-vs-game split relies on two ad-hoc checks
(`m.focused().is_some()` for Q, state swallowing for keys) and never covers the
wheel.

**Fix (minimal):** gate the arm:
```rust
... if !self.mods.state().control_key()
    && self.ui == UiState::Sim && !self.egui_ctx.wants_pointer_input()
```

---

## F6 — MED: Look-mode camera keys are edge-triggered impulses → held-key motion depends on OS key-repeat

**Where:** `camera.rs:186-204` (`apply`), `camera.rs:214-233` (`update`),
`controls.rs:198-231` (classify: `KeyPress` only; releases ignored in Look,
`controls.rs:262-268`).

**Offending code (camera.rs:195-199, 231-232):**
```rust
InputEvent::KeyPress(key) => match key {
    Key::YawLeft => self.vel_yaw += KEY_GAIN,
    ...
self.vel_yaw *= DAMPING.powf(dt * 60.0);
self.vel_pitch *= DAMPING.powf(dt * 60.0);
```

**Mechanism:** in Look mode, WASD/arrows add `0.5 rad/s` *per press event* and
the velocity decays 10%/60 Hz-tick (≈ −99.8%/s). Nothing re-adds it while the
key is held: hold ArrowUp → a 0.5 rad/s burst, ~500 ms of near-stop (the
OS repeat delay), then rotation sustained only at the OS repeat rate, speed and
jitter (±~15% ripple) set by the per-OS repeat frequency — different on every
machine, the canonical "input feels unreliable". Pilot mode shows the right
pattern already (level latch via `Event::KeyRelease`); Look mode has no release
path at all.

**Fix (minimal):** make the four Look camera keys level-driven like Pilot's
attitude latch: on press latch a signed level, on release zero it, and in
`OrbitCamera::update` set `vel_yaw/vel_pitch = level * ROT_RATE` instead of
impulse-accumulate (or feed a per-frame impulse `KEY_GAIN*dt`). Keep wheel +
Q/E impulse semantics.

---

## F7 — LOW/MED: The Q guard blocks zoom for *any* focused egui widget, but Sim has no text fields

**Where:** `app.rs:2739-2743`.

**Offending code:**
```rust
UiState::Sim => {
    if code == KeyCode::KeyQ && self.egui_ctx.memory(|m| m.focused().is_some()) {
        return;
    }
}
```

**Mechanism:** the only focusable widgets in `UiState::Sim` are time-panel
buttons (app.rs:3446-3474). One click on a preset leaves that widget focused →
Q/E-zoom-in goes dead with no feedback until focus moves elsewhere — reads as
"key randomly stopped working". (Text fields exist only in Menu/Settings states,
where presses are already swallowed.)

**Fix (minimal):** delete the guard (Q quit lives only in the Esc menu now, and
no Sim-state text field exists), or check `m.focus().focused_id` against a
tracked TextEdit id.

---

## F8 — LOW: Pilot-mode Q/E zoom ignores the `camera_speed` setting

**Where:** `app.rs:2849-2857`.

**Offending code:**
```rust
let steps = match &ev {
    camera::InputEvent::Scroll(a) => Some(*a * camera_speed),
    camera::InputEvent::KeyPress(camera::Key::ZoomIn) => Some(1.0),
    camera::InputEvent::KeyPress(camera::Key::ZoomOut) => Some(-1.0),
    _ => None,
};
```

**Mechanism:** wheel scales with `camera_speed` here and key presses scale via
`scale_key_impulse` in Look mode (app.rs:2861-2863), but Pilot Q/E are hard
steps — Settings→camera speed does nothing for Q/E while flying.
**Fix:** `Some(camera_speed)` / `Some(-camera_speed)`.

---

## F9 — LOW (design wart): zoom amount is not shared between modes

Wheel/Q-E drive `camera.distance` in Look (camera.rs:192-194) but `chase_dist`
in Pilot (app.rs:2856); toggling with `C` loses the other mode's zoom entirely
(and Look→Pilot `scene.chase = None` re-snaps). One shared "zoom" scalar feeding
both views would fix it; flagging, not counting as a bug.

---

## Checked and *not* a bug (so the next auditor doesn't redo this)

- **MouseMotion cross-platform:** delivered on X11 (XI_RawMotion), Wayland
  (`zwp_relative_pointer_v1`, no pointer lock needed —
  `wayland/seat/pointer/relative_pointer.rs:55-79`), macOS and Windows; the
  mouse camera path is platform-fine.
- **Ctrl+wheel:** correct — `ModifiersChanged` is recorded (app.rs:2563-2565)
  before the wheel arm uses it, and the gesture reaches `apply_zoom_delta`.
- **No double wheel-zoom on X11:** only `WindowEvent::MouseWheel` is routed;
  the `DE::MouseWheel` arm only calls `note_non_pad`.
- **`scale_event` / `scale_key_impulse`** (camera.rs:347-377) are internally
  correct (additive velocity scale, multiplicative distance, clamp-aware).
- **`egui_state.handle_platform_output`** (app.rs:4014) in egui-winit 0.38 *is*
  the full output handler (clipboard `CopyText`, IME, cursor — lib.rs:1230-1268);
  the missing `handle_output` call other integrations use is not a defect in 0.38.
- **Keyboard releases during overlays are routed** (app.rs:2756-2770), so the
  Pilot latch does zero out there — only the pad path (F3) and blur (F1) stick.
- **`chase_settle`** (camera.rs:298-316) and the focus/mode re-snap logic are
  sound; `update()` guards non-finite dt/yaw.

## Priority order for the "unreliable or partially broken" report

F1 + F3 (+F2 if gamepads are advertised) are the actual gameplay-ruining bugs;
F4/F5/F6 are the "feels wrong on every machine" class; F7/F8 are the "works
sometimes" class.
