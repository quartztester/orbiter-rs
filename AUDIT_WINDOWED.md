# AUDIT_WINDOWED.md — windowed app test suites, xvfb+lavapipe, HEAD 8a52d77

Scope: `crates/app/tests/{playability,playtest,menu,dg_launch_flight,controls}.rs`
run directly (prebuilt test binaries under `/tmp/opencode/build`, bin built with
`cargo build -j2 -p app --bins`, `RUST_TEST_THREADS=1`, every command after
`source ~/orbiter-env.sh`). Logs: `~/.hermes/cache/scratch/{suite}.log` (plain),
`{suite}.nc.log` (`--nocapture` — required: libtest swallows passing tests'
stderr, so hidden `SKIP:` eprintlns are invisible without it),
`playability.fix.log` / `playtest.fix.log` (after the xlib env fix, §F1).

## Headline

1. **The 13 windowed "must exit 0" failures were ONE environment bug, not app
   bugs**: the X client libs winit dlopens are not installed (§F1). With three
   missing .so files added via LD_LIBRARY_PATH, 12 of 13 pass; the one that
   still fails is a stale test expectation (§F3).
2. **The user symptom "dg_launch scene corrupted or frozen" REPRODUCES
   in-windowed as a flat-blue EMPTY 3D scene** (HUD + physics alive, zero
   geometry on screen) — and it is a **regression introduced by the HEAD
   commit 8a52d77 itself** (`raise_out_of_bodies` applied without view
   rescale) (§F2).
3. SKIP audit: `menu`, `controls`, `dg_launch_flight` print **no SKIP lines**.
   `playability` (4x) and `playtest` (1x) still print
   `SKIP: STS-61G scenario not present` — honest fixture-absence skips (no
   `SSV/` tree in this checkout), unrelated to xvfb/GPU.

## Suite results (native env, no changes)

| suite | result | detail |
|---|---|---|
| dg_launch_flight | **PASS 2/2** (~10 s) | headless-GPU legs, lavapipe real, no SKIP |
| menu | **PASS 19/19** (~10 s) | no SKIP (C++/headless gates all satisfied) |
| controls | **PASS 15/15** (~11 s) | incl. `shot_bin_writes_nonblack_png_without_display` (1280x720, >10k non-black px) |
| playability | FAIL 6/10 | all six: `binary must exit 0 / left: 1` (→ §F1); SSV legs SKIP |
| playtest | FAIL 7/8 | all seven: same `exit 1` (→ §F1); hold_w SKIPs |

## F1 — every windowed probe run dies in winit init: missing X client libraries

- **file:line**: `~/.cargo/.../winit-0.30.13/src/platform_impl/linux/x11/xdisplay.rs:318`
  (error string), surfacing at `crates/app/src/main.rs:196-198`
- **mechanism**: `xvfb-run` is present and starts Xvfb, so the harnesses'
  `xvfb-run --version` probe passes. The app then builds its winit event loop;
  the X11 backend dlopens libX11 + libXcursor + libXi + libXrandr (+
  libXrandr's own libXrender). Only libX11 (system) and libXrandr (vendored in
  `~/.local/usr/lib/x86_64-linux-gnu`) exist; **`libXcursor.so.1`,
  `libXi.so.6`, `libXrender.so.1` are nowhere on the box**, so `X11_BACKEND`
  init fails, `app::app::run(args)` returns `Err`, and main exits 1:
  ```
  error: os error at .../winit-0.30.13/src/platform_impl/linux/mod.rs:788: Failed to load one of xlib's shared libraries
  ```
  ```rust
  // main.rs:196
  if let Err(e) = app::app::run(args) {
      eprintln!("error: {e}");
      exit(1);
  }
  ```
  The harness SKIP gate never fires because it only skips on the narrow
  "exit 2 + stderr mentions Xvfb" signature
  (`crates/app/tests/playtest.rs:47-53`, playability.rs:96-102), so the
  failure is reported as `assertion failed: binary must exit 0`
  (playtest.rs:210 etc.) — an environment failure dressed as an app failure.
