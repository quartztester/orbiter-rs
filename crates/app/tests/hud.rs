// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! HUD summary tests: exact names/counts from the verbatim upstream ISS
//! fixture, plus fps EMA behaviour.

use app::hud::{self, Hud, FPS_ALPHA};

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

#[test]
fn summary_of_upstream_iss_fixture_is_exact() {
    let sc = scn::parse_file(fixture("upstream_iss.scn")).expect("fixture parses");
    let eph = ephem::Ephemeris::new();
    let s = hud::summarize("upstream_iss", &sc, &eph);
    assert_eq!(s.name, "upstream_iss");
    // vessel names, verbatim and in scenario order
    let vessel_names: Vec<&str> = sc.vessels.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(s.vessels, vessel_names, "vessel names verbatim");
    assert!(
        s.vessels.iter().any(|v| v == "ISS"),
        "ISS fixture must carry the ISS vessel, got {:?}",
        s.vessels
    );
    // focus ship matches the scenario's Focus/Ship line, when present
    assert_eq!(
        s.focus,
        sc.focus.as_ref().and_then(|f| f.ship.clone()),
        "focus matches scenario"
    );
    // body count equals the registry size, exactly
    assert_eq!(s.body_count, eph.system.bodies.len());
    assert!(s.body_count >= 11, "Sol registry, got {}", s.body_count);
    // lines render without panic and mention the key facts
    let hud = Hud::new(s.clone());
    let text = hud.lines().join(" / ");
    assert!(text.contains("upstream_iss"));
    assert!(text.contains(&format!("bodies {}", s.body_count)));
}

#[test]
fn fps_ema_converges_and_ignores_bad_dt() {
    let sc = scn::parse_file(fixture("upstream_iss.scn")).expect("fixture parses");
    let eph = ephem::Ephemeris::new();
    let mut h = Hud::new(hud::summarize("x", &sc, &eph));
    for dt in [0.0, -1.0, f64::NAN] {
        h.frame(dt);
        assert_eq!(h.fps, 0.0, "bad dt {dt} must not touch fps");
    }
    for _ in 0..200 {
        h.frame(0.01); // steady 100 fps
    }
    assert!((h.fps - 100.0).abs() < 0.05, "EMA converged: {}", h.fps);
    h.frame(0.02); // one 50 fps frame nudges by alpha*(50-100)
    let expect = h.fps - FPS_ALPHA * (h.fps - 50.0);
    h.frame(0.02);
    assert!((h.fps - expect).abs() < 1e-9, "EMA recurrence exact");
}

/// T20b: exact HUD strings for the upstream ISS fixture — name/focus/fps,
/// bodies+vessels, and the alt/vel/warp line fed by the bridge state
/// step-through seeding app.rs uses (no window, pure data).
#[test]
fn hud_lines_are_exact_for_upstream_iss_fixture() {
    let sc = scn::parse_file(fixture("upstream_iss.scn")).expect("fixture parses");
    let eph = ephem::Ephemeris::new();
    let s = hud::summarize("upstream_iss", &sc, &eph);
    let focus = s.focus.clone().expect("ISS fixture declares a focus ship");
    // Seed alt/vel exactly like app.rs draw_frame: bridge initial state of
    // the focus vessel, altitude above its primary's surface.
    let mjd = sc.environment.date.unwrap_or(obcore::Mjd::new(51545.0));
    let states = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let (name, st) = states
        .iter()
        .find(|(n, _)| *n == focus)
        .expect("focus vessel has a bridge state");
    let vessel = sc.vessels.iter().find(|v| v.name == *name).unwrap();
    let base = physics::bridge::primary_body(vessel, physics::bridge::focus_body(&sc).as_deref());
    let radius = eph.body(base).expect("base body in registry").radius;
    let alt_km = (st.distance() - radius) / 1.0e3;
    let speed_km_s = st.speed() / 1.0e3;

    let mut h = Hud::new(s.clone());
    h.focused = Some(focus.clone());
    h.alt_km = Some(alt_km);
    h.speed_km_s = Some(speed_km_s);
    h.frame(0.1); // one 100 ms frame from fps 0: EMA = 0.1 * 10 = 1
    let lines = h.lines();
    // T20 sibling may append flight/KEY_HELP lines; the first three are ours.
    assert!(lines.len() >= 3);
    assert_eq!(lines[0], format!("upstream_iss | focus {focus} | fps 1"));
    assert_eq!(
        lines[1],
        format!(
            "bodies {} | vessels [{}]",
            eph.system.bodies.len(),
            s.vessels.join(", ")
        )
    );
    assert_eq!(
        lines[2],
        format!("alt {alt_km:.1} km | vel {speed_km_s:.3} km/s | warp 1x")
    );
    // ISS sanity: LEO altitude + orbital speed in the right ballpark, and
    // warp shows in the same line.
    assert!(alt_km > 300.0 && alt_km < 500.0, "ISS LEO alt km: {alt_km}");
    assert!(
        speed_km_s > 7.0 && speed_km_s < 8.0,
        "ISS speed km/s: {speed_km_s}"
    );
    h.warp = 64.0;
    h.alt_km = None;
    h.speed_km_s = None;
    assert_eq!(h.lines()[2], "alt - km | vel - km/s | warp 64x");
}
