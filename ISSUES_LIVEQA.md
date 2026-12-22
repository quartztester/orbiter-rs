# ISSUES_LIVEQA — live-play QA on frozen `/tmp/qa/orbiter-app` (released main)

Method: `source ~/orbiter-env.sh` then `xvfb-run -a /tmp/qa/orbiter-app <scn> --width 960 --height 540
--frames N --input-script ...` from repo root. Logs `/tmp/qa/*.log`, captures `/tmp/qa/*.png`,
stdlib-only PNG stats `/tmp/qa/pixelstats.py`, probe analyzer `/tmp/qa/probecheck.py`.
Lavapipe ~15 fps: the sim is wall-paced at 0.1 s fixed steps, so `--frames 900` ≈ 60–84 s of sim at 1×.
Ignored as already filed: (a) scenery drift under landed ship, (b) missing engine plume,
(c) flat untextured ground at surface.

Scenarios exercised: dg_launch, earth_flyover, iss_rendezvous, 2024/Demo/DG ISS Approach.scn.

---

## LIVEQA-1 — CRITICAL: Pilot-mode pitch and roll controls are INVERTED (up=pitch-down, rollleft=roll-right); yaw is correct

**Repro (A, never lifts off):**
```
xvfb-run -a /tmp/qa/orbiter-app scenarios/dg_launch.scn --width 960 --height 540 --frames 300 \
  --input-script "5:T+5:T+5:T+5:T+60:Up+240:^Up" --capture /tmp/qa/dg_launch_f300.png
```
**Repro (B, takes off with the DOWN arrow):** same with `+60:Down+280:^Down`.

**Evidence** (nose·up angle computed from the probe quat, nose = body +Z — the app's own
`dg_launch_flight.rs` uses that as the nose axis and takes `rotation_x(-pitch)` for nose-up):
- Up (W/Up = `KeyAction::PitchUp`) held f60–f240: nose travels **0° → −89.4° (into the ground)**,
  `alt=0.00` on all 300 probe lines, thr=1.0/thrN=300000 throughout — vessel scrapes the pad forever
  (`/tmp/qa/dg_launch300.log`; f220: pitch −89.4°, alt 0.00).
- **Down** held instead: nose **0° → +81°**, release condition (pitch >~57° for the DG's T/W=1.196,
  per `dg_launch_flight.rs`) is crossed and the vessel **lifts off**: f210 alt=4.04 m → f270 alt=57.59 m
  (`/tmp/qa/dg_down.log`). So the climb physics is fine — only the key direction is backwards.
- Roll: `Z` (`RollLeft`) pressed f260 banks the vessel **right**: body-up axis tilts east on a
  north heading, bank 0°→+15.8° by f330 (`/tmp/qa/dg_yaw.log`).
- Yaw: `A` (`YawLeft`) turns **left** correctly (heading 090°→042°, f60–f180, same log).

**Suspected root cause:** the press-level table in `crates/app/src/controls.rs::classify`
(~lines 201–209: `PitchUp => (A::Pitch, +1.0)`, `RollLeft => (A::Roll, +1.0)`) feeding
`physics::RcsInput` / `VesselSim::rcs_torque` (`crates/physics/src/vessel.rs` ~179–191, 953–959).
Since yaw arrives correct while pitch and roll arrive mirrored, the PadAxis→RcsInput-bit wiring in
`app.rs::run_command` and the classify signs are not mutually consistent per axis (the
"pitch +X … right-hand rule" docstring in vessel.rs does not match the shipped body frame — nose=+Z).
The playability tests only assert |Δattitude| > 1e-3 and never the direction, which is how this ships.

**Impact:** every scenario is flown "backwards" on two of three axes; the dg_launch takeoff drill is
only winnable by holding the Down arrow. This is the single worst feel bug found.

---

## LIVEQA-2 — MAJOR: chase camera loses the vessel at the max zoom-out clamp (5000 m)