- **severity**: HIGH (blocks the entire windowed suite; zero coverage).
- **minimal fix**: install/vendor the three libs — `apt-get install
  libxcursor1 libxi6 libxrender1` on the test box, or drop the three `.so`
  into `~/.local/usr/lib/x86_64-linux-gnu/` (already on LD_LIBRARY_PATH via
  `orbiter-env.sh`). **Proven**: I extracted exactly these three debs into
  `~/.hermes/cache/scratch/xlibs/ext/usr/lib/x86_64-linux-gnu` (Ubuntu noble
  pool + debian pool for libXi) and exported it in LD_LIBRARY_PATH — the
  windowed dg_launch run then streamed probes and exited 0, and
  playability went 6 fail → 1 fail, playtest 7 fail → 0 fail (§F3).
  Consider also hardening the harness: a winit
  `XNotSupported` stderr signature should SKIP with a loud "X client libs
  missing" message instead of failing 13 tests.

## F2 — THE dg_launch symptom: blue empty 3D scene, regression in HEAD 8a52d77

- **Reproduces?** YES. `xvfb-run orbiter-app scenarios/dg_launch.scn --frames 120
  --capture p.png --width 640 --height 360` → captured frame = flat medium-blue
  viewport with only HUD overlays (status bar, "Press Esc…" hint, MFID, centre
  marker). **No Earth, no pad, no hull.** Not black, not garbled, not hung:
  the sim is live (`vel 0.667 km/s` climbing, probe `posx` integrating, run
  ends `exit 0`). "Corrupted" = yes (scene missing); "frozen" = no (physics,
  probes, clock all tick). The display-free `--shot` path (no winit, no
  raise) renders dg_launch **correctly** (Earth+starfield, exit 0, 487 KB PNG)
  — the defect is specific to the windowed pilot-view draw path.
- **file:line**: `crates/app/src/app.rs:3284-3285` (the raise) +
  `crates/app/src/camera.rs:474-493` (`raise_out_of_bodies`) +
  `crates/app/src/app.rs:4372-4384` (`flight_view` computed `scale=1/d`
  BEFORE the raise).
- **mechanism**: HEAD commit **8a52d77** ("camera eye never inside a body")
  added, on every drawn frame:
  ```rust
  // app.rs:3284
  // F1 (renderer audit): never let the eye sit inside a body.
  view.eye = camera::raise_out_of_bodies(&scene.eph, &scene.mjd, view.eye);
  ```
  with skin `= b.radius * 1.0002` (camera.rs:482) — for Earth that is
  **R + 1274 m**. The dg_launch pad chase eye (150 m behind, ~37 m above the
  pad, `CHASE_UP`) has radius ≈ R + 37 m < R + 1274 m, so EVERY frame the eye
  is teleported radially to the skin, 1283 m from the target. `view.scale`,
  `near`, `far` are never recomputed after the teleport (`flight_view` set
  `scale = 1/|eye−target| = 1/154.6` pre-raise). Live evidence
  (`ORBITER_DEBUG_DRAW=1`):
  ```
  [cam] eye=(-1.35816301072e11, 5.8998421745e10, -546290.3) target=...(-546605.7) scale=0.0064676
  [draw] DG1 ... depth=8.2980 r_view=0.0748  (|eye-target|=1283 m but 1 render unit = 154.6 m)
  ```
  scale-vs-distance off by 8.3×: planets/dome/frustum land misprojected and
  the frame composites as the clear-colour dome. Any landed/pad scenario
  (dg_launch = the shipped stock one) shows an empty blue world from Pilot
  mode — exactly "scene corrupted or frozen" while the HUD keeps flying.
- **severity**: CRITICAL (ships empty first impression on the flagship
  scenario; introduced by HEAD~0).
