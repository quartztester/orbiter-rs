// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Golden tests: fixtures in the workspace root tests/fixtures/ are the spec.

use obcore::Mjd;
use scn::{DescKind, ScnError};

fn fixture(name: &str) -> String {
    let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// --- (1) golden: solar_system.scn ---------------------------------------------

#[test]
fn golden_solar_system() {
    let sc = scn::parse_str(&fixture("solar_system.scn")).expect("parse");

    // Environment: values transcribed from tests/fixtures/solar_system.scn.
    assert_eq!(sc.environment.system.as_deref(), Some("Sol"));
    assert_eq!(sc.environment.date, Some(Mjd(57492.6690198077)));
    assert_eq!(sc.environment.script.as_deref(), Some("solsys2016"));
    assert_eq!(sc.environment.help, None);

    // Focus
    assert_eq!(sc.focus.as_ref().unwrap().ship.as_deref(), Some("GL-01S"));

    // Description: BEGIN_HYPERDESC block
    let d = sc.description.as_ref().unwrap();
    assert_eq!(d.kind, DescKind::HyperText);
    assert!(d.text.contains("<h1>The Solar System</h1>"));

    // Vessels: exactly one legacy entry `GL-01S:DG-S`
    assert_eq!(sc.vessels.len(), 1);
    let v = &sc.vessels[0];
    assert_eq!(v.name, "GL-01S");
    assert_eq!(v.class_name.as_deref(), Some("DG-S"));
    assert_eq!(
        v.status.as_ref().unwrap().text.as_deref(),
        Some("Landed Earth")
    );
    assert!(!v.star && !v.surface);
    assert!(v.navmode.is_none());

    // Legacy keys scn does not model are preserved verbatim, in file order.
    let keys: Vec<&str> = v.unknown.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "POS",
            "HEADING",
            "ALT",
            "AROT",
            "RCSMODE",
            "AFCMODE",
            "PRPLEVEL",
            "NAVFREQ",
            "XPDR",
            "HOVERHOLD",
            "GEAR",
            "AAP",
            "PSNGR",
            "PANELCOL",
            "TANKCONFIG"
        ]
    );
    assert_eq!(
        v.unknown[0],
        ("POS".into(), "-80.6825940 28.5969240".into())
    );
    assert_eq!(
        v.unknown[6],
        ("PRPLEVEL".into(), "0:0.995000 1:1.000000 2:1.000000".into())
    );

    // Unmodelled top-level blocks kept raw, in order (MFD Left/Right disambiguated by arg).
    let names: Vec<(&str, Option<&str>)> = sc
        .extra_blocks
        .iter()
        .map(|b| (b.name.as_str(), b.arg.as_deref()))
        .collect();
    assert_eq!(
        names,
        [
            ("CAMERA", None),
            ("HUD", None),
            ("MFD", Some("Left")),
            ("MFD", Some("Right")),
            ("VC", None),
            ("ExtMFD", None),
        ]
    );
    assert_eq!(
        sc.extra_blocks[0].lines,
        [
            "TARGET Mercury",
            "MODE Extern",
            "POS 33.480000 -20.710000 -17.220000",
            "TRACKMODE TargetRelative",
            "FOV 50.00"
        ]
    );
}

// --- (2) earth_views.scn -------------------------------------------------------

#[test]
fn golden_earth_views() {
    let sc = scn::parse_str(&fixture("earth_views.scn")).expect("parse");

    assert_eq!(sc.environment.date, Some(Mjd(57451.2987058334)));
    assert_eq!(sc.environment.script.as_deref(), Some("earthview2016"));
    assert_eq!(
        sc.environment.help.as_deref(),
        Some("Default\\Earthview2016,Index")
    );

    let d = sc.description.as_ref().unwrap();
    assert_eq!(d.kind, DescKind::Plain);
    assert!(d.text.starts_with("Earth views 2016"));
    assert!(d.text.contains("free space on your hard drive!"));

    assert_eq!(sc.vessels.len(), 1);
    assert_eq!(sc.vessels[0].name, "GL-01S");
    assert_eq!(sc.vessels[0].class_name.as_deref(), Some("DG-S"));
    // Same 15 legacy keys as solar_system (field order of AAP/PSNGR differs — order kept from file)
    assert_eq!(sc.vessels[0].unknown.len(), 15);

    // BEGIN_URLDESC line kept as the description? No: it is a separate block kind.
    // DESC wins for `description` (last wins), URLDESC content is not silently lost
    // only if DESC absent — here plain DESC is the spec.
    assert_eq!(sc.focus.as_ref().unwrap().ship.as_deref(), Some("GL-01S"));
}

