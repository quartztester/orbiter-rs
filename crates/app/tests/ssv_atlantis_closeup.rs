// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! SSV-crash-fix mesh gate: with the LandingSite abort fixed, the staged
//! SSV addon's hull key `SSV\OV\OV` (ParameterValues.h:170) must resolve to
//! the real SSV/Meshes/SSV/OV/OV.msh through VesselModels AND rasterize: a
//! 90 m chase camera on the "Atlantis in orbit" scenario vessel must move
//! >2000 px against the vessels-cleared baseline (issue27 harness pattern —
//! the old blank-vessel failure mode measured exactly 0 px). Capability
//! gates: SSV/Meshes absent -> SKIP; no GPU adapter -> SKIP.

use obcore::Vec3;
use renderer::{RenderView, Renderer, SolarSystemScene};

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn diff_px(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x[0] != y[0] || x[1] != y[1] || x[2] != y[2])
        .count()
}

#[test]
fn ssv_atlantis_hull_rasterizes_at_90m_chase_cam() {
    const W: u32 = 640;
    const H: u32 = 480;
    let root = repo_root();
    if !root.join("SSV/Meshes/SSV/OV/OV.msh").exists() {
        eprintln!("SKIP: SSV/Meshes not present (Atlantis hull unresolvable)");
        return;
    }
    let scn_path = root.join(
        "SSV/Scenarios/Space Shuttle Vessel/Theoretical missions/STS-61G/Atlantis in orbit.scn",
    );
    let sc = scn::parse_file(&scn_path).expect("Atlantis in orbit.scn parses");
    let mjd = sc.environment.date.expect("scenario date");
    let eph = ephem::Ephemeris::new();
    let mut r = match Renderer::headless(W, H) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };
    let assets = std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| root.join("assets/textures/planetary"));
    let scene = SolarSystemScene::new(&r, &assets).expect("planet textures load");
    let roots = vec![root.join("SSV/Meshes")];
    let models = renderer::VesselModels::new(&r, &roots, &sc.vessels);
    assert!(
        !models.unresolved.iter().any(|c| c == "SSV_OV"),
        "class SSV_OV must resolve through SSV/Meshes stem fallback: {:?}",
        models.unresolved
    );
    let (parts, radius) = models.model("SSV_OV").expect("SSV_OV resolves");
    assert!(!parts.is_empty(), "SSV_OV hull has no parts");
    eprintln!("Atlantis hull: {} parts, radius {radius:.1} m", parts.len());

    let states = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let (_, atl) = states
        .iter()
        .find(|(n, _)| n == "Atlantis")
        .expect("Atlantis state");
    let pos =
        renderer::vessel_ecliptic_pos(&eph, &mjd, "Earth", &atl.pos).expect("Earth-frame pos");

    let scale = 1.0 / 90.0;
    let view = RenderView {
        eye: pos + Vec3::new(1.0, 0.3, 0.7).normalized() * 90.0,
        target: pos,
        up: Vec3::Z,
        scale,
        near: 0.02,
        far: 6.0,
        fov_y: 50f64.to_radians() as f32,
        sky: false,
        min_dot_px: None,
    };
    let items = renderer::scenario_items(&scene, &models, &eph, &mjd, &sc, &view, H, None);
    renderer::apply_view(&mut r, &view);
    let img = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);

    // Vessels-cleared baseline (planets clip at far=540 m -> black sky).
    let mut no_ships = sc.clone();
    no_ships.vessels.clear();
    let empty_models = renderer::VesselModels::new(&r, &roots, &no_ships.vessels);
    let planets_only =
        renderer::scenario_items(&scene, &empty_models, &eph, &mjd, &no_ships, &view, H, None);
    renderer::apply_view(&mut r, &view);
    let img_empty = r.render_items(&planets_only, [0.0, 0.0, 0.0, 1.0]);

    let hull_px = diff_px(&img, &img_empty);
    eprintln!("SSV closeup: hull_px (vs cleared baseline) = {hull_px}");
    assert!(
        hull_px > 2000,
        "Atlantis mesh must rasterize at the chase cam, got {hull_px} px — blank-vessel regression"
    );
    // shots/ is gitignored — house rule, no literal /tmp from tests.
    std::fs::create_dir_all(root.join("shots")).expect("mkdir shots");
    renderer::save_png(&root.join("shots/ssvfix_atlantis_closeup.png"), W, H, &img)
        .expect("save png");
}
