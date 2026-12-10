// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Golden tests: fixtures in the workspace root tests/fixtures/ are the spec.
//! body_sample.cfg is a legacy-format Body.cfg reconstructed from upstream
//! constants (shortcut: becomes golden when a real 2016 Body.cfg lands);
//! earth_gc.atm.cfg is byte-identical to upstream Config/GC/Earth.atm.cfg.

use planetary::{atm, bodycfg, sol, BodyError};

fn fixture(name: &str) -> String {
    let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// --- (a) body_sample.cfg golden values ---------------------------------------

#[test]
fn golden_body_sample() {
    let bodies = bodycfg::parse_str(&fixture("body_sample.cfg")).expect("parse");
    assert_eq!(bodies.len(), 10);

    let sun = bodies.iter().find(|b| b.name == "Sun").unwrap();
    assert_eq!(sun.radius, Some(6.96e8));
    // mu transcribed from Sun.cfg Mass * G; matches registry exactly.
    assert_eq!(sun.mu, Some(sol::sol().lookup("Sun").unwrap().mu));
    assert_eq!(sun.parent, None);

    let earth = bodies.iter().find(|b| b.name == "Earth").unwrap();
    assert_eq!(earth.radius, Some(6.37101e6));
    assert_eq!(earth.mu, Some(3.986004418e14));
    assert_eq!(earth.rot_period, Some(86164.10132));
    assert_eq!(earth.obliquity, Some(0.4090928023));
    assert_eq!(earth.atm_radius, Some(6.571e6));
    assert_eq!(earth.mesh.as_deref(), Some("earth_m.tls"));
    assert_eq!(earth.clouds_tex.as_deref(), Some("cmod_earth_clouds.tga"));
    assert_eq!(earth.albedo_tex.as_deref(), Some("cmod_earth.tga"));

    let luna = bodies.iter().find(|b| b.name == "Luna").unwrap();
    assert_eq!(luna.parent.as_deref(), Some("Earth"));
    // Venus retrograde rotation must survive as a signed value.
    let venus = bodies.iter().find(|b| b.name == "Venus").unwrap();
    assert!(venus.rot_period.unwrap() < 0.0);
}

// --- (d) unknown keys preserved ----------------------------------------------

#[test]
fn unknown_keys_preserved() {
    let bodies = bodycfg::parse_str(&fixture("body_sample.cfg")).expect("parse");
    let earth = bodies.iter().find(|b| b.name == "Earth").unwrap();
    assert_eq!(
        earth.unknown,
        vec![("TerrainSpec".to_string(), "0.5 2.0".to_string())]
    );

    // nested blocks inside a body are preserved verbatim, order intact
    let src = "BEGIN_BODY Foo\nRadius = 1.0\nBEGIN_LAYER low\nbase = 0\nEND_LAYER\nEND_BODY\n";
    let b = &bodycfg::parse_str(src).unwrap()[0];
    assert_eq!(b.blocks[0].0, "LAYER");
    assert_eq!(b.blocks[0].1, vec![("base".to_string(), "0".to_string())]);
}

#[test]
fn body_error_cases() {
    assert_eq!(
        bodycfg::parse_str("BEGIN_BODY A\nRadius = xyz\nEND_BODY").unwrap_err(),
        BodyError::BadNumber {
            key: "Radius".into(),
            line: 2,
            value: "xyz".into()
        }
    );
    assert!(matches!(
        bodycfg::parse_str("BEGIN_BODY A\nRadius = 1"),
        Err(BodyError::Unclosed { .. })
    ));
    assert!(matches!(
        bodycfg::parse_str("BEGIN_BODY A\nEND_BODY\nBEGIN_BODY A\nEND_BODY"),
        Err(BodyError::Duplicate { .. })
    ));
    assert!(matches!(
        bodycfg::parse_str("END_BODY"),
        Err(BodyError::StrayEnd { .. })
    ));
    assert!(matches!(
        bodycfg::parse_str("Radius = 1\n"),
        Err(BodyError::NestedAtTopLevel { .. })
    ));
    // parse_file round-trips the same fixture
    let path = format!(
        "{}/../../tests/fixtures/body_sample.cfg",
        env!("CARGO_MANIFEST_DIR")
    );
    assert_eq!(bodycfg::parse_file(&path).unwrap().len(), 10);
}

// --- (b) sol() sanity ----------------------------------------------------------

#[test]
fn sol_registry() {
    let sys = sol::sol();

    let earth = sys.lookup("Earth").unwrap();
    let rel = (earth.mu - 3.986004418e14).abs() / 3.986004418e14;
    assert!(rel < 1e-6, "Earth mu rel err {rel}");
    assert!((earth.radius - 6.371e6).abs() / 6.371e6 < 1e-3);

    // case-insensitive lookup + legacy alias
    assert_eq!(sys.lookup("eArTh").unwrap().name, "Earth");
    let luna = sys.lookup("luna").unwrap();
    assert_eq!(luna.name, "Moon");
    assert_eq!(luna.parent, Some("Earth"));
    assert_eq!(sys.lookup("MOON").unwrap().name, "Moon");
    assert!(sys.lookup("Counter-Earth").is_none());

    // parent/child structure
    assert_eq!(sys.children("Sun").len(), 8); // 8 planets
    assert_eq!(sys.children("Jupiter").len(), 4); // Galileans
    assert_eq!(sys.children("Moon").len(), 0);
    assert_eq!(sys.lookup("Sun").unwrap().parent, None);
}

// --- (e) circular_orbit_period LEO sanity --------------------------------------

#[test]
fn circular_orbit_period_leo() {
    let sys = sol::sol();
    let earth = sys.lookup("Earth").unwrap();
    let t = sol::circular_orbit_period(earth, 400e3); // typical LEO
                                                      // 400 km circular: ~92.4 min
    assert!((t / 60.0 - 92.4).abs() < 2.0, "LEO period {t:.1} s");
    // sanity: higher orbit is slower, Kepler III (T^2 ∝ a^3)
    let t2 = sol::circular_orbit_period(earth, 35786e3); // GEO
    let ratio = (t2 / t).powi(2);
    let aratio = ((earth.radius + 35786e3) / (earth.radius + 400e3)).powi(3);
    assert!((ratio - aratio).abs() / aratio < 1e-12);
}

// --- (c) verbatim atm fixture ----------------------------------------------------

#[test]
fn atm_golden_earth() {
    let a = atm::parse_str(&fixture("earth_gc.atm.cfg")).expect("parse atm");

    // byte-identical copy of upstream Config/GC/Earth.atm.cfg
    assert_eq!(a.entries.len(), 83);
    assert_eq!(a.get("Shader"), Some(&atm::AtmValue::Text("Earth".into())));
    assert_eq!(a.get("Planet"), Some(&atm::AtmValue::Text("Earth".into())));
    assert_eq!(a.number("OrbitAlt"), Some(250000.0));
    assert_eq!(a.number("Srf_RPwr"), Some(3.968));
    assert_eq!(a.number("Hig_Aux5"), Some(0.370602));
    // multi-token values stay raw text, order preserved
    assert_eq!(
        a.get("zcolor"),
        Some(&atm::AtmValue::Text("1 1 0.6".into()))
    );
    assert_eq!(a.entries.first().unwrap().key, "Shader");
    assert_eq!(a.entries.last().unwrap().key, "Hig_Aux5");

    // nested-block support (not in the shipped file, forward-compatible path)
    let nested = atm::parse_str("K = 1\nBEGIN_SUB\nJ = 2\nEND_SUB\n").unwrap();
    match nested.get("SUB") {
        Some(atm::AtmValue::Block(entries)) => {
            assert_eq!(entries[0].key, "J");
            assert_eq!(entries[0].value.as_number(), Some(2.0));
        }
        other => panic!("expected block, got {other:?}"),
    }
    assert!(matches!(
        atm::parse_str("END_ORPHAN"),
        Err(BodyError::StrayEnd { .. })
    ));
    assert!(matches!(
        atm::parse_str("BEGIN_A\nK = 1"),
        Err(BodyError::Unclosed { .. })
    ));
}
