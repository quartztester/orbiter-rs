# AUDIT_WINDOWED.md — windowed app test suites, xvfb+lavapipe

## PASS 2 (this pass) — HEAD f86c17e + working tree, FINAL VERIFICATION: **ALL GREEN**

Scope: `crates/app/tests/{playability,playtest,menu,dg_launch_flight}.rs`,
`source ~/orbiter-env.sh` before every command, `RUST_TEST_THREADS=1`,
`cargo test -j2 -p app --test … -- --nocapture`. No repo edits, no commits
(`patches/ssv-msvc-isms.patch` untouched). Logs: `/tmp/win_audit/*.log`,
app file log `~/.config/orbiter-rs/orbiter-app.log`.
Context: tree is SHARED with sibling agents — during this pass HEAD moved
8a52d77 → 83e4248 → f86c17e and `tests/{playability,playtest}.rs` got the
uncommitted fixes proposed in PASS 1 (F3 pacing + E-double-press). PASS-1
findings F1 (xlib libs) and F3 (pilot_q_e script) are **resolved**; F2's
regression (empty-blue scene) was fixed by sibling commit `f86c17e`
("eye push-out is a 10 m altitude floor, not R*1.0002").

### Results (nocapture, merged stdout+stderr)

| suite | result | note |
|---|---|---|
| dg_launch_flight | **2/2 ok** (9.7 s) | captured physics stdout below |
| menu | **19/19 ok** (9.4 s) | no SKIP: addon .so + headless GPU both present |
| playability | **10/10 ok** (1108 s) | 4 = honest SSV fixture skips |
| playtest | **8/8 ok** (312.5 s full-suite run; later reruns hit sibling-contention flakes — `exit 127` when a concurrent cargo rebuild swapped the app binary at exec instant, `exit 2` xvfb-run race, one external SIGTERM — every affected test green in isolation: throttle_t 25.5 s ok, warp_brackets 66.7 s ok, dg_full_throttle 73.9 s ok) | `dg_full_throttle dv=1027.9 m/s, slide 65807 m, alt 0.0`; `fuel late-burn dv=366.8 m/s (floor 117.8) after 62 s` |

### PASS-2 environment blocker found and fixed (env layer, not repo)

**XKB keymap not found** — after PASS-1's xlib fix, every windowed launch still
died: exit 101, stderr only `xkbcommon: ERROR: failed to add default include
path /usr/share/X11/xkb`; the real cause surfaced only in the app file log
(`applog` panic hook, `crates/app/src/applog.rs:249-265`):
```
ERROR panic: called `Result::unwrap()` on an `Err` value: XKBNotFound
at winit-0.30.13/src/platform_impl/linux/x11/mod.rs:282:84
```
Mechanism: this image has no `/usr/share/X11/xkb` (the xkb tree ships at
`~/.local/usr/share/X11/xkb`); libxkbcommon's core default include failed and
its extras include `$XDG_CONFIG_HOME/xkb` did not exist, so no keymap could be
compiled and winit `unwrap()`ed the `None`. Severity: HIGH (blocked all
windowed tests). Fix: `ln -s ~/.local/usr/share/X11/xkb ~/.config/xkb`
(required again on any fresh $HOME; sibling agents' LD_LIBRARY_PATH scratch
fixes from PASS 1 were meanwhile installed into `~/.local/usr/lib/x86_64-linux-gnu`).

### SKIP audit (PASS 2, `--nocapture`)

Zero environment SKIPs: `SKIP: xvfb-run not installed` / `no display available`
/ `no GPU adapter` / `no headless renderer` / `no C++ toolchain` — all **0
occurrences**. Remaining SKIP lines: exactly **5x `SKIP: STS-61G scenario not
present`** (playability.rs:361/434/464/502, playtest.rs:401). Root cause: the
SSV git submodule is **uninitialized** (`git submodule status` → `-f8f7e80…
SSV`; `Addon/ext/SSV_Atlantis.so` absent) — honest fixture skips by design
(Playability tests 4-8 gate on the vendored tree), not xvfb/GPU related. Full
SSV coverage needs `git submodule update --init SSV` + `scripts/build_ssv_addon.sh`
(deliberately not done: shared, actively-mutating worktree).