#[test]
fn parse_file_matches_parse_str() {
    let text = fixture("earth_views.scn");
    let a = scn::parse_str(&text).unwrap();
    let b = scn::parse_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/earth_views.scn"
    ))
    .unwrap();
    assert_eq!(a, b);
}

// --- (3) structural errors ------------------------------------------------------

#[test]
fn unclosed_block_errors() {
    // unclosed BEGIN_ENVIRONMENT
    let e = scn::parse_str("BEGIN_ENVIRONMENT\n  System Sol\n").unwrap_err();
    assert_eq!(
        e,
        ScnError::Unclosed {
            block: "BEGIN_ENVIRONMENT".into(),
            line: 1
        }
    );
    // unclosed vessel brace block
    let e = scn::parse_str("BEGIN_SHIPS\nX:Y\n  STATUS\n  {\n    Pos 0 0 0\n")
        .map(|_| ())
        .expect_err("unclosed brace must fail");
    assert!(matches!(e, ScnError::Unclosed { .. }), "{e}");
    // stray END at top level
    let e = scn::parse_str("END\n").unwrap_err();
    assert!(matches!(e, ScnError::StrayEnd { line: 1 }), "{e}");
    // duplicate top-level block
    let e =
        scn::parse_str("BEGIN_ENVIRONMENT\nEND_ENVIRONMENT\nBEGIN_ENVIRONMENT\nEND_ENVIRONMENT")
            .map(|_| ())
            .unwrap_err();
    assert!(matches!(e, ScnError::Duplicate { .. }), "{e}");
}

// --- (4) case-insensitivity -------------------------------------------------------

#[test]
fn keywords_are_case_insensitive() {
    let sc = scn::parse_str(
        "begin_environment\n\
         \x20 system Sol\n\
         \x20 date MJD 57000.25\n\
         End_Environment\n\
         BEGIN_VESSEL Probe\n\
         \x20 ClassName Base\n\
         \x20 STATUS\n\x20 {\n\x20\x20 base_altitude 500.0\n\x20 }\n\
         \x20 NAVMODE 2\n\
         \x20 FUEL\n\
         \x20 \x20 {\n Prop 0 0.5\n TANK 1 0.25\n }\n\
         end\n",
    )
    .expect("parse");
    assert_eq!(sc.environment.system.as_deref(), Some("Sol"));
    assert_eq!(sc.environment.date, Some(Mjd(57000.25)));
    assert_eq!(sc.vessels.len(), 1);
    let v = &sc.vessels[0];
    assert_eq!(v.name, "Probe");
    assert_eq!(v.class_name.as_deref(), Some("Base"));
    assert_eq!(v.navmode, Some(2));
    let st = v.status.as_ref().unwrap();
    assert!(st
        .fields
        .iter()
        .any(|(k, val)| k == "base_altitude" && val == "500.0"));
    let fuel = v.fuel.as_ref().unwrap();
    assert_eq!(fuel.propellant, [(0, 0.5)]);
    assert_eq!(fuel.tanks, [(1, 0.25)]);
}

// --- (5) unknown content preserved -------------------------------------------------

#[test]
fn unknown_content_preserved() {
    let sc = scn::parse_str(
        "BEGIN_ENVIRONMENT\n System Sol\n Date MJD 50000.0\n GFIX 42\nEND_ENVIRONMENT\n\
         BEGIN_WEIRD BlockArg\n  anything 1 2 3\n  { nested }\nEND_WEIRD\n\
         BEGIN_VESSEL X\n\
         \x20 ZetaKey zeta\n\
         \x20 Star TRUE\n\
         \x20 Surface TRUE\n\
         \x20 ATTITUDE\n\x20 {\n\x20\x20 AIM 1.5\n\x20\x20 PANEL 0.0\n\x20\x20 PBR 0.0\n\x20 }\n\
         \x20 THRUST\n\
         \x20 {\n Level 0.75\n Lim 1.0\n }\n\
         \x20 ARRAY\n\x20 {\n\x20\x20 1 2 3\n\x20 }\n\
         END\n",
    )
    .expect("parse");
    assert_eq!(
        sc.environment.extras,
        [("GFIX".to_string(), "42".to_string())]
    );

    let w = &sc.extra_blocks[0];
    assert_eq!(w.name, "WEIRD");
    assert_eq!(w.arg.as_deref(), Some("BlockArg"));
    assert_eq!(w.lines, ["anything 1 2 3", "{ nested }"]);

    let v = &sc.vessels[0];
    assert_eq!(v.unknown, [("ZetaKey".to_string(), "zeta".to_string())]);
    assert!(v.star && v.surface);
    let a = v.attitude.as_ref().unwrap();
    assert_eq!((a.panel, a.pbr, a.aim), (Some(0.0), Some(0.0), Some(1.5)));
    let t = v.thrust.as_ref().unwrap();
    assert_eq!((t.level, t.lim), (Some(0.75), Some(1.0)));
    // ARRAY keeps its name and body lines (brace-delimited form)
    assert_eq!(v.arrays.len(), 1);
    assert_eq!(v.arrays[0].name, "ARRAY");
    assert_eq!(v.arrays[0].arg, None);
    assert_eq!(v.arrays[0].lines, ["1 2 3"]);
}

