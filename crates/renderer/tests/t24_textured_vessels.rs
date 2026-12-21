// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T24 headline gates (real GPU, needs `ORBITER_REF` for the upstream asset
//! tree — SKIP eprintln otherwise, like the T8/T16 legs). ONE test, one live
//! device at a time (three concurrent wgpu devices SIGSEGV the NVIDIA
//! harness). Stages:
//! (b1) earth-cam of the verbatim upstream ISS scenario at 1280x720: the
//!      two-pass diff silhouette (T16 precedent) must carry >= 8 distinct
//!      quantized colours on the textured/material-coloured ProjectAlpha_ISS
//!      mesh, versus the pre-T24 baseline (hardcoded ISS.msh, one flat tint,
//!      no textures — re-rendered here as the "before" reference). Since T29
//!      Atlantis resolves via the procedural ShuttleA-hull alias; the
//!      unresolved/fallback path itself is asserted in cli (Wheel).
//!      -> /tmp/t24_iss_earthcam.png
//! (b2) closeup (camera 45 m from hull, < 200 m) of LDEF — a class whose
//!      shipped .cfg names its mesh and whose .msh embeds real dds refs
//!      (LDEF.dds / LDEFend.dds under Src/Vessel/LDEF/Textures): silhouette
//!      >= 30 distinct quantized colours AND the silhouette mean colour
//!      within +-40 of the LDEF.dds file mean per channel (decoded through
//!      the same load_rgba pipeline — objective texture-pixel proof).
//!      -> /tmp/t24_vessel_closeup.png

use obcore::Vec3;
use renderer::{save_png, Renderer, SolarSystemScene};

