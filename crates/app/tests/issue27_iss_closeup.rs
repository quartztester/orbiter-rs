// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #27: the f32 close-range view-transform wall. A NATIVE vessel
//! (no addons) sits at the verbatim `upstream_iss.scn` ISS position, i.e.
//! ~1 AU heliocentric; the chase camera is 90 m out (`scale = 1/90`), so the
//! items' absolute render translations are |pos*scale| ~ 1.7e9 units. The
//! pre-fix path cast those absolute numbers to f32 (ulp ~200 units, while a
//! 100 m hull is ~1.1 render units), collapsing the hull to nothing before
//! raster — the t81 finding, delta = 0 px. The fix composes proj*view*model
//! per item in f64 with a SINGLE f32 cast of the final matrix
//! (`Renderer::encode_item`), so the cancellation happens at f64 ulp.
//!
//! Proof: with the locator OFF (`vessel_min_px = None`, `min_dot_px = None`)
//! two 90 m chase cameras must move the true hull pixels by > 2000 px, the
//! hull must cover > 2000 px against an empty scene (the old 0-px failure
//! mode), and the same items re-centred into a studio frame (t81 pattern)
//! must agree the mesh rasterizes. Capability-gated like t81: no adapter ->
//! honest SKIP. No temp dirs needed (no chdir); no literal /tmp.

use obcore::Vec3;
use renderer::{RenderView, Renderer, SolarSystemScene};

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

/// Pixels whose RGB differs between two RGBA frames.
fn diff_px(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x[0] != y[0] || x[1] != y[1] || x[2] != y[2])
        .count()
}

