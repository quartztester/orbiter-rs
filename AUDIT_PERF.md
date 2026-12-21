# AUDIT_PERF — frame-loop performance / resource management (2026-12-21)

HEAD 8a52d77. Measurements: lavapipe + Xvfb, `scenarios/dg_launch.scn` unless noted,
`--frames 240`, avg of last 30 (the `frame_ms` HUD field, app.rs:4124-4131).
Release build = `/tmp/opencode/build` (cargo -j2). Machine: 96 cores, load ~15
(concurrent agents; timings ±5-10%). No repo edits.

## Measured matrix (avg ms/frame, last 30)

| build   | scenario        | size     | warp | ms/f |
|---------|-----------------|----------|------|------|
| debug   | dg_launch       | 1280x720 | 1    | 287.2 |
| debug   | dg_launch       | 320x240  | 1    | 239.3 |
| debug   | dg_launch       | 320x240  | 1000 | 397.7 |
| release | dg_launch       | 1280x720 | 1    | 63.2  |
| release | dg_launch       | 320x240  | 1    | 47.7  |
| release | dg_launch       | 320x240  | 1000 | 117.1 |
| release | iss_rendezvous (sky gated off) | 320x240 | 1 | 38.2 |
| release | iss_rendezvous  | 320x240  | 1000 | 39.5  |
| release | iss_rendezvous  | 64x64    | 1000 | 36.1  |
| release | earth_flyover (sky on) | 320x240 | 1 | 45.6 |
| release | earth_flyover   | 320x240  | 1000 | 103.7 |
| release | earth_flyover   | 64x64    | 1    | 50.9  |
| release | earth_flyover   | 64x64    | 1000 | 112.3 |

Readings:

- **Raster (lavapipe-only):** 1280x720 − 320x240 = 63.2 − 47.7 = **+15.5 ms** for ~0.96 MPix.
  Pure software-raster cost; vanishes on a real GPU. Debug inflation vs release ≈ ×4.5.
- **Fixed CPU frame cost ≈ 36-51 ms** even at 64x64 (nothing to raster). This is
  wgpu record + per-frame GPU-object churn + lavapipe submit/present sync; on a real
  GPU it shrinks, but the churn component below persists.
- **Warp 1000 with sky gated OFF costs +1.3 ms/frame** (iss 39.5 vs 38.2): physics
  substeps are NOT a problem at max warp for 1-2 vessels.
- **Warp 1000 with sky active costs +58…61 ms/frame** and the delta is
  resolution-independent (64x64: 112.3 vs 50.9) → it is CPU-side texture work,
  not raster → **it survives on a real GPU**.

## F1 — sky dome: 2 MB GPU texture created + uploaded EVERY frame — HIGH

`crates/renderer/src/sky.rs:235` (inside `Atmosphere::new`, called every frame from
`app.rs:3312`):

```rust
        let set = TextureSet {
            textures: vec![renderer.upload_image(&img)],
```

`upload_image` → `upload_texture` (`texture.rs:135-142`) does `device.create_texture`
+ 2 MB `queue.write_texture` unconditionally — even when the CPU `SKY_CACHE` hit and
the bytes are unchanged (`sky.rs:220-233` re-`clone()`s the 2 MB image and re-uploads
every frame regardless of key change). Worse: when the quantised sun-elevation key
`ke` changes each frame (any fast camera or warp motion — `ke` = 1/256° of the
elevation sine, `sky.rs:218`), `dome_texture()` rebuilds 1024×512 per-texel
(`sky.rs:96-176`, per-pixel `asin`/`powi`) and re-uploads: **measured +61 ms/frame at
64×64** (release, earth_flyover warp 1000) — CPU-bound, so real-GPU users get the
same hit. This is the biggest single CPU sink in the measured frame path, and the
largest GPU-buffer churn (one 2 MB image alloc/free + 2 MB PCIe copy per frame,
~120 MB/s at 60 fps).

Minimal fix: keep one persistent `GpuTexture` for the dome (create lazily once, e.g.
in the same thread_local as `SKY_CACHE` or on `Renderer`); on key change reuse it via
`queue.write_texture`, never `create_texture`; on cache hit upload only if the key
changed this frame (drop the per-frame `img.clone()` too — store the last uploaded
key).

## F2 — uniform buffer + bind group created per mesh group per frame — HIGH

`crates/renderer/src/lib.rs:766-797` (`encode_item`, runs for every mesh group of
every visible item, every frame):

```rust
            let mut mu = m.clone();
            ...
            let bytes: Vec<u8> = mu.iter().flat_map(|v| v.to_le_bytes()).collect();
            let uniform = self.make_buffer("mesh uniform", &bytes, wgpu::BufferUsages::UNIFORM);
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
```

(`make_buffer` = fresh `create_buffer` + `write_buffer`, lib.rs:832-841.) Measured
group count in dg_launch via `ORBITER_DEBUG_DRAW=1` `groups=[…]` dumps: hulls alone
carry 14 + 22 + 25 + 50 + … group ranges → **~140 new uniform buffers + ~140 new
bind groups + ~140 `Vec<u8>` + ~140 `m.clone()` per frame**, all destroyed after
present. This is the 'F3' architecture-audit lead confirmed: it matters on a real
GPU (µs each, but 280 Vulkan object create/destroy per frame = allocator churn and
a per-draw CPU floor ~1-3 ms that scales with scene complexity; in debug the wgpu
validation multiplies it — a large part of the debug 239 ms).