#[test]
fn direction_attitude_and_navmode_legacy_ship() {
    let sc = scn::parse_str(
        "BEGIN_SHIPS\n\
         ShipA:ClassB\n\
         \x20 ATTITUDE\n\x20 {\n\x20\x20 DIRECTION 0 1 0 E\n\x20 }\n\
         \x20 NAVMODE 4\n\
         END\n\
         END_SHIPS\n",
    )
    .expect("parse");
    let v = &sc.vessels[0];
    assert_eq!(v.name, "ShipA");
    assert_eq!(v.class_name.as_deref(), Some("ClassB"));
    assert_eq!(v.navmode, Some(4));
    let d = v.attitude.as_ref().unwrap().direction.unwrap();
    assert_eq!((d.x, d.y, d.z), (0.0, 1.0, 0.0));
}

// --- (T32) AROT/VROT attitude parsing ---------------------------------------

#[test]
fn arot_vrot_parsed_and_fixture_attitude() {
    let sc = scn::parse_str(
        "BEGIN_VESSEL ShipA\n  STATUS\n  {\n    BASE Earth\n  }\n  AROT -110.5 12.25 -84.0\n  VROT 0.1 -0.2 30.0\nEND_VESSEL\n",
    )
    .expect("parse");
    assert_eq!(sc.vessels[0].arot, Some([-110.5, 12.25, -84.0]));
    assert_eq!(sc.vessels[0].vrot, Some([0.1, -0.2, 30.0]));
    // malformed line: nothing modelled, raw line still preserved
    let sc = scn::parse_str("BEGIN_VESSEL B\n  AROT 1 2\nEND_VESSEL\n").unwrap();
    assert_eq!(sc.vessels[0].arot, None);
    assert_eq!(sc.vessels[0].unknown[0].0, "AROT");
    // upstream fixture values (degrees, verbatim)
    let sc = scn::parse_str(&fixture("upstream_iss.scn")).unwrap();
    assert_eq!(sc.vessels[0].arot, Some([110.0, -10.0, 80.0]));
    assert_eq!(sc.vessels[1].arot, Some([-70.0, 10.0, 100.0]));
    assert_eq!(sc.vessels[0].vrot, None);
}

#[test]
fn calendar_date_string() {
    let sc = scn::parse_str("BEGIN_ENVIRONMENT\n Date 08 Feb 2016 07:10:08\nEND_ENVIRONMENT")
        .expect("parse");
    let m = sc.environment.date.unwrap();
    // cross-checked against obcore's own calendar conversion
    assert_eq!(
        m,
        Mjd::from_calendar_time(
            2016,
            2,
            8,
            0.0 + (7.0 * 3600.0 + 10.0 * 60.0 + 8.0) / 86400.0
        )
    );
    assert_eq!(m.to_iso8601(), "2016-02-08T07:10:08Z");
}

// --- (T16) upstream legacy `STATUS Orbiting <body>` compat ------------------

