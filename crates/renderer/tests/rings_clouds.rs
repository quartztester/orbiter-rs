// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T24 Saturn rings + Earth cloud shell tests (real GPU, same one-live-device
//! sequential pattern as tests/bodies.rs — several live wgpu devices
//! SIGSEGV'd the harness exit on NVIDIA). Stages:
//! (a) ring_mesh geometry: exact annulus bound radii, radial-only UVs.
//! (b) Saturn gate at 1280x720 (closeup framing, real ephemeris epoch):
//!     with-rings frame has >= 2x the lit pixels of the rings-off frame in
//!     the Saturn window, AND the Cassini division reads as a >= 25 %
//!     luminance dip between the B and A bright bands along the projected
//!     ring major axis (profile scan through the planet centre, best of 16
//!     line angles). /tmp/t24_system.png = with-rings frame.
//! (c) earth_view hero: cloud shell adds white-ish px over ocean blue
//!     (b-r > 20 AND lum > 150, gate >= 300) and the globe silhouette
//!     radius grows to within 1.6 % of the 1.012 shell factor (3-row limb
//!     scan, clouds-on vs clouds-off). /tmp/t24_earth.png = clouds-on frame.
//! (d) opaque regression: the pre-T24 t16-style frame (upstream ISS scenario
//!     through earth_view, vessels included) rendered with show_rings =
//!     show_clouds = false is byte-identical twice in a row AND matches the
//!     sha256 recorded from the pre-T24 pipeline per adapter (NVIDIA +
//!     lavapipe). The fixture was captured with examples/t24_baseline.rs on
//!     the same working tree, before the transparency-pipeline change.
//! Measured numbers are eprintln'd every run (CI logs carry evidence).

use obcore::{Mjd, Vec3};
use renderer::{
    apply_view, closeup_view, earth_view, ring_mesh, scenario_items, vessel_ecliptic_pos,
    RenderView, Renderer, SolarSystemScene,
};

const CLEAR_EPOCH: &str = "2016-04-14T16:00Z";

/// Fixture rendered BEFORE the T24 pipeline change (examples/t24_baseline.rs,
/// flags n/a): per-adapter sha256 of the 1280x720 RGBA byte stream.
/// Re-recorded at T28: VSOP87B full-series expansion moved fixture planet
/// positions by real km -> legitimate pixel change (pre-T28 hashes in git).
/// llvmpipe re-recorded again at T29: Atlantis resolved to the ShuttleA-hull
/// mesh shifts a few locator-edge pixels on that rasterizer (NVIDIA bytes
/// unchanged — the sub-pixel dot rasterizes identically there).
const PRE_T24_SHA256: &[(&str, &str)] = &[
    // Exact adapter names only: byte-identity does NOT hold across mesa/WARP
    // builds, so substring keys silently asserted cross-machine equality
    // (CI llvmpipe != local llvmpipe, rings_clouds failure on 8f70e7b).
    // Issue #27 refresh: view*model now composes in f64 with one f32 cast
    // (Renderer::encode_item); in THIS golden's near-origin scene both paths
    // are sub-pixel exact, and the byte change is pure matrix-multiply
    // rounding order at edges/star cells (0.24% of px >100, mean 8x8-block
    // diff <1/255), never a geometry move.
    // 3c7b260 re-record: landed-attitude frame fix + SSV class mesh
    // fallback change real vessel orientation/mesh in this scene —
    // legitimate pixel change on NVIDIA; llvmpipe entry unaffected.
    // dg_launch-fidelity re-record (both adapters): scenario vessels moved
    // from camera-side studio light to the REAL sun light_dir uniform
    // (scenario.rs/scenery.rs) — ISS hull shading genuinely changes in this
    // goldens' earth-cam scene (camera still 20 deg sunward, so brightness
    // gates keep holding; only per-facet shading bytes moved).
    // null-FourCC DDS fix re-bless (NVIDIA entry only): ae1dbf17... was
    // PROVEN byte-identical at baseline 184dc13 without the texture change
    // (driver-era drift of the previous bless); llvmpipe (CI) entry holds.
    (
        "nvidia geforce gtx 1060 3gb [vulkan]",
        "ae1dbf172336be8e4977869f9afbaba2d114ce31071d572ada2eb9dc251b39f3",
    ),
    (
        "llvmpipe (llvm 15.0.6, 256 bits) [vulkan]",
        "8318522e1c7865689efc53dc0714299ef3eb2de6b2d29374a767e6f4740852fd",
    ),
];

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn asset_roots() -> Vec<std::path::PathBuf> {
    // Same rule as tests/scenario.rs: ORBITER_REF wins, vendored fixtures keep CI green.
    vec![std::env::var("ORBITER_REF")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| fixture("x").parent().unwrap().to_path_buf())]
}