**Repro (settled, still broken):**
```
xvfb-run -a /tmp/qa/orbiter-app scenarios/dg_launch.scn --width 960 --height 540 --frames 350 \
  --input-script "5:E+7:E+9:...+35:E" --capture /tmp/qa/dg_zout3_f350.png   # 16 E presses, settles to f350
```
**Evidence:** `chase=5000.0` (CHASE_MAX clamp, camera.rs:298) reached by f45, capture 300+ frames later
shows the camera centred on the **empty pad** with the vessel stranded in the lower-left corner
(`/tmp/qa/dg_zout3_f350.png`, second independent occurrence `/tmp/qa/dg_zout_f200.png`); at
chase=1423 m the same run-type centres the vessel correctly (`/tmp/qa/dg_zout2_f400.png`), and at the
20 m min clamp the hull renders cleanly, un-occluded (`/tmp/qa/dg_zin_f100.png`). So framing breaks
only at/near max distance while the vessel is static (`alt=0.00`, pos unchanged).
**Suspected:** `camera.rs::chase_view` eye/target vs `chase_settle` lerp and `scale = 1/dist`
(camera.rs:327–368) interacting with the sphere at km-scale offsets; the pad (drawn from scenario
scenery) stays centred while the live hull lands off-axis — reminiscent of the transform class of
bug that `dg_launch_flight.rs` pins at short range.
**Impact:** pulling the zoom wheel/key to the limit loses your ship; must zoom back in to recover.

---

## LIVEQA-3 — MAJOR: `AROT` attitude is ignored for `BASE_STATE` vessels → every F9 save restores with wrong attitude (identity quat)

**Repro:**
```
xvfb-run -a /tmp/qa/orbiter-app scenarios/dg_launch.scn --frames 120 \
  --input-script "5:T+5:T+50:F9" --save-dir /tmp/qa/saves          # slide off, save at 432 m/s
xvfb-run -a /tmp/qa/orbiter-app /tmp/qa/saves/dg_launch_saved_*.scn --frames 60 \
  --capture /tmp/qa/dg_saved_f60.png
```
**Evidence:** the saved file carries `AROT 90.000 −25.344 118.608` (+ correct Pos/Vel/FUEL), but the
restore's probe shows `q=1.0000000000 0 0 0` (inertial identity) on **every** frame (f1–f60,
`/tmp/qa/dg_saved.log`) — the pad attitude (`q=-0.2188 0.4856 0.5140 0.6724`, heading 090) is gone:
HUD reads `hdg 000.0`, `pit +28.6°`, and `/tmp/qa/dg_saved_f60.png` shows the glider **sliding
nose-up at 432 m/s with the chase horizon rolled ~75°** (body +Y = inertial Z). Same on the ISS
pair: restored STS-101 probes `q=1 0 0 0` (`/tmp/qa/iss_saved2.log`) while dock=1 survives.
It is not a save-format artifact either — the pre-baked `earth_flyover.scn` ships
`AROT 20 0 110` in the same `BASE_STATE` grammar (its own description calls it "a T32 parse
exercise") and also boots with `q=1 0 0 0` (`/tmp/qa/ef_stab.log` f1): the DG coasts with its nose
at the celestial pole instead of the authored attitude.
**Suspected:** the `BASE_STATE` branch of `physics::bridge` / `app::seed_sims` reads Pos/Vel but
drops the accompanying `AROT` (legacy `STATUS Landed` path applies attitude fine — dg_launch's own
pad attitude is correct, so the two loaders diverge).
**Good news found in the same runs:** position, velocity, mjd, fuel and DOCKINFO all restore
faithfully; docked pair stays rigid (dock=1). Only attitude breaks.

---

## LIVEQA-4 — MINOR: iss_rendezvous ISS orbit is 161.1° retrograde ("upstream ISS fixture" should be ~51.6°)

**Repro:** load `scenarios/iss_rendezvous.scn`, read the MFD: `i 161.10°` (also
`/tmp/qa/iss_stab.log` state; likewise `2024/Demo/DG ISS Approach.scn` inherits 161.10° for the
same ISS vectors).
**Evidence:** hand-computed from the file's own vectors (RPOS 6604547.6 32785.98 −1288983.25,
RVEL 431.660 −7419.871 2010.494) h = r×v gives i = 161.1° exactly — the app faithfully propagates
what the **scenario fixture contains**; the header claims "State vectors from the upstream ISS
fixture" (real ISS 51.6°). Scenario data transcription bug, not solver math. Both vessels share the
plane so docking/apo-per (370/358 km) stay self-consistent — it only puts the fake ISS over the
wrong ground track.