#[test]
fn upstream_iss_verbatim_fixture() {
    // Fixture is upstream Scenarios/Space Stations/ISS.scn trimmed to its
    // first two vessels, every kept line byte-identical.
    let sc = scn::parse_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/upstream_iss.scn"
    ))
    .expect("upstream scenario must parse");
    assert_eq!(sc.environment.date, Some(Mjd(51982.0304054282)));
    assert_eq!(sc.focus.as_ref().unwrap().ship.as_deref(), Some("ISS"));
    assert_eq!(sc.vessels.len(), 2);
    let iss = &sc.vessels[0];
    assert_eq!(iss.name, "ISS");
    assert_eq!(iss.class_name.as_deref(), Some("ProjectAlpha_ISS"));
    // Legacy one-line status: word "Orbiting" + base body "Earth".
    let st = iss.status.as_ref().unwrap();
    assert_eq!(st.text.as_deref(), Some("Orbiting Earth"));
    assert!(st.base_state.is_none());
    // Unknown legacy keys survive verbatim (RPOS/RVEL carry the state).
    let keys: Vec<&str> = iss.unknown.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        ["RPOS", "RVEL", "AROT", "PRPLEVEL", "DOCKINFO", "NAVFREQ", "XPDR"]
    );
    let rpos = &iss.unknown.iter().find(|(k, _)| k == "RPOS").unwrap().1;
    assert_eq!(rpos, "6604547.60 32785.98 -1288983.25");
    let sts = &sc.vessels[1];
    assert_eq!(sts.name, "STS-101");
    assert_eq!(sts.class_name.as_deref(), Some("Atlantis"));
    assert_eq!(
        sts.status.as_ref().unwrap().text.as_deref(),
        Some("Orbiting Earth")
    );
}

#[test]
fn tolerates_flightparams_and_modern_blocks() {
    // FLIGHTPARAMS uses the inline-brace form seen in modern .scn files; scn
    // must tolerate it (and its sibling unknown keys), never error.
    let sc = scn::parse_str(concat!(
        "BEGIN_VESSEL ShipX\n",
        "  CLASSNAME ShuttleA\n",
        "  FLIGHTPARAMS 2\n",
        "    3.0e7 0.5\n",
        "    1.0e6 1.0\n",
        "  STATUS\n",
        "  {\n",
        "    BASE Earth\n",
        "    BASE_STATE\n",
        "    {\n",
        "      Pos 7e6 0 0\n",
        "      Vel 0 7.5e3 0\n",
        "    }\n",
        "  }\n",
        "  NAVMODE 4\n",
        "END_VESSEL\n",
    ))
    .expect("unknown keys must never be an error");
    let v = &sc.vessels[0];
    assert_eq!(
        v.status
            .as_ref()
            .unwrap()
            .base_state
            .unwrap()
            .vel
            .unwrap()
            .y,
        7.5e3
    );
    let base = &v.status.as_ref().unwrap().fields;
    assert_eq!(base[0], ("BASE".to_string(), "Earth".to_string()));
    let keys: Vec<&str> = v.unknown.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        keys.contains(&"FLIGHTPARAMS"),
        "FLIGHTPARAMS lost: {keys:?}"
    );
}

// --- T30: DOCKINFO parsing ------------------------------------------------------

#[test]
fn dockinfo_fields_exact() {
    let sc = scn::parse_str(&fixture("upstream_iss.scn")).expect("parse");
    let iss = sc.vessels.iter().find(|v| v.name == "ISS").unwrap();
    assert_eq!(
        iss.dock_info,
        Some(scn::DockInfo {
            own_port: "1".into(),
            partner_port: "0".into(),
            partner_name: "STS-101".into(),
        }),
        "ISS DOCKINFO 1:0,STS-101 (fixture line 'DOCKINFO 1:0,STS-101')"
    );
    let sts = sc.vessels.iter().find(|v| v.name == "STS-101").unwrap();
    assert_eq!(
        sts.dock_info,
        Some(scn::DockInfo {
            own_port: "0".into(),
            partner_port: "1".into(),
            partner_name: "ISS".into(),
        })
    );
    // Backwards compat: raw line stays in `unknown` (nothing is lost).
    for v in [iss, sts] {
        assert!(
            v.unknown.iter().any(|(k, _)| k == "DOCKINFO"),
            "{}: DOCKINFO lost from unknown",
            v.name
        );
    }
    // Vessels without DOCKINFO keep the additive-default None.
    let plain =
        scn::parse_str("BEGIN_SHIPS\nX:ShuttleA\n  STATUS Landed Earth\nEND\nEND_SHIPS\n").unwrap();
    assert_eq!(plain.vessels[0].dock_info, None);
    // Malformed record: tolerated, unknown-only, no panic.
    let bad =
        scn::parse_str("BEGIN_SHIPS\nX:ShuttleA\n  DOCKINFO nonsense\nEND\nEND_SHIPS\n").unwrap();
    assert_eq!(bad.vessels[0].dock_info, None);
    assert_eq!(bad.vessels[0].unknown[0].0, "DOCKINFO");
}

// --- (9) T37: ELEMENTS lines + bare-name ship headers -------------------------

