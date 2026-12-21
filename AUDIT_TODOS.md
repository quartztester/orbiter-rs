# Repo completeness + race audit (HEAD 8a52d77)

## Triage of markers
- `TODO`/`FIXME`/`XXX`: 18 hits, **all inside `crates/orbitersdk_shim/include2024/*.h` and
  `tests/fixtures/sdk2024/`** (vendored upstream C++). Zero Rust markers. Harmless — never edit vendored files.
- `todo!`/`unimplemented!`: 0.
- `shortcut:` comments: 52. ~45 are documented approximations with upgrade triggers
  (physics: single-primary gravity vessel.rs:523, 1 s control sub-steps vessel.rs:986, spring-dock
  dt ceiling vessel.rs:818; render: clouds alpha bodies.rs:230, studio light scenario.rs:28;
  planetary: isothermal atmosphere atmosphere.rs:304, moon registry sol.rs:20; CLI/ephem epochs,
  TLE, AGC protocol). **Harmless as a class.** The load-bearing ones are A1–A4 below.

## A1 — F6 CONFIRMED: addon per-vessel state is lost on F9 save/reload — HIGH
- `crates/app/src/app.rs:1270-1305` `save_scenario` → `physics::persist::to_scn_text`
  (`crates/physics/src/persist.rs:97`) writes physics grammar only (RPOS/RVEL/AROT/STATUS/DOCKINFO/PARKING_BRAKE).
  Addon `clbkSaveState` is **never called and cannot be**: the shim exports
  `set_state`/`load_state`/`post_step`/`post_creation` (`crates/orbitersdk_shim/src/loader.rs:286-309,446-470`)
  but there is **no save-state drive**, and the C++ base stub is empty (`shim.cpp:1218`, `shim2024.cpp:1061`).
- Reload path feeds the *saved* block to `clbkLoadStateEx` (`app.rs:1510-1541` `vessel_block`,
  `app.rs:1551+` `spawn_addon_vessels`, `registry.rs:458-513`) — since the saved block has no addon
  fields, everything addon-owned (SSV `MISSION=` subsystem state, TransX targeting, custom tanks) is gone.
- **Blast radius:** every F9 save of a scenario containing addon-class vessels; silent data loss on reload.
- **Minimal completion:** add `orbitersdk_addon_save_state(void*, char** out)` in shim.cpp that runs the
  virtual `clbkSaveState` against a line-**capture** stream (mirror of the existing load line-queue), a
  `save_state` symbol in `loader.rs`, and append the captured block under the vessel in `save_scenario`
  (the scn parser tolerates unknown keys — `persist.rs:143-150` precedent).

## A2 — stock fuel state also not persisted — MEDIUM
- No `FUEL` grammar in `to_scn_text` (`persist.rs` — the only fuel marker is the RCS disclaimer at :40);
  reload re-fills from class engine specs (`app.rs:1427-1435`). A partially-burned vessel saves and
  reloads **full tanks**. Minimal completion: emit one `FUEL <kg>` record per vessel and read it back in
  seed (same unknown-key-tolerant path as PARKING_BRAKE).

## A3 — scenario Lua exists only in the CLI; the windowed app never runs scripts — MEDIUM
- `app/Cargo.toml` has no `script` dependency; no `ScriptHost` anywhere in `app/src/app.rs`.
  `script/src/lib.rs:10` says "app/cli embed the same host — v0 ships cli lua-run"; the camera-hook
  embedder API (`lib.rs:596-623` `set_camera_hooks` etc.) has **no embedder in the repo** — dead pub waiting
  for that wiring. Scripts referenced by `BEGIN_ENVIRONMENT`/`Script` never fire in-game.
- Blast radius: missing feature, no breakage. Safe to leave if the milestone is scheduled; otherwise the
  completion is: construct a `ScriptHost` in `build_scene` when the scenario names a script, step it from
  the frame loop, wire the two camera hooks.