#[test]
fn issue27_iss_hull_true_scale_at_90m_chase_cam() {
    const W: u32 = 640;
    const H: u32 = 480;
    let sc = scn::parse_file(repo_root().join("tests/fixtures/upstream_iss.scn"))
        .expect("upstream_iss.scn parses");
    let mjd = sc.environment.date.expect("scenario date");
    let eph = ephem::Ephemeris::new();

    let mut r = match Renderer::headless(W, H) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };
    eprintln!("adapter: {}", r.adapter_name());
    let scene = SolarSystemScene::new(&r, &assets_dir()).expect("planet textures load");
    let roots = vec![repo_root().join("tests/fixtures")];
    let models = renderer::VesselModels::new(&r, &roots, &sc.vessels);
    assert!(
        !models.unresolved.iter().any(|c| c == "ProjectAlpha_ISS"),
        "ProjectAlpha_ISS must resolve to the real ISS.msh hull: {:?}",
        models.unresolved
    );
    let (parts, radius) = models.model("ProjectAlpha_ISS").expect("class resolves");
    assert!(!parts.is_empty(), "ISS hull has no parts");
    eprintln!("ISS hull: {} parts, radius {radius:.1} m", parts.len());

    // Verbatim scenario position (bridge rule shared with scenario_items).
    let states = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let (_, iss) = states.iter().find(|(n, _)| n == "ISS").expect("ISS state");
    let pos = renderer::vessel_ecliptic_pos(&eph, &mjd, "Earth", &iss.pos).expect("ISS pos");
    eprintln!("ISS heliocentric |pos| = {:.4e} m", pos.norm());
    assert!(
        pos.norm() > 1.4e11 && pos.norm() < 1.5e11,
        "ISS must sit at ~1 AU, got {:.3e}",
        pos.norm()
    );

    // Reproduction of the OLD failure mode, computed (no GPU needed): the
    // absolute render translation f32-quantises far coarser than the hull.
    let scale = 1.0 / 90.0;
    let abs = pos * scale;
    let quant = Vec3::new(
        abs.x as f32 as f64,
        abs.y as f32 as f64,
        abs.z as f32 as f64,
    ) - abs;
    let hull_ru = 2.0 * radius * scale;
    eprintln!(
        "pre-fix wall: |pos*scale| = {:.3e} render units, f32 quantisation {:.1} units, \
         hull extent {hull_ru:.2} units -> hull was {:.0}x under the f32 grid",
        abs.norm(),
        quant.norm(),
        quant.norm() / hull_ru.max(1e-30),
    );
    assert!(
        quant.norm() > 10.0 * hull_ru,
        "documented wall expected: quant {:.1} vs hull {hull_ru:.2}",
        quant.norm()
    );

    // 90 m chase cameras: scale = 1/90 per the T13 rule, near/far in render
    // units; everything beyond ~540 m (Earth, planets, sun) clips away, so
    // the frames show the true-scale vessels on black.
    let chase = |dir: Vec3| RenderView {
        eye: pos + dir.normalized() * 90.0,
        target: pos,
        up: Vec3::Z,
        scale,
        near: 0.02,
        far: 6.0,
        fov_y: 50f64.to_radians() as f32,
        sky: false,
        min_dot_px: None,
    };
    let view_a = chase(Vec3::new(1.0, 0.3, 0.7));
    let view_b = chase(Vec3::new(-0.6, 1.0, 0.2));

    // True scale: locator OFF everywhere.
    let items_a = renderer::scenario_items(&scene, &models, &eph, &mjd, &sc, &view_a, H, None);
    let items_b = renderer::scenario_items(&scene, &models, &eph, &mjd, &sc, &view_b, H, None);
    renderer::apply_view(&mut r, &view_a);
    let img_a = r.render_items(&items_a, [0.0, 0.0, 0.0, 1.0]);
    renderer::apply_view(&mut r, &view_b);
    let img_b = r.render_items(&items_b, [0.0, 0.0, 0.0, 1.0]);

    // Empty-scene baseline (planets only, clipped -> black): the old 0-px
    // close-range hull made this delta ~0.
    let mut no_ships = sc.clone();
    no_ships.vessels.clear();
    let empty_models = renderer::VesselModels::new(&r, &roots, &no_ships.vessels);
    let planets_only = renderer::scenario_items(
        &scene,
        &empty_models,
        &eph,
        &mjd,
        &no_ships,
        &view_a,
        H,
        None,
    );
    renderer::apply_view(&mut r, &view_a);
    let img_empty = r.render_items(&planets_only, [0.0, 0.0, 0.0, 1.0]);

    let hull_px_a = diff_px(&img_a, &img_empty);
    let hull_px_b = diff_px(&img_b, &img_empty);
    let delta_ab = diff_px(&img_a, &img_b);
    eprintln!(
        "issue#27 chase-cam deltas: hull_px(A vs empty)={hull_px_a}, \
               hull_px(B vs empty)={hull_px_b}, delta(A vs B)={delta_ab}"
    );
    // shots/ is gitignored — CI checkouts lack it.
    std::fs::create_dir_all(repo_root().join("shots")).expect("mkdir shots");
    for (name, img) in [("a", &img_a), ("b", &img_b)] {
        renderer::save_png(
            &repo_root().join(format!("shots/issue27_iss_closeup_{name}.png")),
            W,
            H,
            img,
        )
        .expect("save png");
    }

    // (a) same items, studio frame (t81 re-centre pattern): proves the mesh
    // itself rasterizes and the harness is not measuring background noise.
    let c = items_a[planets_only.len()].transform.translation;
    let k = 0.7 / items_a[planets_only.len()].transform.scale;
    let hull: Vec<renderer::DrawItem> = items_a[planets_only.len()..]
        .iter()
        .map(|it| renderer::DrawItem {
            mesh: it.mesh,
            transform: renderer::ModelTransform {
                rotation: it.transform.rotation,
                translation: (it.transform.translation - c) * k,
                scale: it.transform.scale * k,
            },
            albedo: it.albedo,
            textures: it.textures,
            light_dir: it.light_dir,
            lit: it.lit,
            light_override: it.light_override,
            transparent: it.transparent,
            dome: it.dome,
        })
        .collect();
    let studio = RenderView {
        eye: Vec3::new(45.0, 35.0, 70.0),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::new(0.0, 1.0, 0.0),
        scale: 1.0,
        near: 0.5,
        far: 500.0,
        fov_y: 0.7,
        sky: false,
        min_dot_px: None,
    };
    renderer::apply_view(&mut r, &studio);
    let img_studio = r.render_items(&hull, [0.0, 0.0, 0.0, 1.0]);
    let img_studio_empty = r.render_items(&[], [0.0, 0.0, 0.0, 1.0]);
    let studio_px = diff_px(&img_studio, &img_studio_empty);
    eprintln!("issue#27 studio-frame hull px = {studio_px}");

    // ACCEPTANCE: true hull geometry, locator off, moves > 2000 px between
    // two 90 m chase cams at the real ISS position; and it no longer draws
    // 0 px at close range.
    assert!(
        hull_px_a > 2000,
        "close-range hull must cover pixels (old failure mode was 0 px): {hull_px_a}"
    );
    assert!(hull_px_b > 2000, "chase cam B hull px {hull_px_b} <= 2000");
    assert!(
        delta_ab > 2000,
        "issue #27 acceptance: hull changed {delta_ab} px between 90 m chase cams, want > 2000"
    );
    assert!(
        studio_px > 2000,
        "studio-frame reference render degenerate: {studio_px} px"
    );
}
