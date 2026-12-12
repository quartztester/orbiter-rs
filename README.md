# orbiter-rs

The Orbiter spaceflight simulator's engine, rewritten in Rust. Orbiter's
simulation is beloved; its 25-year-old C++ core is not portable, crashes take
the whole process, and addons crash it too. This is a memory-safe, cross-platform
core — Linux, Windows, macOS — that keeps the real assets, real physics, and
real addon protocols.

[![CI](https://github.com/quartztester/orbiter-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/quartztester/orbiter-rs/actions/workflows/ci.yml)
[![License: AGPL-3.0](https://img.shields.io/github/license/quartztester/orbiter-rs)](LICENSE)

![The Launchpad](docs/screenshots/launchpad.png)
*Zero-argument launch goes straight to the Launchpad — scenario list with dates
and descriptions, filter box, and a `Run` button, in the vocabulary the desktop
Launchpad always used, now inside the game.*

## Launch and play

```
cargo run -p app
```

No arguments, no config files, no external launcher. The Launchpad lists every
scenario found in `scenarios/` (the repo ships three stock ones, and your own
`.scn` files dropped in that directory appear immediately — or add more
directories with `--scenario-dir`). Up/Down select, Enter runs, `Esc` inside a
flight opens the overlay (Resume / Save scenario / Settings / back to
Launchpad), `F9` saves. Settings (camera speed, HUD, save directory,
resolution, window mode) persist across launches.

![DG launch in progress](docs/screenshots/dg_launch_hud.png)
*Stock `dg_launch`: DeltaGlider at Kennedy LC-39A with the live HUD and
orbital-elements readout (frame at spawn, engines not yet lit).*

![Esc overlay](docs/screenshots/esc_menu.png)
![Settings](docs/screenshots/settings.png)

![ISS with docked orbiter over Earth](docs/screenshots/iss_shuttle_earth.png)
*Upstream `upstream_iss.scn` rendered from the real scenario file: ProjectAlpha
ISS mesh, dds textures, Atlantis at the docking port. Reproduce:*
`cargo run -p cli -- render tests/fixtures/upstream_iss.scn --cam earth --out out.png`

## What works

- **Real scenario files** — upstream `.scn` parses, simulates, and renders,
  vessels and all
- **Real meshes and textures** — upstream `.msh`/`.dds` assets load as shipped
  (ISS, LDEF, DeltaGlider, ShuttleA hulls)
- **Planets at ephemeris grade** — 1990–2035 versus JPL DE441: Jupiter within
  **496 km**, Earth within **2,042 km**, Luna within **127 km** (harness in
  `crates/ephem/tests/parity.rs`)
- **Flight dynamics** — RK4 orbits, atmosphere re-entry heating tables, RCS,
  attitude autopilots, launch-to-orbit in tests
- **Native app** — winit/egui window, HUD + orbital-elements MFD, warp,
  scenario save (verified headless under Xvfb on Vulkan)
- **Launch and play** — one command, in-game Launchpad (scenario browser with
  dates, descriptions, filter), Esc overlay, persisted settings; scenario
  states save and reload bit-exact
- **Addon bridges** — NASSP-derived AGC protocol over TCP and byte-exact
  DSKYOut UDP; a safe native plugin ABI with the unsafe confined to a loader
  island
- **Lua scenario scripts** — `obiter` API v0 mapped to upstream `oapi.*` names

## Quick start

Development guidelines: [CONTRIBUTING.md](CONTRIBUTING.md).

Rust stable, Vulkan-capable GPU or software driver (llvmpipe works).

```
cargo build
cargo test --workspace
```

Render the canonical docking scenario:

```
cargo run -p cli -- render tests/fixtures/upstream_iss.scn --cam earth --out out.png
```

```
RENDERED scenario tests/fixtures/upstream_iss.scn 2001-03-14T00:43:47Z cam=earth vessels=2 unresolved_classes=0 -> out.png 1280x720
```

Full solar system for a date:

```
cargo run -p cli -- render-scene 2026-12-11T00:00:00Z --all --out sol.png
```

Simulate a launch to orbit, then save the result:

```
cargo run -p cli -- simulate <file.scn> --attitude prograde --burn 60,180,prograde --save-out saved.scn
```

Run the windowed app (needs a display):

```
cargo run -p app -- tests/fixtures/upstream_iss.scn
```

![App HUD with orbital elements MFD](docs/screenshots/app_hud_mfd.png)
*Windowed app: telemetry bar plus MFD showing Kepler elements derived from the
live state vector.*

![DeltaGlider](docs/screenshots/deltaglider.png)
*DeltaGlider Mk.IV — geometry loaded from upstream `deltaglider_ns.msh`, the
exact file `DeltaGlider.cpp` loads.*

![Saturn rings](docs/screenshots/saturn_rings.png)
*Procedural ring profile with Cassini division and Earth cloud shell —
transparent-path render, no extra asset files.*

## CLI reference

Pasted from `cargo run -p cli -- help` (drift-free):

```text
usage: orbiter-cli <command> [args]
  info      <file.scn>                        describe a scenario
  simulate  <file.scn> [--dt/--steps] [--vessel-at lat,lon]
            [--burn t0,t1,prograde|retrograde|radial] [--attitude ...]
            [--save-out FILE.scn] [--mass/--thrust/--isp]
  bodies                                      list the Sol body registry
  render-msh <file.msh> --out out.png [--texture ...]
  render-scene <ISO8601> [--focus Body] [--distance km] --out out.png [--all]
  render    <file.scn> --out out.png [--cam earth|system]
  agc-sim   <file.scn> [--port N] [--udp] [--headless-demo ...]
  lua-run   <file.lua> [--ticks N] [--dt S]
```

## How it fits together

| crate | job |
|---|---|
| `obcore` | time, state vectors, frames — zero deps |
| `scn` | upstream scenario parser |
| `msh` | MSHX1 loader, binary round-trip tested |
| `planetary` | body registry, atmospheres (Atm2006 tables, cited) |
| `ephem` | full-amplitude VSOP87B + ELP2000-82 Luna, DE441 parity harness |
| `physics` | RK4, vessels, RCS/autopilot, persistence — pure, no unsafe |
| `renderer` | wgpu Vulkan renderer: assets, rings, clouds, locators |
| `app` | winit/egui window, HUD, MFD, capture |
| `agc` | Apollo Guidance Computer link layer (TCP JSON + native DSKYOut UDP) |
| `plugin`, `plugin_api` | safe native plugin ABI; `unsafe` only in the loader |
| `script` | mlua-based scenario Lua host |

## What it is not (yet)

- **Not a DLL host.** NASSP and other C++ addons are Windows MSVC binaries;
  they are reached through the AGC/plugin bridges, not loaded in-process.
- **No AGC emulation.** The link layer is byte-exact against upstream
  `dsky.cpp`; the computer itself is a separate project.
- **Ephemeris floor.** Residual ~20,000 km (Uranus) versus DE441 is the
  VSOP87 generation itself: every version (B through E5) shares integration
  constants fitted to DE200 in 1977 — measured, IMCCE's newest E5 tables move
  it by <1% (`crates/ephem/README.md` has the B-vs-E table). Closing it needs
  numerical DE441 integration or VSOP2013-class constants, not more VSOP terms.
  An optional runtime data path for E5 ships anyway (`--vsop87e DIR`).
- **Lua is v0**: the API subset listed in `crates/script`, not the full
  upstream `oapi.*` surface.
- Windowed mode is compile- and capture-verified under Xvfb CI; day-to-day
  desktop ergonomics (camera UI, menus) are minimal.

## Developing

```
cargo test --workspace          # GPU tests serialize themselves
cargo fmt --all --check
```

Renderer tests run on NVIDIA and llvmpipe in CI and locally; pixel-identity
gates are keyed to exact adapter names. Debug artifacts go to `temp_dir()`.

## Credits and license

Upstream Orbiter (C++ reference implementation, cited by `file:line`
throughout the sources; referenced by name only per CONTRIBUTING etiquette). Planet textures: Solar System Scope (CC-BY-4.0) and public-domain
NASA imagery — see `assets/CREDITS.md`. Vendored vessel meshes are byte-identical
copies of upstream `.msh` files, provenance noted in
`crates/renderer/assets/vessels/README.md`.

Code is AGPL-3.0-or-later; asset notices are retained per file and are not
relicensed by this repo.
