// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! dg_launch PAD STARTUP pixel gate (windowed flight-pilot draw path).
//!
//! The symptom this locks out: the startup chase view of scenarios/dg_launch
//! rendered a flat void — the deck/tarmac planes covered ~64% of the hull
//! pixels because the landed vessel draws its ORIGIN at surface altitude
//! while the DG mesh hangs to y = -2.57 m (origin at hull centre, gear
//! below). `scenario_items_live` now lifts a landed hull by
//! `VesselModels::ground_clearance` (lowest mesh point onto the surface);
//! before that fix only a 12x13 px sliver of hull showed against the pad,
//! after it the full 54x15 px delta silhouette with gear (measured on the
//! windowed 640x400 frame-40 captures).
//!
//! Headless by design (issue27 pattern — same lavapipe raster, no xvfb
//! flake): the windowed app composes exactly these calls
//! (scenario_items_live + ksc_scenery + scenery_items) with the same chase
//! geometry, so gating them headlessly gates the windowed seam.
//!
//! Deviation from the original gate spec: no star assertion is possible on
//! the PAD frame itself — the dg_launch epoch is local noon (sun 94% zenith)
//! and sky.rs correctly gates stars out under the day dome. Stars are gated
//! instead with the atmosphere absent (second capture), which is the
//! code path a missing-starfield regression would break.

use obcore::{Mat3, Vec3};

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

/// Chase view exactly as `app::camera::chase_view` builds it for the dg pad
/// (dist 150 m, CHASE_UP 0.25, BASE_FOV 45 deg, near 0.005, far = 2e6/dist).
fn pad_chase(
    eph: &ephem::Ephemeris,
    mjd: &obcore::Mjd,
    v: &scn::Vessel,
    pos: Vec3,
) -> renderer::RenderView {
    let dist = 150.0f64;
    let rot = renderer::landed_attitude(eph, mjd, v, "Earth");
    let wrot = Mat3::rotation_x(eph.body("Earth").unwrap().obliquity) * rot;
    let fwd = wrot * Vec3::Z;
    let up = wrot * Vec3::Y;
    renderer::RenderView {
        eye: pos - fwd * dist + up * dist * 0.25,
        target: pos,
        up,
        scale: 1.0 / dist,
        near: 0.005,
        far: (600.0f64.max(2.0e6 / dist)) as f32,
        fov_y: std::f32::consts::FRAC_PI_4,
        sky: true,
        min_dot_px: None,
    }
}