/// Debug/vision artifacts must not hardcode /tmp (absent on Windows runners).
fn artifact(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(name)
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn ref_root() -> Option<std::path::PathBuf> {
    match std::env::var("ORBITER_REF") {
        Ok(r) => Some(std::path::PathBuf::from(r)),
        Err(_) => {
            eprintln!("SKIP: T24 headline needs ORBITER_REF (upstream asset tree)");
            None
        }
    }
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

/// Per-channel mean over `sel` px, plus the selected count.
fn mean_rgb(img: &[u8], sel: &[bool]) -> ([f64; 3], usize) {
    let mut acc = [0.0f64; 3];
    let mut n = 0usize;
    for (i, p) in img.chunks_exact(4).enumerate() {
        if sel[i] {
            for c in 0..3 {
                acc[c] += p[c] as f64;
            }
            n += 1;
        }
    }
    (
        if n == 0 {
            acc
        } else {
            [acc[0] / n as f64, acc[1] / n as f64, acc[2] / n as f64]
        },
        n,
    )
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

#[test]
fn t24_textured_vessel_headlines() {
    let root = match ref_root() {
        Some(r) => r,
        None => return,
    };
    let roots = [root.clone()];

    // ---- (b1) ISS earth-cam, 1280x720 -------------------------------------
    const W: u32 = 1280;
    const H: u32 = 720;
    let sc = scn::parse_file(fixture("upstream_iss.scn")).expect("fixture parses");
    let mjd = sc.environment.date.unwrap();
    let mut r = match headless_or_skip(W, H) {
        Some(r) => r,
        None => return,
    };
    eprintln!("adapter: {}", r.adapter_name());
    let eph = ephem::Ephemeris::new();
    let scene = SolarSystemScene::new(&r, &assets_dir()).expect("planet textures load");
    let models = renderer::VesselModels::new(&r, &roots, &sc.vessels);
    assert!(
        !models.unresolved.iter().any(|c| c == "ProjectAlpha_ISS"),
        "ProjectAlpha_ISS must resolve via its .cfg: {:?}",
        models.unresolved
    );
    assert!(
        !models.unresolved.iter().any(|c| c == "Atlantis"),
        "Atlantis must resolve via procedural ShuttleA hull (T29): {:?}",
        models.unresolved
    );
    let states = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let (_, iss) = states.iter().find(|(n, _)| n == "ISS").expect("ISS state");
    let focus = physics::bridge::focus_body(&sc);
    let base = physics::bridge::primary_body(
        sc.vessels.iter().find(|v| v.name == "ISS").unwrap(),
        focus.as_deref(),
    );
    let pos = renderer::vessel_ecliptic_pos(&eph, &mjd, base, &iss.pos).unwrap();
    let view = renderer::earth_view(&eph, &mjd, base, &pos).unwrap();

    let planets_only = scene.view_items(&eph, &mjd, &view, H);
    renderer::apply_view(&mut r, &view);
    let img_a = r.render_items(&planets_only, [0.0, 0.0, 0.0, 1.0]);
    drop(planets_only);
    let items = renderer::scenario_items(&scene, &models, &eph, &mjd, &sc, &view, H, Some(30.0));
    renderer::apply_view(&mut r, &view);
    let img = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    save_png(&artifact("t24_iss_earthcam.png"), W, H, &img).expect("save");
    let sel = silhouette(&img_a, &img);
    let after = distinct_q(&img, &sel, 3);
    let after_q4 = distinct_q(&img, &sel, 4);
    let after_raw = distinct_q(&img, &sel, 0);
    let n_tex = models.texture_count("ProjectAlpha_ISS");
    let (_, n_sel) = mean_rgb(&img, &sel);

    // "before" reference = the pre-T24 pipeline (hardcoded Meshes/ISS.msh,
    // one flat class tint, no textures) through the identical camera.
    let old_mesh = msh::parse_file(root.join("Meshes/ISS.msh")).expect("ISS.msh");
    let old_gpu = r.upload_mesh(&old_mesh);
    let radius = renderer::mesh_radius(&old_mesh);
    let tan_half = (f64::from(view.fov_y) * 0.5).tan();
    let r_min = (pos - view.eye).norm() * 30.0 * tan_half * 2.0 / H as f64;
    let old_scale = (r_min / radius).max(1.0); // old code: uncapped locator scale
    let rot = Mat3old::rotation_x(eph.body(base).map(|b| b.obliquity).unwrap_or(0.0));
    let ldir = (view.eye - pos).normalized();
    let old_item = renderer::DrawItem {
        mesh: &old_gpu,
        transform: renderer::ModelTransform::scaled(rot, pos * view.scale, old_scale * view.scale),
        albedo: renderer::class_tint("ISS"),
        textures: None,
        light_dir: [ldir.x as f32, ldir.y as f32, ldir.z as f32],
        lit: true,
        light_override: true,
        transparent: false,
        dome: false,
    };
    let img_old = r.render_items(&[old_item], [0.0, 0.0, 0.0, 1.0]);
    save_png(&artifact("t24_iss_flat_baseline.png"), W, H, &img_old).expect("save baseline");
    let sel_old = silhouette(&img_a, &img_old);
    let before = distinct_q(&img_old, &sel_old, 3);
    let before_q4 = distinct_q(&img_old, &sel_old, 4);
    let before_raw = distinct_q(&img_old, &sel_old, 0);
    eprintln!(
        "T24 ISS earthcam: silhouette_px={n_sel} textures_uploaded={n_tex} distinct>>3 before={before} after={after} | >>4 before={before_q4} after={after_q4} | raw before={before_raw} after={after_raw}"
    );
    assert!(n_sel >= 200, "ISS silhouette {n_sel} px < 200");
    // Objective texture-binding proof: the cfg-scanned ProjectAlpha_ISS mesh
    // must carry its embedded ISS dds refs into uploaded texture sets (the
    // flat-tint baseline had zero by construction).
    assert!(
        n_tex >= 10,
        "ProjectAlpha_ISS uploaded textures {n_tex} < 10 (embedded refs unresolved?)"
    );
    assert!(after >= 8, "textured ISS distinct colours {after} < 8");
    drop(img);
    drop(img_a);
    drop(img_old);
    drop(items);
    drop(models);
    drop(scene);
    drop(r); // one-live-device rule

    // ---- (b2) LDEF closeup, 640x480, hull distance 45 m --------------------
    const CW: u32 = 640;
    const CH: u32 = 480;
    let sc2 = scn::parse_file(fixture("t24_ldef.scn")).expect("ldef fixture parses");
    let mut r = headless_or_skip(CW, CH).expect("same adapter as stage b1");
    let models2 = renderer::VesselModels::new(&r, &roots, &sc2.vessels);
    assert!(
        !models2.unresolved.iter().any(|c| c == "LDEF"),
        "LDEF must resolve via LDEF.cfg -> LDEF.msh: {:?}",
        models2.unresolved
    );
    let parts = models2.model("LDEF").expect("LDEF model resolved").0;
    // Closeup anchored at the vessel origin (T8 precedent): the T13
    // scale=1/dist rule cannot survive f32 here — heliocentric |pos| ~1.5e11 m
    // with dist 45 m puts the model translation at ~3e9 render units, where
    // one f32 ulp is hundreds of metres of vertex noise. Only the frame
    // ANCHOR differs from the scenario pipeline; asset scan, material split
    // and texture upload are the identical VesselModels code path.
    let eye_m = Vec3::new(35.0, 25.0, 12.0); // 44.7 m off the hull (< 200 m)
    let dist = eye_m.norm();
    assert!(dist < 200.0, "closeup distance {dist} >= 200 m");
    let scale = 1.0 / dist;
    let ldir = eye_m.normalized();
    let items: Vec<renderer::DrawItem> = parts
        .iter()
        .map(|p| renderer::DrawItem {
            mesh: &p.mesh,
            transform: renderer::ModelTransform::scaled(obcore::Mat3::IDENTITY, Vec3::ZERO, scale),
            albedo: p.albedo,
            textures: p.textures.as_ref(),
            light_dir: [ldir.x as f32, ldir.y as f32, ldir.z as f32], // studio light, camera side
            lit: true,
            light_override: true,
            transparent: false,
            dome: false,
        })
        .collect();
    r.set_camera_full(
        eye_m * scale,
        Vec3::ZERO,
        Vec3::Z,
        0.05,
        4.0,
        45f64.to_radians() as f32,
    );
    let img = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    save_png(&artifact("t24_vessel_closeup.png"), CW, CH, &img).expect("save");
    // silhouette vs the black clear colour
    let black = vec![0u8; (CW as usize * CH as usize) * 4];
    let sel = silhouette(&black, &img);
    let colors = distinct_q(&img, &sel, 3);
    let (rm, n_sel) = mean_rgb(&img, &sel);

    // The shipped mesh's own texture table must reference LDEF.dds.
    let ldef_mesh =
        msh::parse_file(root.join("Src/Vessel/LDEF/Meshes/LDEF.msh")).expect("LDEF.msh parses");
    assert!(
        ldef_mesh
            .textures
            .iter()
            .flatten()
            .any(|t| t.eq_ignore_ascii_case("LDEF.dds")),
        "LDEF.msh texture table lacks LDEF.dds: {:?}",
        ldef_mesh.textures
    );
    let dds_path = root.join("Src/Vessel/LDEF/Textures/LDEF.dds");
    let dds = renderer::load_rgba(&dds_path).expect("LDEF.dds decodes");
    let d = dds.as_raw();
    let mut dacc = [0.0f64; 3];
    for p in d.chunks_exact(4) {
        for c in 0..3 {
            dacc[c] += p[c] as f64;
        }
    }
    let npixels = (d.len() / 4) as f64;
    let dm = [dacc[0] / npixels, dacc[1] / npixels, dacc[2] / npixels];
    eprintln!(
        "T24 LDEF closeup: dist={dist:.0} m silhouette_px={n_sel} distinct={colors} render_mean=({:.1},{:.1},{:.1}) dds_mean=({:.1},{:.1},{:.1})",
        rm[0], rm[1], rm[2], dm[0], dm[1], dm[2]
    );
    assert!(
        n_sel >= 1000,
        "LDEF silhouette {n_sel} px too small at 45 m"
    );
    assert!(colors >= 30, "LDEF dds silhouette distinct {colors} < 30");
    for c in 0..3 {
        assert!(
            (rm[c] - dm[c]).abs() <= 40.0,
            "channel {c}: render mean {:.1} vs dds mean {:.1} apart > 40",
            rm[c],
            dm[c]
        );
    }
}

// Local alias: the stage-b1 "before" render needs obliquity rotation only.
type Mat3old = obcore::Mat3;