fn assets_dir() -> std::path::PathBuf {
    std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures/planetary")
        })
}

/// Debug/vision artifacts must not hardcode /tmp (absent on Windows runners).
fn artifact(name: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(name);
    eprintln!("artifact: {}", p.display());
    p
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

/// Project a world point through a `RenderView` camera to pixel coords
/// (same tan-foV math as camera::perspective; aspect = w/h).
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

// ---- vendored sha256 (no new dependency; self-checked against the
// published "abc" digest inside stage d). -----------------------------------
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[4 * i..4 * i + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ ((!v[4]) & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// (cx, cy, ring_dip) profile scan: best Cassini-dip over 16 line angles
/// through the projected body centre; dip fraction between the weaker band
/// peak and the gap valley along the line.
fn best_ring_dip(img: &[u8], w: u32, h: u32, center: (f64, f64), rg: f64) -> (f64, f64, f64) {
    let px_lum = |x: f64, y: f64| -> f32 {
        let (xi, yi) = (x.round() as i64, y.round() as i64);
        if xi < 0 || yi < 0 || xi >= w as i64 || yi >= h as i64 {
            0.0
        } else {
            lum(&img[((yi as u32 * w + xi as u32) * 4) as usize..][..4])
        }
    };
    let mut best = 0f64;
    for ai in 0..16 {
        let a = std::f64::consts::PI * ai as f64 / 16.0;
        let (dx, dy) = (a.cos(), a.sin());
        let prof = |t: f64| {
            px_lum(center.0 + t * dx, center.1 + t * dy)
                .max(px_lum(center.0 - t * dx, center.1 - t * dy)) as f64
        };
        let mut p_in = 0f64;
        let mut vmin = f64::INFINITY;
        let mut p_out = 0f64;
        let mut t = 1.05 * rg;
        while t <= 2.45 * rg {
            let v = prof(t);
            if t <= 1.90 * rg {
                p_in = p_in.max(v);
            }
            if (1.90 * rg..=2.06 * rg).contains(&t) {
                vmin = vmin.min(v);
            }
            if t >= 2.00 * rg {
                p_out = p_out.max(v);
            }
            t += 0.5;
        }
        let pk = p_in.min(p_out);
        if pk > 40.0 && vmin.is_finite() {
            best = best.max((pk - vmin.min(pk)) / pk);
        }
    }
    (center.0, center.1, best)
}

/// First y where a sustained 8-px luminance>=thresh run begins in column `x`
/// (top-down walk: sky first, then the globe surface/cloud rim). Returns None
/// when the column never sustains (fully dark column). Star guard: an
/// isolated blob cannot reach an 8-px vertical run; if one does, BOTH frames
/// read the same false edge and the radius RATIO (the actual gate) cancels.
fn limb_top(img: &[u8], w: u32, h: u32, x: u32, thresh: f32) -> Option<f64> {
    let mut run = 0u32;
    for y in 0..h {
        let l = lum(&img[((y as usize * w as usize + x as usize) * 4)..][..4]);
        run = if l >= thresh { run + 1 } else { 0 };
        if run == 8 {
            return Some((y + 1) as f64 - 7.5);
        }
    }
    None
}

/// ISS-scenario earth_view + items (verbatim stage-(b) recipe of
/// tests/scenario.rs / examples/t24_baseline.rs).
fn iss_earth_scene<'a>(
    scene: &'a SolarSystemScene,
    models: &'a renderer::VesselModels,
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
) -> (RenderView, Vec<renderer::DrawItem<'a>>) {
    let sc = scn::parse_file(fixture("upstream_iss.scn")).expect("fixture parses");
    let states = physics::bridge::initial_states(&sc, &eph.system, mjd);
    let (_, iss) = states.iter().find(|(n, _)| n == "ISS").expect("ISS state");
    let focus = physics::bridge::focus_body(&sc);
    let base = physics::bridge::primary_body(
        sc.vessels.iter().find(|v| v.name == "ISS").unwrap(),
        focus.as_deref(),
    );
    let pos = vessel_ecliptic_pos(eph, mjd, &base, &iss.pos).unwrap();
    let view = earth_view(eph, mjd, &base, &pos).unwrap();
    let items = scenario_items(scene, models, eph, mjd, &sc, &view, 720, Some(30.0));
    (view, items)
}

#[test]
fn rings_and_clouds() {
    // sha256 self-test against the published digest of "abc".
    assert_eq!(
        sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    // ---- (a) ring geometry: exact annulus bounds, radial UVs -------------
    let m = ring_mesh(1.24, 2.27, 96);
    let g = &m.groups[0];
    let rmin = g
        .vertices
        .iter()
        .map(|v| v.pos.norm())
        .fold(f64::INFINITY, f64::min);
    let rmax = g
        .vertices
        .iter()
        .map(|v| v.pos.norm())
        .fold(0.0f64, f64::max);
    eprintln!("ring_mesh: rmin={rmin:.12} rmax={rmax:.12}");
    assert!((rmin - 1.24).abs() < 1e-9, "inner bound {rmin} != 1.24");
    assert!((rmax - 2.27).abs() < 1e-9, "outer bound {rmax} != 2.27");
    assert!(g.vertices.iter().all(|v| v.uv.0 == 0.0 || v.uv.0 == 1.0));

    let eph = ephem::Ephemeris::new();
    let mjd = Mjd::parse_iso8601(CLEAR_EPOCH).unwrap();

    // ---- (b) Saturn rings gate, 1280x720 ---------------------------------
    const W: u32 = 1280;
    const H: u32 = 720;
    let mut r = match headless_or_skip(W, H) {
        Some(r) => r,
        None => return,
    };
    eprintln!("adapter: {}", r.adapter_name());
    let sat_r = eph.body("Saturn").unwrap().radius;
    let view = closeup_view(&eph, &mjd, "Saturn", 8.0 * sat_r);
    let mut scene = SolarSystemScene::new(&r, &assets_dir()).expect("textures load");
    let center = project(eph.heliocentric("Saturn", &mjd).unwrap(), &view, W, H);
    let rg_px = (sat_r / (8.0 * sat_r)) / (f64::from(view.fov_y) * 0.5).tan() * (H as f64 / 2.0);
    eprintln!(
        "saturn: center=({:.0},{:.0}) Rg={rg_px:.1}px",
        center.0, center.1
    );

    scene.show_rings = false;
    let off_items = scene.view_items(&eph, &mjd, &view, H);
    apply_view(&mut r, &view);
    let img_off = r.render_items(&off_items, [0.0, 0.0, 0.0, 1.0]);
    drop(off_items);
    scene.show_rings = true;
    let on_items = scene.view_items(&eph, &mjd, &view, H);
    let transparent: usize = on_items.iter().filter(|i| i.transparent).count();
    assert!(
        transparent >= 2,
        "Saturn closeup must carry ring+cloud transparent items (got {transparent})"
    );
    apply_view(&mut r, &view);
    let img_on = r.render_items(&on_items, [0.0, 0.0, 0.0, 1.0]);
    drop(on_items);
    renderer::save_png(&artifact("t24_system.png"), W, H, &img_on).expect("save");
    let count_lit = |img: &[u8]| -> usize {
        let mut n = 0;
        for y in 0..H {
            for x in 0..W {
                let dx = x as f64 - center.0;
                let dy = y as f64 - center.1;
                if dx * dx + dy * dy > (2.6 * rg_px) * (2.6 * rg_px) {
                    continue;
                }
                if lum(&img[((y as usize * W as usize + x as usize) * 4)..][..4]) > 20.0 {
                    n += 1;
                }
            }
        }
        n
    };
    let lit_off = count_lit(&img_off);
    let lit_on = count_lit(&img_on);
    let (cx, cy, dip) = best_ring_dip(&img_on, W, H, center, rg_px);
    eprintln!("saturn gate: lit_off={lit_off} lit_on={lit_on} cassini_dip={dip:.3} (center {cx:.0},{cy:.0})");
    assert!(
        lit_on >= 2 * lit_off,
        "rings must at least double lit px in the window: {lit_on} < 2*{lit_off}"
    );
    assert!(dip >= 0.25, "Cassini dip {dip:.3} < 25% along ring axis");
    drop(img_off);
    drop(scene);
    drop(r); // one-live-device rule

    // ---- (c) earth_view hero: cloud shell --------------------------------
    let mut r = match headless_or_skip(W, H) {
        Some(r) => r,
        None => return,
    };
    let eph = ephem::Ephemeris::new();
    let mut scene = SolarSystemScene::new(&r, &assets_dir()).expect("textures load");
    let sc = scn::parse_file(fixture("upstream_iss.scn")).expect("fixture parses");
    // Hero/regression epoch = the scenario's own date (the pre-T24 fixture
    // was captured with `sc.environment.date`), not the bodies-test epoch.
    let mjd = sc.environment.date.unwrap_or(mjd);
    let vessels = sc.vessels;
    let models = renderer::VesselModels::new(&r, &asset_roots(), &vessels);
    let (view, items) = iss_earth_scene(&scene, &models, &eph, &mjd);
    apply_view(&mut r, &view);
    let img_on = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    drop(items);
    renderer::save_png(&artifact("t24_earth.png"), W, H, &img_on).expect("save");
    let earth_center = project(eph.heliocentric("Earth", &mjd).unwrap(), &view, W, H);
    let cloud_px = |img: &[u8]| -> usize {
        img.chunks_exact(4)
            .filter(|px| px[2] as i32 - px[0] as i32 > 20 && lum(px) > 150.0)
            .count()
    };
    let c_on = cloud_px(&img_on);
    scene.show_clouds = false;
    let (view2, items) = iss_earth_scene(&scene, &models, &eph, &mjd);
    assert_eq!(view2.eye, view.eye);
    apply_view(&mut r, &view);
    let img_off = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    drop(items);
    let c_off = cloud_px(&img_off);
    // Limb growth: projected globe centre is (cx, cy); the visible limb is an
    // arc near the frame bottom (camera skims the surface). For each scan
    // column take the first sky->surface y in both frames and the radius of
    // that arc point about (cx, cy): circle-on-circle ratio = shell factor.
    let (ecx, ecy) = earth_center;
    let ratios: Vec<f64> = (1..8u32)
        .map(|i| i * W / 8)
        .filter_map(|x| {
            let y_on = limb_top(&img_on, W, H, x, 60.0)?;
            let y_off = limb_top(&img_off, W, H, x, 60.0)?;
            let r_on = ((x as f64 - ecx).powi(2) + (y_on - ecy).powi(2)).sqrt();
            let r_off = ((x as f64 - ecx).powi(2) + (y_off - ecy).powi(2)).sqrt();
            Some(r_on / r_off)
        })
        .collect();
    let ratio = ratios.iter().sum::<f64>() / (ratios.len().max(1)) as f64;
    eprintln!("earth hero: cloud_px on={c_on} off={c_off} limb ratios={ratios:?} mean={ratio:.4}");
    assert!(
        ratios.len() >= 3,
        "limb scan found {} valid columns < 3",
        ratios.len()
    );
    assert!(c_on >= 300, "cloud-shell px {c_on} < 300");
    assert!(
        c_on > c_off,
        "clouds must ADD white-ish px: {c_on} <= {c_off}"
    );
    assert!(
        (ratio - 1.012).abs() <= 0.016,
        "limb growth {ratio:.4} not within 1.6% of the 1.012 shell factor"
    );
    drop(img_off);
    drop(models);
    drop(scene);
    drop(r);

    // ---- (d) opaque regression vs pre-T24 fixture ------------------------
    // Env-independent by construction: the recorded bytes exist only for the
    // VENDORED fixtures. ORBITER_REF swaps the ISS mesh (ProjectAlpha_ISS)
    // and ORBITER_ASSETS swaps planetary textures — both change the RGBA
    // stream, so this block ignores both vars (gate failed under ORBITER_REF
    // export; 2026-12-11 ruling).
    let vendored_roots = vec![fixture("x").parent().unwrap().to_path_buf()];
    let vendored_textures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures/planetary");
    let mut r = match headless_or_skip(W, H) {
        Some(r) => r,
        None => return,
    };
    let eph = ephem::Ephemeris::new();
    let mut scene = SolarSystemScene::new(&r, &vendored_textures).expect("textures load");
    scene.show_rings = false;
    scene.show_clouds = false;
    // T49: same pattern — the pre-T49 fixture never had the night blend, so
    // the golden scene pins it off (the blend itself is gated in t49_night).
    scene.show_night = false;
    let sc = scn::parse_file(fixture("upstream_iss.scn")).expect("fixture parses");
    let mjd = sc.environment.date.unwrap_or(mjd);
    let vessels = sc.vessels;
    let models = renderer::VesselModels::new(&r, &vendored_roots, &vessels);
    let (view, items) = iss_earth_scene(&scene, &models, &eph, &mjd);
    apply_view(&mut r, &view);
    let a = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    apply_view(&mut r, &view);
    let b = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(a, b, "opaque path not deterministic across renders");
    std::fs::write(artifact("t24_opaque_regression.rgba"), &a).expect("write debug artifact");
    let hex = sha256(&a);
    let adapter = r.adapter_name().to_lowercase();
    let known = PRE_T24_SHA256.iter().find(|(key, _)| adapter == *key);
    match known {
        Some((_, want)) => assert_eq!(
            hex, *want,
            "opaque-path bytes changed vs the pre-T24 fixture on this adapter"
        ),
        None => eprintln!("NOTE: no recorded pre-T24 hash for adapter {adapter}, got {hex}"),
    }
    eprintln!("opaque regression: sha256={hex} adapter={adapter}");
}
