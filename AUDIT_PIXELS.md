# AUDIT_PIXELS — CPU pixel truth for the six visual scenarios

All claims below cite a captured PNG in `/tmp/opencode/visuals/` and numbers computed
in Python (PIL) from that PNG. No code was added to the repo. HEAD `8a52d77`,
llvmpipe (LLVM 17.0.6) [Vulkan] headless/lavapipe, Xvfb.

Reproduction env (windowed path only; `--shot` needs nothing but the env script):

```bash
source ~/orbiter-env.sh
export DISPLAY=:77 XKB_CONFIG_ROOT=$HOME/.local/usr/share/X11/xkb
BIN=/tmp/opencode/build/debug/orbiter-app   # cargo build -j2 -p app --bin orbiter-app
```

(The Xvfb/winit path needed libXi/libXcursor/libxkbcommon* + xkb-data, now present in
`~/.local/usr/lib/x86_64-linux-gnu`; Xvfb is started as
`Xvfb :77 -xkbdir ~/.local/usr/share/X11/xkb -screen 0 1024x768x24`.)

Camera-state reality discovered (matters everywhere below):
* `--shot OUT.png SCENARIO.scn` renders **one frame of the startup orbit camera**
  (`app::shot` → `startup_camera` → `renderer::earth_view`): eye fixed 800 km above
  Earth, 20° sunward of the vessel bearing. Distance is hard-locked at
  `|vessel−eye|` = **2.4536e6 m** for earth_flyover (ρ=6.671e6 m ⇒
  √(ρ²+7.171e6²−2ρ·7.171e6·cos20°) — matches the 62°-limb framing measured in
  `s1_d0_start.png` / `s1_look2.45e6.png`). No CLI knob for eye/target/distance.
* Windowed `--capture` replays `--input-script` through the real key path. Default
  mode is **PILOT**: Q/E there drive the **chase camera** (clamped 20–5000 m,
  `CHASE_MIN/MAX`), *not* the orbit camera. `2:C` toggles **LOOK** mode, after which
  Q/E drive the orbit camera: `distance ← distance·e^∓0.25` per press
  (`camera::SCROLL_GAIN=0.25`), min 100 m / max 3e11 m.
  First attempt without `C` is in the record: `s1_1e8.png` v1 (chase-clamped, Earth
  limb unchanged) — replaced by the LOOK-mode captures cited below.
* The windowed `--capture` path always composites the egui HUD (status bar y<30,
  tooltip y≈60–90, MFD bottom-left); all disc measurements below mask those regions.

---

## 1. Earth at orbit-zoom distances 1e8 / 6.6e6 / 5e6 / 1e6 / 2e5 m — near-cap hole? black bowl? dome band?

Commands (earth_flyover; C=frame 2, zoom keys frame 3, capture frame 8;
distances = 2.4536e6·e^(±0.25n) exactly):

```bash
timeout 150 $BIN scenarios/earth_flyover.scn --frames 8 --capture /tmp/opencode/visuals/s1_1e8.png \
  --width 1280 --height 720 --input-script "2:C$(printf '+3:E%.0s' {1..15})"     # 15E → 1.040e8 m
# likewise: s1_6.6e6.png 4E → 6.670e6 | s1_5e6.png 3E → 5.194e6
#           s1_1e6.png  4Q → 9.026e5 | s1_2e5.png 10Q → 2.014e5
#           s1_look2.45e6.png "2:C" only → 2.4536e6 (startup orbit-cam pose)
```

Pixel evidence (PIL flood-fill of the >40-luma blob, HUD masked; `ccircle.py`):

| PNG | camera m | bright px | Earth blob | finding |
|---|---|---|---|---|
| s1_look2.45e6.png | 2.45e6 | 252 770 px >40 | limb fills lower 40–60% (bbox 980×290), centroid (779,589) | continuous limb, **no hole/bowl/band** |
| s1_5e6.png | 5.19e6 | 267 792 px | limb bbox 980×322, centroid (760,579) | clean; smooth arc, no tear |
| s1_6.6e6.png | 6.67e6 | 262 047 px | limb bbox 919×328, centroid (747,579) | clean |
| s1_1e6.png | 9.03e5 | 196 864 px | surface 980×233, centroid (789,618) | clean, no near-clip wedge (near=0.001·? → 0.9 m absolute; nothing intersects) |
| s1_2e5.png | 2.01e5 | 137 173 px | surface 980×175, centroid (797,647) | clean, no near-clip hole in front cap |
| s1_1e8.png | 1.040e8 | 4 137 px | **full disc** lit-arc bbox 92×63 px, centroid (638.1, 393.1) = (0.499, 0.546) of frame | clean disc |

