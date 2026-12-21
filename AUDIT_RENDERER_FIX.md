# AUDIT_RENDERER_FIX — F1/F2 churn kills + texture mips (crates/renderer)

HEAD `f86c176` + this change. Measures: lavapipe (`llvmpipe LLVM 17.0.6 [Vulkan]`),
Xvfb, debug builds, `RUST_TEST_THREADS=1`. Ownership: `crates/renderer/{src,tests}`
+ this file. No new dependencies; `#![forbid(unsafe_code)]` intact.

## What changed (three measured wastes)

### F1 — sky dome texture: created + uploaded EVERY frame → once per renderer

`sky.rs` previously cloned a cached CPU image and called `upload_image` every
frame = 1 `create_texture` (1024×512 = 2 MB) + ≥1 `write_texture` per frame, on
cache hits too. Now one persistent `GpuTexture` lives on the `Renderer`
(`Renderer::sky_gpu`, dies with its device); same-key frames clone the wgpu
handle (zero GPU traffic, no 2 MB CPU clone), key changes rewrite the SAME
texture in place via `texture::write_mip_chain`.

Counters (`renderer::sky::sky_gpu_creations()` = (creates, rewrites)),
measured by `tests/t90_churn.rs::sky_dome_texture_is_created_once`:

| | before (code-fact, old `Atmosphere::new`) | after (measured) |
|---|---|---|
| 5 same-key frames | 5 `create_texture` + 5×2 MB uploads | **1 create, 0 rewrites** |
| key change (later Mjd) | 1 create + upload | **0 creates, 1 in-place rewrite** |

The audit's +58…61 ms/frame at warp 1000 was dominated by the CPU
`dome_texture()` rebuild (kept — it is the texture generation) plus the per-frame
2 MB clone+upload (removed).

### F2 — per-group uniform buffer + bind group → ring buffer + bind-group cache

Old `encode_item` (lib.rs:766-797): per mesh group per frame
`m.clone()` + `Vec<u8>` + `create_buffer` + `write_buffer` + `create_bind_group`.
New: one persistent `MeshRing` uniform buffer per renderer (64 slots initial,
doubling on overflow), slot stride = `MESH_UNIFORM_BYTES(112)` rounded to
`min_uniform_buffer_offset_alignment`; `mesh_bgl` binding 0 becomes
`has_dynamic_offset: true`; bind groups cached per `(day GpuTexture.id,
night GpuTexture.id)` — a fresh `GpuTexture` id per upload makes a stale-pixel
bind group impossible, and ring growth drops the (old-buffer) cache. Per group
per frame now: 1 `queue.write_buffer` + 1 hashmap hit.

Counters (`renderer::mesh_uniform_creations()` = (ring buffers, bind groups)),
measured by `tests/t90_churn.rs::per_frame_mesh_uniform_churn_is_amortised`
(3 frames × 24 groups × 2 texture pairs, +2 verification frames):

| | before (code-fact: 2 objects/group/frame) | after (measured) |
|---|---|---|
| 3×24-group frames | 72 buffers + 72 bind groups | **+1 ring (64→128 grow once), +2 bind groups** |
| steady frames | 24 + 24 / frame | **+0 / +0** |

dg_launch (AUDIT_PERF `ORBITER_DEBUG_DRAW` dump, ~140 groups/frame):
before ~140 buffers + 140 bind groups/frame; after ≈ (distinct texture pairs,
one-time) total, 0/frame steady. Dynamic-offset correctness is asserted
(`px(albedo=white) != px(albedo=red)` with identical mesh/bind group) and by
the whole existing multi-group suite (t24/t46/t47/…) passing.

### Mips — planet/body textures: `mip_level_count: 1` → full chain, trilinear sampler

Adopted `/tmp/opencode/visuals/mip.patch` (validated in AUDIT_MIPLOD §1) into
`texture.rs`: `mip_levels()` integer-halving (NPOT-safe), per-level
`write_texture` with the 256-aligned staging loop, CPU 2×2 box chain.
`make_core` sampler gained `mipmap_filter: MipmapFilterMode::Linear` (the wgpu
31 trilinear knob; `min_filter` unchanged — magnification path untouched).
`GpuTexture` default view already spans all levels; bind layouts and
`shader.wgsl` unchanged. Cost: +33 % VRAM/upload per texture LOAD (one-time).

