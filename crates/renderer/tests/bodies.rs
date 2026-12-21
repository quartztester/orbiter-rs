// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T13 solar-system scene tests. Real GPU (same SKIP pattern as render.rs).
//! ONE test, sequential devices on one thread: three wgpu devices alive at
//! once SIGSEGV'd the harness exit on the NVIDIA driver (lavapipe is fine),
//! so each stage drops its device before the next opens. Stages:
//! (a) Earth close-up: lit-side blue dominance + terminator fraction,
//! (b) Mars close-up: red share of lit pixels,
//! (c) top-down `--all` at 2048²: per-planet brightest-cluster centroid vs
//!     the ephemeris-predicted ray < 2°.
//! (d) the `render-scene` CLI test lives in crates/cli/tests/cli.rs.
//! Measured numbers are eprintln'd every run (CI logs carry evidence).

use obcore::{Mjd, Vec3};
use renderer::{save_png, Renderer, SolarSystemScene};

const CLEAR_EPOCH: &str = "2016-04-14T16:00Z";
const PLANETS: [&str; 8] = [
    "Mercury", "Venus", "Earth", "Mars", "Jupiter", "Saturn", "Uranus", "Neptune",
];

fn assets_dir() -> std::path::PathBuf {
    std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures/planetary")
        })
}

fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

fn lum(px: &[u8]) -> f32 {
    0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32
}

/// Close-up pixels of `name` from altitude `alt_m`, `edge`-square frame;
/// device dropped before returning (one-live-device rule, see module docs).
/// Returns None when the adapter is absent (skip contract).
fn closeup(edge: u32, name: &str, alt_m: f64) -> Option<Vec<u8>> {
    let mut r = headless_or_skip(edge, edge)?;
    eprintln!("adapter: {}", r.adapter_name());
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd::parse_iso8601(CLEAR_EPOCH).unwrap();
    let dist = eph.body(name).unwrap().radius + alt_m;
    let view = renderer::closeup_view(&eph, &mjd, name, dist);
    let scene = SolarSystemScene::new(&r, &assets_dir()).expect("textures load");
    let px = scene.render(&mut r, &eph, &mjd, &view);
    drop(scene);
    drop(r);
    Some(px)
}

/// Stats over the body disc: disc = lum > 8 (lit floor 20, night floor ~1),
/// lit = lum > 20. Returns (disc, lit, mean b-r on lit, red-share on lit).
fn disc_stats(img: &[u8]) -> (usize, usize, f64, f64) {
    let mut disc = 0usize;
    let mut lit = 0usize;
    let mut bd = 0f64;
    let mut red = 0usize;
    for px in img.chunks_exact(4) {
        let l = lum(px);
        if l > 8.0 {
            disc += 1;
        }
        if l > 20.0 {
            lit += 1;
            bd += px[2] as f64 - px[0] as f64;
            if px[0] as f64 > px[2] as f64 + 10.0 && px[0] as f64 > px[1] as f64 + 5.0 {
                red += 1;
            }
        }
    }
    (
        disc,
        lit,
        bd / lit.max(1) as f64,
        red as f64 / lit.max(1) as f64,
    )
}

/// Project a world point through the top-down camera (same tan-foV math as
/// `camera::perspective`) to pixel coords of an `edge`-square frame.
fn project(p: Vec3, eye: Vec3, up_hint: Vec3, fov_y: f64, edge: u32) -> (f64, f64) {
    let f = (Vec3::ZERO - eye).normalized(); // target = origin
    let s = f.cross(up_hint).normalized();
    let u = s.cross(f);
    let d = p - eye;
    let l = -((-f).dot(d)); // along-view distance, > 0
    let tan_half = (fov_y * 0.5).tan(); // square frame: aspect 1
    let xn = (s.dot(d) / l) / tan_half;
    let yn = (u.dot(d) / l) / tan_half;
    (
        (xn + 1.0) * 0.5 * edge as f64,
        (1.0 - yn) * 0.5 * edge as f64,
    )
}

