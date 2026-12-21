# AUDIT: texture mipmaps + sphere tessellation LOD (measured on lavapipe)

Adapter: `llvmpipe (LLVM 17.0.6, 256 bits) [Vulkan]` (lavapipe ICD), headless
1024², epoch `2016-04-14T16:00Z`, `assets/textures/planetary/earth_daymap.jpg`
(2048×1024). Captures + A/B built in a /tmp prototype copy of HEAD 8a52d77
(`/tmp/opencode/visuals/orb`, patch `/tmp/opencode/visuals/mip.patch`,
harness `crates/renderer/examples/audit.rs`, metrics `/tmp/opencode/visuals/analyze.py`).
No repo file changed except this one.

---

## 1. MIPMAPS — measured need: REAL, fix validated

### What the captures show
Current `texture.rs` uploads `mip_level_count:1` and the mesh sampler is
`min_filter: Linear` (wgpu 31 = 2×2 texel blend of mip 0 only). Minified
Earth therefore point-aliases: sub-pixel camera motion swaps high-frequency
detail between pixels frame-to-frame (shimmer).

Quantified by rendering each zoom twice, the second frame shifted 0.5 px
laterally (sub-pixel parallax — same geometry, pure texture-phase change),
then taking the luma difference over the disc interior (`r < 0.8·r_disc`,
lit pixels only). Fixed fov 45°, 1024²:

| zoom (Earth dist) | disc r (px) | λ texel/px | build | diff MAD | diff RMS | frac |Δluma|>16 |
|---|---|---|---|---|---|---|
| 6 R_e  | 209 | 2.5  | current | 2.05 | 3.67 | 0.84 % |
| 6 R_e  | 209 | 2.5  | +mips   | 0.97 | 1.70 | 0 |
| 20 R_e | 62  | 8.3  | current | 1.58 | 3.02 | 0.21 % |
| 20 R_e | 62  | 8.3  | +mips   | 0.20 | 0.36 | 0 |
| 60 R_e | 21  | 24.8 | current | 2.96 | 4.71 | 0 |
| 60 R_e | 21  | 24.8 | +mips   | 0.03 | 0.12 | 0 |

Shimmer MAD drops 53 % / 87 % / 99 % with distance-driven minification — at
λ≈8 the aliasing amplitude (1.6 luma) is 8× the correctly-filtered value.
A second, earlier sweep with the disc pinned to 150 px (λ≈3.4) gave the same
signature: MAD 2.58→1.05, speckle fraction >16 2.7 %→0 (frames
`shim1_*_{base,mip}` of that run). Edge-crop A/B:
`/tmp/opencode/visuals/shimmer_ab.png` (base j0/j1 pair shows speckle that
shuffles between frames; mip pair is stable) — the captured-image evidence
for the artifact is `shim2_0_base.png` vs `shim2_1_base.png` (same scene,
0.5 px apart) and the identical-distance `shim2_*_mip.png` pair.

Close-zoom is untouched by the fix (magnification path unchanged):
full-frame mean-abs diff current-vs-mips = 0.003 at 1.25 R_e fov 120°,
0.017 at 3 R_e (`limb_close_*`/`limb_3re_*`).

Secondary win (not separately measured): the `min_dot_px` locator discs in
`--all` overviews sample the full 2048² map into ~2–4 px billboards
(λ≈500); mips cap the LOD instead of hashing it.

### Minimal fix (validated in prototype, diff = `/tmp/opencode/visuals/mip.patch`, 141 lines)
1. **texture.rs `upload_texture` only.** Chain sizes by integer halving with
   clamp-to-1 (`(w/2).max(1)`, `(h/2).max(1)`) until 1×1 — NPOT-safe, no
   log2 formula. 2048×1024 → **12 levels**; chain bytes 11,184,812 =
   exactly 4/3 of the 8,388,608-byte base (verified numerically,
   `mip_math.py` output; level PNGs `mipchain_l2.png`, `mipchain_l4.png`).
2. **Layout**: `mip_level_count: levels.len()`; keep the existing
   COPY_ALIGN staging loop per level (stride recomputed per level) and
   `write_texture` once per level with `mip_level: lvl`. Levels are built on
   CPU by 2×2 box averages (odd dims clamp the last row/col). Default
   `create_view` already spans all levels → `GpuTexture`, bind layouts,
   shader (`textureSample`, implicit LOD) all unchanged.