- **minimal fix**: one place, after the raise in `app.rs:3285`:
  ```rust
  let d = (view.eye - view.target).norm().max(1.0);
  view.scale = 1.0 / d; // + scale view.near/far by d/d_prev as flight_view's `pk` does
  ```
  and/or make the skin additive-capped so it never outranks a legitimate
  eye height: `skin = b.radius + (b.radius * 0.0002).min(50.0)`
  (camera.rs:482). The rescale is the root fix; the cap keeps pad cameras from
  being yanked 1.27 km off the deck in the first place.

## F3 — `pilot_q_e_zoom_changes_chase_distance` genuinely FAILS (stale expectation)

- **file:line**: `crates/app/tests/playability.rs:590-596` vs
  `crates/app/src/app.rs:2818-2821` (F4 auto-repeat filter, added in
  **19bb170**, HEAD~1) and `app.rs:2880-2881` (script queue pops each event
  exactly once).
- **mechanism**: script `10:Q+12:Q+30:^Q+40:E+60:^E`; Pilot chase zoom moves
  `chase_dist` one exponential step **per KeyPress event** (app.rs:2904-2910).
  The script feed synthesises one press + one release only
  (`while self.script.front()...pop_front()`), and since 19bb170 OS key-repeat
  is dropped for everything except throttle:
  ```rust
  if *repeat && !matches!(action, KeyAction::ThrottleUp | KeyAction::ThrottleDown) { return; }
  ```
  So E held 40→60 yields a single step: `91 -> 116.8 -> 116.8`, while the test
  asserts `e2.chase > e1.chase`. Fails on any platform, not just this env.
- **severity**: LOW (test-side; product behaviour is the intended F4 design).
- **minimal fix**: press E twice in the script —
  `"10:Q+12:Q+30:^Q+40:E+50:E"` — matching how Q's two presses are already fed.

## F4 — suite-level flake: concurrent windowed runs collide on one GPU

During the xlib-fixed playtest re-run, `playtest_dg_full_throttle_launches`
(300 frames) failed `exit 1` while my manual windowed runs happened to overlap
it; re-run in isolation it **PASSES** (74.8 s, `dv 805 m/s, slide 17780 m, alt
0.0`). The in-binary `WINDOWED` mutex (playtest.rs:28, playability.rs:35)
serializes only within one test binary — parallel suites / sibling agents on
the same lavapipe box still collide (their stderr was also captured empty →
`left: 1`). Note this box currently has other agents' `xvfb-run`+orbiter-app
processes running concurrently. Treat cross-suite windowed runs as one global
lane. (Also: several stale Xvfb servers `:77`, `:99`–`:104` are accumulating —
`xvfb-run -a` burns a new display per launch.)

## SKIP inventory (the "no SKIP lines" check)

- `menu.rs` — none. `controls.rs` — none. `dg_launch_flight.rs` — none.
- `playability.rs` — 4x `SKIP: STS-61G scenario not present` (ssv_* legs);
  `playtest.rs` — 1x same (hold_w). Cause: repo has no `SSV/Scenarios/...`
  tree (nor `Addon/ext/SSV_Atlantis.so`), so these are honest fixture skips,
  visible only under `--nocapture`. Not xvfb-related.

## What I did not check / risks

- Did not install system packages or touch the repo (read-only respected);
  the xlib proof uses scratch-extracted .so files via LD_LIBRARY_PATH — the
  parent should vendor them properly or apt-install on the test box.
- Did not A/B-build pre-8a52d77 to double-confirm F2 (mutating git forbidden);
  the pin rests on `git log -S` attribution + the eye/scale numeric mismatch,
  which is conclusive on its own.
- The 1274 m skin margin also affects any surface-level Look-mode eye, not
  only the Pilot chase path — the fix in F2 covers both, but Look-mode pad
  views deserve a pixel test once fixed.
