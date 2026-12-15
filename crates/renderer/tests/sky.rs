// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Atmosphere sky pass gate tests (no pixels — the visual proofs live in
//! the capture workflow; this pins the draw/no-draw decision and the item
//! shape). Pattern follows tests/bodies.rs (one live device, skip on
//! adapter absence).

use obcore::{Mjd, Vec3};
use renderer::sky::Atmosphere;
use renderer::{RenderView, Renderer, SolarSystemScene};

/// KSC pad eye (same placement math as the emitters day-gate), 1 m up.
fn pad_view(eph: &ephem::Ephemeris, mjd: &Mjd) -> RenderView {
    let st = physics::bridge::landed_surface_state(eph, "Earth", 28.608, -80.604, 1.0, mjd)
        .expect("pad surface state");
    let eye = renderer::vessel_ecliptic_pos(eph, mjd, "Earth", &st.pos).unwrap();
    let ep = eph.heliocentric("Earth", mjd).unwrap();
    let up = (eye - ep).normalized();
    RenderView {
        eye,
        target: eye + up * 100.0,
        up,
        scale: 1.0 / 200.0,
        near: 0.02,
        far: 600.0,
        fov_y: 45f64.to_radians() as f32,
        sky: true,
        min_dot_px: None,
    }
}

/// Independent sun-elevation sine at the pad (same formula the pass uses).
fn sun_elev(eph: &ephem::Ephemeris, mjd: &Mjd) -> f64 {
    let v = pad_view(eph, mjd);
    let ep = eph.heliocentric("Earth", mjd).unwrap();
    let up = (v.eye - ep).normalized();
    up.dot((Vec3::ZERO - v.eye).normalized())
}

#[test]
fn atmosphere_gates_and_items() {
    let renderer = match Renderer::headless(64, 64) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter: {e}");
            return;
        }
    };
    let scene = SolarSystemScene::new(
        &renderer,
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures/planetary"),
    )
    .unwrap();
    let eph = ephem::Ephemeris::new();
    // dg_launch noon epoch: sun high -> pass active.
    let noon = Mjd(60000.724);
    assert!(
        sun_elev(&eph, &noon) > 0.5,
        "fixture sanity: noon sun is up"
    );
    let view = pad_view(&eph, &noon);
    let a = Atmosphere::new(&renderer, &eph, &noon, &view).expect("noon sky");
    let items = a.items(scene.gpu_sphere(), &view);
    assert_eq!(items.len(), 1);
    assert!(items[0].transparent, "sky must ride the blend pipeline");
    assert!(!items[0].lit, "sky texture is emissive");
    let r = items[0].transform.scale / view.far as f64;
    assert!(
        (0.5..=0.79).contains(&r),
        "dome radius fraction {r} outside depth-safe band"
    );
    // local midnight epoch (MJD 60000.224): elevation deep below the
    // gate -> no items at all (starfield frame stays byte-identical).
    let night = Mjd(60000.224);
    assert!(
        sun_elev(&eph, &night) < -0.16,
        "fixture sanity: night sun is down"
    );
    assert!(
        Atmosphere::new(&renderer, &eph, &night, &pad_view(&eph, &night)).is_none(),
        "night pad view must not draw the sky pass"
    );
    // Low-orbit view (ISS ~360 km): above the fade -> no pass.
    let mut ov = pad_view(&eph, &noon);
    let ep = eph.heliocentric("Earth", &noon).unwrap();
    ov.eye = ep + ov.up * (eph.body("Earth").unwrap().radius + 360_000.0);
    assert!(
        Atmosphere::new(&renderer, &eph, &noon, &ov).is_none(),
        "orbit must fade out"
    );
}