/// Ray direction (world) back through a pixel of the top-down camera.
fn unproject(px: f64, py: f64, eye: Vec3, up_hint: Vec3, fov_y: f64, edge: u32) -> Vec3 {
    let f = (Vec3::ZERO - eye).normalized();
    let s = f.cross(up_hint).normalized();
    let u = s.cross(f);
    let tan_half = (fov_y * 0.5).tan();
    let xn = px / edge as f64 * 2.0 - 1.0;
    let yn = 1.0 - py / edge as f64 * 2.0;
    s * (xn * tan_half) + u * (yn * tan_half) + f
}

fn save_target(name: &str, edge: u32, img: &[u8]) {
    save_png(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(name),
        edge,
        edge,
        img,
    )
    .expect("save");
}

#[test]
fn solar_system_scene_stages() {
    // ---- (a) Earth, 20 000 km up @ 2016-04-14T16:00: mean lit pixel
    // blue-dominant AND a real terminator (lit fraction 0.25..0.85 only
    // happens with the sun direction from the ephemeris).
    let img = match closeup(1536, "Earth", 2.0e7) {
        Some(img) => img,
        None => return,
    };
    let (disc, lit, blue_delta, _) = disc_stats(&img);
    let frac = lit as f64 / disc.max(1) as f64;
    eprintln!(
        "earth1536: disc={disc} lit={lit} lit_fraction={frac:.4} mean_blue_minus_red_on_lit={blue_delta:.2}"
    );
    assert!(disc > 10_000, "earth disc too small: {disc}");
    assert!(
        blue_delta > 10.0,
        "lit Earth must be blue-dominant, mean b-r = {blue_delta:.2}"
    );
    assert!(
        (0.25..0.85).contains(&frac),
        "lit fraction {frac:.4} outside 0.25..0.85 — terminator geometry wrong"
    );
    save_target("t13_earth.png", 1536, &img);
    drop(img);

    // ---- (b) Mars: > 0.75 of lit pixels red-dominant (r > b+10 && r > g+5).
    // 1024² frame: at 512² the AA rim dragged the share to 0.79 (measured);
    // the disc body measured 0.928 with the old antipodal (flipped) equirect
    // mapping; with the uv equirect fix the white polar cap lands on the lit limb
    // where it belongs, diluting the share to ~0.78 (measured) — cap pixels
    // are white, not non-red terrain.
    let img = closeup(1024, "Mars", 5.0e7).expect("same adapter as stage a");
    let (disc, lit, _, red_share) = disc_stats(&img);
    eprintln!("mars1024: disc={disc} lit={lit} red_share={red_share:.4}");
    assert!(lit > 3_000, "mars lit area too small: {lit}");
    assert!(red_share > 0.75, "mars red share {red_share:.4} <= 0.75");
    drop(img);

    // ---- (c) top-down --all at 2048². Big frame because the --all FOV is
    // fisheye (≈167° to hold 30 AU Neptune from a 3 AU mast): at 512² one
    // centre pixel already spans ≈2.4° of direction, so a 2° centroid
    // tolerance needs the higher resolution. CLI --all stays 512² (locator
    // picture, not a measurement).
    const EDGE: u32 = 2048;
    let mut r = headless_or_skip(EDGE, EDGE).expect("same adapter as stage a");
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd::parse_iso8601(CLEAR_EPOCH).unwrap();
    let view = renderer::overview_view(&eph, &mjd, 3.0 * renderer::AU, EDGE, EDGE);
    eprintln!(
        "overview fov_y = {:.1} deg",
        f64::from(view.fov_y).to_degrees()
    );
    let scene = SolarSystemScene::new(&r, &assets_dir()).expect("textures load");
    let img = scene.render(&mut r, &eph, &mjd, &view);
    save_target("t13_overview.png", EDGE, &img);

    let eye = view.eye;
    let fov = f64::from(view.fov_y);
    let mut preds: Vec<(&str, f64, f64)> = Vec::new();
    for name in PLANETS {
        let p = eph.heliocentric(name, &mjd).unwrap();
        let (px, py) = project(p, eye, view.up, fov, EDGE);
        assert!(
            px > 20.0 && px < EDGE as f64 - 20.0 && py > 20.0 && py < EDGE as f64 - 20.0,
            "{name} projected outside frame: ({px:.0},{py:.0})"
        );
        preds.push((name, px, py));
    }
    // Per-planet search window: 0.35x distance to nearest neighbour,
    // clamped to [3, 10] px; predictions must be > 8 px apart.
    let mut wins = Vec::new();
    for (i, (_, x, y)) in preds.iter().enumerate() {
        let nearest = preds
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, (_, x2, y2))| ((x - x2).powi(2) + (y - y2).powi(2)).sqrt())
            .fold(f64::INFINITY, f64::min);
        assert!(
            nearest > 8.0,
            "preds too close to separate: {nearest:.1} px"
        );
        wins.push((nearest * 0.35).clamp(3.0, 10.0));
    }
    let mut max_err = 0f64;
    for ((name, px, py), win) in preds.iter().zip(wins.iter()) {
        let (cx0, cy0) = (px.round() as i32, py.round() as i32);
        let w = *win as i32;
        let mut win_max = 0f32;
        for y in (cy0 - w)..=(cy0 + w) {
            for x in (cx0 - w)..=(cx0 + w) {
                if x < 0 || y < 0 || x >= EDGE as i32 || y >= EDGE as i32 {
                    continue;
                }
                let i = ((y as u32 * EDGE + x as u32) * 4) as usize;
                win_max = win_max.max(lum(&img[i..i + 4]));
            }
        }
        assert!(win_max > 15.0, "{name}: no visible dot (max lum {win_max})");
        let thresh = 0.85 * win_max;
        let (mut sx, mut sy, mut sw) = (0f64, 0f64, 0f64);
        for y in (cy0 - w)..=(cy0 + w) {
            for x in (cx0 - w)..=(cx0 + w) {
                if x < 0 || y < 0 || x >= EDGE as i32 || y >= EDGE as i32 {
                    continue;
                }
                let i = ((y as u32 * EDGE + x as u32) * 4) as usize;
                let l = lum(&img[i..i + 4]);
                if l >= thresh {
                    sx += x as f64 * l as f64;
                    sy += y as f64 * l as f64;
                    sw += l as f64;
                }
            }
        }
        let (cx, cy) = (sx / sw, sy / sw);
        let pred = eph.heliocentric(name, &mjd).unwrap();
        let dpred = (pred - eye).normalized();
        let dmeas = unproject(cx, cy, eye, view.up, fov, EDGE).normalized();
        let err = dpred.dot(dmeas).clamp(-1.0, 1.0).acos().to_degrees();
        eprintln!(
            "{name}: pred=({px:.1},{py:.1}) centroid=({cx:.2},{cy:.2}) win={w} max={win_max:.1} err={err:.3} deg"
        );
        max_err = max_err.max(err);
    }
    eprintln!("overview: max angular error {max_err:.3} deg");
    assert!(max_err < 2.0, "max angular error {max_err:.3} deg >= 2 deg");

    // ---- (d) T17: the static-Luna shortcut is dead — view_items carries a
    // real Moon item. Before T17 the count here was 9 (sun + 8 planets, no
    // sky in overview_view); every other registry moon still lacks a series
    // and must stay skipped. Note for centroid windows: the Moon dot sits
    // < 1 px from Earth at this 3 AU overview scale (384 400 km vs ~45 m/px)
    // and never leaves Earth's window, which is why the stage-(c) gate above
    // still passes untouched.
    let items = scene.view_items(&eph, &mjd, &view, EDGE);
    eprintln!(
        "view_items: {} items (T24: expect 12 = sun + 8 planets + Moon + ring + cloud shell; was 10 pre-T24)",
        items.len()
    );
    assert_eq!(
        items.len(),
        12,
        "sun + 8 planets + Moon + Saturn ring + Earth cloud shell, sky off"
    );
    let s = view.scale;
    let moon = eph.heliocentric("Moon", &mjd).expect("T17: Moon ephemeris");
    let moon_scaled = moon * s;
    assert!(
        items
            .iter()
            .any(|it| it.transform.translation == moon_scaled),
        "no view item at the ephemeris Moon position"
    );
    assert!(
        eph.heliocentric("Io", &mjd).is_none(),
        "Io must stay None (no series shipped)"
    );
}
