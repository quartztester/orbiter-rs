# AUDIT_STUCK — "objects not moving / not rendering / some systems stuck"

HEAD 8a52d77, llvmpipe+Xvfb (libXi/libXcursor vendored into ~/.local to make winit load).
Sessions driven with `--input-script` + `probe frame=` lines + `ORBITER_DEBUG_DRAW=1`
(`[cam]`/`[draw]` lines) + `--capture` vision inspection. Reference clock: the single
`dt_sim = dt.min(0.25) * warp` site (app.rs:3109) -> `scene.mjd` (app.rs:3188) is ALIVE:
HUD alt/vel/orbit, mjd, ephemeris sky/sun, chase camera target and every vessel sim all
track it (suite `playability` epoch-rate probe: `1.200e-6 -> 5.647e-6 d/frame` after `]`).

## Verdicts on the six probe tasks

- (a) THROTTLE ALIVE. `5:T x4` -> `thr=0.0000->1.0000`, `thrN=0->300000.0`,
  `v=407.9->414.4->546.2->5480.1 m/s`, posx moves 5.0549e6->5.5624e6; `G` steps it back
  (`thr 0.5000->0.2500`); HUD line `thr 25% | PILOT | warp 0.1 s/step` transcribed from
  capture (hud.rs:170-173 fed by app.rs:3204-3215). sim+HUD+position all move together.
- (b) RCS TRANSLATION: DEAD FEATURE, not a seam — nothing was ever plumbed. See Finding 2.
- (c) CAMERA FOLLOWS VESSEL: ALIVE. `[cam] target == sim pos` every frame; LEO capture
  (DG ISS Approach) shows the hull centered with Earth limb/stars/texture;
  `eye-target = 154 m` at 359 km alt. But see Finding 1 (pinned to 1283 m near surfaces).
- (d) DRAWN HULL TRACKS SIM: ALIVE (a04cb30 works). `dg_launch_flight.rs` passes:
  "drawn hull live-offset: min=91365 m max=91365 m vs sim slide 91365 m"; `[draw] DG1
  view_c=(-0.000,0.000,-8.298) culled=false` puts the live hull dead-center of the frame.
- (e) MULTI-VESSEL: ALIVE. `step_addon_sims` loops ALL sims (app.rs:1683
  `for (name, sim) in sims.iter_mut()`); measured: DG-01 advanced 13.7 km during
  frames 100-110 while ISS was focused, ISS advanced 13 km during frames 110-120
  while DG-01 was focused (DG ISS Approach, F-cycled fi 1<->0).