Minimal fix: one ring uniform buffer (`176 B × groups` per frame, rebuilt in
`write_frame_uniform` era) bound with `MIN_BINDING_SIZE` dynamic offsets
(`BufferUsages::UNIFORM | COPY_DST`, layout `has_dynamic_offsets: true`), and cache
the day/night bind group on `GpuTexture`/`TextureSet` (keyed `(day view, night view)`)
instead of recreating it at encode time.

## F3 — egui HUD painter: 2 fresh GPU buffers per clipped primitive per frame — MEDIUM

`crates/app/src/app.rs:987-1011` (`HudPainter::draw`):

```rust
            let vbytes: Vec<u8> = mesh.vertices.iter().flat_map(|v| { ... }).collect();
            let ibytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            let vbuf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("egui-vertices"), ...
            let ibuf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("egui-indices"), ...
```

Same class as F2 (classic egui integrations keep one growing vertex/index buffer).
Today the HUD tessellates to only 2 primitives → 4 buffers/frame (measured
`hud: 2 draw calls, 1254 triangles`), so it is small **now** but grows with every HUD
panel added. Minimal fix: keep `vbuf`/`ibuf` in the painter, recreate only when the
needed size exceeds capacity; `set_vertex_buffer` with mesh-relative slices.

## F4 — substep count vs warp: fine; one dead preset — INFO/LOW

`crates/app/src/app.rs:1667`: `n_sub = ceil(|dt_sim| / 10).max(1)` with
`dt_sim = dt.min(0.25) * warp` (app.rs:3109) → hard cap 25 RK4 substeps/frame at
`WARP_MAX = 1000` (controls.rs:20). Measured release cost at the cap: **+1.3 ms/frame**
(iss warp 1000), linear in vessel count (`for (name, sim) in sims.iter_mut()` outer
loop, per-substep work is ephemeris-free — `accel()` uses primary-fixed gravity,
vessel.rs:803-810). No action needed. Nit: `WARP_PRESETS` lists `10000`
(controls.rs:27) but `Controls::apply` clamps to 1000 — the panel entry silently
becomes 1000.

## F5 — minor per-frame trivia — LOW

- `surface.rs:298-301`: swapchain `TextureView` created every `begin_surface_frame`.
- Per-frame `std::env::var` scans in hot paths: `lib.rs:586` (write_frame_uniform),
  `lib.rs:711` (encode_item, gated by `scale < 0.05` first), `scenario.rs:1125+1128`,
  `sky.rs:188`, `app.rs:3286` — cache into a `OnceLock<bool>` at startup.
- `hud.rs:146+` `lines()`/`mfd_lines()` rebuild ~20 `String`s every frame (also fed
  to the HUD every frame regardless of change; `last_dock_reject` shows the repo
  already has a repaint-on-change pattern).
- `scenario_items_live` (scenario.rs:1121) re-propagates every vessel's bridge state
  each frame even when live sim state overrides it; VSOP87B ships all ~35k terms
  (`vsop87_data.rs:7`) and `heliocentric_velocity` costs 3× position evals
  (bodies.rs:142-149) — ~0.5-1 ms/frame, acceptable; an SPK kernel short-circuits it.

## Verified NOT problems

- Staging-buffer readback (`lib.rs:537` `render_items`, `surface.rs:487`) is only on
  `--shot`/`--capture` paths (app.rs:4104, app.rs:4458) — not per-frame.
- No unbounded Vec growth found: `frame_ms` drains at 600 (app.rs:4095-4097);
  `SKY_CACHE` is a single replacing slot; `AnimHost::apply` re-uploads only on
  visibility change (animation.rs:169-174); `upload_mesh` sites are load/toggle-only
  (app.rs:3322-3330, bodies.rs:249-287).

## Churn that matters on a real GPU vs lavapipe-only

- **Matters (CPU-side, GPU-agnostic):** F1 sky rebuild/upload (+61 ms measured at
  64×64), F2 ~280 Vulkan object create/destroy per frame, F3 (scales with UI), F5 env
  vars/Strings (sub-ms).
- **lavapipe-only:** +15.5 ms 720p raster, most of the submit/present sync inside the
  ~36-51 ms fixed floor, and the ×4.5 debug-build factor.
- **Not a problem:** physics at max warp (+1.3 ms), HUD (2 draw calls), per-frame
  item vector (~13 DrawItems).

## Env note (not repo)

To run the windowed app on this box I installed missing X client libs
(libXcursor/libXi/libXinerama/libXrender/libXfixes/libxkbcommon{,-x11}, Ubuntu debs
via tuna mirror) into `~/.local/usr/lib/x86_64-linux-gnu` (already on LD_LIBRARY_PATH)
and symlinked `~/.local/share/xkb -> ~/.local/usr/share/X11/xkb`. Without them winit
panicked `XKBNotFound` (also hit by concurrent test agents). Downloads under
/tmp/opencode/xlibs.