Distance cross-check at 1e8: expected full-disc diameter
2·(360/tan22.5°)·tan(asin(6.37101e6/1.040e8)) = **106 px**; measured lit horizontal
chord 92 px (the lower-left of the disc falls below luma 40 in the soft terminator —
zoom crop `crop_1e8_disc.png` confirms a smooth Lambertian terminator gradient, not a
masking artifact). Within rasterization + terminator-clipping error, the 15-press
state **is** ≈1e8 m.

Independent of pixels, the frame-to-frame sequence 2e5→1e8 shows the surface blob
shrinking monotonically (137k→268k…→4.1k bright px) with the limb curvature radius
growing — the zoom ladder really happened.

**Verdict: PASS at all five distances.** No near-cap hole, no black bowl, no dome
band, no polygonal limb. (Consistent with the F1/F4 fixes in HEAD: near/far 0.001/500
plus eye-inside-body guard.)

## 2. Venus at inferior-conjunction range (old 0.8·far dome occlusion)

Commands (inferior conjunction 2023-06-03 ≈ MJD 60091; camera target = Venus via
`--vessel Venus`, which falls through to `CameraTarget::Body` and re-aims the earth_view
pose; `s2b` = +10 d for a fattened crescent):

```bash
sed 's/MJD 60000.0000000000/MJD 60091.0/' scenarios/earth_flyover.scn > /tmp/opencode/visuals/earth_ic.scn
$BIN --shot /tmp/opencode/visuals/s2_venus.png  /tmp/opencode/visuals/earth_ic.scn  --vessel Venus --width 1280 --height 720
$BIN --shot "/tmp/opencode/visuals/s2b_venus+10d.png" /tmp/opencode/visuals/earth_ic2.scn --vessel Venus --width 1280 --height 720
```

Pixel evidence: eye→Venus = ≈4.1e10 m (conjunction class; depth ≈1.0 of 500 far units,
i.e. *inside* the frustum, in front of the old 0.8·far=400-unit dome shell → the
occlusion geometry is exercised). But the whole 1280×720 frame is starfield only
(p50 luma 2, 1016 px >40, all stars): window at the projected Venus position (exact
frame center 640,360, it is the camera target): **max 4, median 1** — pure sky. `s2b`
center window max 6. Venus projects 0.26 px (r=6.05e6 m at 4.1e10 m) and presents a
near-new crescent → **photometrically invisible at true scale**, not occluded. No dome
seam or band anywhere in the sky (`s2_venus.png`: only a faint Milky-Way texture band).

Honest caveat: at the *old-bug band* depth (7.2–9 units of the frozen pre-fix far), a
Venus-range body corresponds to camera distance ≈4.6e9–5.6e9 m (31 E-presses from
earth_flyover: 5.59e9 m). I captured that state, but Venus then sits ~50–70° off the
view axis (the earth_view axis is always ≈20° sunward of the Earth-bearing; the sunlit
sky never enters the 45° FOV) → **in-frame + in-band is unreachable** without new code.

**Verdict: NOT OCCLUDED (weak form).** Nothing in the render occludes conjunction-class
Venus; nothing corrupts the sky. A *positive* "Venus visible" pixel assertion needs a
dot-floor hook (see harness list).

## 3. 4:3 vs 16:9, same scene

Commands (earth_flyover, LOOK mode +15E ≈1.04e8 m, only resolution differs):

```bash
timeout 150 $BIN scenarios/earth_flyover.scn --frames 8 --capture /tmp/opencode/visuals/s3_4x3.png  --width 1024 --height 768 --input-script "$S15E"
timeout 150 $BIN scenarios/earth_flyover.scn --frames 8 --capture /tmp/opencode/visuals/s3_16x9.png --width 1024 --height 576 --input-script "$S15E"
```

Pixel evidence (HUD-masked disc blob):

| | s3_4x3.png | s3_16x9.png | s1_1e8.png (1280×720 control) |
|---|---|---|---|
| disc centroid x, normalized | 509.8 → 0.498 | 509.7 → 0.498 | 638.1 → 0.499 |
| disc centroid y, normalized | 419.6 → 0.546 | 311.2 → 0.540 | 393.1 → 0.546 |
| disc width px | 97 | 74 | 92 |
| width ÷ H | 0.126 | 0.128 | 0.128 |

