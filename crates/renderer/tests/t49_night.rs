// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T49 (issue #9) night textures v0. Three stages:
//! (a) CPU, no device: `_n` sidecar discovery through ClassAssets on the
//!     vendored fixtures (`t49_day.png` + `t49_day_n.png` pair found;
//!     `stripes.dds` has no `stripes_n.*` anywhere -> None).
//! (b) CPU-convention: night_sidecar_name spelling (unit-tested in
//!     src/texture.rs; here only the re-export is exercised).
//! (c) GPU Earth closeup (110 deg phase, terminator mid-disc): night ON vs
//!     OFF with the same scene. Gates: deep-day window BYTE-IDENTICAL (band
//!     pinned 0 -> the neutral path), deep-night window strictly brighter
//!     with night on AND some changed pixels (city-lights lift), terminator
//!     band window strictly partial blend (changed > 200, not all). Plus a
//!     bind-level check: `t49_day.png` group gets group_night Some, and the
//!     vendored-fixture vessels get group_night all-None (no sidecars ->
//!     1x1 black fallback -> the pre-T24 golden frames, pinned in
//!     rings_clouds stage (d), stay byte-exact).

use obcore::{Mjd, Vec3};
use renderer::{
    closeup_view, night_sidecar_name, uv_sphere, ClassAssets, Renderer, SolarSystemScene,
    VesselModels,
};

const EPOCH: &str = "2016-04-14T16:00Z";
const W: u32 = 1024;
const H: u32 = 1024;

fn fixtures_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn assets_dir() -> std::path::PathBuf {
    std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures/planetary")
        })
}

