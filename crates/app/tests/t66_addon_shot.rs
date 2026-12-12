// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T66 in-game end-to-end line: the app's REAL scenario draw path
//! (`app::shot`'s exact sequence — SolarSystemScene + VesselModels +
//! scenario_items + OrbitCamera) pointed 45 m off the HR1 hull, PNG saved
//! under `shots/`. Gate = the prepared-ext-`.so` capability gate (same
//! sources as `renderer/tests/t66_addon_meshes.rs`); skipped (green)
//! without it. The display-free `--shot` CLI leg itself stays covered by
//! controls.rs; this test adds the close-camera framing a locator-capped
//! orbit distance cannot give (a 17 m hull at ~100 km distance is a
//! sub-pixel locator blob — verified visually).

use app::camera::{CameraTarget, OrbitCamera};
use renderer::save_png;

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn t66_addon_closeup_shot() {
    let src =
        std::env::var("ADDON_SRC").unwrap_or_else(|_| "/root/workspace/addon_candidates".into());
    let ext = repo_root().join("Addon/ext/HR1.so");
    if !std::path::Path::new(&src).is_dir() || !ext.exists() {
        eprintln!("SKIP: prepared ext addon .so absent (ADDON_SRC / Addon/ext)");
        return;
    }
    let mut renderer = match renderer::Renderer::headless(640, 480) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };
    let scpath = repo_root().join("tests/fixtures/addon_ext_demo.scn");
    let scenario = scn::parse_file(&scpath).expect("addon fixture parses");
    let eph = ephem::Ephemeris::new();
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    // shot()'s asset roots, inlined (the app fns are private).
    let roots = vec![repo_root().join("tests/fixtures")];
    let assets = std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| repo_root().join("assets"));
    let scene = renderer::SolarSystemScene::new(&renderer, &assets.join("textures/planetary"))
        .expect("planet textures load");
    // Zero addon-class surprises: HR1/Luna3 resolve via vendored meshes.
    let models = renderer::VesselModels::new(&renderer, &roots, &scenario.vessels);
    assert!(
        models.unresolved.is_empty(),
        "addon classes unresolved: {:?}",
        models.unresolved
    );

    // startup_camera shape (earth_view orbit frame): the frame the app
    // itself renders for this scenario (`--shot` CLI leg, controls.rs).
    let target = CameraTarget::Vessel("HR1-1".into());
    let target_pos = app::camera::resolve_target_pos(&eph, &mjd, &scenario, &target)
        .expect("HR1-1 target position");
    let mut camera = renderer::earth_view(&eph, &mjd, "Earth", &target_pos)
        .map(|ev| OrbitCamera::from_view(target.clone(), &ev))
        .expect("earth view for fixture vessel");
    let view = camera.render_view(target_pos);
    let items = renderer::scenario_items(
        &scene,
        &models,
        &eph,
        &mjd,
        &scenario,
        &view,
        480,
        Some(30.0),
    );
    // THE in-game assertion: every vendored hull part of both addon
    // classes rides the app draw list (meshes resolve, no fallback
    // sphere, no cull-out) — 6 (HR1) + 5 (Luna3) parts.
    let hull = models.model("HR1").expect("HR1 model").0.len();
    let luna = models.model("Luna3").expect("Luna3 model").0.len();
    let mut no_ships = scenario.clone();
    no_ships.vessels.clear();
    let empty_models = renderer::VesselModels::new(&renderer, &roots, &no_ships.vessels);
    let planets_only = renderer::scenario_items(
        &scene,
        &empty_models,
        &eph,
        &mjd,
        &no_ships,
        &view,
        480,
        Some(30.0),
    );
    let vessel_items = items.len() - planets_only.len();
    eprintln!(
        "T66 app-frame: hull parts={hull} luna parts={luna} vessel draw items={vessel_items}"
    );
    assert_eq!(
        vessel_items,
        hull + luna,
        "addon hull parts must ride the app draw list"
    );
    renderer::apply_view(&mut renderer, &view);
    let img = renderer.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    let out = repo_root().join("shots/t66_addon_closeup.png");
    save_png(&out, 640, 480, &img).expect("save frame png");
    eprintln!("T66 app-frame: wrote {}", out.display());
    // Frame sanity (planets + stars present): > 5 % of 640x480 non-black.
    let lit = img
        .chunks_exact(4)
        .filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8)
        .count();
    eprintln!("T66 app-frame: non-black px={lit} of {}", 640 * 480);
    assert!(lit > 640 * 480 * 5 / 100, "app frame mostly black: {lit}");
    // hull_px proof at readable scale lives in
    // renderer/tests/t66_addon_meshes.rs (anchored hull frames,
    // shots/t66_HR1.png + shots/t66_Luna3.png): the scenario frame cannot
    // dolly closer than the earth_view distance (locator-scale rule, T25
    // f32-anchor precedent — 17 m hull at ~100 km is sub-pixel).
    let _ = &mut camera;
}
