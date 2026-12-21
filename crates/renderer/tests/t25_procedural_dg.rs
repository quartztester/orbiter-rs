// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T25 headline gates: the procedural (vendored upstream) DeltaGlider mesh
//! renders WITHOUT any ORBITER_REF asset tree (mesh bytes are embedded in
//! the crate; only the planetary textures come from the repo's own assets).
//! ONE test, one live device (T24 rule). Stages:
//! (a) registry: DG-S scenario + EMPTY asset roots -> class resolves
//!     procedurally, `unresolved` empty (the unresolved-warn stays silent),
//!     mesh is the genuine upstream file (122 groups / 27 materials).
//!     With ORBITER_REF present the dgmk4 dds refs additionally bind
//!     (texture_count >= 1 asserted on that leg).
//! (b) hull render gate, 1280x720: the DG parts drawn at the vessel-origin
//!     ANCHOR (T24 b2 precedent — an un-anchored close dolly is impossible:
//!     heliocentric |pos| ~1.5e11 m at scale 1/160 m puts eye/target ~1e9
//!     render units apart from f32 rounding, ~10 km of vertex noise vs the
//!     ~1 km of scene depth budget, so the hull lands off-axis), camera 115 m
//!     off the hull in the scenario attitude, studio light from the camera.
//!     Two-pass diff (empty-frame vs hull frame) -> silhouette >= 200 px,
//!     distinct quantised colours >= 5, part (material bucket) count >= 3.
//!     -> /tmp/t25_dg.png (+ PID-suffixed copy)
//! (c) the untouched earth_view locator pass: the mesh's parts are the items
//!     the full scenario pipeline draws (14-part draw list, not a fallback
//!     sphere) -> /tmp/t25_dg_locator.png for context. The projected blob
//!     stays ~px-sized: LOCATOR_SCALE_CAP bounds it to 2*20*r^2 m diameter
//!     (documented T24 locator behaviour for small hulls).

use obcore::{Mat3, Vec3};
use renderer::{save_png, Renderer, SolarSystemScene};

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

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