3. **Sampler** (lib.rs:938): wgpu 31 has no `FilterMode::MipmapLinear` —
   the knob is the separate field `mipmap_filter: MipmapFilterMode::Linear`
   (trilinear). One line; `min_filter: Linear` stays.
   `crates/app/src/app.rs`'s 1-mip textures are the screen-res **egui UI
   atlas** (never minified) — correctly out of scope.
4. **Costs**: +33 % VRAM and +33 % upload bytes per texture (daymap
   8.4→11.2 MB, one load-time CPU pass); trilinear = 2×(2×2) taps, free on
   any real sampler hardware.
5. **Anisotropy: skip it.** The measured zoom-out shimmer is fully killed by
   isotropic mips (all tables above). AF only pays for *grazing* footprints
   (Saturn ring plane, limb bands, terrain meshes) — unrelated to this
   artifact — and would add adapter-feature gating
   (`ANISOTROPIC_FILTERING` + `max_anisotropy` with fallback). If a grazing
   angle audit ever fires, it is one sampler field plus a feature check;
   leave `max_anisotropy = 1` for now.

---

## 2. TESSELLATION LOD — measured need: NONE at 1024-class frames

Radial limb scan (256 rays, sub-pixel luma-threshold crossing, textured
Earth, clouds/night off, full phase) vs the analytic tangent-circle radius:

| frame | disc r (px) | ideal (px) | median−ideal | 32-lobe DFT | 64-lobe DFT |
|---|---|---|---|---|---|
| `limb_3re_base` (3 R_e fov45)  | 436.2 | 437.0 | −0.8 | 0.20 px | 0.17 px |
| `limb_close_base` (1.25 R_e fov120) | 392.5 | 394.1 | −1.6 | 0.32 px | 0.25 px |

(The wide p10–p90 tails — 3.6–18 px — are dark-ocean rays crossing the
luma>8 disc threshold, texture photometry, not geometry; the polygon
signature is the lobe amplitude.) The 64-lobe amplitude *is* the slice-chord
frequency: worst-case sagitta predicts `r·(1−cos(π/64))` = 0.53 px at
436 px, and the 32-stack worst case would be 2.1 px — neither appears; both
sit at/below the ±0.5 px binary-coverage grid quantization (this pipeline
has no MSAA; the T50 NVIDIA probe already pinned that floor at 2.25 px ptp
and showed the same ≤0.13 px lobes, with its 8×16 control firing at 13.25 px
to prove metric sensitivity — `crates/renderer/tests/t50_limb_lod.rs`). The
mipped build measures the same lobes (0.11/0.14 px), so the mipmap fix
neither creates nor hides tessellation error.

**Verdict**: at any disc size a 1024² frame can project (≤512 px radius),
the 32×64 silhouette deviates ≤0.35 px from the true circle — invisible.
This reproduces and extends T50's already-shipped cannot-reproduce verdict
to the textured path and to lavapipe. **No LOD is needed today.**

**Minimal scheme IF one is ever warranted** (4K/telephoto work, design only):
pre-upload a second tier `uv_sphere(64, 128)` next to the existing
`SPHERE_STACKS` sphere in `SolarSystemScene::new` (~8.4 k verts); in
`bodies.rs::view_items` the projected radius is already half-computed for
the dot floor (`depth·px·tan_half·2/height`), so per body add
`r_px = tan(asin(min(1, radius/depth)))·(height/2)/tan_half` and pick
`t if r_px > 512 else sphere` for the body AND the EarthClouds shell item
(same mesh ref). One comparison per body per frame, no GPU-side change, no
new uniforms. Switch threshold: slice sagitta exceeds 1 px at r_px > 414,
but measured deviation ran 3× below the sagitta prediction — 512 (frame
half-height) is the honest first tier; a third tier buys nothing (64×128
sagitta at r_px→∞ stays <1 px until ~1700 px).

---

## Not checked / risks
- Only Earth/textured-globe path measured; ring and vessel-mesh grazing
  angles assumed (not proven) to be the only cases where anisotropy matters.
- A/B ran on llvmpipe; on a real GPU mip selection is identical by
  definition, but golden-image hashes of existing tests WILL change at
  zoom-out (`limb_3re` disc area already shifts 1 % by mip edge averaging) —
  regenerate goldens together with the patch.
- CPU box-chain costs one load-time pass per texture; huge-texture mods
  (8K maps) would want a GPU blit chain instead (out of scope).