fn lum(px: &[u8]) -> f32 {
    0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32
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

/// Project a world point through the closeup camera to pixel coords (same
/// tan-foV math as the other GPU tests).
fn project(p: Vec3, eye: Vec3, target: Vec3, up: Vec3, fov_y: f32, w: u32, h: u32) -> (f64, f64) {
    let f = (target - eye).normalized();
    let s = f.cross(up).normalized();
    let u = s.cross(f);
    let d = p - eye;
    let l = f.dot(d);
    let tan_half = (f64::from(fov_y) * 0.5).tan();
    let aspect = w as f64 / h as f64;
    let xn = (s.dot(d) / l) / tan_half / aspect;
    let yn = (u.dot(d) / l) / tan_half;
    ((xn + 1.0) * 0.5 * w as f64, (1.0 - yn) * 0.5 * h as f64)
}

#[test]
fn night_sidecar_discovery_cpu() {
    // ---- (b) convention spelling via the public re-export ----------------
    assert_eq!(night_sidecar_name("ISS\\iss_dc.dds"), "ISS\\iss_dc_n.dds");

    // ---- (a) discovery through the real ClassAssets resolver -------------
    let assets = ClassAssets::scan(&[fixtures_dir()]);
    assert!(
        assets.resolve_texture("t49_day.png").is_some(),
        "day fixture must resolve"
    );
    let night = assets
        .resolve_night_for("t49_day.png")
        .expect("t49_day_n.png sidecar must resolve");
    assert_eq!(
        night.get_pixel(1, 0).0,
        [200, 180, 90, 255],
        "sidecar must be the _n file, not the day map"
    );
    // Absent sidecar -> None (stripes.dds has no stripes_n.* anywhere in
    // the fixtures tree).
    assert!(assets.resolve_texture("stripes.dds").is_some());
    assert!(
        assets.resolve_night_for("stripes.dds").is_none(),
        "no stripes_n.* fixture may exist"
    );
    // The sidecar name itself is never confused for a day texture lookup.
    assert!(assets.resolve_night_for("t49_day_n.png").is_none());
}

#[test]
fn earth_night_terminator_gpu() {
    // ---- (a CPU part) bind-level sidecar wiring ---------------------------
    let eph = ephem::Ephemeris::new();
    let mjd = Mjd::parse_iso8601(EPOCH).unwrap();
    let mut r = match headless_or_skip(W, H) {
        Some(r) => r,
        None => return,
    };
    eprintln!("adapter: {}", r.adapter_name());

    // Group bound to t49_day.png must also bind its t49_day_n.png sidecar.
    let mut mesh = uv_sphere(4, 8);
    mesh.textures = vec![Some("t49_day.png".into())];
    mesh.groups[0].texture = Some(0);
    let assets = ClassAssets::scan(&[fixtures_dir()]);
    let set = r.bind_textures_with_night(
        &mesh,
        |n| assets.resolve_texture(n),
        |n| assets.resolve_night_for(n),
    );
    assert_eq!(set.group_texture, vec![Some(0)], "day map bound");
    assert_eq!(set.group_night, vec![Some(1)], "night sidecar bound");
    assert_eq!(set.textures.len(), 2, "both uploaded, deduped once");

    // No sidecar on disk (stripes.dds has no stripes_n.*): day binds, night
    // stays None -> 1x1 black fallback + lit.y = 0 -> zero visual change.
    mesh.textures = vec![Some("stripes.dds".into())];
    let set2 = r.bind_textures_with_night(
        &mesh,
        |n| assets.resolve_texture(n),
        |n| assets.resolve_night_for(n),
    );
    assert_eq!(set2.group_texture, vec![Some(0)], "day binds alone");
    assert_eq!(set2.group_night, vec![None], "absent sidecar -> None");
    assert_eq!(set2.textures.len(), 1, "no night upload");

    // ---- vessels without sidecars: group_night all-None ------------------
    let sc = scn::parse_file(fixtures_dir().join("upstream_iss.scn")).expect("scn parses");
    let vessels = sc.vessels;
    let models = VesselModels::new(&r, &[fixtures_dir()], &vessels);
    let mut checked_parts = 0usize;
    for v in &vessels {
        let class = v.class_name.clone().unwrap_or_else(|| v.name.clone());
        if let Some((parts, _)) = models.model(&class) {
            for p in parts {
                if let Some(ts) = &p.textures {
                    assert!(
                        ts.group_night.iter().all(|g| g.is_none()),
                        "vendored fixtures ship no *_n sidecars — any Some here is a discovery bug"
                    );
                    checked_parts += 1;
                }
            }
        }
    }
    eprintln!("vessel parts with day textures checked: {checked_parts}");

    // ---- (c) Earth terminator measurement ---------------------------------
    let view = closeup_view(&eph, &mjd, "Earth", 2.0e7);
    let mut scene = SolarSystemScene::new(&r, &assets_dir()).expect("textures load");
    scene.show_rings = false;
    scene.show_clouds = false; // isolate the globe blend
    assert!(
        scene.show_night,
        "night must default ON (issue #9 design-in)"
    );
    let items_on = scene.view_items(&eph, &mjd, &view, H);
    let has_night_item = items_on.iter().any(|i| {
        i.textures
            .is_some_and(|ts| ts.group_night.iter().any(|g| g.is_some()))
    });
    assert!(has_night_item, "Earth item must carry the night blend set");
    renderer::apply_view(&mut r, &view);
    let img_on = r.render_items(&items_on, [0.0, 0.0, 0.0, 1.0]);
    drop(items_on);
    scene.show_night = false;
    let items_off = scene.view_items(&eph, &mjd, &view, H);
    renderer::apply_view(&mut r, &view);
    let img_off = r.render_items(&items_off, [0.0, 0.0, 0.0, 1.0]);
    drop(items_off);

    let ep = eph.heliocentric("Earth", &mjd).unwrap();
    let er = eph.body("Earth").unwrap().radius;
    let (cx, cy) = project(ep, view.eye, view.target, view.up, view.fov_y, W, H);
    let dist = (view.eye - ep).norm();
    let rp = (er / dist) / (f64::from(view.fov_y) * 0.5).tan() * (H as f64 / 2.0);
    eprintln!("earth: center=({cx:.0},{cy:.0}) radius_px={rp:.0} (up = sun side)");
    assert!(rp > 100.0, "earth disc too small to measure: {rp}");

    // Exact per-pixel sun dot (same math the shader uses): ray-sphere hit,
    // N = surface normal, sdir = toward sun. Windows: day ndl >= 0.25,
    // night ndl <= -0.25 — the 0.10 margin over the +-0.15 band edge covers
    // the 32x64 sphere's interpolated-facet normal error (~2.8 deg ~ 0.05),
    // so those pixels see band pinned at exactly 0/1 (smoothstep clamps).
    // Band window |ndl| <= 0.10 stays strictly interior (band in ~0.02..0.98).
    let eye = view.eye;
    let f = (view.target - eye).normalized();
    let s = f.cross(view.up).normalized();
    let u = s.cross(f);
    let tan_half = f64::from(view.fov_y) * 0.5;
    let tan_half = tan_half.tan();
    let aspect = W as f64 / H as f64;
    let sdir = (Vec3::ZERO - ep).normalized();
    let oc = ep - eye;
    let mut day: Vec<usize> = Vec::new();
    let mut night: Vec<usize> = Vec::new();
    let mut band: Vec<usize> = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let xn = (x as f64 + 0.5) / W as f64 * 2.0 - 1.0;
            let yn = 1.0 - (y as f64 + 0.5) / H as f64 * 2.0;
            let dir = (s * (xn * tan_half * aspect) + u * (yn * tan_half) + f).normalized();
            let b = dir.dot(oc);
            let c = oc.dot(oc) - er * er;
            let disc = b * b - c;
            if disc <= 0.0 {
                continue; // background
            }
            let hit = eye + dir * (b - disc.sqrt());
            let ndl = (hit - ep).normalized().dot(sdir);
            let i = (y as usize * W as usize + x as usize) * 4;
            if ndl >= 0.25 {
                day.push(i);
            } else if ndl <= -0.25 {
                night.push(i);
            } else if ndl.abs() <= 0.10 {
                band.push(i);
            }
        }
    }

    let stats = |win: &[usize]| -> (usize, f64, u32) {
        let mut changed = 0usize;
        let mut sum_off = 0f64;
        let mut sum_on = 0f64;
        for &i in win {
            if img_on[i..i + 4] != img_off[i..i + 4] {
                changed += 1;
            }
            sum_off += lum(&img_off[i..i + 4]) as f64;
            sum_on += lum(&img_on[i..i + 4]) as f64;
        }
        let n = win.len().max(1);
        (
            changed,
            sum_on / n as f64 - sum_off / n as f64,
            win.len() as u32,
        )
    };
    let (day_changed, day_delta, day_n) = stats(&day);
    let (night_changed, night_delta, night_n) = stats(&night);
    let (band_changed, band_delta, band_n) = stats(&band);
    let mean_lum = |win: &[usize], img: &[u8]| -> f64 {
        win.iter().map(|&i| lum(&img[i..i + 4]) as f64).sum::<f64>() / win.len().max(1) as f64
    };
    eprintln!(
        "night gate: day n={day_n} changed={day_changed} lum_delta={day_delta:+.3} | \
         night n={night_n} changed={night_changed} lum_delta={night_delta:+.3} | \
         band n={band_n} changed={band_changed} lum_delta={band_delta:+.3}"
    );
    eprintln!(
        "night side mean lum on={:.1} off={:.1}; day side on={:.1} off={:.1}",
        mean_lum(&night, &img_on),
        mean_lum(&night, &img_off),
        mean_lum(&day, &img_on),
        mean_lum(&day, &img_off),
    );

    assert!(day_n > 5_000, "day window degenerate: {day_n} px");
    assert!(night_n > 5_000, "night window degenerate: {night_n} px");
    // Neutral-when-band-zero proof: deep day is BIT-EXACT with night bound.
    assert_eq!(
        day_changed, 0,
        "deep-day pixels must be byte-identical when band = 0 ({day_changed}/{day_n} changed)"
    );
    // City lights: night side strictly lifted, some pixels changed.
    assert!(
        night_changed > 500,
        "night side must show changed px (city lights): {night_changed}"
    );
    assert!(
        night_delta > 0.05,
        "night-side mean luminance must rise with the night map: {night_delta:+.3}"
    );
    // Realism v0: lights must not outshine the day side.
    assert!(
        mean_lum(&night, &img_on) < mean_lum(&day, &img_on),
        "night side must stay darker than day side"
    );
    // Terminator band: strictly partial blend (more than a hard flip line).
    assert!(
        band_changed > 200 && band_changed < band_n as usize,
        "terminator band must be a strict partial blend: {band_changed}/{band_n}"
    );
    assert!(
        band_delta.abs() > 1e-6,
        "band window pixels must move at all: {band_delta:+.3}"
    );
}
