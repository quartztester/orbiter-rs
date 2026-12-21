// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Golden-image pixel regression suite (CI gate, lavapipe-safe).
//!
//! Captures the six key visual states — Earth far / near zoom, Venus-range
//! visibility, the 4:3 vs 16:9 aspect pair, AROT vessel attitude, the
//! dg_launch scene and a close crescent silhouette — through the SAME
//! headless render path `orbiter-app --shot` uses (Renderer::headless +
//! scenario_items + save_png), all at ≤256x160 so the goldens stay small.
//! Assertions are STRUCTURAL per frame (disc present, centre-column
//! solidity = no black-hole cap, centroid stability across aspect ratios,
//! vessel hull bbox plausible, Venus disc present, frame not single-color)
//! plus a foreground-relative golden-diff gate (mean |Δlum| ≤ 4/255 over
//! non-background px, ≤0.5 % of them off by >24 lum) that catches content
//! drift the structural checks would miss; the black surround is excluded
//! so tiny AA diffs at the limb stay under the gate.
//!
//! Regenerate deliberately: `ORBITER_BLESS=1 cargo test -p renderer
//! --test golden_pixels` (writes assets/goldens/*.png instead of
//! asserting). Graceful-loud-skip without a GPU adapter, same convention
//! as tests/render.rs / surface_capture.rs. ONE test fn: multiple live
//! wgpu devices in parallel threads SIGSEGV'd the harness at T13, so all
//! renders are sequential through one renderer per size.

use obcore::{Mjd, Vec3};
use renderer::{save_png, RenderView, Renderer, SolarSystemScene};

const EPOCH: &str = "2016-04-14T16:00Z";
/// Earth equatorial radius (m) — same value the ephemeris registry ships.
const R_E: f64 = 6_371_000.0;
/// Luma above which a pixel is "not the black clear colour".
const BG: u32 = 6;

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn assets_dir() -> std::path::PathBuf {
    std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| repo_root().join("assets/textures/planetary"))
}

fn asset_roots() -> Vec<std::path::PathBuf> {
    if let Some(r) = std::env::var("ORBITER_REF").ok() {
        return vec![std::path::PathBuf::from(r)];
    }
    vec![repo_root().join("tests/fixtures")]
}

fn goldens_dir() -> std::path::PathBuf {
    repo_root().join("assets/goldens")
}

fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP golden_pixels: no GPU adapter on this leg (and headless capture needs no xvfb): {e}");
            None
        }
    }
}

struct Frame {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

impl Frame {
    fn at(&self, x: u32, y: u32) -> &[u8] {
        &self.px[((y * self.w + x) as usize) * 4..]
    }
}

fn lum(p: &[u8]) -> f32 {
    0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])
}

fn is_bg(p: &[u8]) -> bool {
    p[0].max(p[1]).max(p[2]) < BG as u8
}

/// Count + centroid of all non-background pixels.
fn blob(f: &Frame) -> (usize, f64, f64) {
    let mut n = 0usize;
    let (mut sx, mut sy) = (0f64, 0f64);
    for y in 0..f.h {
        for x in 0..f.w {
            if !is_bg(f.at(x, y)) {
                n += 1;
                sx += f64::from(x);
                sy += f64::from(y);
            }
        }
    }
    if n == 0 {
        return (0, 0.0, 0.0);
    }
    (n, sx / n as f64, sy / n as f64)
}

/// Centre-column background pixels sandwiched between the first and last
/// non-background pixel: the "black hole cap" probe (a hollow-disc cap bug
/// punches a background run straight through the middle of the planet).
fn col_gap(f: &Frame) -> usize {
    let x = f.w / 2;
    let hits: Vec<u32> = (0..f.h).filter(|y| !is_bg(f.at(x, *y))).collect();
    if hits.len() < 2 {
        return 0;
    }
    let mut gap = 0;
    for w in hits.windows(2) {
        gap += w[1] - w[0] - 1;
    }
    gap as usize
}

