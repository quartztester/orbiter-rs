# AUDIT_CI.md — CI enablement: make GPU/windowed suites run, never silently skip

Scope: `.github/workflows/ci.yml` (+ `CONTRIBUTING.md` lavapipe notes).
Method: read-only audit of HEAD `8a52d77`. The diff below was generated from
the real file and verified with `git apply --check` against HEAD, and the
guard's grep logic was exercised against a simulated test log.

## What CI already gets right (do not re-add)

- ubuntu-latest is pinned to ubuntu-24.04 runners (live-Vulkan SIGSEGV on 26.04).
- The ubuntu **test leg already** apt-installs `mesa-vulkan-drivers vulkan-tools
  libvulkan1 libxkbcommon-x11-0 libxkbcommon0`, resolves the lvp ICD manifest
  (`*lvp*`/`*lavapipe*` in `/usr/share/vulkan/icd.d`), exports
  `VK_ICD_FILENAMES` via `$GITHUB_ENV` (so it also reaches binaries the tests
  spawn, incl. under `xvfb-run`), and hard-gates
  `vulkaninfo --summary | grep -i llvmpipe` (ci.yml:43-67).
- The install step is gated `matrix.job == 'test'` → fmt/check legs (incl. the
  x86_64-pc-windows-gnu cross check) do no apt work and stay fast. **This gate
  is the "headless-only jobs stay fast" mechanism; it is kept.**

## The three gaps this diff closes

1. **`xvfb` is not installed.** The windowed suites (`crates/app/tests/
   playtest.rs:33`, `playability.rs:79`) exec `xvfb-run` themselves and print
   `SKIP: xvfb-run not installed` when it's absent. No `DISPLAY` export is
   wanted: `xvfb-run -a` allocates its own server per invocation; exporting
   `DISPLAY` pointing at nothing would only make the app fail differently.
