# AUDIT_SURFACE_FIX — t91 resize idempotence + AUDIT_PERF F3 HUD buffer churn

Owner: renderer/surface slice. Repo HEAD at start: `47388c0`. No commits made.

## TASK 1 — same-size resize → swapchain reconfigure: **REFUTED** (guard was already there; t91 now pins it)

`Renderer::resize_surface` (`crates/renderer/src/surface.rs`) short-circuited duplicate
events before this change:

```rust
if width == 0 || height == 0 || (width == s.width && height == s.height) { return; }
```

so a winit `Resized` event that duplicates the current extent (WM dupes / hiDPI jitter)
never reaches `surface.configure()` / depth-texture rebuild. The livelock/black-window
hypothesis does not reproduce in this code.

Still landed as a guard: the predicate is now the named, unit-testable
`surface::needs_reconfigure(cur, next)` used verbatim by `resize_surface`, and
`crates/renderer/tests/t91_resize_idempotent.rs` asserts the table:

- 1000× same-extent `(1280,720)` → 0 reconfigures;
- zero-width / zero-height → 0 reconfigures (also covers configure(0) panic);
- single-pixel real changes → reconfigure;
- headless `resize_surface` (50 calls incl. same-extent + changes) is inert —
  `extent()` unchanged. (Tests never open windows per repo convention, so the
  real `SurfaceState` path cannot exist headless; the predicate + inertness is
  what a CI test can honestly assert.)

## TASK 2 — AUDIT_PERF F3 (egui HUD: 2 fresh GPU buffers per clipped primitive per frame): **CONFIRMED, FIXED**

The integration is repo-owned glue — `EguiPainter` in `crates/app/src/app.rs`
(egui-wgpu is deliberately NOT a dependency: `crates/app/Cargo.toml:23` — it
pins wgpu 30 vs the workspace's 31). So no upstream pooling exists to refute
against; the churn was real.

### Fix

`EguiPainter` now retains `vbuf: Option<wgpu::Buffer>` / `ibuf: Option<...>`
(grow-only, recreated only when a frame needs more bytes than ever) and each
frame packs ALL clipped primitives into ONE vertex + ONE index payload written
in place (`reuse_buf`). Per-primitive draws bind mesh-relative buffer slices.
Disjoint within-frame offsets are load-bearing: `queue.write_buffer` lands at
submit time, so primitives must not share offset 0 in one frame.

### Measured before/after (this machine, lavapipe + xvfb)

Harness: temporary `eprintln!` at every `create_buffer("egui-vertices"/
"egui-indices")`; run = `xvfb-run orbiter-app --capture out.png --frames 8
--width 320 --height 240` (3 clipped HUD primitives/frame, main + capture
painter). "Before" = HEAD `47388c0` in a detached worktree (sibling WIP
excluded); "after" = same worktree + this fix; the fix was then ported
byte-identically (probe line excepted) into the main tree.

| run | vertex-buffer creates | index-buffer creates | total |
|---|---|---|---|
| before (8 frames) | 24 | 24 | **48** |
| after  (8 frames) | 2  | 2  | **4**  |

After = first-frame allocation per painter (2 painters × v+i), 0 creates on
steady frames — same amortisation shape as the F1/F2 gates in `t90_churn.rs`.
`--capture` output is **pixel-identical** before vs after (320×240,
`ImageChops.difference` bbox `None`, 0/230400 differing pixels) and the app
still reports `hud: 3 draw calls, 1556 triangles (frame 8)`.

## Verification

- `cargo check -j2 --workspace --all-targets` → exit 0 (clean).
- `cargo test -j2 -p renderer` → all green, incl. `golden_pixels_suite` (39.9s,
  no bless) and the new `t91_resize_idempotent` (2 tests).
- `cargo fmt -p renderer -- --check` / `-p app` → clean.

## Files touched

- `crates/renderer/src/surface.rs` — extract `pub fn needs_reconfigure` (same
  semantics as the inline guard; one testable source of truth).
- `crates/renderer/tests/t91_resize_idempotent.rs` — new guard test.
- `crates/app/src/app.rs` — `EguiPainter` buffer reuse (struct field ×2,
  `reuse_buf`, two-phase `draw`). Localized to the painter; sibling WIP
  (save/reload, lines 1280+) untouched.
- `AUDIT_SURFACE_FIX.md` — this file.