#[test]
fn dg_startup_pad_hull_ground_star_gates() {
    const W: u32 = 640;
    const H: u32 = 400;
    let sc =
        scn::parse_file(repo_root().join("scenarios/dg_launch.scn")).expect("dg_launch parses");
    let mjd = sc.environment.date.expect("scenario date");
    let eph = ephem::Ephemeris::new();

    let mut r = match renderer::Renderer::headless(W, H) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };
    eprintln!("adapter: {}", r.adapter_name());
    let scene = renderer::SolarSystemScene::new(&r, &assets_dir()).expect("planet textures");
    let roots = vec![repo_root().join("tests/fixtures"), repo_root()];
    let models = renderer::VesselModels::new(&r, &roots, &sc.vessels);
    assert!(
        !models.unresolved.iter().any(|c| c == "DG-S"),
        "DG-S must resolve to the real hull: {:?}",
        models.unresolved
    );
    // Ground contact exists on the DG mesh: origin at hull centre means a
    // meaningful clearance, and it must be exactly the gear depth.
    let clearance = models.ground_clearance("DG-S");
    eprintln!("DG-S ground clearance = {clearance:.3} m");
    assert!(
        (clearance - 2.567).abs() < 0.01,
        "DG-S lowest mesh point must sit 2.57 m under the origin, got {clearance:.3}"
    );

    let live = physics::bridge::initial_states_with(&sc, &eph, &mjd);
    let vessel_pos =
        renderer::vessel_ecliptic_pos(&eph, &mjd, "Earth", &live[0].1.pos).expect("vessel pos");
    let view = pad_chase(&eph, &mjd, &sc.vessels[0], vessel_pos);

    let scenery = renderer::scenery::SceneryModels::new(&r);
    let placed = renderer::ksc_scenery(&eph, &mjd);
    assert!(!placed.is_empty(), "KSC scenery must place");

    // Pass 1: full pad startup scene, hull included.
    let mut items =
        renderer::scenario_items_live(&scene, &models, &eph, &mjd, &sc, &view, H, None, &live);
    items.extend(renderer::scenery_items(&scenery, &placed, &view));
    renderer::apply_view(&mut r, &view);
    let img_hull = r.render_items(&items, [0.02, 0.02, 0.03, 1.0]);

    // Pass 2: identical scene with the vessel removed — the two-pass hull
    // delta, like the arot_vessel golden gate.
    let mut no_ships = sc.clone();
    no_ships.vessels.clear();
    let empty_models = renderer::VesselModels::new(&r, &roots, &no_ships.vessels);
    let mut items2 = renderer::scenario_items_live(
        &scene,
        &empty_models,
        &eph,
        &mjd,
        &no_ships,
        &view,
        H,
        None,
        &[],
    );
    items2.extend(renderer::scenery_items(&scenery, &placed, &view));
    renderer::apply_view(&mut r, &view);
    let img_pad = r.render_items(&items2, [0.02, 0.02, 0.03, 1.0]);

    std::fs::create_dir_all(repo_root().join("shots")).expect("mkdir shots");
    renderer::save_png(
        &repo_root().join("shots/dg_startup_pad_hull.png"),
        W,
        H,
        &img_hull,
    )
    .expect("save png");
    renderer::save_png(
        &repo_root().join("shots/dg_startup_pad_nohull.png"),
        W,
        H,
        &img_pad,
    )
    .expect("save png");

    // (1) HULL PRESENCE: two-pass delta inside the central 200x120 box
    // (the chase camera centres the vessel). MEASURED: buried-hull
    // regression = 180 px (torso sliver above the deck plane), lifted hull
    // = 528 px; gate sits between at 350.
    let mut hull_px = 0usize;
    let (wi, hi) = (W as usize, H as usize);
    for y in hi / 2 - 60..hi / 2 + 60 {
        for x in wi / 2 - 100..wi / 2 + 100 {
            let i = (y * W as usize + x) * 4;
            let p = &img_hull[i..i + 4];
            let q = &img_pad[i..i + 4];
            if p[0] != q[0] || p[1] != q[1] || p[2] != q[2] {
                hull_px += 1;
            }
        }
    }
    eprintln!("hull two-pass delta px (centre box) = {hull_px}");
    assert!(
        hull_px > 350,
        "landed DG must draw a full-size hull on the pad: {hull_px} px \
         (buried-hull regression measured 180 px)"
    );

    // (2) GROUND PRESENT: the lower frame must be covered by the lit pad
    // deck (concrete grey ~ (209,209,218)), not a starfield/sky void — the
    // failure mode when scenery/cull breaks. (The deck itself is authored
    // texture-less, so a distinct-colour count would gate nothing here.)
    let mut deck = 0usize;
    let mut cells = 0usize;
    for y in (hi / 2 + 20..hi).step_by(2) {
        for x in (0..wi).step_by(2) {
            let i = (y * wi + x) * 4;
            cells += 1;
            let p = &img_hull[i..i + 4];
            if p[0] > 170 && p[1] > 170 && p[2] > 170 {
                deck += 1;
            }
        }
    }
    let frac = deck as f64 / cells as f64;
    eprintln!("lower-frame lit-deck coverage = {frac:.2}");
    assert!(
        frac > 0.6,
        "pad ground must fill the lower frame (lit deck): coverage {frac:.2}"
    );

    // (3) STARS: with sky on and the (window-only) atmosphere dome absent,
    // the starfield dome must contribute bright isolated pixels to the top
    // band. (On the pad frame proper, day correctly hides them.)
    let mut items3 = scene.view_items(&eph, &mjd, &view, H);
    items3.extend(renderer::scenario_items_live(
        &scene,
        &empty_models,
        &eph,
        &mjd,
        &no_ships,
        &view,
        H,
        None,
        &[],
    ));
    renderer::apply_view(&mut r, &view);
    let img_sky = r.render_items(&items3, [0.0, 0.0, 0.0, 1.0]);
    renderer::save_png(
        &repo_root().join("shots/dg_startup_pad_skysky.png"),
        W,
        H,
        &img_sky,
    )
    .expect("save png");
    let lit = |x: usize, y: usize| -> bool {
        let i = (y * wi + x) * 4;
        img_sky[i] > 100 && img_sky[i + 1] > 100 && img_sky[i + 2] > 100
    };
    let stars = (4..150usize)
        .flat_map(|y| (0..wi).map(move |x| (x, y)))
        .filter(|&(x, y)| lit(x, y))
        .count();
    eprintln!("upper-band starfield-lit px = {stars}");
    assert!(
        stars > 500,
        "starfield dome must draw (measured 2803; black dome = 0): {stars}"
    );
}
