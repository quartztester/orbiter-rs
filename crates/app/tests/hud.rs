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