/// Golden gate: bless mode writes, otherwise decode + lenient diff.
fn golden(f: &Frame, name: &str) {
    let dir = goldens_dir();
    let path = dir.join(format!("{name}.png"));
    if std::env::var("ORBITER_BLESS").is_ok() {
        std::fs::create_dir_all(&dir).expect("goldens dir");
        save_png(&path, f.w, f.h, &f.px).expect("bless save");
        eprintln!("BLESS: wrote golden {}", path.display());
        return;
    }
    let bytes = std::fs::read(&path).unwrap_or_else(|_| {
        panic!(
            "golden {name} missing at {} — regenerate deliberately with \
             ORBITER_BLESS=1 cargo test -p renderer --test golden_pixels",
            path.display()
        )
    });
    let g = image::load_from_memory(&bytes)
        .unwrap_or_else(|e| panic!("golden {name} undecodable: {e}"))
        .to_rgba8();
    assert_eq!(
        g.dimensions(),
        (f.w, f.h),
        "{name}: golden/frame size drift"
    );
    let mut sad = 0f64;
    let mut off = 0usize;
    // Foreground-relative gate: on a small disc, a whole-frame mean is
    // diluted to nothing by the black surround (a Venus golden swapped in
    // for Earth once passed it). Only pixels non-background in either
    // frame are scored.
    let mut fg = 0usize;
    for (a, b) in f.px.chunks_exact(4).zip(g.as_raw().chunks_exact(4)) {
        if is_bg(a) && is_bg(b) {
            continue;
        }
        fg += 1;
        let d = (lum(a) - lum(b)).abs();
        sad += f64::from(d as u32);
        if d > 24.0 {
            off += 1;
        }
    }
    assert!(fg > 0, "{name}: frame and golden both fully background");
    let mean = sad / fg as f64;
    eprintln!("{name}: golden diff fg={fg} mean|dlum|={mean:.3} off>24 {off}");
    assert!(
        mean <= 4.0,
        "{name}: mean |Δlum| vs golden over foreground {mean:.2} > 4.0 — visual drift"
    );
    assert!(
        off * 200 <= fg,
        "{name}: {off} of {fg} foreground px off golden by >24 lum ({:.1}%) — regression or stale golden (ORBITER_BLESS=1)",
        off as f64 * 100.0 / fg as f64
    );
}

/// Straight anti-sun full-phase view of `body` at `dist_r` body radii.
fn antisun_view(
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    body: &str,
    dist_r: f64,
    fov_deg: f64,
) -> RenderView {
    let pos = eph.heliocentric(body, mjd).unwrap();
    let r = if body == "Earth" {
        R_E
    } else {
        R_E * body_radius_frac(body)
    };
    let sdir = (Vec3::ZERO - pos).normalized();
    RenderView {
        eye: pos - sdir * (dist_r * r),
        target: pos,
        up: Vec3::Z,
        scale: 1.0 / (dist_r * r),
        near: 0.02,
        far: 500.0,
        fov_y: fov_deg.to_radians() as f32,
        sky: false,
        min_dot_px: None,
    }
}

/// Relative radii (Earth=1) for the two bodies used with antisun_view.
fn body_radius_frac(body: &str) -> f64 {
    match body {
        "Earth" => 1.0,
        "Venus" => 0.9499, // R_venus / R_earth (measured: disc scale matches)
        other => unimplemented!("golden view helper: {other}"),
    }
}

fn render(mut r: &mut Renderer, view: &RenderView, items: &[renderer::DrawItem]) -> Vec<u8> {
    renderer::apply_view(&mut r, view);
    r.render_items(items, [0.0, 0.0, 0.0, 1.0])
}

/// Project a world point through a `RenderView` (same tan-foV math as
/// camera::perspective; copied from tests/scenario.rs).
fn project(p: Vec3, view: &RenderView, w: u32, h: u32) -> (f64, f64) {
    let f = (view.target - view.eye).normalized();
    let s = f.cross(view.up).normalized();
    let u = s.cross(f);
    let d = p - view.eye;
    let l = f.dot(d);
    let tan_half = (f64::from(view.fov_y) * 0.5).tan();
    let aspect = w as f64 / h as f64;
    let xn = (s.dot(d) / l) / tan_half / aspect;
    let yn = (u.dot(d) / l) / tan_half;
    ((xn + 1.0) * 0.5 * w as f64, (1.0 - yn) * 0.5 * h as f64)
}