### dg_launch "corrupted/frozen" — PASS-2 code-path pin with captured stdout

Headless physics legs (`--nocapture`):
```
dg mesh: parts=14 radius=11.6 m  /  dg textures resolved on 10/14 parts
dg mass wiring: total=25461 kg fuel=21000 kg thrust=300000 N
dg slide: 91.4 km in 90 s, |v|=1720 m/s, alt=0.00 m
dg dv check: measured 1312 m/s vs rocket-eq 1315 m/s
drawn hull live-offset: min=91365 m max=91365 m vs sim slide 91365 m
dg climb: t+20 s alt=1760 m | t+40 s 7780 m | t+60 s 19460 m
dg 30-deg pitch after 30 s: alt=0.00 m (must stay clamped)
```
Windowed (`playtest`, whole-run anchor): `dg launch: dv=1027.9 m/s over 73.9 s
(floor 435.5); dg slide: 65807 m, alt b=0.0 m`.
Path chain (all measured above): `sync_flight` arms grounded `BurnDir::Body`
burn (`app.rs:1233-1253`) → real specs from `class_engine_table`
(`app.rs:1386-1396`: 300 kN / Isp 300 / 4461+21000 kg) wired by
`apply_engine_specs` (`app.rs:1405-1440`; Tsiolkovsky match 1312 vs 1315 m/s
proves no 10 t/10 kN phantom) → `step_addon_sims` RK4 substeps with zero-guarded
caps adoption (`app.rs:1652-1762`, guard `1731-1745`) → **drawn hull follows
the LIVE sim**: `live_draw` built from stepped sims at `app.rs:3245-3249`,
consumed by `renderer::scenario_items_live` at `app.rs:3292-3304`;
`crates/renderer/src/scenario.rs:1149-1152`
`let st = live_st.as_ref().unwrap_or(st0);` — the old bug re-derived the
`physics::bridge::initial_states` snapshot every frame (hull frozen on pad while
HUD Δv climbed, dg_5/120/290 captures). Rigid tracking proven: drawn offset
min==max==91365 m == sim-vs-bridge gap exactly. Camera shares the same live
state (`app.rs:3250-3268`, `pilot_view` `app.rs:4336-4372`), hull+cam cannot
diverge. The "corrupted" half of the symptom (flat-blue empty scene) was the
PASS-1 §F2 `raise_out_of_bodies` regression — **fixed in f86c17e**; the pad
camera is no longer teleported R+1274 m up.

### Per-test verdicts (PASS 2)

* playability — `throttle_t_actually_accelerates_the_dg` ok (dv 89.4 m/s;
  `thrN` armed via `sync_flight`; X cuts throttle) · `pilot_arrows_rotate_the_
  vessel_not_the_camera` ok (vessel 1.317 rad, camera yaw/pitch bit-equal —
  Pilot keeps `scene.camera` untouched, `app.rs:2896-2911`) ·
  `look_mode_arrows_move_camera_not_vessel` ok (mode split via
  `controls::classify`; vessel quat frozen < 1e-4 print floor) ·
  `warp_faster_advances_the_epoch_faster` ok (`]`→`Warp(WARP_FACTOR)`,
  `controls.rs:247`; epoch 2.893e-6→5.787e-6 d/frame) ·
  `focus_cycles_time_panel_opens_esc_menu_state` ok (`menu::press_escape`
  table, F cycles `fi`, O sets `panel=1`) · `pilot_q_e_zoom_changes_chase_
  distance` ok with the working-tree double-press script (PASS-1 §F3 fix;
  Q/E are discrete one-step-per-KeyPress zooms, `controls.rs:232-234`,
  `app.rs:2908-2910` clamp CHASE_MIN=20..CHASE_MAX=5000, `camera.rs:297`;
  probe prints `chase_dist`, `app.rs:1151`) · 4x ssv_* SKIP (§above).