---

## LIVEQA-5 — MINOR: HUD top bar shows junk "ground orbit" + corotation speed for a landed vessel

**Repro:** load dg_launch, sit on the pad, read the HUD (e.g. `/tmp/qa/dg_stab_f900.png`):
top bar `vel 0.408 km/s` for a vessel at rest on the runway (that is the pad's corotation speed;
Orbiter shows ~surface-relative speed), and the MFD prints a degenerate orbit: `a 3190 km |
e 0.9973 | T 1793 s | apo 0 km | per −6363 km | nu 180.00°`. Numerically "correct" from the state
vector, but a landed ship displayed as an ellipse burying its periapsis 6363 km inside the planet
reads as broken telemetry to any player; Orbiter suppresses orbital elements while landed.

---

## LIVEQA-6 — COSMETIC: mission clock cell clipped off the right window edge

All 4 scenarios at 960×540: the top bar's last cell renders as `mjd 6…` cut by the frame edge
(`/tmp/qa/dg_stab_f900.png`, `/tmp/qa/s24_stab_f900.png`, etc.) — the mission clock is unreadable
anywhere on screen. Suspected: fixed-width cell layout in `hud.rs`/`ui_text.rs` without wrap/shrink.

## LIVEQA-7 — COSMETIC: "Press Esc for the Menu — missions, settings, modules" prompt never dismisses

It sits centred at the top of the viewport in every capture — during launch roll, in orbit, after
focus switches and after undocking (all 12 PNGs). A first-run hint should fade on any input;
permanent placement over the scene centre is chrome soup.

### Not filed (checked, couldn't pin down)
- K docking-debug overlay: probe routes `evt=Key(DockDebugToggle)`, but no coloured axis/cone lines
  are visible in `/tmp/qa/iss_focus_f120.png`; a vision-reported "full-height black line" does **not**
  exist in the pixels (no dark-column dip vs control) so the overlay may be drawn sub-pixel at 150 m —
  needs a close-range check by the fixers, no solid repro of misbehaviour yet.
- Earth limb stair-stepping / blurred earth texture at 2024-pack run: plausibly mip/LOD + the known
  ground-texture issue family; single-occurrence vision claims only.
- MFD text contrast (light grey on light grey over bright pad scenes) — legibility taste-call, one
  line here instead of an issue.
- Wheel zoom itself is not reachable through `--input-script` (no wheel event in the grammar); Q/E
  exercised the same Pilot zoom path at both clamps, and LOOK-mode orbit-cam zoom (2.48e6 m → 648 m
  over 32 presses, no black/clipped frames, `/tmp/qa/dg_look_f200.png`). `Tab` is unbound
  (`key_action` has no Tab) so the checklist's "tab" toggle has nothing to test.

---

## PASS list (genuinely good)

- **Stability ×4 scenarios, 900 frames each** (dg_launch, earth_flyover, iss_rendezvous, 2024 DG
  ISS Approach): exit 0, 900/900 probe lines, **zero NaN/inf, zero mjd regressions, no crashes or
  hangs**; quat norms stay 1.0000.
- **Warp sweep:** `]`×7 → 128× held ~390 frames (~7700 s sim) on earth_flyover: mjd advanced at
  warp×wall-dt, orbit held 300 km ±0.5 m, `apo=per` still 300/300, `[`×7 recovered to 1.0×, night-side
  Earth + stars render coherently after time-jump (`/tmp/qa/ef_warp_f900…ef_warp_f600.png`).
- **Launch physics honesty:** throttle ramps 0.25/press, thrN pins 300 kN, Δv tracks the rocket
  equation while the ground clamp nets the normal (no silent altitude cheat); lifting off only past
  the T/W release angle is the *designed* model (dg_launch_flight test) — with LIVEQA-1 fixed, the
  drill works.
