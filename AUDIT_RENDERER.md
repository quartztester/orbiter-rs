# Renderer audit: zoom-dependent planet breakage (orbiter-rs)

Scope: app `camera.rs` (OrbitCamera/deep_space_view/chase_view) → app frame loop →
`renderer` `encode_item`/`write_frame_uniform`/`view_items`/sky dome/depth/culling.
Host has no GPU; findings are from code reading + pure-math checks (numbers below
computed, not measured on frames). Parent fix `resize_surface` width/height sync is
excluded.

---

## F1 — HIGH: nothing bounds orbit zoom against the target body → eye goes inside the planet; front-cap near-clip before that

**Files**
- `crates/app/src/app.rs:1188` (`camera.min_distance = 100.0;` in `startup_camera`)
- `crates/app/src/camera.rs:241-243` (`eye()`), `:206-210` (`set_distance` clamp), `:181-183` (`retarget` keeps all clamps)
- `crates/app/src/camera.rs:247-259` (`render_view`: `scale = 1.0 / self.distance`, near/far fixed render units)

**Quoted**
```rust
camera.min_distance = 100.0;
camera.max_distance = 3.0e11;
```
```rust
pub fn eye(&self, target_pos: Vec3) -> Vec3 {
    target_pos + self.direction() * self.distance
}
```

**Mechanism.** `distance` is eye-to-**target** metres and the target of a body/vessel on a
planet is essentially the planet's surface point (or centre). With `min_distance = 100 m`
the eye can be placed anywhere on a 100 m sphere around the target — for Earth that is
**underground** once `distance < R = 6.371e6 m`. With `cull_mode: None`
(`crates/renderer/src/lib.rs:956`, `cull_mode: None, // msh winding is not guaranteed`)
the near-plane cut opens the sphere and the GPU shades the **interior back faces** with
outward normals → planet turns into a lit-black scrambled bowl, then emptiness. Even
before the surface is reached, the fixed near plane (`0.05` render units inherited from
`earth_view`, see F4 = 0.05·distance metres) chews the front cap: front-cap near-clip
starts at `d < R/(1−0.05) = 6.706e6 m`. Verified: `d_clip = 6.706e6 m`, allowed
`min_distance = 100 m`. The "sometimes" in the symptom = the user must also pitch below
the limb (mouse drag) while zoomed in; `retarget()` deliberately preserves distance and
clamps, so a close zoom survived from a vessel focus carries straight into a body focus.

**Minimal fix.** Floor the distance at the target body's size where the target resolves —
one clamp at the same site as the existing one, keyed off the focus body:
```rust
// startup_camera / retarget site, with eph available:
camera.min_distance = 100.0_f64.max(1.05 * body_radius_of_target);
```
(defensive alternative, one line in `draw_frame` after `target_pos`: raise the eye
radially to `body_radius + margin` when `|eye − body_pos| < body_radius`.)

---

## F2 — MEDIUM-HIGH: opaque starfield dome writes depth at 0.8·far → occludes every body with view depth in (0.8·far, far)

**Files**
- `crates/renderer/src/bodies.rs:353-363` (sky dome item), `:30-34` (module doc claim)
- `crates/renderer/src/lib.rs:981` (`pipeline` = opaque, `depth_write_enabled: Some(true)`)

**Quoted**
```rust
items.push(DrawItem {
    mesh: &self.sphere,
    transform: ModelTransform::scaled(Mat3::IDENTITY, eye, 0.8 * view.far as f64),
    ...
    transparent: false,
});
```

**Mechanism.** The dome is drawn first (so it passes the 1.0 depth clear — true) but it is
an **opaque, depth-writing** sphere at 0.8·far. Any body whose view depth lands in
(0.8·far, far) passes the frustum but fails the `Less` test against the dome depth and is
painted over by stars — the doc's claim that "bodies later pass the same Less test and
correctly overwrite stars" only holds for bodies *in front of* the dome. With the app's
fixed `far = 9.0` units (F4) the occluded band is depths 7.2–9.0 render units = 7.2·d to
9·d metres, i.e. camera distances `d ∈ (dist_body/9, dist_body/7.2)`. Computed example:
Venus at inferior conjunction (4.5e7 m, **234 px** apparent at 720p/45°) is invisible for
`d ∈ (5.00e6, 6.25e6) m` — zooming out, Venus *pops into existence* at d≈6.25e6 instead
of shrinking continuously. Same for the Sun at `d ∈ (1.67e10, 2.08e10) m`. This is exactly
"zooming in/out sometimes renders planets incorrectly (mispositioned/missing)".