/// Quantized distinct colours (`shift` bits per channel) among `sel`-flagged px.
fn distinct_q(img: &[u8], sel: &[bool], shift: u8) -> usize {
    img.chunks_exact(4)
        .enumerate()
        .filter(|(i, _)| sel[*i])
        .map(|(_, p)| [p[0] >> shift, p[1] >> shift, p[2] >> shift])
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// Two-pass silhouette: pixels differing (sum-abs > 12) between the
/// planets-only and full-scenario renders of an identical camera.
fn silhouette(a: &[u8], b: &[u8]) -> Vec<bool> {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .map(|(x, y)| {
            (x[0] as i32 - y[0] as i32).abs()
                + (x[1] as i32 - y[1] as i32).abs()
                + (x[2] as i32 - y[2] as i32).abs()
                > 12
        })
        .collect()
}

fn n_sel(sel: &[bool]) -> usize {
    sel.iter().filter(|b| **b).count()
}

#[test]
fn t25_procedural_dg_headlines() {
    const W: u32 = 1280;
    const H: u32 = 720;
    let mut r = match headless_or_skip(W, H) {
        Some(r) => r,
        None => return,
    };
    eprintln!("adapter: {}", r.adapter_name());
    let sc = scn::parse_file(fixture("t25_dg.scn")).expect("t25_dg fixture parses");
    let mjd = sc.environment.date.unwrap();

    // ---- (a) registry resolution with NO asset roots (the CI condition) ----
    let models = renderer::VesselModels::new(&r, &[], &sc.vessels);
    assert!(
        models.unresolved.is_empty(),
        "DG-S must resolve via the procedural registry, got unresolved {:?} — the unresolved-warn would fire",
        models.unresolved
    );
    let (parts, radius) = models.model("DG-S").expect("DG-S model present");
    eprintln!("T25 DG-S: parts={} radius={radius:.1} m", parts.len());
    assert!(parts.len() >= 3, "DG material buckets {} < 3", parts.len());
    assert!((radius - 9.0).abs() < 3.0, "DG radius {radius} implausible");
    let mesh = renderer::procedural::delta_glider_scramjet_mesh();
    assert_eq!(mesh.groups.len(), 122, "not the upstream DG file");
    assert_eq!(mesh.materials.len(), 27);
    // With the upstream tree present, the embedded DG\DGMK4_*.dds refs must
    // resolve through ClassAssets into uploaded textures.
    if let Ok(root) = std::env::var("ORBITER_REF") {
        let models_ref =
            renderer::VesselModels::new(&r, &[std::path::PathBuf::from(root)], &sc.vessels);
        let n_tex = models_ref.texture_count("DG-S");
        eprintln!("T25 DG-S with ref tree: textures_uploaded={n_tex}");
        assert!(n_tex >= 1, "dgmk4 dds refs unresolved with ref tree");
        drop(models_ref);
    }

    let eph = ephem::Ephemeris::new();
    let scene = SolarSystemScene::new(&r, &assets_dir()).expect("planet textures load");
    let states = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let (_, st) = states.iter().find(|(n, _)| n == "DG1").expect("DG1 state");
    let pos = renderer::vessel_ecliptic_pos(&eph, &mjd, "Earth", &st.pos).expect("Earth frame");

    // ---- (b) hull render gate: anchored hull frame, 1280x720 -------------
    // T24 b2 anchor precedent: model at the origin, camera 115 m out (see the
    // module doc for why the un-anchored dolly cannot survive f32 here). The
    // parts + attitude + studio light mirror scenario_items exactly.
    let eye_m = Vec3::new(58.0, 42.0, 88.0); // 114.5 m off the hull
    let dist = eye_m.norm();
    let scale = 1.0 / dist;
    let ldir = eye_m.normalized();
    let obliq = eph.body("Earth").map(|b| b.obliquity).unwrap_or(0.0);
    // Same AROT Euler convention as scenario::vessel_attitude (legacy path).
    let arot: Vec<f64> = sc.vessels[0]
        .unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("arot"))
        .map(|(_, v)| {
            v.split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(arot.len(), 3, "fixture AROT must be present");
    let rot = Mat3::rotation_x(obliq)
        * Mat3::rotation_z(arot[2].to_radians())
        * Mat3::rotation_y(arot[1].to_radians())
        * Mat3::rotation_x(arot[0].to_radians());
    let items: Vec<renderer::DrawItem> = parts
        .iter()
        .map(|p| renderer::DrawItem {
            mesh: &p.mesh,
            transform: renderer::ModelTransform::scaled(rot, Vec3::ZERO, scale),
            albedo: p.albedo,
            textures: p.textures.as_ref(),
            light_dir: [ldir.x as f32, ldir.y as f32, ldir.z as f32],
            lit: true,
            light_override: true,
            transparent: false,
            dome: false,
        })
        .collect();
    let empty: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    r.set_camera_full(
        eye_m * scale,
        Vec3::ZERO,
        Vec3::Y,
        0.05,
        4.0,
        45f64.to_radians() as f32,
    );
    let img_a = r.render_items(&[], empty);
    let img = r.render_items(&items, empty);
    let sel = silhouette(&img_a, &img);
    let colors = distinct_q(&img, &sel, 3);
    let colors_raw = distinct_q(&img, &sel, 0);
    eprintln!(
        "T25 DG hull render (dist {dist:.0} m): silhouette_px={} distinct>>3={colors} distinct_raw={colors_raw} parts={}",
        n_sel(&sel),
        parts.len()
    );
    assert!(n_sel(&sel) >= 200, "DG silhouette {} px < 200", n_sel(&sel));
    assert!(
        colors >= 5,
        "DG distinct colours {colors} < 5 (material split lost?)"
    );
    let tmp = std::env::temp_dir().join(format!("t25_dg_{}.png", std::process::id()));
    save_png(&tmp, W, H, &img).expect("save pid temp png");
    if !cfg!(windows) {
        save_png(std::path::Path::new("/tmp/t25_dg.png"), W, H, &img).expect("save /tmp png");
    }
    drop(img);
    drop(img_a);
    drop(items);

    // ---- (c) untouched earth_view locator pass (context + draw-list gate) -
    let v = renderer::earth_view(&eph, &mjd, "Earth", &pos).expect("earth view");
    let planets_only = scene.view_items(&eph, &mjd, &v, H);
    let items2 = renderer::scenario_items(&scene, &models, &eph, &mjd, &sc, &v, H, Some(30.0));
    // The DG vessel contributes exactly its mesh parts (14 here), NOT the
    // single fallback sphere: the procedural mesh is what the full pipeline
    // draws at the earth-cam.
    assert_eq!(
        items2.len() - planets_only.len(),
        parts.len(),
        "earth-cam draw list must carry the DG mesh parts, not a fallback sphere"
    );
    renderer::apply_view(&mut r, &v);
    let img_a2 = r.render_items(&planets_only, [0.0, 0.0, 0.0, 1.0]);
    let img2 = r.render_items(&items2, [0.0, 0.0, 0.0, 1.0]);
    let blob = n_sel(&silhouette(&img_a2, &img2));
    eprintln!("T25 DG locator pass: blob_px={blob} (capped by LOCATOR_SCALE_CAP)");
    if !cfg!(windows) {
        save_png(std::path::Path::new("/tmp/t25_dg_locator.png"), W, H, &img2).expect("save");
    }
}