2. **Skips are invisible *and* unpunished.** Two compounding bugs:
   - `cargo test` (libtest) captures stdout/stderr of **passing** tests, so
     the harness `eprintln!("SKIP: …")` lines never even appeared in CI logs.
     The test step now runs `-- --nocapture` (the tests capture their own
     subprocess output via `Command::output()`, so nothing depends on harness
     capture).
   - Nothing failed the job on skips. New step greps the teed log: any
     `SKIP:` line **not** whitelisted in `.ci/skip-ok.txt` fails the ubuntu
     test leg. `set -o pipefail` is mandatory with `tee` (otherwise tee masks
     cargo's exit code — the classic silent-green pipe).
3. **No whitelist contract.** `.ci/skip-ok.txt` (new file, in the diff) is the
   allow-list: one `grep -F` substring per line. Deliberately **not**
   whitelisted: `no GPU adapter`, `no headless renderer`, `xvfb`, `display` —
   this leg provably has lavapipe (vulkaninfo gate), xvfb and xkb, so those
   skips are the masquerade we're killing.

## Exact diff (paste-ready; applies at repo root with `git apply -p1`)

```diff
--- a/.github/workflows/ci.yml
+++ b/.github/workflows/ci.yml
@@ -53,7 +53,11 @@
           # libxkbcommon-x11: winit's X11 backend dlopens it at window
           # creation (xkbcommon-dl x11.rs expect() panics without it);
           # runner images ship Xvfb but not this library.
-          sudo apt-get install -y --no-install-recommends mesa-vulkan-drivers vulkan-tools libvulkan1 libxkbcommon-x11-0 libxkbcommon0
+          # xvfb: the windowed suites exec `xvfb-run` themselves
+          # (app/tests/playtest.rs, playability.rs) and SKIP without it —
+          # install it explicitly so runner-image drift can't re-silence
+          # the windowed legs.
+          sudo apt-get install -y --no-install-recommends mesa-vulkan-drivers vulkan-tools libvulkan1 libxkbcommon-x11-0 libxkbcommon0 xvfb
           # ICD manifest name varies across mesa releases (lvp_icd*.json vs
           # lavapipe_icd*.json); resolve it once and pin the loader to it so
           # the leg is deterministic even if other ICDs appear later.
@@ -80,4 +84,23 @@
           cargo check --target x86_64-pc-windows-gnu -p app
       - name: test
         if: matrix.job == 'test'
-        run: cargo test --workspace --no-fail-fast
+        # --nocapture: libtest swallows eprintln of PASSING tests, so the
+        # SKIP guard below would never see a skip without it. pipefail:
+        # tee would otherwise mask cargo test's exit code.
+        run: |
+          set -o pipefail
+          cargo test --workspace --no-fail-fast -- --nocapture 2>&1 | tee test-output.log
+      # Skip guard: every "SKIP:" printed on the ubuntu test leg must match
+      # .ci/skip-ok.txt (fixed-string substring, grep -F). This leg pins the
+      # lavapipe ICD (hard vulkaninfo gate above) and installs xvfb+xkb, so
+      # GPU/display suites must RUN — a new skip is work masquerading as a
+      # pass. Windows/macOS legs are exempt: unix-only suites legitimately
+      # skip there.
+      - name: Fail on unapproved SKIPs
+        if: matrix.os == 'ubuntu-latest' && matrix.job == 'test'
+        run: |
+          unapproved=$(grep -F 'SKIP:' test-output.log | grep -v -F -f .ci/skip-ok.txt || true)
+          if [ -n "$unapproved" ]; then
+            printf '::error::tests skipped work CI must run:\n%s\n' "$unapproved"
+            exit 1
+          fi
--- /dev/null
+++ b/.ci/skip-ok.txt
@@ -0,0 +1,32 @@
+# SKIP-guard whitelist (.github/workflows/ci.yml "Fail on unapproved SKIPs").
+# One fixed-string SUBSTRING per line (grep -F -f); any printed "SKIP:" line
+# containing one of these is expected-environment, everything else is red.
+# To un-cap a suite for CI: give it its missing input (submodule, env var,
+# fixtures, binary) and delete the matching line — then a future skip of
+# that suite fails the leg instead of masquerading as a pass.
+# NEVER add here: "no GPU adapter", "no headless renderer", "xvfb", "display".
+#
+# --- SSV submodule not checked out in CI (shallow submodule, huge tree) ---
+SKIP: SSV
+for the SSV addon build
+SKIP: STS-61G scenario not present
+SKIP: Addon/ext/SSV_Atlantis.so not built
+# --- upstream reference tree absent (ORBITER_REF is a local dev tree) ---
+SKIP: reference tree not present
+needs ORBITER_REF
+# --- third-party addon candidate sources absent (ADDON_SRC defaults to a
+#     local dev path; the builds need sources CI does not vendor) ---
+SKIP: addon sources (ADDON_SRC)
+SKIP: prepared ext addon .so absent
+SKIP: no C++ toolchain / addon .so
+capability gate
+SKIP: build gate
+# --- wine-only shim probes: opt-in (ORBITER_LEGACY_PROBE=1) + a docker
+#     wine32mgw:probe image + binary fixtures CI does not carry ---
+SKIP: wine probe
+set ORBITER_LEGACY_PROBE=1
+SKIP: no docker CLI or wine32mgw
+SKIP: Pylon binary fixtures absent
+# --- external binaries CI does not ship / transient host state ---
+SKIP: RAGC_BIN not set
+SKIP: 127.0.0.1:19697 busy
```

## Suites that still legitimately skip on the ubuntu leg (all whitelisted)

I enumerated all 115 `SKIP:` strings in `crates/**` and kept exactly the ones
whose precondition CI cannot satisfy:

- **SSV-dependent** (submodule `SSV` is declared but not checked out in CI —
  `git submodule status` shows it uninitialized; huge tree, kept out on
  purpose): `t79_ssv_atlantis_meshes.rs`, `t80_app_addon.rs`,
  `t81_app_addon_hull.rs`, `ssv_*_sweep.rs`, `ssv_in_game.rs`,
  `host_meshes.rs`/`scenario.rs` mesh gates, playtest/playability STS-61G
  tests (scenario lives at `SSV/Scenarios/.../STS-61G/Atlantis in orbit.scn`).
- **ORBITER_REF upstream tree** (`cli.rs:195` mesh refs, `t24` headline):
  external asset tree, not vendored.
- **Third-party addon candidates** (`ADDON_SRC` defaults to a local dev path):
  `t66_addon_meshes.rs`, `t66_addon_shot.rs`, `ext_addons.rs`, `menu.rs` addon
  gate.
- **wine-only shim probes** (`legacy_class_probe.rs`, `legacy_win32_probe.rs`,
  `legacy_broker_probe.rs`): need `ORBITER_LEGACY_PROBE=1` opt-in, a
  `wine32mgw:probe` docker image and Pylon binary fixtures — keep these
  skip-only in CI; run them via the documented local/wine workflow.
- **RAGC_BIN** (ragc_interop) and the `:19697 busy` port-contention skip
  (transient host state, not a real gate).

Never whitelisted (now red): any `no GPU adapter` / `no GPU adapter on this
leg` (21+ sites), `no headless renderer`, `xvfb-run not installed`, `no
display available`. `cfg(not(unix))` skips (`wine probe path is unix-only`,
`… addon build path is unix-only`, `sscanf_s interpose probe is unix-only`)
can't fire on ubuntu, so they stay out of the whitelist — if one ever prints
there, something is wrong.

**How to whitelist / de-whitelist:** add/remove a substring line in
`.ci/skip-ok.txt` — that file is the entire policy. To make a skipped suite
actually run, supply its input first (`submodules: true` + fetch depth for
SSV; export `ORBITER_REF`/`ADDON_SRC`/`RAGC_BIN`; commit fixtures), then
delete its whitelist line so the guard enforces it from then on.

## PATH/XDG exports — audited, none needed (deliberate omission)

- `DISPLAY`: harmful to set globally (see gap 1); `xvfb-run -a` is self-
  sufficient, all windowed tests use it.
- `XDG_CONFIG_HOME`/`XDG_RUNTIME_DIR`: the only XDG consumer is
  `crates/app/src/config.rs:243`, which falls back to `$HOME/.config` (always
  set on runners); the tests that assert XDG behavior `set_var`/`remove_var`
  it themselves (`app/tests/config.rs`, `diagnostics.rs:165`) and are
  unaffected by an inherited value.
- `PATH`: everything the suites exec (`xvfb-run`, `g++`/`c++` for addon
  builds, the app binary via `CARGO_BIN_EXE_*`) is on the default PATH after
  apt.

## What changes on first CI run (expect, don't panic)

The guard is *supposed* to go red the first time if any GPU/windowed suite
still skips (e.g. lavapipe limits, or a suite gated on something this audit
missed). That is the feature: each unapproved line names exactly one suite to
fix or to consciously whitelist. `--nocapture` also makes all suite chatter
visible in the log from now on.

## Not checked (honesty line)

I could not run cargo/`xvfb-run`/lavapipe here (read-only audit, no GPU), so
"the suites now pass under lavapipe+Xvfb in CI" is a prediction, not a
measurement — the guard step is designed to prove or disprove it on the first
run. One residual risk accepted: with `--no-fail-fast`, if a test *fails* the
guard step never runs (job is already red, so nothing can masquerade as green).