## A4 — addon MFDs record but never draw — MEDIUM (MFD UX incomplete system)
- `crates/orbitersdk_shim/src/shim2024.cpp:19` ("no pixel buffer") and `:103` ("v0 recorder, not a
  raster: ops are stored, never drawn"): MFD draw ops are captured (`orbitersdk_addon_mfd_op_text`)
  for text only; no RGBA raster ever reaches the screen. TransX/DG MFD pages are invisible. Load-bearing
  only if MFD display is in scope; the recorder seam is already there for the upgrade.

## A5 — abandoned plugin mechanism: `crates/plugin`, `crates/plugin_api`, `crates/plugin_examples/*` — LOW
- T23 in-process vtable ABI with **zero production consumers** (no app/cli/renderer dependency; only
  mentioned in orbitersdk_shim docs). Superseded by `orbitersdk_shim` (issue #24). Still built and tested
  by the workspace. Verdict: harmless but confusing to contributors — either delete the three members or
  state in the plugin README that orbitersdk_shim is canonical.

## A6 — UiState machine (app/menu.rs vs every producer) — LOW, one latent mismatch
- Transition table `press_escape` is exhaustive and consistent; all Esc/pad-Start routes go through
  `apply_ui` (`app.rs:2566-2571`, `2612-2617`) which drops the scene on out-of-sim states (`app.rs:2302`)
  and clears pad latches. `UiAction::Resume` sets `Sim` directly (`app.rs:2375`) but is produced only by
  the Esc overlay (`app.rs:3836`), which implies a live scene — safe.
- **Latent:** `menu.rs:508-513` `open_settings` matches `Menu | MenuSettings` explicitly and everything
  else with `_` → from `MenuModules` it would return `(SimSettings, SimEsc)`, i.e. a sim-based overlay
  with no scene. Currently **unreachable** (the Modules dialog has no Settings button,
  `app.rs:3863-3901`). Safe to leave; if that button is ever added, give `MenuModules` its own arm.
- `OpenSettings`/`CloseSettings`/`OpenDiagnostics`/`CloseDiagnostics` (`app.rs:2349-2367`) assign
  `self.ui` directly, bypassing `apply_ui`'s pad-latch clear — all four are in-sim→in-sim today, so the
  skip is benign (worst case: a latched pad throttle drops to zero until the next stick event).

## Races — audited, clean
- Production threads: exactly one spawn site outside tests/CLI-harness — `agc/src/server.rs:279` accept
  loop. The sim is **moved into** the server thread (`run(mut sim, ...)`), client commands arrive via
  mpsc (`server.rs:273-322`), shutdown is `Arc<AtomicBool>` SeqCst. No shared mutable sim state. The
  windowed app spawns nothing; wgpu device/queue are used only on the winit event-loop thread.
- Renderer statics are bounded and lock-shy: `WARNINGS` mutex capped at 256 entries
  (`renderer/src/lib.rs:52-60`), `sky.rs:150` thread_local, `addon_meshes.rs` OnceLock over embedded
  (compile-time) assets. No deadlock/reentrancy path (warn() never called while holding).
- mlua reentrancy: safe by construction. `pump_tasks` (`script/src/lib.rs:630-685`) **removes** the task
  from `state.tasks` before `thread.resume` and re-inserts after; every `Rc<RefCell<SimState>>` borrow is
  scoped to non-Lua code, so re-entrant `obiter.*` calls from `tick`/task bodies never hit a live borrow.
  The one contract that could break it: camera hook closures run under `state.borrow()`
  (`lib.rs:479-500`) and must not re-enter the host — documented (`lib.rs:143-144`) and unexercised
  (no embedder yet, see A3). Safe to leave.
- The `EnvSeam` process-global env-var seam (`app.rs:1484-1504`) is correct **only while the app stays
  single-threaded** (stated at `app.rs:1480-1483`); adding any worker thread that spawns addon vessels
  would race it. Keep the invariant or replace with a passed-down struct if threading arrives.

## Resource management — per-reload leak REFUTED
- There is no global mesh/texture cache: `VesselModels` (`renderer/src/scenario.rs:667`) is built per
  scenario (`app.rs:1786`) and dropped with the `Scene` on back-to-menu / scenario switch
  (`app.rs:2302-2304`); `TextureSet` uploads are deduped per bind call (`texture.rs:209-238`); the egui
  painter removes freed textures (`app.rs:936`); `cache: None` wgpu pipeline caches are per-painter.
- Real (minor) cost, not a leak: reload re-uploads all GPU assets (full reload cost per load), and the
  same texture name on different meshes uploads once **per mesh** within a scenario. Acceptable; upgrade
  only if load hitching shows up.

## Verdict summary
| # | Item | Severity | Verdict |
|---|------|----------|---------|
| A1 | addon clbkSaveState never driven → F6 confirmed | High | complete (capture-stream save drive + merge into scn block) |
| A2 | fuel not persisted across F9 | Medium | complete (one FUEL record, parser tolerates unknown keys) |
| A3 | ScriptHost not embedded in windowed app; camera-hook API dead pub | Medium | leave if milestone pending, else wire in build_scene |
| A4 | MFD recorder, no raster | Medium | leave (seam exists), schedule when MFD display is in scope |
| A5 | plugin/plugin_api/plugin_examples crates unconsumed | Low | delete or document as superseded |
| A6 | open_settings `_` arm would mis-route MenuModules (unreachable today) | Low | safe to leave |
| — | races (AGC thread, mlua, statics) | — | clean, no action |
| — | mesh/texture per-reload leak | — | refuted, no action |