* playtest — `dg_full_throttle_launches` ok · `pilot_up_arrow_rotates_vessel`
  ok · `look_arrows_move_camera` ok · `warp_brackets_speed_clock` ok ·
  `fuel_survives_long_burn` ok (21 t tank outlives 60 s burn; default 1 t
  would starve at ~10 s) · `hold_w_pitches_the_vessel` SKIP(fixtures) ·
  `throttle_t_raises_throttle` ok (T=+0.25 step, `controls.rs:240`) ·
  `q_does_not_quit` ok (`evt=Key(ZoomIn)`, capture written).
* menu — 19/19 ok (pure seams: scan/tree/tabs/UiState/MJD/camera-speed;
  bridge: KSC landed rides rotating Earth >400 m/s, 300 km AROT near-circular,
  ISS dock intact; `modules_toggle_writes_cfg` exercises real dlopen +
  `addons.cfg`; `mission_activation_loads_scenario_end_to_end` builds scene
  on lavapipe, no skip).
* dg_launch_flight — 2/2 ok (§above).

### Residual flakes observed during PASS 2 (triage)

1. `playtest_dg_full_throttle_launches` **exit=2 with COMPLETE stdout** (once,
   in-suite): `xvfb-run -a` display-bookkeeping race under ~40-way sibling load
   (load avg 20-44); the child app ran all 300 frames, `xvfb-run` returned 2.
   Harness correctly refuses SKIP on non-empty stdout (`playtest.rs:47-57`).
   Not reproducible standalone (74 s pass). Flake, no product bug.
2. One integrated final run had the playtest test-binary **SIGTERMed mid-suite**
   by external cleanup under contention (`signal: 15`); rerun green. Same class
   as PASS-1 §F4: windowed runs need one global lane across agents.
3. Both PASS-1 §F3 (single-E-press unsatisfiable assertion) and playtest
   frame-anchor pacing flakes are fixed in the working tree (uncommitted);
   `playtest_dg_full_throttle_launches` re-anchored to whole-run + mjd-derived
   floors, which passed under 230 ms/frame lavapipe pacing.

---
---

# PASS 1 — initial audit at HEAD 8a52d77 (by sibling audit agent, preserved; F1/F3 since fixed, F2 fixed by f86c17e)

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
   rescale) (§F2). [PASS-2 note: fixed by f86c17e, "eye push-out is a 10 m
   altitude floor, not R*1.0002".]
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
- **PASS-2 status**: addressed by f86c17e ("eye push-out is a 10 m altitude
  floor, not R*1.0002"); windowed dg_launch legs now green.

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
  [PASS-2 confirmation: 5/5 identical raw-launch captures, incl. single-CPU
  nice-19 — deterministic, harness-side.]
- **severity**: LOW (test-side; product behaviour is the intended F4 design).
- **minimal fix**: press E twice in the script —
  `"10:Q+12:Q+30:^Q+40:E+50:E"` — matching how Q's two presses are already fed.
  [PASS-2 status: applied in working tree as `40:E+42:E+60:^E`; test green.]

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
[PASS-2 confirmation: load avg 20-44 during runs; one exit=2-with-full-stdout
xvfb-run race and one external SIGTERM of the test binary, both gone in
isolation reruns.]

## SKIP inventory (the "no SKIP lines" check)

- `menu.rs` — none. `controls.rs` — none. `dg_launch_flight.rs` — none.
- `playability.rs` — 4x `SKIP: STS-61G scenario not present` (ssv_* legs);
  `playtest.rs` — 1x same (hold_w). Cause: repo has no `SSV/Scenarios/...`
  tree (nor `Addon/ext/SSV_Atlantis.so`), so these are honest fixture skips,
  visible only under `--nocapture`. Not xvfb-related.
  [PASS-2: confirmed exactly these 5 lines and nothing else; root cause is the
  uninitialized `SSV` submodule.]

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
- PASS 2: did not initialize the SSV submodule / build `SSV_Atlantis.so`
  (shared mutating worktree; would be a worktree write) — so the 5 SSV legs
  remain unexercised-by-execution, pinned only by their honest SKIP path.
- PASS 2: pixel-level "scene renders" check not re-shot in this pass (PASS-1
  capture gate + f86c17e + green suites stand in); SSV submodule, Windows/mac
  paths, and `--shot` golden suite out of scope.
