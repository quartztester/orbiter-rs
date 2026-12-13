# Contributing

All commands below were executed on this repo; do not document commands you
have not run. Every prose claim here must be greppable against the tree.

## Build and test gates

Every change must pass, in this order:

```
cargo fmt --check
cargo check --workspace --all-targets
cargo build --workspace
cargo test --workspace --no-fail-fast
```

Renderer tests are dual-adapter golden tests. Run the two legs **sequentially,
never in parallel** — the second leg starts only after the first exits:

```
cargo test --workspace --no-fail-fast
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json cargo test --workspace --no-fail-fast
```

- Leg 1 uses the default adapter (local: NVIDIA). Leg 2 pins lavapipe via
  `VK_ICD_FILENAMES` so the software rasterizer is deterministic, not whatever
  ICD the loader happens to pick.
- More than two concurrent live wgpu devices SIGSEGV the harness exit on the
  NVIDIA driver (lavapipe is fine). GPU test files create **one device at a
  time, sequentially** — see `crates/renderer/tests/scenario.rs:4` and
  `crates/renderer/tests/t24_textured_vessels.rs:5`.
- CI matrix: `ubuntu-latest` (mapped to `ubuntu-24.04` runner),
  `windows-latest`, `macos-latest`, jobs `{fmt (linux only), check, test}` —
  see `.github/workflows/ci.yml`. The ubuntu test leg apt-installs
  `mesa-vulkan-drivers`, pins the lavapipe ICD, and hard-gates
  `vulkaninfo --summary | grep -i llvmpipe` so GPU tests run, never silently
  skip.

## Running SSV Atlantis in game (staged SSV addon)

The Space Shuttle Vessel (SSV) OV module builds into a real shim addon with
the same in-game path as any third-party `.so`:

```
SSV_SRC=/path/to/Space.Shuttle.Vessel/SSVlib scripts/build_ssv_addon.sh
```

The script stages the SSV tree (`scripts/ssv_stage.sh`), compiles the whole
OV closure against the vendored shim, and writes `Addon/ext/SSV_Atlantis.so`
(unix only; without an SSV tree or a C++ compiler it skips with exit 2).

1. Copy `Addon/ext/SSV_Atlantis.so` into the `Addon/` directory next to the
   executable (or point `ORBITER_ADDON_DIR` at `Addon/ext`) — the startup
   scan reads `*.so` from that one directory, not recursively.
2. Start the app. The Launchpad's **Modules** dialog lists
   `SSV_Atlantis.so — Atlantis [enabled]`; the toggle flips enable state and
   persists it to `Config/addons.cfg` (live enable mid-session works too).
3. Select or create a scenario whose vessel `CLASSNAME` is `Atlantis` and
   press **Run** — the class resolves through the addon registry and spawns.

Known v0 wall (reported, not hidden): SSV reads its `Atlantis.cfg` through
the scenario-file API, which the shim warns-and-stubs, so clbkSetClassCaps
bails to zero caps (mass/size/thrusters read 0) and the vessel has no
physics config yet; meshes and MFD panels are likewise stub-warned. Spawn,
`clbkPreStep` ticking and destroy run clean. Pin:
`crates/orbitersdk_shim/tests/ssv_in_game.rs`.

## License

- Workspace license: `AGPL-3.0-or-later` (`Cargo.toml` `[workspace.package]`);
  every crate manifest inherits it (`license = { workspace = true }`;
  `renderer`/`script` use the equivalent `license.workspace = true` form).
- Every `.rs` file (all 126, verified by `head -1`) starts with the exact
  2-line header (copied from `crates/obcore/src/lib.rs`):

  ```
  // SPDX-License-Identifier: AGPL-3.0-or-later
  // Copyright (c) 2026 orbiter-rs contributors
  ```

- Vendored upstream fixtures keep their MIT terms and are listed in
  `tests/fixtures/NOTICE`; the vendored 2024 scenario pack carries
  `scenarios/2024/LICENSE-UPSTREAM.md`. Do not relicense these.

## Test hygiene (rules and reasons)

- **Temp artifacts: `std::env::temp_dir()` + process id. No `/tmp` literals**
  — `/tmp` is absent on Windows runners and shared paths race across parallel
  test legs. Enforced pattern
  (`crates/renderer/tests/t47_transparent_sort.rs:44`):

  ```rust
  std::env::temp_dir().join(format!("t47_{}_{name}", std::process::id()))
  ```

- **Byte-golden fixtures are pinned per EXACT adapter string, never substring
  `contains`.** Byte-identity does not hold across mesa/WARP builds; substring
  keys silently asserted cross-machine equality and broke CI once a local
  llvmpipe differed from CI's (failure on 8f70e7b, documented at
  `crates/renderer/tests/rings_clouds.rs:42`). Keys are full adapter names in
  the `PRE_T24_SHA256` table.
- **Capability-conditional tests must not silently self-skip a whole
  assertion group.** If an adapter is required, the environment must prove it
  (the CI `vulkaninfo` hard gate above); an opt-in test like
  `spk_barycentre_semantics_issue19` is a single gated test, never a gate on
  unrelated assertions.
- **Golden re-record procedure:** capture the artifact BEFORE the assert,
  record the sha256 per adapter, update `PRE_T24_SHA256` AND its provenance
  comment (what changed, which adapter, why the pixels moved) in the same
  commit — see the T28/T29 re-record notes above that table.

## Issue-queue culture

- Verify an issue body's premises against the tree and against ground truth
  before implementing. Issue bodies, including our own, have contained false
  claims. Real example: the DE440s issue body claimed NAID `10 = EMB, no Sun
  segment`; probed with CSPICE that was FALSE for the file
  (`crates/ephem/src/spk.rs:42`).
- Measurement before fix for visual artifacts: capture a before-artifact and
  a number (pixel delta, sha) before touching the pipeline.
- Regression gates use live metrics (measured shas, fixture residuals), not
  hand-set expectations.

## AI-assist policy

This repo is developed with AI assistance. Explicitly:

- Humans own issues, design decisions, and review.
- Every AI-proposed change is gated by the full test suite on **both**
  adapters (sequential legs above) and a human-reviewed commit.
- Commit messages state what was **measured**, not just what was changed.
- No fabricated citations. Reference `file:line` you have opened, or say
  "authored-by-us".
- Privacy: no real names or personal emails anywhere in this repo. The
  project identity is `quartztester` only.

## Upstream cross-reference etiquette

This repo references upstream Orbiter C++ sources by `FILE:LINE` only
(e.g. `Vessel.cpp:2068`) and issue numbers as plain text (e.g. `Orbiter #227`).
Never hyperlink to the upstream org repository — not in code, commit
messages, README, or CONTRIBUTING. This is deliberate policy; do not "fix" it
by adding links.