- (f) WARP MOVES EPHEMERIS TARGETS: ALIVE. At warp 64 the heliocentric camera target
  advances 1.0e7 m/frame-window = Earth's 29.8 km/s orbital rate (warp-1 run measured
  29.6 km/s ground-truth); mjd advances at `warp x real dt` exactly.
  Note `[`/`]` are x0.5/x2 (WARP_FACTOR=2, controls.rs) — 10x/100x come from the
  time panel presets (issue #38), brackets give 8x/64x.

## Finding 1 (HIGH): chase eye pinned to Earth's "skin" = +1274 m — grounded/low-altitude
vessels render ~10 px, zoom keys look dead, view is a featureless grey/brown field.
- file:line: crates/app/src/camera.rs:482 (`let skin = b.radius * 1.0002;`) applied at
  app.rs:3285 (`view.eye = camera::raise_out_of_bodies(&scene.eph, &scene.mjd, view.eye);`)
  AFTER pilot_view/chase_settle.
- Mechanism: skin = R*1.0002 = Earth radius + 1274 m. ANY eye below 1274 m above the
  sphere is pushed radially out to it, overriding the chase distance the user just set.
  The dg_launch pad vessel lives at alt 0 forever (ground clamp), so the eye is pinned:
  measured `|eye-target| = 1283.0 m` constant for ALL 120 frames of a warp-1 run and
  1263 m at warp 64 — exactly sqrt(1274^2 + 150^2) = 1282.8 m, i.e. the skin distance.
  Q/E change `chase_dist` (probe `chase=91->116.8`) but the eye never moves.
- Evidence: `--capture` at frame 120: uniform grey ground / flat blue sky, hull NOT
  identifiable; zoomed crop shows <2 px of grey at the reticle. `[draw] DG1 ...
  radius=11.6m ... depth=8.298 r_view=0.0748` = ~9 px projected. User reads this as
  "objects not moving, objects not rendering" — everything IS moving, it is sub-pixel.
- Quote: camera.rs:472-474 "the eye could go UNDER a planet's spherical surface ...
  Push the eye radially just above whichever body sphere contains it".
- Fix: make the skin an altitude, not a radius fraction — e.g.
  `skin = b.radius + b.radius.min(1.0e5).max(10.0) * 0.0` → simply
  `skin = b.radius + 10.0` (10 m), or clamp only below `radius` proper
  (`skin = b.radius`), keeping 8a52d77's interior-view fix while letting the chase eye
  fly at 20-5000 m as CHASE_MIN/CHASE_MAX intend.

## Finding 2 (MEDIUM): translational RCS does not exist end-to-end.
- file:line: crates/physics/src/vessel.rs:171-198 (RcsInput doc), vessel.rs:1412
  ("RCS torque is pure couple: no translational effect"); app.rs:310-347 (`key_action`
  — no Ctrl modifier, no translational KeyAction at all); controls.rs:141-184 (`Effect`
  enum — no translational variant); pad_registry `PadAxis` = Roll/Pitch/Yaw/Throttle only.
- Mechanism: upstream `THGROUP_ATT_*` translational groups were reduced to *torque*
  commands; no input route and no force term exists, so "RCS translations move the ship"
  can never happen — WASD/arrows in PILOT only rotate (verified: W hold rotates q, v
  unchanged).
- Quote: vessel.rs:173-176 "Six discrete RCS attitude keys, mirroring the upstream
  translational RCS group members ... reduced to *torque* commands ... a deliberate
  simplification".
- Fix: add `RcsInput` translation bits -> body-axis force `rcs_thrust_n * level` in
  `VesselSim::step` (the T11 translational tests already expect zero couple at lever 0),
  plus Ctrl+arrows in `key_action`/`classify`. Feature work, not a broken seam.

## Finding 3 (MEDIUM, red suite): `playability::pilot_q_e_zoom_changes_chase_distance`
FAILS at HEAD: "E must push the chase cam back out: 91 -> 116.8 -> 116.8".
- file:line: crates/app/src/app.rs:2902-2911 (`run_command` Pilot zoom branch),
  test crates/app/tests/playability.rs:590.
- Mechanism: Pilot zoom applies one multiplicative step per discrete KeyPress event;
  `--input-script` delivers exactly one `40:E` press, so `chase_dist` is (correctly)
  constant between frames 40 and 60 — there is no per-frame held-key ramp, and the
  script cannot generate X11 auto-repeat. The test asserts monotonic growth mid-hold.
  Real keyboards auto-repeat, so user-visible zoom works — but the suite is red and the
  probe has no way to see continuous zoom.
- Fix: either add `^[E` style repeat lines / assert per-event step in the test, or give
  Pilot zoom a latch (press=level, release=0) like the RCS axes.

## Finding 4 (LOW, probe blind spot): U (undock) is not observable on the probe channel.
Pressed U at frame 30 on a DOCKINFO pair (iss_rendezvous, focus STS-101): run exits 0,
motion continuous, but no probe field reflects dock state and the "DOCK ... undocked (U)"
notice (app.rs:3009) had been overwritten by the menu hint at capture time. Add a
`dock=` field to probe_line (app.rs:1144) to make this verifiable.

## Finding 5 (LOW, env): nondeterministic segfault at teardown.
The 300-frame session exited 139 AFTER printing `frames: 300` + capture (llvmpipe/X11
teardown; identical 60-300 frame reruns exit 0). Same family the a04cb30 message pins
with the render.rs GPU mutex ("nvidia parallel-teardown deadlock"). Not reproducible on
demand; no user-visible data loss (capture already written).

## Explicitly checked, alive (no action)
- HUD consumes the stepped focus sim every frame (app.rs:3189-3237) — capture shows
  alt/vel/warp/thr/kepler matching the probe values on the same frame.
- `scenario_items_live` live-state override matches by name and replaces pos+quat
  (renderer/src/scenario.rs:1151-1166); `[draw]` proves per-frame model translation.
- Throttle/keys: T/G/X-step verified incl. `thrN` wiring (300 kN class table,
  10 kN default visible on ISS: `thrN=10000.0 -> 2500.0` at thr=0.25).
- `scene.anim.step(dt_sim)` (app.rs:3160) and sky/atmosphere (app.rs:3312) ride the same
  sim clock; no second clock found — the old shim-clock pattern is gone.

## Caveats
- llvmpipe runs at ~4 fps; `dt.min(0.25)` makes the sim clock run at ~60 % of wall clock
  under this software renderer only — not a code bug on real GPUs.
- U-undock (Finding 4) and the ground-clamp climb physics (suite's
  "30-deg pitch stays clamped") were exercised but only partly observable; not audited
  beyond what is stated.