**Minimal fix.** `build_pipeline` already parameterises depth-write
(`lib.rs:922-981`), so add one no-blend/depth-write-**off** variant
(`build_pipeline(fmt, None, false)`), set it for the dome draw, and keep caller order —
the dome then tests (against clear, always passes) but never occludes. Cheaper but only
shrink-the-band: raise `0.8 * view.far` to `0.95` and the atmosphere clamp `0.79→0.94`
(`sky.rs:248`); residual z-fight remains in the 0.95–1.0 band.

---

## F3 — MEDIUM: `pilot_view` recomputes `scale` from the settled distance but reuses `want`'s near/far built for `chase_dist`

**File**
- `crates/app/src/app.rs:4286-4298`
- `crates/app/src/camera.rs:333-337` (`chase_view` near/far rule)

**Quoted**
```rust
let (eye, target) = camera::chase_settle(&mut scene.chase, &name, &want, k);
let d = (eye - target).norm().max(1.0);
Some(renderer::RenderView {
    eye,
    target,
    up: want.up,
    scale: 1.0 / d,
    near: want.near,
    far: want.far,
```
```rust
near: CHASE_NEAR,
far: (600.0f64.max(2.0e6 / dist)) as f32,
```

**Mechanism.** Chase near/far are specified in render units of the **wanted** distance
(`2.0e6/dist` keeps 2000 km of world depth). `chase_settle` eases the eye offset from the
old to the new distance (~0.25 s), so mid-settle the metres-per-unit ratio is `d`, not
`dist`, while `far` still belongs to `dist`. Zoom out 150→5000 m: `want.far = max(600,
2e6/5000) = 600` units; at settle start `d = 150` → **far plane = 600·150 = 90 km** — all
terrain/planet limb beyond 90 km is far-clipped and pops in as `d` settles (computed:
90 km → 300 km → 900 km → 1.8e6 m over the settle). The `deep_space_view` branch is worse
in kind (`near: 0.5, far: min(...,32)` are all functions of want's framing distance).
Transient but precisely a zoom-triggered planet misrender.

**Minimal fix.** Derive the bracket from the settled `d`, mirroring `chase_view`:
```rust
near: CHASE_NEAR,
far: (600.0f64.max(2.0e6 / d)) as f32,
```
(acceptable: for the deep-space branch near/far stay `want`'s, since there the settle
ratio is bounded by `settle_k` at one frame's zoom step).

---

## F4 — LOW-MEDIUM: LOOK-mode near/far are frozen at the startup `earth_view` values (0.05 / 9.0 units) across a 100 m … 3e11 m zoom range

**Files**
- `crates/app/src/camera.rs:165-166` (`from_view` copies planes once), `:117-118` (defaults `near: 0.02, far: 500.0`)
- `crates/renderer/src/scenario.rs:1053-1054` (`earth_view`: `near: 0.05, far: 9.0`)
- `crates/app/src/app.rs:1185` (`camera = OrbitCamera::from_view(target.clone(), &ev);`)

**Mechanism.** `scale = 1/distance` is per-frame but the planes are metres-scaled by the
*startup* distance forever after: `far_m = 9·d`, `near_m = 0.05·d`.
(a) Zoomed in at LEO (`d < 4.3e7 m`) the Moon (3.84e8 m) sits beyond `far` and is silently
far-clipped even though it would cover ~4 px; the Sun is likewise gone at every LEO zoom
(the `bodies.rs:36-38` doc calls far-plane sun removal "free", but with far=9·d it also
removes it at d=1e7…1.7e10 m where it is 1–30 px and expected).
(b) `near_m = 0.05·d` grows the front-cap chew proportionally with zoom (feeds F1).
Not a crash — it is why planets are *missing* at particular zoom levels.

**Minimal fix.** One constant change + stop copying: raise the orbit-camera far in
`startup_camera` after `from_view` (e.g. `camera.far = 500.0;`, ratio far/near=1e4 is fine
for Depth32Float) instead of inheriting 9.0; per-frame adaptive near/far only when F1's
clamp shows it still matters.

---

## F5 — LOW: body tessellation is fixed (32×64) with no LOD → faceted "distorted" planet silhouette at close zoom

**File**
- `crates/renderer/src/bodies.rs:48-50, 249`

**Quoted**
```rust
/// LOD used for every body and the sky dome (task: 32x64 is fine).
pub const SPHERE_STACKS: usize = 32;
pub const SPHERE_SLICES: usize = 64;
```

**Mechanism.** One unit sphere uploaded at scene load; when a planet fills the frame
(close view, d ~ altitude), its silhouette is a visible 64-gon and latitude bands show at
the terminator — reads as "distorted planet" at high zoom specifically. Positions/phases
are exact; only the tessellation betrays the zoom.

**Minimal fix.** Acceptable to defer; if not, select stacks/slices in
`SolarSystemScene::view_items` from the projected radius `radius*scale/depth` (upload the
2–3 LODs alongside `sphere` at scene load — do not rebuild per frame).

---

## F6 — INFO: silent camera teleport on target-resolution failure

`crates/app/src/app.rs:3200`: `.unwrap_or(obcore::Vec3::ZERO)` — a failed
`live_target_pos` (vessel not in bridge states, ephemeris miss) parks the camera at the
**Sun's centre** for that frame instead of keeping the last target: one-frame "planet
explodes to full screen". Minimal fix: keep the previous `target_pos` (store it on `Scene`)
instead of `ZERO`.

---

## Traced clean (no zoom-dependent breakage found)

- **f64 view fold / f32 cast** (`lib.rs:658-699`): `view_rot*t_m + t_v` cancels the ~1e9–1e10
  render-unit absolute translations in f64 before the single f32 cast; dome centre
  `eye*scale` cancels *exactly* (identical f64 product both sides). No f32 overflow or
  quantisation path reached at any zoom (worst surviving entries are O(far) ≈ O(1e3)).
- **`write_frame_uniform`** (`lib.rs:570-605`): identity view, proj from `self.near/far/
  fov_y` + `self.width/height`; surface path `draw_items_on_surface` calls the same fn
  (`surface.rs:319`) and both targets use Depth32Float (`lib.rs:310`, `surface.rs:153,176,259`)
  — no surface-vs-headless projection difference (aspect staleness = the parent fix).
- **Stale view**: `draw_frame` steps sims → advances `scene.mjd` → builds the view from
  `live_target_pos`/`pilot_view` using the *same* live states handed to
  `scenario_items_live` (`app.rs:3181-3234`). Camera and hulls cannot diverge in-frame.
- **Chase anchor lag**: `chase_settle` target sticks exactly (`camera.rs:298-316`, pinned by
  `chase_anchor_zero_lag_on_moving_vessel`).
- **`deep_space_view` dome-vs-planet bracket** (`camera.rs:492-497`): the `far` branch keeps
  `0.8·far = 1.28·(d+r)/dist > body depth`; with the gate `d > 6r` the `.min(32.0)` cap
  cannot put the dome in front of the body (checked).
- **Atmosphere dome** (`sky.rs:245-258`): transparent, depth-tested, radius clamped
  ≤ 0.79·far with a documented far/near-scaled back-off — correctly inside the starfield
  dome, no sun-sprite sort hazard (sun baked in the dome texture).
- **`min_dot_px` / culling**: floor uses view-axis depth (not Euclidean), planets are never
  distance-culled in app frames (`view.min_dot_px = None` there); the only "culled" flag is
  the `ORBITER_DEBUG_DRAW` diagnostic (`scenario.rs:1182-1212`).
- **Emitters/vessel lights**: real-metre scale, never culled (documented policy), so no
  zoom pop; sun glare rides the sky dome texture at fixed angular size.

---

**Priority:** F1 (zoom-in black bowl), F2 (dome occlusion band — zoom-dependent
planet disappearance), F3 (settle-time far-clip pop), F4 (Moon/Sun silently clipped at
LEO zoom), F5 (faceting at high zoom), F6 (one-frame teleport).