#[test]
fn elements_line_parsed_to_structured_form() {
    // Line transcribed verbatim from the 2024 demo `Demo__Earth.scn` ISS entry.
    let sc = scn::parse_str(concat!(
        "BEGIN_SHIPS\n",
        "ISS:ProjectAlpha_ISS\n",
        "  STATUS Orbiting Earth\n",
        "  ELEMENTS 6734918.9 0.00090 74.51300 169.03400 328.27205 361.47656 51982.10678799\n",
        "END\n",
        "END_SHIPS\n",
    ))
    .unwrap();
    let el = sc.vessels[0].elements.expect("ELEMENTS parsed");
    assert_eq!(el.a, 6734918.9);
    assert!((el.e - 0.00090).abs() < 1e-12);
    assert!((el.inc - 74.513f64.to_radians()).abs() < 1e-12);
    assert!((el.node - 169.034f64.to_radians()).abs() < 1e-12);
    assert!((el.lon_peri - 328.27205f64.to_radians()).abs() < 1e-12);
    // field 6 > 360 deg proves it is mean LONGITUDE, not an anomaly: keep
    // unwrapped (upstream Vesselstatus.cpp:82-85 hands it to el->Set as L).
    assert!((el.mean_lon - 361.47656f64.to_radians()).abs() < 1e-12);
    assert!((el.epoch.0 - 51982.10678799).abs() < 1e-9);
    // to_kepler: omega = lPeri - node, M = l - lPeri (Element.cpp:141).
    let ke = el.to_kepler();
    assert!((ke.arg_peri - (328.27205f64 - 169.034).to_radians()).abs() < 1e-12);
    let m = ke.mean_anom.rem_euclid(std::f64::consts::TAU);
    assert!((m - (361.47656f64 - 328.27205).to_radians()).abs() < 1e-12);
    // Raw line stays in `unknown` too (nothing is lost, DOCKINFO convention).
    assert!(sc.vessels[0].unknown.iter().any(|(k, _)| k == "ELEMENTS"));
}

#[test]
fn bare_name_ship_line_defaults_class_to_none_name_matches() {
    // `Smack!`-style bare `ISS` header: Psys.cpp:77-79 yields classname = 0,
    // Vessel.cpp:89 defaults it to the name — scn keeps class_name None and
    // the name itself; consumers fall back (`unwrap_or(name)`).
    let sc = scn::parse_str(concat!(
        "BEGIN_SHIPS\n",
        "ISS\n",
        "  STATUS Orbiting Earth\n",
        "  ELEMENTS 6752092.4 0.00095 74.51282 169.03388 332.51046 341.56613 51982.80410458\n",
        "END\n",
        "END_SHIPS\n",
    ))
    .unwrap();
    assert_eq!(sc.vessels.len(), 1);
    assert_eq!(sc.vessels[0].name, "ISS");
    assert_eq!(sc.vessels[0].class_name, None);
    assert!(
        sc.vessels[0].elements.is_some(),
        "ELEMENTS on bare-name ship"
    );
}

#[test]
fn elements_malformed_line_tolerated() {
    let sc = scn::parse_str(concat!(
        "BEGIN_SHIPS\n",
        "X:ShuttleA\n",
        "  ELEMENTS 1 2 3\n",
        "  ELEMENTS a b c d e f g\n",
        "END\n",
        "END_SHIPS\n",
    ))
    .unwrap();
    assert_eq!(sc.vessels[0].elements, None);
    assert_eq!(
        sc.vessels[0]
            .unknown
            .iter()
            .filter(|(k, _)| k == "ELEMENTS")
            .count(),
        2
    );
}

/// T39 regression: upstream 2024 saves can carry Windows-1252 bytes (0xB0
/// '°') in free text. parse_file must decode lossily, not hard-error on
/// the invalid UTF-8 sequence.
#[test]
fn file_with_windows1252_bytes_parses_lossily() {
    let dir = std::env::temp_dir().join(format!("scn-1252-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cp1252.scn");
    std::fs::write(
        &path,
        b"BEGIN_DESC\r\nGlidepath down to -15\xB0. Use the PAPI\r\nEND_DESC\r\n\r\n\
          BEGIN_ENVIRONMENT\r\n  System Sol\r\n  Date MJD 60000.0\r\nEND_ENVIRONMENT\r\n\r\n\
          BEGIN_SHIPS\r\nX:DG\r\nEND\r\nEND_SHIPS\r\n",
    )
    .unwrap();
    let sc = scn::parse_file(&path).expect("lossy decode, no hard error");
    let desc = sc.description.as_ref().unwrap().text.clone();
    let desc: &str = &desc;
    assert!(desc.contains("-15\u{FFFD}."), "replacement char: {desc:?}");
    assert_eq!(sc.vessels.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