- **P prograde** slews the nose toward the velocity vector (0.02→0.59 y-component, `/tmp/qa/ef_p.log`).
- **F9 save/restart data path:** Pos/Vel/mjd/FUEL/DOCKINFO all survive; restored dock pair stays
  rigid (`dock=1` at f10 of the restore, `/tmp/qa/iss_saved2.log`); `--save-dir` honoured.
- **U undock:** `dock=1 → 0` exactly on the keypress frame; vessels drift apart sanely.
- **F focus cycle:** fi 0→1→0 wraps, per-vessel HUD/MFD data swaps, no scene glitch, no camera NaN.
- **O time panel** toggles cleanly (panel 0→1→0), scene intact both sides; K toggle doesn't corrupt
  anything else on screen.
- **Pixel stats across 14 captures:** zero all-black frames, zero >95% single-color frames, no
  stars drawn over the daylit Earth, no dead black rectangles; day scene means: pad 180, orbit-day
  66, orbit-night 18, correctly lit/dark.
- Probe channel (evt lines routed pre-step) — great instrumentation, made this whole pass scriptable.

## Issue table

| ID | Sev | One-liner | Evidence |
|----|-----|-----------|----------|
| LIVEQA-1 | CRITICAL | Pilot pitch & roll inverted (Down takes off, Up never does; Z banks right; yaw OK) | dg_launch300.log / dg_down.log / dg_yaw.log |
| LIVEQA-2 | MAJOR | Chase cam loses the vessel at 5000 m clamp (pad centred, ship in corner) | dg_zout3_f350.png, dg_zout_f200.png |
| LIVEQA-3 | MAJOR | AROT ignored for BASE_STATE ⇒ F9 restores land at identity attitude (rolled horizon, nose-up slide) | dg_saved_f60.png, ef_stab.log f1, iss_saved2.log |
| LIVEQA-4 | MINOR | ISS fixture inclination 161.1° retrograde (should be ~51.6°) | iss_stab MFD + hand-computed h=r×v |
| LIVEQA-5 | MINOR | Landed vessel shown with 408 m/s "vel" and e=0.9973 / per −6363 km "orbit" on HUD/MFD | dg_stab_f900.png |
| LIVEQA-6 | COSMETIC | mjd cell clipped off the right edge of the top bar | dg_stab_f900.png |
| LIVEQA-7 | COSMETIC | "Press Esc for the Menu" hint never dismisses | all 12+ captures |

Counts: 1 CRITICAL, 2 MAJOR, 2 MINOR, 2 COSMETIC (7 filed). All cited PNGs retained under /tmp/qa/.

## R2-A1 — MAJOR: addon-class landed vessels ignore scenario POS — spawn on equator
**Repro (HEAD d87b3fb, rebuilt 23:10):** 'SSV/.../LC39 Test scenario.scn' & '.../STS-8 Launch.scn'
--frames 150: focused orbiter probe `posz=0.0 v=464.581` (= ωR at LAT 0) while its own
scenario block says `POS -80.6493245 28.5852249` (KSC) — should be `posz≈3.03e6 v≈407.9`.
Same files' `MLP-3:SSV_MLP` (no POS, ATTACHED) DOES sit at KSC (`posz=3050162 v=407.878`).
Captures /tmp/qa2/ssvc39.png /tmp/qa2/ssvst8.png; logs /tmp/qa2/ssvc39.log ssvst8.log.
Native (DeltaGlider) landed path honors POS (dg_launch correct), so the seam is in the
addon spawn placement (spawn_addon_vessels / spawn_from_block landed handling).