/// Bounding box + count of the pixels where two same-camera frames differ
/// by > 20 lum (the exact vessel silhouette, scenario.rs two-pass trick).
fn diff_bbox(a: &[u8], b: &[u8], w: u32, h: u32) -> (usize, u32, u32, u32, u32) {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    let mut n = 0usize;
    for i in 0..(w * h) as usize {
        if (lum(&a[i * 4..]) - lum(&b[i * 4..])).abs() > 20.0 {
            let (x, y) = ((i as u32) % w, (i as u32) / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            n += 1;
        }
    }
    if n == 0 {
        return (0, 0, 0, 0, 0);
    }
    (n, x0, y0, x1, y1)
}

#[test]
fn golden_pixels_suite() {
    // ---- 256x160 leg: Earth far/near, Venus, silhouette, AROT, dg_launch ----
    let (w, h) = (256u32, 160u32);
    {
        let Some(mut r) = headless_or_skip(w, h) else {
            return;
        };
        eprintln!("adapter: {}", r.adapter_name());
        let eph = ephem::Ephemeris::new();
        let mjd = Mjd::parse_iso8601(EPOCH).unwrap();
        let scene = SolarSystemScene::new(&r, &assets_dir()).expect("planet textures load");

        // (1) Earth at far zoom: small full-phase disc, centre solid.
        let view = antisun_view(&eph, &mjd, "Earth", 8.0, 50.0);
        let items = scene.view_items(&eph, &mjd, &view, h);
        let f = Frame {
            w,
            h,
            px: render(&mut r, &view, &items),
        };
        let (n, cx, cy) = blob(&f);
        eprintln!(
            "earth_far: disc px={n} centroid=({cx:.1},{cy:.1}) colgap={}",
            col_gap(&f)
        );
        assert!(
            (700..=2600).contains(&n),
            "earth_far: disc px {n} outside far-zoom band 700..2600"
        );
        assert!(
            (w as f64 * 0.5 - cx).abs() <= 3.0 && (h as f64 * 0.5 - cy).abs() <= 3.0,
            "earth_far: disc centroid ({cx:.1},{cy:.1}) off frame centre"
        );
        assert_eq!(col_gap(&f), 0, "earth_far: black-hole cap in centre column");
        golden(&f, "earth_far");

        // (2) Earth at near zoom: disc overflows the frame height.
        let view = antisun_view(&eph, &mjd, "Earth", 1.8, 50.0);
        let items = scene.view_items(&eph, &mjd, &view, h);
        let f = Frame {
            w,
            h,
            px: render(&mut r, &view, &items),
        };
        let (n, _, _) = blob(&f);
        let frac = n as f64 / (w * h) as f64;
        eprintln!(
            "earth_near: disc px={n} frac={frac:.2} colgap={}",
            col_gap(&f)
        );
        assert!(
            frac > 0.55,
            "earth_near: disc covers only {frac:.2} of frame — zoom lost"
        );
        assert_eq!(
            col_gap(&f),
            0,
            "earth_near: black-hole cap in centre column"
        );
        golden(&f, "earth_near");

        // (3) Venus range: Venus-sized disc present and centred.
        let view = antisun_view(&eph, &mjd, "Venus", 8.0, 50.0);
        let items = scene.view_items(&eph, &mjd, &view, h);
        let f = Frame {
            w,
            h,
            px: render(&mut r, &view, &items),
        };
        let (n, cx, cy) = blob(&f);
        eprintln!(
            "venus_range: disc px={n} centroid=({cx:.1},{cy:.1}) colgap={}",
            col_gap(&f)
        );
        assert!(
            (400..=2200).contains(&n),
            "venus_range: Venus px {n} outside band 400..2200 — not visible"
        );
        assert!(
            (w as f64 * 0.5 - cx).abs() <= 3.0 && (h as f64 * 0.5 - cy).abs() <= 3.0,
            "venus_range: centroid ({cx:.1},{cy:.1}) off centre"
        );
        golden(&f, "venus_range");

        // (4) Close quarter-phase silhouette (90 deg): sunlit half only,
        // centroid pulled sunward, dark hemisphere as silhouette.
        {
            let pos = eph.heliocentric("Earth", &mjd).unwrap();
            let sdir = (Vec3::ZERO - pos).normalized();
            let perp = sdir.cross(Vec3::Z).normalized();
            let th = 90f64.to_radians();
            let (c, s) = (th.cos(), th.sin());
            let d = 2.5 * R_E;
            let view = RenderView {
                eye: pos + (sdir * (c * d) + perp * (s * d)),
                target: pos,
                up: Vec3::Z,
                scale: 1.0 / d,
                near: 0.02,
                far: 500.0,
                fov_y: 50f64.to_radians() as f32,
                sky: false,
                min_dot_px: None,
            };
            let items = scene.view_items(&eph, &mjd, &view, h);
            let f = Frame {
                w,
                h,
                px: render(&mut r, &view, &items),
            };
            // Lit mask (lum > 30): ambient 0.15 makes the night side dim
            // (~10 lum), the Earth palette is mid-dark — the plain 6-lum
            // background threshold would see a full disc.
            let mut n = 0usize;
            let (mut sx, mut sy) = (0f64, 0f64);
            for y in 0..f.h {
                for x in 0..f.w {
                    if lum(f.at(x, y)) > 30.0 {
                        n += 1;
                        sx += f64::from(x);
                        sy += f64::from(y);
                    }
                }
            }
            let (cx, cy) = (sx / n.max(1) as f64, sy / n.max(1) as f64);
            let off = ((cx - w as f64 * 0.5).powi(2) + (cy - h as f64 * 0.5).powi(2)).sqrt();
            eprintln!("silhouette: lit px={n} centroid=({cx:.1},{cy:.1}) off-centre={off:.1}");
            assert!(
                (400..=6500).contains(&n),
                "silhouette: lit px {n} outside crescent band 400..6500"
            );
            assert!(
                off > 12.0,
                "silhouette: lit centroid only {off:.1} px off centre — phase gone (full disc?)"
            );
            golden(&f, "silhouette");
        }

        // ---- AROT vessel attitude + dg_launch scene (real scenario) ----
        let sc =
            scn::parse_file(repo_root().join("scenarios/dg_launch.scn")).expect("dg_launch parses");
        let smjd = sc.environment.date.unwrap();
        let states = physics::bridge::initial_states(&sc, &eph.system, &smjd);
        let (_, st) = states.iter().find(|(n, _)| n == "DG1").expect("DG1 state");
        let pos =
            renderer::vessel_ecliptic_pos(&eph, &smjd, "Earth", &st.pos).expect("DG1 ecliptic pos");
        let models = renderer::VesselModels::new(&r, &asset_roots(), &sc.vessels);
        let mut no_vessels = sc.clone();
        no_vessels.vessels.clear();
        let empty_models = renderer::VesselModels::new(&r, &asset_roots(), &no_vessels.vessels);
        let up = pos.normalized();
        let tang = up.cross(Vec3::Z).normalized();

        let vessel_frames =
            |r: &mut Renderer, dist: f64, alt: f64, fov: f64, scenery: bool| -> (Frame, Frame) {
                let eye = pos + (tang * dist + up * alt);
                let dd = (dist * dist + alt * alt).sqrt();
                let view = RenderView {
                    eye,
                    target: pos,
                    up,
                    scale: 1.0 / dd,
                    near: 0.005,
                    far: 60.0,
                    fov_y: fov.to_radians() as f32,
                    sky: false,
                    min_dot_px: None,
                };
                let full_items =
                    renderer::scenario_items(&scene, &models, &eph, &smjd, &sc, &view, h, None);
                let bare_items = renderer::scenario_items(
                    &scene,
                    &empty_models,
                    &eph,
                    &smjd,
                    &no_vessels,
                    &view,
                    h,
                    None,
                );
                // DrawItem is not Clone — build the scenery item list per pass.
                let (a, b) = if scenery {
                    let sm = renderer::SceneryModels::new(r);
                    let placed = renderer::ksc_scenery(&eph, &smjd);
                    let mut full = full_items;
                    full.extend(renderer::scenery_items(&sm, &placed, &view));
                    let mut bare = bare_items;
                    bare.extend(renderer::scenery_items(&sm, &placed, &view));
                    (render(r, &view, &full), render(r, &view, &bare))
                } else {
                    (render(r, &view, &full_items), render(r, &view, &bare_items))
                };
                let pxy = project(pos, &view, w, h);
                eprintln!(
                    "dgcam dist={dd:.0}m projected ship at ({:.1},{:.1})",
                    pxy.0, pxy.1
                );
                (Frame { w, h, px: a }, Frame { w, h, px: b })
            };

        // (5) AROT vessel attitude: hull silhouette bbox plausible for a
        // ~17 m DG at 145 m (a mirrored/inverted-attitude bug shifts the
        // bbox rows/columns — 19bb170 regression).
        {
            let (full, bare) = vessel_frames(&mut r, 140.0, 40.0, 50.0, false);
            let (n, x0, y0, x1, y1) = diff_bbox(&full.px, &bare.px, w, h);
            let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
            eprintln!("arot_vessel: hull px={n} bbox={bw}x{bh} at ({x0},{y0})");
            assert!(
                n >= 25,
                "arot_vessel: only {n} hull px — vessel vanished at 140 m"
            );
            assert!(
                (3..=45).contains(&bh) && (3..=45).contains(&bw),
                "arot_vessel: hull bbox {bw}x{bh} implausible for 17 m DG at 140 m (attitude?)"
            );
            golden(&full, "arot_vessel");
        }

        // (6) dg_launch scene with KSC scenery (pad-scale, DG ~2 px there):
        // frame is not >95 % one colour bucket. Vessel presence at pad scale
        // is covered by the arot_vessel golden above.
        {
            let (full, _bare) = vessel_frames(&mut r, 2200.0, 500.0, 55.0, true);
            let mut hist = std::collections::HashMap::new();
            for p in full.px.chunks_exact(4) {
                *hist
                    .entry((p[0] >> 4, p[1] >> 4, p[2] >> 4))
                    .or_insert(0usize) += 1;
            }
            let top = *hist.values().max().unwrap();
            let frac = top as f64 / (w * h) as f64;
            eprintln!(
                "dg_launch: top colour bucket {frac:.2}, colours={}",
                hist.len()
            );
            assert!(
                frac <= 0.95,
                "dg_launch: {frac:.2} of frame is one colour bucket — empty scene?"
            );
            golden(&full, "dg_launch");
        }

        // (7) Aspect pair renders in the size legs below (renderer size is
        // fixed at construction; sequential devices, no parallel wgpu).
    }
    // Two more renderer sizes, dropped-in-sequence (no parallel devices).
    let pair = |w: u32, h: u32| -> Option<Vec<u8>> {
        let mut r = headless_or_skip(w, h)?;
        let eph = ephem::Ephemeris::new();
        let mjd = Mjd::parse_iso8601(EPOCH).unwrap();
        let scene = SolarSystemScene::new(&r, &assets_dir()).expect("textures load");
        let view = antisun_view(&eph, &mjd, "Earth", 4.0, 50.0);
        let items = scene.view_items(&eph, &mjd, &view, h);
        Some(render(&mut r, &view, &items))
    };
    let a16 = pair(256, 144).expect("16:9 leg (adapter present: leg 1 ran)");
    let a43 = pair(192, 144).expect("4:3 leg");
    {
        let f16 = Frame {
            w: 256,
            h: 144,
            px: a16.clone(),
        };
        let f43 = Frame {
            w: 192,
            h: 144,
            px: a43.clone(),
        };
        let (n16, cx16, _) = blob(&f16);
        let (n43, cx43, _) = blob(&f43);
        let d = (cx16 - 128.0) - (cx43 - 96.0);
        eprintln!(
            "aspect pair: 16:9 px={n16} cx={cx16:.2} | 4:3 px={n43} cx={cx43:.2} | dx={d:.2}"
        );
        assert!(
            n16 > 900 && n43 > 900,
            "aspect pair: discs vanished ({n16}/{n43} px)"
        );
        assert!(
            d.abs() <= 2.0,
            "aspect fix: planet centroid x drift {d:.2} px between 16:9 and 4:3"
        );
        golden(&f16, "aspect_16x9");
        golden(&f43, "aspect_4x3");
    }
}
