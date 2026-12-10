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
- [x] T8 textures: DDS BC1-BC7 decode + sampler binding + per-material texturing
- [~] T9 assets: PD planetary map fetcher — RUNNING sa-0-08d4b187 (parallel to T7, no cargo overlap)
- [ ] T10 ephemeris: VSOP87-lite body positions; kill static-body shortcut
- [x] T11 vessel sim: surface frames, ground contact, thrusters/attitude, navmodes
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
- T9 assets (`assets/scripts/fetch_assets.py` stdlib fetcher: 15/17 textures ok — Solar System Scope 2k equirect set (8 planets+moon+sun+2 starfields+saturn ring strip, CC-BY-4.0, attribution in assets/CREDITS.md), magic-byte enforcement, sha256-idempotent re-run verified 15/15 skip; `convert_assets.py`: stdlib SOF/IHDR dims parse all 2048x1024 (ring 2048x125) + Pillow JPEG->PNG 14 derivatives in textures/planetary/png/; manifest.json real sha256s; 2 NASA-PD eoimages URLs fail: host TCP-timeout from build network, retried per run): DONE, no cargo touched.
- T7 renderer (wgpu 31 offscreen layer: Vulkan-only headless instance, upload_mesh merge+interleave with index synthesis for indexless groups, WGSL lambert+ambient with frame/per-mesh uniforms, camera.rs Mat4/look_at/perspective [0,1] depth, 256-aligned readback, PNG via png-0.18): DONE, 7/7 tests green (`cargo test -p renderer`: 2 camera unit + 5 real-GPU pixel tests), workspace 69/69 green, zero warnings. Verified on both adapters: llvmpipe lavapipe [Vulkan] (software, CI-deterministic) and NVIDIA GTX 1060 [Vulkan] — sphere64: 316-317 distinct pixels, lit 3950 vs dark 146, center 203.1 vs corner 2.3; two-sphere row shows 2 lit runs; far(100x)=0 lit px vs near=15790; PNG 1031-1040 bytes w/ magic. shortcut: no backface culling (msh winding unverified), flat albedo (no textures/material colors yet), camera fixed to look-at-origin +Z eye via set_camera.
- T10 ephem (self-contained ephemeris crate: data-driven truncated VSOP87B series, real coefficients for Mercury..Neptune embedded from orbiter-ref Src/Celbody/Vsop87/Data/Vsop87B_*.dat (1359 terms, 24/16/8/4/3/3 per tau-order, regen script crates/ephem/scripts/gen_vsop87_data.py); bodies::Ephemeris{heliocentric m ecliptic-J2000, rotation_angle}=VSOP+planetary::sol() radii/mu/periods+cfg SidRotOffset table (path:line cited), moons=None; ground.rs sphere geodetic->ECEF->equatorial-ECI (sphere approx cited); KeplerianPropagator path NOT needed — real VSOP87 terms found): DONE, 8/8 tests green (`cargo test -p ephem`: 4 unit + 4 acceptance). Verified: Earth r(MJD 57492.669) within 0.5%/0.1% of registry-GM 1 AU (Kepler III) and of inline JPL mean-element Kepler; Saturn-Earth 9.36113 AU vs JPL Horizons live query 9.361107 AU (dev 2.5e-6 rel; brief's 9.054 AU was the 2016-06-03 opposition value, Horizons delta at 2016-04-14 16:00 UT is 9.3611; heliocentric r 10.0234); Earth rotation 2pi/sidereal-day <1e-4; Kepler<->state roundtrip <1e-9. shortcut: no moons in ephemeris (VSOP87 planets-only), no precession/nutation in rotation phase, sphere-only ground frames; root Cargo.toml untouched (no new deps).
- T8 textures (`texture.rs`: load_rgba via image-0.25.10 dds/png/jpeg (workspace dep, BC1-BC7 CPU decode), upload_texture(rgba,w,h)+upload_image w/ 256-aligned staging, 1x1 white default texture, linear+clamp sampler; WGSL uv->textureSample x material albedo x lambert; mesh bind group 1 now uniform+texture+sampler, per-group draw via GpuMesh.group_ranges, msh plumbing = group.texture else material.texture_idx -> Mesh.textures names (ASCII has no material tex idx; names keep `sub\\dir.dds` spelling, load_mesh_textured maps backslashes under Textures dir); cli `render-msh <msh> --out out.png [--texture] [--width/--height]` default 128x128; fixture tests/fixtures/stripes.dds 64x64 DXT1 + NOTICE line): DONE, renderer 12/12 green (`cargo test -p renderer`: 2 camera + 5 T7 + 5 new), cli 10/10, workspace 84/84 green, zero warnings, both adapters (NVIDIA GTX 1060 + lavapipe). Measured: stripes.dds decoded 85 distinct colors -> textured quad 374 distinct (bilinear), untextured same quad 1 distinct (white default proves binding), textured sphere mean lum 159.5 vs plain 185.1 = 13.9% delta (>5% gate). Fixed sibling's examples/mars_check.rs to real API (expected imagined upload_texture(&img)/render_scene_textured). shortcut: no mips/anisotropy, no sRGB (Rgba8Unorm raw multiply), no alpha blending, one sampler shared.
- T11 vessel sim (`physics::vessel`: VesselSim point-mass flight model — RK4 + thrust along snap attitude quatern (quat_from_rot/look_rot in physics, obcore untouched), NavMode::{Surface,Orbital}, BurnDir prograde/retrograde/radial(+/-)/normal(+/-), Tsiolkovsky fuel ṁ=F/(Isp·g0) Isp default 300 s, inelastic ground support ground_contact (position clamp mirrors Vessel.cpp:3665-3667; velocity simplification vs AddSurfaceForces Vessel.cpp:4427+ documented; Coulomb friction mu off by default); bridge: initial_states(+mjd) puts Landed vessels in rotating SURFACE FRAME pos=Rz(rot)·ECEF vel=ωẑ×r (Vessel.cpp:3566-3569, POS lng/lat keys) — static +X point GONE; +heliocentric_state (VSOP pos, ±1 s fd velocity via new ephem Ephemeris::heliocentric_velocity) +landed_surface_state +heliocentric_surface_state (planet state + Rx(obliquity) equatorial→ecliptic); moons stay static planetary::sol() until SPK/circumlunar module (bridge docs); cli simulate +--vessel-at lat,lon (surface-rotation demo) +--burn t0,t1,prograde|retrograde|radial +--mass/--thrust/--isp on first Orbit vessel, PNG path untouched. T10 LEFTOVER KILLED: Orbiter Vsop87B_*.dat tables are epoch MJD 51545.0, not 51544.5 (Orbiter's own Vsop87.cpp:164 carries the resulting 12 h / 1.3e6 km along-track error); vsop87 now evaluates with DATA_EPOCH_SHIFT=0.5 — Earth now within ~2e3 km of live Horizons (was 1.3e6 km) at Apr/May/Jun-2016 epochs. Deliberate test changes: propagate.rs bridge_fixture test gains mjd arg (assertions unchanged, start state now rotating surface state); cli 'surface-fixed' output string kept. physics +10 tests (6 vessel unit + 4 acceptance a–d incl. 60 s prograde burn Δa vs 2a²vΔv/μ <0.5%, landed equator 440..490 m/s + <1e-3 m radius drift/6 h, drop-from-100 m rests at radius no sink/bounce <200 s, Earth r(MJD 57492.6667) within 1e-4 AU of Horizons 1.0030475 AU), cli +3): DONE, workspace 97/97 green, zero warnings.