### R2-A1 RESOLVED (host-side, this commit)
Root cause: NOT a dropped POS — the attached orbiter/MLP blocks carry NO POS at all
(`Discovery ATTACHED 0:0,MLP-3 -> LC-39B` is the position chain; the quoted
`POS -80.6493 28.5852` belongs to the LCC block, which was always correct). Legacy
`ATTACHED` was never modelled by the scn parser (only `DOCKINFO` was), so the hull got
no dock edge, and `bridge::landed_pos` fell back to the documented (0,0) default.
Fix (3 parts + test):
1. scn parser: `attached` joins `dockinfo` (identical upstream `own:partner,name` grammar).
2. physics bridge: landed arm seeds via `landed_pos_in(scenario, v)` — an anchored-less
   landed hull inherits its ATTACHED partner's anchor transitively (depth-capped), else
   `dock_to` would capture the (0,0)->pad chord (~4000 km) as the rigid offset.
3. gate `crates/app/tests/ssv_landed_pos.rs` (fails pre-fix lat=0.0000, passes after).
Falsification note: the filed "MLP lands correctly at KSC pre-fix" claim did NOT
reproduce — `--vessel MLP-3` pre-fix probes `posz=0.0 v=464.581` too; only the POS-bearing
SSV_LC39/SSV_LCC blocks were ever right.
Before/after (LC39 Test, frame 150, focused Discovery):
`posz=0.0 v=464.581 dock=0` -> `posz=3052407 v=407.789 dock=1` (lat 28.6272 = LC-39B pad;
STS-8 Challenger `posz=3050569 v=407.862`; MLP-3 identical to pad; capture r2a1_after
shows tower/pad ground under the craft, not ocean).

## R2-A1-adjacent — 5 playability failures at HEAD d87b3fb with the local .so (also fixed here)
Not caused by R2-A1 (stashed clean-HEAD binary reproduces all 5). Three independent
pre-existing breaks, fixed host-side:
a) ssv_rig (playability.rs) staged LITERAL-backslash data files, but d87b3fb's patched
   .so opens the SLASH form `Config/...` -> 134 abort in clbkPostCreation. Rig now
   stages both forms.
b) Atlantis dv went NEGATIVE (-35.7 m/s): SSV caps report the Orbiter DefThruster
   `dir` = APPLIED-thrust vector ((0,0,1) on the aft SSME group), while
   VesselConfig::engine_dir is EXHAUST (force=-dir) -> caps adoption ran every SSV main
   burn retrograde. physics_bridge now negates dir for SSV-family classes on adoption
   (burn dv now +35.6, thrN 542683@0.25 unchanged).
c) iss_rendezvous `STS-101:Atlantis` SIGBUS in PayloadBay::CreateAttachments: the block
   has no MISSION line and SSV creates subsystems only on it (Atlantis.cpp:1048).
   spawn_addon_vessels now skips SSV-library spawns whose block lacks MISSION and keeps
   the native sim (warning printed). Playability 10/10 green with the local .so.

## R2-B1 — MAJOR: warp-up while LANDED collapses frame rate (~2 s/frame at 320x200)
**Repro (7d127f6):** dg_launch.scn --input-script '5:]' --frames 120 --width 320 --height 200:
74 frames in 140 s wall (exit 124 timeout). Same scene same rig WITHOUT ']' = ~150 frames
in ~70 s (0.5 s/frame) → warp=2 on ground costs ~8x per frame. Probe state healthy
(v=407.863 const, quat finite, alt 0) — pure perf seam, likely physics substep/contact
re-solve or scenery spin rebuild scaling with warp. Log /tmp/qa2/warpground.log.

## Round-2 verdict (parent-run, HEAD 7d127f6, 2026-12-21 ~00:20)
Regressions: LIVEQA-4 recomputed from raw .scn vectors (i=51.600/51.600, peri/apo 358/370)
PASS; LIVEQA-5 seen live in /tmp/r2a1_final.png HUD `vel 0.000 km/s (ins 0.408)` PASS;
ssv_* playability x4 execute (NOT skip) with local .so + pass 10/10 PASS.
Roster all exit 0 w/ sane states, 0 hudbar-overflow: earth_flyover (7729.9 m/s), Mir
(7733.8), Docked-at-ISS (7729.9), Saturn scene, Today scene, SSV x6 (61G 7763.9 orbit,
EDW 7836.3 entry, STS-8 N descent 1058.7). New: R2-A1 (fixed+landed 7d127f6), R2-B1
(warp-on-ground perf, fixer in flight). DEFERRED-KNOWN seen: grazing terrain flatten.
Counts R2: 1 MAJ fixed, 1 MAJ open, plus 3 latent SSV crashes fixed en route (rig CSV
form, thruster sign, MISSION guard).