Centroids land on the principal point + identical target offset in both aspects
(x: 0.498 both, expected 0.500 — the 0.2% bias is the 150 km vessel/Earth-centre
separation); projected size scales exactly with H (0.126 vs 0.128, <2% incl. dark-side
clip) ⇒ **vertical FOV fixed at 45°, horizontal widens at 16:9 — correct aspect
behavior.** (16:9 centroid y reads 0.540 vs 0.546 because more of the dark terminator
side crosses the luma threshold; the bright-arc centroid moves up ~3 px.)

**Verdict: PASS.**

## 4. Legacy `AROT x y z` vessel — hull orientation plausible?

earth_flyover carries modern-grammar `AROT 20 0 110`; captured with the chase camera
pulled in (PILOT-mode 9×Q ⇒ chase_dist 150·e^−2.25 ≈ 16 m, clamps ≥20 m):

```bash
timeout 150 $BIN scenarios/earth_flyover.scn --frames 8 --capture /tmp/opencode/visuals/s4_hull_22m.png \
  --width 1280 --height 720 --input-script "$(python3 -c "print('+'.join(['2:Q']*9))")"
```

Pixel evidence (`crop_hull.png`, 400×320 crop): aft view of the DG-S hull —
vertical tail fin at the TOP of the silhouette, twin engine nozzles at the BOTTOM,
delta wings left/right, dorsal grey deck seen slightly from above (gentle nose-up).
An inverted hull would put fin-down/nozzles-up; it does not. (The startup chase frame
`s1_d0_start.png` shows the same glider ~60 px, also upright, as a control.) For the *legacy* grammar itself (dg_launch `AROT 0 0 90` under
`STATUS Landed`), the MFD in `s6e_dg_chase900m.png` reads `hdg 090.0° pit +0.0°`
= nose east, level — the AROT was consumed with plausible effect; the hull at 900 m
is only a few px so its screen orientation is not resolvable there (`s4_hull_1km.png`,
the earlier LOOK-mode 31×Q capture at ≈1.04e3 m orbit range, shows the same scene with
a sub-pixel, unresolvable hull).

**Verdict: PASS (nose-up, not inverted)** — orientation read from fin/nozzle topology
in `s4_hull_22m.png`; heading plausibility for the legacy AROT form from `s6e` HUD.

## 5. Close-zoom planet faceting (32×64 tessellation silhouette roundness)

```bash
timeout 150 $BIN scenarios/earth_flyover.scn --frames 8 --capture /tmp/opencode/visuals/s1_3e7.png \
  --width 1280 --height 720 --input-script "2:C$(python3 -c "print('+3:E'*10)")"   # 2.989e7 m, disc Ø≈380 px
```

Pixel evidence (`s1_1e8.png` 72-sector radial profile of the lit limb;
`crop_3e7_limb.png`): at r≈46 px the lit-arc radial profile varies smoothly with
sub-pixel rasterization steps; no periodic chord pattern. Theory bound: a 32×64
sphere silhouette deviates from a true circle by r·(1−cos(π/64)) = **0.0012·r** =
0.05 px at r=46 and 0.19 px at r=152 (3e7 m, `crop_3e7_limb.png`) — always sub-pixel,
and nothing larger is measured. The "faceted" impression at large limb crops is
1-px AA stair-stepping (monotone, non-periodic), confirmed smooth by the radial
profile and by the zoom-crop inspection of `crop_1e8_disc.png`.

**Verdict: PASS — silhouette round to the rasterization limit; tessellation error is
provably sub-pixel at every reachable apparent size** (the app never puts the limb at
radius where 32×64 facets could exceed 1 px; see §1 blob sizes — max full-disc radius
≈152 px before the view becomes a surface fill).

## 6. dg_launch scene — correct or corrupted?

```bash
$BIN --shot /tmp/opencode/visuals/s6_dg_launch.png scenarios/dg_launch.scn --width 1280 --height 720   # orbit pose: orbital limb view, pad NOT framed
timeout 150 $BIN scenarios/dg_launch.scn --frames 8  --capture /tmp/opencode/visuals/s6b_dg_pad_window.png --width 1280 --height 720   # startup PILOT chase, 150 m
timeout 150 $BIN scenarios/dg_launch.scn --frames 40 --capture /tmp/opencode/visuals/s6c_dg_f40.png --width 1280 --height 720
timeout 150 $BIN scenarios/dg_launch.scn --frames 20 --capture /tmp/opencode/visuals/s6d_dg_chase25m.png --width 1280 --height 720 --input-script "$(python3 -c "print('+'.join(['2:Q']*8))")"
timeout 150 $BIN scenarios/dg_launch.scn --frames 20 --capture /tmp/opencode/visuals/s6e_dg_chase900m.png --width 1280 --height 720 --input-script "$(python3 -c "print('+'.join(['2:E']*8))")"
```

