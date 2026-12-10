# orbiter-rs — Rust rewrite of Orbiter Space Flight Simulator

Phased, cross-platform (Linux/Windows/macOS) rewrite of https://github.com/orbitersim/orbiter
(~320k LOC C++ engine). This rewrite is AGPL-3.0-or-later (see LICENSE). Upstream is MIT;
no C++ code is copied — only the file formats and test fixtures (MIT notices retained in
tests/fixtures/NOTICE).

## Ground rules
- Pure Rust core. No Win32/MFC anywhere. Graphics via wgpu (Vulkan/Metal/D3D12/GL backends).
- Every milestone is headless-testable first; rendering is an optional layer on top.
- Fixtures: real files copied from upstream `orbiter-ref/` into `tests/fixtures/`.
- Reference C++ source available at /root/workspace/orbiter-ref/Src for format archaeology.

## Crate layout (cargo workspace)
- `crates/obcore`   — math (d3 vectors/matrices), MJD time system, body state types
- `crates/scn`     — Orbiter .scn scenario parser (BEGIN_/END_ token grammar)
- `crates/msh`     — Orbiter .msh mesh parser (ASCII + binary, MATERIAL/MESH/ATTACH sections)
- `crates/planetary` — Body.cfg planetary config parser, Sol system defaults, GravityModel (.gmx) loader
- `crates/physics` — Keplerian + Newtonian (RK4) propagators, celestial body registry
- `crates/renderer` — wgpu pipeline: mesh upload, camera, offscreen PNG snapshot for CI
- `crates/cli`     — `orbiter-cli`: load scn, step physics, dump state, optionally render

## Milestones
- M1 (executing now): scn + msh + planetary parse real upstream fixtures; obcore math/time;
  RK4 newtonian + kepler propagators; CLI runs `Solar system.scn` on all 3 OSes.
- M2: wgpu renderer — real meshes shaded, surface/offscreen target, CI snapshots.
- M3: vessel dynamics (point-mass + aero stub), thruster/attitude control, navmodes.
- M4: stable C plugin ABI (native .so/.dll/.dylib modules), telemetry recorder.
- M5: Lua host (mlua) for scenario scripts, MFC-free UI (egui), DSKY/AGC TCP bridge for
  the user's external Rust AGC.

## What this is NOT
Not a load-compatible Orbiter: existing C++ vessels/NASSP will not load. A new stable
plugin ABI is defined in M4. NASSP fidelity is a separate, larger project.

## Task queue (one subagent at a time; parent verifies + commits)
- [x] T1 obcore, T2 scn, T3 msh, T4 planetary, T5 physics, T6 cli — M1 DONE
- [~] T7 renderer (wgpu headless/lavapipe, pixel-assert tests) — RUNNING sa-0-0e1a2bb3
- [ ] T8 textures: DDS BC1-BC7 decode + sampler binding + per-material texturing
- [~] T9 assets: PD planetary map fetcher — RUNNING sa-0-08d4b187 (parallel to T7, no cargo overlap)
- [ ] T10 ephemeris: VSOP87-lite body positions; kill static-body shortcut
- [ ] T11 vessel sim: surface frames, ground contact, thrusters/attitude, navmodes
- [ ] T12 CI: cross-compile matrix linux/win/mac (cargo check per OS) + test runner
- [ ] M4: stable C plugin ABI; M5: Lua host + UI + AGC TCP bridge

## Status log
(append per task: task id, result, test count)
- T1 obcore (scaffold+math/time/kepler): DONE, 27/27 tests green, commit 8bea11d.
- T2 scn (scenario parser, legacy+modern vessels, golden fixtures): DONE, 8/8 tests green (`cargo test -p scn`).
- Convention: every .rs opens with SPDX AGPL-3.0-or-later header; crates use license = { workspace = true }.
- T3 msh (ASCII MSHX1 mirroring Mesh.cpp + crate-defined binary MSHB records, MATERIAL/GEOM/TEXTURES/ATTACH/LINE_*): DONE, 6/6 tests green (`cargo test -p msh`), workspace 41/41 green, zero warnings.
- T4 planetary (legacy Body.cfg parser + unknown-key/nested-block preservation, Sol registry from Celbody cfg constants with path:line citations, *.atm.cfg passthrough parser): DONE, 6/6 tests green (`cargo test -p planetary`), workspace 47/47 green, zero warnings. NOTE: master snapshot has no SolarSystem.cpp/CSphere; constants cited from Src/Celbody/*/Config/*.cfg, golden atm fixture from Config/GC/Earth.atm.cfg.
- T5 physics (RK4 Newtonian propagator over static-body gravity field, Keplerian propagate/state_to_kepler, SimTime clock on obcore MJD, ScenarioBridge scn+sol()->initial states): DONE, 7/7 tests green (`cargo test -p physics`), workspace 54/54 green, zero warnings. Tolerances: RK4 400km LEO 100s steps |r| dev <1e-4 rel (measured 7e-6) + return angle <0.02 rad over period-shortfall; kepler quarter-period geometry <1e-9 m-rel; elements round-trip <1e-9 rel (a,e) + re-propagated state <1e-3 m; vis-viva energy drift <1e-6 rel at dt=10s (measured ~3e-11); SimTime bit-exact vs obcore Mjd add. shortcuts: bodies static (no VSOP87 ephemeris yet); surface vessels = static point at radius+ALT (no rotation/surface frame); BASE_STATE taken as primary-body ECI.
- T6 cli (`orbiter-cli`: info/simulate/bodies/help; scn dump w/ MJD+ISO, Meshes/*.msh scan resolved under ORBITER_REF (default /root/workspace/orbiter-ref) parsed via msh; RK4 simulate w/ per-vessel primary-body static gravity, hand-rolled arg parse, no new deps): DONE, 7/7 tests green (`cargo test -p cli`: 1 unit + 6 integration driving the binary), workspace 61/61 green, zero warnings. shortcut: simulate uses primary-body centre-frame point gravity (no ephemeris, no ground support — landed vessels free-fall); meshes resolved only from raw-text Meshes/...*.msh tokens.
- M1 COMPLETE: scn+msh+planetary+obcore+physics+cli — real fixtures parse, Sol RK4 sim runs headless via `orbiter-cli simulate tests/fixtures/solar_system.scn`.
- T7 renderer (wgpu 31 offscreen layer: Vulkan-only headless instance, upload_mesh merge+interleave with index synthesis for indexless groups, WGSL lambert+ambient with frame/per-mesh uniforms, camera.rs Mat4/look_at/perspective [0,1] depth, 256-aligned readback, PNG via png-0.18): DONE, 7/7 tests green (`cargo test -p renderer`: 2 camera unit + 5 real-GPU pixel tests), workspace 69/69 green, zero warnings. Verified on both adapters: llvmpipe lavapipe [Vulkan] (software, CI-deterministic) and NVIDIA GTX 1060 [Vulkan] — sphere64: 316-317 distinct pixels, lit 3950 vs dark 146, center 203.1 vs corner 2.3; two-sphere row shows 2 lit runs; far(100x)=0 lit px vs near=15790; PNG 1031-1040 bytes w/ magic. shortcut: no backface culling (msh winding unverified), flat albedo (no textures/material colors yet), camera fixed to look-at-origin +Z eye via set_camera.