## R2-B1 — FIXED: warp-landed collapse was the beacon blink whole-class re-upload (not physics)
Profiled with ORBITER_PROF=1 gated accumulators (crates/physics/src/prof.rs, observation-only;
the RK4-substep suspicion is FALSIFIED: `n_sub = ceil(dt_sim/10)` is 1 for both warps at the
0.25 s dt cap, `phys.step_total` = 0.5 ms/60 frames at warp 1 AND warp 2). Culprit:
`AnimHost::apply` -> `VesselModels::set_group_visible` re-ran `split_parts` (mesh clone +
texture resolve + full class GPU re-upload) on EVERY blink flip, and the 1 s sim-time blink
flips per wall-second scale with warp (warp 2 dt_sim=0.5 -> both DG-S lenses flip every frame).
Before (60 frames, 320x200, debug, llvmpipe): warp1 347 ms/frame (app.anim 18.3 s), warp2
1845 ms/frame (app.anim 99.6 s) -> 5.3x. Fix (behavior-safe): memoize part sets per
(class, hidden-group set) so flips are buffer swaps (`parts_cache`), batch a frame's flips
per class through `set_groups_visible` (no intermediate GPU states), and `AnimHost::warm`
pre-builds both blink states at scene boot. After: warp1 54.2 ms/frame, warp2 54.0
(1.00x, bound <=2.5x); warp-1 itself got 6.4x faster. Physics byte-unchanged (measurement-only
diff in vessel.rs; physics suite green; landed_pad_ride pose windows green). Gate:
playability 10/10 incl. warp_faster_advances_the_epoch_faster (whose old "ratio ~5" was
measuring the bug — now ~2 = the honest warp factor). New keep: crates/app/tests/
warp_perf_keep.rs (warp-2 landed 60 frames < 90 s wall, xvfb-skipped, 19 s locally).

## R3-A1 — MAJOR: addon landed hulls spawn with IDENTITY attitude (AROT/HEADING dropped on ATTACHED-inherit path)
**Repro (b36d1b4):** LC39 Test scenario frame-150 probe `q=0.9999993 -0.00016 -0.00019 -0.00116`
(≈identity ⇒ orbiter lying in the ecliptic) while its block declares AROT/HEADING 270 and the
physical pad stack must stand vertical (local zenith). MFD agrees: `hdg 000.0` vs declared 270.
Consequence chain: camera up = rot·Y points into space ⇒ black void + stars over the pad and a
tilted 'slab' of the stack at ANY chase distance (/tmp/qa2/r3_lc39_375m.png, r3_lc39_stack.png).
Native landed path applies AROT correctly (dg_launch quat (-0.23,0.47,0.52,0.68), sky up ✓).
Fix seam: R2-A1 landed_pos_in / bridge landed arm — attitude side of anchor inheritance.
Extend ssv_landed_pos.rs with attitude assert (zenith dot(bodyY, local_up) > 0.99 at pad).

## R3-B1 — MAJOR: vessel/stack textures never resolve — everything draws flat white/grey
**Evidence (b36d1b4/0993946):** /tmp/r3a1_after.png (noon LC39): ET not orange, orbiter/SRBs/tower
all flat untextured polys; R3-A1 fixer counted 11 unresolved .tex names on SSV OV.msh.
Renderer HAS a texture pipeline (texture.rs load_rgba/texture_name_for) but resolution
apparently probes too few roots (repo assets only). Native DG likewise flat. Picky-player
verdict: game looks like placeholder clay. Scope: resolve TEX names against mesh-relative
dirs, repo Meshes dirs, SSV/Meshes + addon Meshes; decode tga/bmp/dds (image crate ok);
material diffuse fallback stays for genuinely-textureless groups.