Re-measured on THIS tree (throwaway 0.5 px-parallax probe, Earth @20 R_e,
fov 45°, 1024², disc-interior luma MAD — same metric as AUDIT_MIPLOD):
**HEAD 0.2848 → with mips 0.0608 (−79 %)** (audit measured −87 % at this zoom
with its own harness). `t50_limb_lod` unaffected (lobes 0.1 px floor unchanged).

## Golden re-bless (allowed case: real visual improvement)

Pixel gates ran BEFORE re-bless: `t50_limb_lod` **green unmodified**;
`golden_pixels` structural gates **all green**; the luminance-diff gate failed
only from mip filtering of minified textures (earth_far: mean|Δlum| 1.84, but
8/1489 = 0.54 % fg px > 24 vs the 0.5 % gate — the exact limb/terrain
edge-averaging effect AUDIT_MIPLOD predicted, "disc area shifts 1 % by mip
edge averaging").

Old-vs-new blessed captures (fg-relative, luma):

| golden | mean\|Δlum\| | off>24 | Δcentroid (px) | Δfg-count |
|---|---|---|---|---|
| arot_vessel | 4.52 | 3/118 (2.5 %) | 0.00, 0.00 | 0 |
| aspect_16x9 | 1.97 | 36/5054 (0.71 %) | +0.05, −0.09 | −15 |
| aspect_4x3 | 1.97 | 36/5054 (0.71 %) | +0.05, −0.09 | −15 |
| dg_launch | **0.000** | 0 | 0.00, 0.00 | 0 |
| earth_far | 2.25 | 8/1489 (0.54 %) | +0.03, +0.01 | −11 |
| earth_near | 1.20 | 134/33618 (0.40 %) | −0.00, +0.01 | −73 |
| silhouette | 1.93 | 130/17919 (0.73 %) | +0.14, −0.10 | +13 |
| venus_range | 1.76 | **0** | 0.00, 0.00 | 0 |

No centroid or disc-area movement (sub-pixel/sub-0.25 % = limb AA); no lit-
fraction jump; one frame bit-identical. That is neutral-to-improved sampling
(the MAD −79 % above is the improvement proof), so `assets/goldens/*.png` were
re-blessed: `ORBITER_BLESS=1 cargo test -p renderer --test golden_pixels`.

Determinism: blessed twice; `sha256sum` of all 8 goldens identical across the
two runs (`/tmp/bless1.sha` == `/tmp/bless2.sha`). Tamper: 100 px of
`earth_far.png` brightened by +200 luma -> gate FAILS as required
(`mean |Δlum| 13.53 > 4.0 — visual drift`); the golden was then restored and
re-verified byte-identical to `bless2`. (Honest limitation of the committed
gate, not of this change: a SINGLE tampered pixel stays green — 1 px fits the
0.5 % off-budget and dilutes the mean; the gate is a drift detector.)
Final assertion: plain `RUST_TEST_THREADS=1 cargo test -j2 -p renderer
--test golden_pixels --test t50_limb_lod --test t90_churn` (no bless env):
`golden_pixels_suite ... ok`, t50 2/2 ok, t90 2/2 ok.

## Gate results (this tree)

* `cargo check -j2 --workspace --all-targets`: renderer + all dependent
  targets clean EXCEPT `crates/app/src/camera.rs` (sibling's in-flight WIP
  `free.clone()` on `RenderView`, pre-existing at handoff, not renderer).
* `cargo test -j2 -p renderer` (whole suite, sequential): 20/21 targets green,
  incl. t50, bodies (after `mkdir target` — the test writes diagnostics to
  `<repo>/target/`, missing because builds use a shared target dir), t90 churn
  gates. Only `golden_pixels` red before re-bless (above).

## Skipped / risks

* Anisotropic filtering: skipped per AUDIT_MIPLOD (grazing angles unrelated).
* egui HUD buffers (F3, app.rs) and swapchain-view churn (F5): outside ownership.
* Bind-group cache grows by one entry per distinct (day, night) upload pair
  and never evicts — bounded by texture uploads (load-time), acceptable;
  upgrade: LRU if per-frame re-uploads ever appear.
* Sky rewrite assumes constant dome dims (DOME_W/H are consts).