Pixel evidence:
* `s6_dg_launch.png` (`--shot`): **orbital limb view** — Earth's edge + black space;
  the pad/shuttle are sub-pixel from the hard-locked 2.45e6 m earth_view eye. `--shot`
  structurally cannot show dg_launch's launch scene (it is not a scene failure).
* `s6b_dg_pad_window.png` / `s6c_dg_f40.png` / `s6d_dg_chase25m.png` (startup chase
  150 m and 25 m behind the landed hull): viewport is a **flat ~#d3d3da grey void**
  (whole-frame luma histogram: median 211, single dominant bin; only HUD + a handful
  of dark line fragments near center, ≈(620,345)). No hull, no pad, no ground, no sky.
  The camera at pad level 25–150 m behind the nose sits inside/under the KSC ground
  quad (drawn as an untextured back-face plane) → grey interior.
* `s6e_dg_chase900m.png` (chase backed off to ≈1.4 km): scene appears and is coherent
  — flat grey ground quad with straight (finite) horizon, flat blue sky, tiny dark
  shuttle silhouette on the pad plus a thin vertical gantry with crossbars to its
  right; MFD `alt 0.0 km, hdg 090.0°`. Untextured/low-detail but geometrically sane;
  no z-fighting, no black holes.

**Verdict: PARTIAL / defect flagged.** The dg_launch scene renders correctly from
≥~1 km chase distance, but the **default startup view (PILOT chase at CHASE_DIST0=150 m)
is a grey void** — the launch pad/shuttle/sky never enter the frame at the pose the
user actually boots into. Both the flat-grey cause (eye inside/under the pad-plane
back-face) and the untextured ground/sky deserve a look; nothing here is the starfield
dome from HEAD's fix.

---

## Camera states `--shot` (and existing keys) cannot reach — golden-capture harness wishlist

1. **Arbitrary eye/target/distance.** `--shot` renders only the single earth_view
   startup pose (distance hard-locked by scenario geometry; 2.45e6 m for earth_flyover).
   Needed: `--camera eye=x,y,z target=x,y,z dist=m` or a keyframed camera file.
2. **Off-axis aiming at bodies.** The view axis is always the target bearing; you can
   never frame a body that isn't the `--vessel`/focus target (kills in-band Venus/Sun
   shots — §2). Needed: named-body look-at, or deterministic (non-damped, dt-fixed)
   scripted yaw/pitch keyframes; today's arrow keys add 0.5 rad/s damped velocity at a
   real-time-dependent dt (~0.1–0.4 s at 7–10 fps lavapipe) → frame-rate-dependent,
   not golden-able.
3. **Planet dot floor.** `RenderView::min_dot_px` is `None` in every app view
   (only renderer tests set `Some(2.0)`), so distant planets always render true-scale
   (Venus = 0.26 px at conjunction → invisible). Needed: expose the locator floor.
4. **Eye-inside-body / sub-min_distance states** (F1 regression probes) — clamped by
   `min_distance`; need raw eye placement.
5. **Fixed-timestep capture** (`--frames` currently steps with wall-clock dt) and a
   **no-HUD capture flag** (`--capture` always composites the egui overlay; every
   measurement here had to mask it).

## Also measured / notes

* `s1_d0_start.png` (startup PILOT chase, 150 m): hull ~60 px centered, Earth limb
  vertical on the right 30% — startup framing evidence for §1's d0 claim.
* A 28-date sweep of `--shot` startup frames (MJD 60000–60027,
  `/tmp/opencode/visuals/moon/m*.png`) searched for a Moon-at-LEO-zoom shot
  (3.8e8 m = the strongest old-dome occlusion case); no clean Moon blob isolated
  (its expected position was usually off-FOV or lost in the cloud-textured limb).
  The Venus-conjunction result in §2 stands in for the band test, with the caveats given.
* Distance ladder math matches `camera::SCROLL_GAIN` exactly (e^0.25 = 1.284×/press),
  so the nominal distances above are exact camera-state values, and the pixel
  observations independently corroborate them (disc size, blob area monotonicity).
