// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! dg_launch playability: a full-throttle DG must LEAVE the pad — in
//! physics (surface position integrates; pitch-up nets thrust against the
//! ground normal and altitude climbs) AND on screen (the drawn hull's
//! transform follows the live sim, not the scenario-seeded snapshot).
//!
//! Suite-hole this closes: every older playability assertion keyed on Δv /
//! attitude, so a vessel whose POSITION never reached the renderer could
//! accumulate velocity forever with the launch pad dead-centre in frame —
//! the shipped-build bug (captures dg_5/dg_120/dg_290: thr 100 %, vel
//! 0.408->0.767 km/s, alt pinned at 0.0 km, pad still in frame at 290).

use obcore::{Mat3, Vec3};

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .to_path_buf()
}

/// GPU legs skip like `t81_app_addon_hull` (no adapter -> early return).
fn headless_renderer() -> Option<renderer::Renderer> {
    match renderer::Renderer::headless(64, 64) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

/// Measured DG numbers from the class engine table (app::class_engine_table).
const DG_EMPTY_KG: f64 = 4_461.0;
const DG_FUEL_KG: f64 = 21_000.0;
const DG_THRUST_N: f64 = 300.0e3;

/// Boot dg_launch.scn through the app's own path: seed_sims + the real
/// apply_engine_specs (no hand-copied numbers).
fn booted(
    models: &renderer::VesselModels,
) -> (
    scn::Scenario,
    ephem::Ephemeris,
    obcore::Mjd,
    Vec<(String, physics::VesselSim)>,
) {
    let scenario =
        scn::parse_file(&repo_root().join("scenarios/dg_launch.scn")).expect("dg_launch parses");
    let eph = ephem::Ephemeris::new();
    let mjd = scenario.environment.date.expect("scenario date");
    let mut sims = app::app::seed_sims(&scenario, &eph, &mjd);
    app::app::apply_engine_specs(&mut sims, &scenario, models, &[]);
    (scenario, eph, mjd, sims)
}

/// DeltaGlider must draw as the real hull, never the fallback: the `DG-S`
/// class resolves to a parsed mesh (the fallback path is a 1-part unit
/// sphere, the vendored DeltaGlider mesh buckets into dozens of parts with
/// a ~9 m bounding radius), and the GC-format `DeltaGlider.cfg` being
/// ignored by the class scan must not break that.
#[test]
fn dg_class_resolves_to_real_hull_not_fallback() {
    let Some(_r) = headless_renderer() else {
        return;
    };
    let renderer = _r;
    let scenario =
        scn::parse_file(&repo_root().join("scenarios/dg_launch.scn")).expect("dg_launch parses");
    let models = renderer::VesselModels::new(&renderer, &app::app::meshes_dir(), &scenario.vessels);
    assert!(
        !models.unresolved.iter().any(|c| c == "DG-S"),
        "DG-S must never land unresolved: {:?}",
        models.unresolved
    );
    let (parts, radius) = models.model("DG-S").expect("DG-S class resolves");
    println!("dg mesh: parts={} radius={radius:.1} m", parts.len());
    assert!(
        parts.len() > 4,
        "real hull expected (many texture buckets), got {} parts",
        parts.len()
    );
    assert!(
        radius > 4.0 && radius < 25.0,
        "DG hull radius must be hull-sized (~9 m), got {radius:.1} m"
    );
    let textured = parts.iter().filter(|p| p.textures.is_some()).count();
    println!("dg textures resolved on {textured}/{} parts", parts.len());
}

/// THE regression: after a full-throttle ground slide the DRAWN hull
/// position (scenario_items transform) must equal where the SIM says the
/// vessel is — the frozen-pad bug lived exactly here: `scenario_items`
/// re-derived the bridge snapshot every frame, so a vessel could integrate
/// kilometres of tangential motion while its hull (and the chase camera)
/// stayed at the pad.
#[test]
fn dg_slide_moves_drawn_hull_and_mass_threads() {
    let Some(renderer) = headless_renderer() else {
        return;
    };
    let scenario0 =
        scn::parse_file(&repo_root().join("scenarios/dg_launch.scn")).expect("dg_launch parses");
    let models =
        renderer::VesselModels::new(&renderer, &app::app::meshes_dir(), &scenario0.vessels);
    let (scenario, eph, mjd, mut sims) = booted(&models);
    let (_, sim) = sims.iter_mut().find(|(n, _)| n == "DG1").unwrap();

    // C) mass threading: the class table (not the 10 t default) must sit in
    // the sim `apply_engine_specs` just wired.
    let (mass, fuel, thrust) = (sim.config.mass, sim.fuel, sim.config.thrust_n);
    println!("dg mass wiring: total={mass:.0} kg fuel={fuel:.0} kg thrust={thrust:.0} N");
    assert!(
        (mass - (DG_EMPTY_KG + DG_FUEL_KG)).abs() < 1.0,
        "DG total mass must thread to {:.0} kg, got {mass:.0}",
        DG_EMPTY_KG + DG_FUEL_KG
    );
    assert!((thrust - DG_THRUST_N).abs() < 1.0, "thrust {thrust:.0} N");

    // Pad pose seeded (HEADING frame, not identity): nose is level, +Y up.
    let up = sim.state.pos.normalized();
    let nose = sim.att().to_mat3() * Vec3::Z;
    assert!(
        nose.dot(up).abs() < 1e-6,
        "seeded DG nose must start level on the pad (got pitch {:.1} deg)",
        nose.dot(up).to_degrees()
    );

    // A) ground slide: full throttle 90 s, thrust level (no pitch-up):
    // surface position MUST integrate (the clamp keeps alt ~0, tangential
    // motion is free — friction off).
    let pos0 = sim.state.pos;
    let v0 = sim.state.vel.norm();
    let mut nominal: Vec<(String, f64)> = sims
        .iter()
        .map(|(n, s)| (n.clone(), s.config.thrust_n))
        .collect();
    let addons = orbitersdk_shim::registry::AddonRegistry::default();
    for _ in 0..90 {
        app::app::step_addon_sims(
            &mut sims,
            &mut Vec::new(),
            &mut nominal,
            &addons,
            Some("DG1"),
            1.0,
            1.0,
            59000.0,
        );
    }
    let sim = &sims.iter().find(|(n, _)| n == "DG1").unwrap().1;
    let slide = (sim.state.pos - pos0).norm();
    let alt = sim.state.pos.norm() - sim.primary.radius;
    println!(
        "dg slide: {:.1} km in 90 s, |v|={:.0} m/s, alt={alt:.2} m",
        slide / 1e3,
        sim.state.vel.norm()
    );
    assert!(
        slide > 1.0e3,
        "surface position must integrate: slid only {slide:.1} m in 90 s at full throttle"
    );
    assert!(
        alt.abs() < 1.0,
        "level thrust must keep a grounded clamp: alt {alt:.2} m"
    );
    // mass actually moved the needle: Δv over the burn must match the
    // Tsiolkovsky rocket equation for Isp 300 s (the 10 t default config
    // would burn out 1 t of fuel in <10 s and read 3x-high / fuel-starved).
    let dv = sim.state.vel.norm() - v0;
    let m0 = DG_EMPTY_KG + DG_FUEL_KG;
    let g0 = 9.80665_f64;
    let m1 = m0 - DG_THRUST_N / (300.0 * g0) * 90.0;
    let dv_exp = 300.0 * g0 * (m0 / m1).ln();
    println!("dg dv check: measured {dv:.0} m/s vs rocket-eq {dv_exp:.0} m/s");
    assert!(
        (dv - dv_exp).abs() / dv_exp < 0.15,
        "measured dv {dv:.0} m/s must match Tsiolkovsky {dv_exp:.0} m/s \
         (a 3x-high reading means the 10 t default mass is back)"
    );

    // Drawn hull follows the SIM: same frame, static draw vs live draw —
    // the DG translation must move with the sim position.
    let target = app::camera::CameraTarget::Vessel("DG1".into());
    let tp = app::camera::resolve_target_pos(&eph, &mjd, &scenario, &target).unwrap();
    let ev = renderer::earth_view(&eph, &mjd, "Earth", &tp).unwrap();
    let camera = app::camera::OrbitCamera::from_view(target, &ev);
    let view = camera.render_view(tp);
    let scene = renderer::SolarSystemScene::new(
        &renderer,
        &repo_root().join("assets").join("textures/planetary"),
    )
    .expect("planet textures");
    let dg_items = |live: &[(String, obcore::BodyState)]| {
        let items = renderer::scenario_items_live(
            &scene, &models, &eph, &mjd, &scenario, &view, 360, None, live,
        );
        // the DG's parts all share one translation; planets differ — take
        // every translation and let the delta speak.
        items
            .iter()
            .map(|i| i.transform.translation)
            .collect::<Vec<_>>()
    };
    let live = vec![("DG1".to_string(), sim.state)];
    let static_t = dg_items(&[]);
    let live_t = dg_items(&live);
    assert_eq!(static_t.len(), live_t.len());
    let moved: Vec<f64> = static_t
        .iter()
        .zip(&live_t)
        .filter_map(|(a, b)| {
            let d = (*a - *b).norm();
            (d > 1e-12).then_some(d / view.scale)
        })
        .collect();
    assert!(
        !moved.is_empty(),
        "live sim state must move drawn hull parts"
    );
    let d_min = moved.iter().fold(f64::INFINITY, |a, &b| a.min(b));
    let d_max = moved.iter().fold(0.0_f64, |a, &b| a.max(b));
    println!(
        "drawn hull live-offset: min={d_min:.0} m max={d_max:.0} m vs sim slide {:.0} m",
        slide
    );
    // every shifted part shifted by the SAME hull offset (rigid), and that
    // offset IS the sim-vs-bridge position gap (chord, metres).
    let bridge_gap = {
        let st = physics::bridge::initial_states(&scenario, &eph.system, &mjd)
            .into_iter()
            .find(|(n, _)| n == "DG1")
            .unwrap()
            .1;
        (sim.state.pos - st.pos).norm()
    };
    assert!(
        (d_max - bridge_gap).abs() / bridge_gap.max(1.0) < 0.05,
        "drawn offset {d_max:.0} m must equal the sim-vs-bridge gap {bridge_gap:.0} m"
    );
    assert!(
        d_min > bridge_gap * 0.95,
        "all hull parts must follow together"
    );
    assert!(
        bridge_gap > 1.0e3,
        "after the slide the sim and the bridge snapshot must be kilometres apart"
    );

    // B) takeoff: pitch the nose to 70 deg and keep the burn. The
    // unilateral ground normal nets against the thrust vertical component
    // (release at T*sin(pitch)/m > g; DG T/W = 1.196 -> clears at ~57 deg),
    // then altitude must climb.
    let (_, sim) = sims.iter_mut().find(|(n, _)| n == "DG1").unwrap();
    let pitch = 70f64.to_radians();
    let m_new = sim.att().to_mat3() * Mat3::rotation_x(-pitch);
    sim.state.quat = Some(physics::vessel::quat_from_rot(m_new));
    let mut alts = Vec::new();
    for k in 1..=60 {
        app::app::step_addon_sims(
            &mut sims,
            &mut Vec::new(),
            &mut nominal,
            &addons,
            Some("DG1"),
            1.0,
            1.0,
            59000.0,
        );
        if k % 20 == 0 {
            let s = &sims.iter().find(|(n, _)| n == "DG1").unwrap().1;
            let a = s.state.pos.norm() - s.primary.radius;
            println!("dg climb: t+{k} s alt={a:.0} m");
            alts.push(a);
        }
    }
    assert!(
        alts[0] > 100.0,
        "70 deg pitch at full throttle must climb off the pad: alt(20 s)={:.0} m",
        alts[0]
    );
    assert!(
        alts[0] < alts[1] && alts[1] < alts[2],
        "altitude must keep climbing: {alts:?}"
    );

    // Honesty gate on the physics itself: a 30 deg pitch (T*sin30/m = 5.9 <
    // g) must NOT lift off — the clamp nets the normal force.
    let mut sims = {
        let mut sims = app::app::seed_sims(&scenario, &eph, &mjd);
        app::app::apply_engine_specs(&mut sims, &scenario, &models, &[]);
        let (_, sim) = sims.iter_mut().find(|(n, _)| n == "DG1").unwrap();
        let m_new = sim.att().to_mat3() * Mat3::rotation_x(-30f64.to_radians());
        sim.state.quat = Some(physics::vessel::quat_from_rot(m_new));
        sims
    };
    let mut nominal: Vec<(String, f64)> = sims
        .iter()
        .map(|(n, s)| (n.clone(), s.config.thrust_n))
        .collect();
    for _ in 0..30 {
        app::app::step_addon_sims(
            &mut sims,
            &mut Vec::new(),
            &mut nominal,
            &addons,
            Some("DG1"),
            1.0,
            1.0,
            59000.0,
        );
    }
    let s = &sims.iter().find(|(n, _)| n == "DG1").unwrap().1;
    let alt = s.state.pos.norm() - s.primary.radius;
    println!("dg 30-deg pitch after 30 s: alt={alt:.2} m (must stay clamped)");
    assert!(
        alt < 1.0,
        "T*sin(30)/m < g must NOT lift off (unilateral normal not netted): {alt:.2} m"
    );
}
