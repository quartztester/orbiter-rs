// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T24 asset-scan unit tests (no GPU): the class-config grammar and the
//! locator cap. The two cfg payloads below are byte-for-byte copies of real
//! upstream files: `Config/Vessels/ISS.cfg` and
//! `Src/Vessel/LDEF/Config/LDEF.cfg` (orbiter-ref master).

use renderer::ClassAssets;

const ISS_CFG: &str = r#"; === Configuration file for the International Space Station ===

Meshname = ISS
Mass = 450e3
Size = 55.0
ClipRadius = 68.4
Inertia = 395 559 290
CrossSections = 897.2 3641.3 610.8
EnableFocus = FALSE
EnableXPDR = TRUE
XPDR = 466

; === Docking ports ===
BEGIN_DOCKLIST
13.67 5.56 0   1 0 0   0 1 0    588
-4.32 17.6 0   0 1 0   1 0 0    578
-36   4.21 0  -1 0 0   0 -1 0   568
END_DOCKLIST
"#;

const LDEF_CFG: &str = r#"; === Config file for LDEF Satellite  ===
ClassName = LDEF
MeshName = LDEF
ImageBmp = Images\Vessels\Default\LDEF.bmp

Size = 12.0
EnableFocus = TRUE
EnableXPDR = TRUE
XPDR = 470
Mass = 2500
TouchdowPoints = 0 -2.93 9  -2 -2.93 -8   2 -2.93 -8

Inertia = 11.7 11.7 2.85       ; was: 7.57 5.85 10.94
GravityGradientDamping = 10.0;
CrossSections = 53.9 54.3 18.8 ; was: 18.67 12.77 60.27

PropellantResource1 = 50
ISP = 97654321
MaxAttitudeThrust = 500
MaxAttitudeRotAccel = 20
RotResistance = 60

; === Attachment specs ===
BEGIN_ATTACHMENT
P 0     2.6  0   0  1 0  0 0  1  XS
P 0.05 -2.6  0   0 -1 0  0 0 -1  GS
C 0 0 -5         0 0 1   0 1 0   X
END_ATTACHMENT
"#;

#[test]
fn cfg_scan_builds_class_mesh_map() {
    let dir = std::env::temp_dir().join("t24_cfg_scan");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmpdir");
    std::fs::write(dir.join("ISS.cfg"), ISS_CFG).unwrap();
    std::fs::write(dir.join("LDEF.cfg"), LDEF_CFG).unwrap();

    let assets = ClassAssets::scan(&[dir.clone()]);
    // ClassName present -> value; absent (ISS.cfg) -> file stem, upstream rule
    assert_eq!(assets.class_mesh_name("ISS"), Some("ISS"));
    assert_eq!(assets.class_mesh_name("ldef"), Some("LDEF"));
    assert_eq!(assets.class_mesh_name("Atlantis"), None);
    // dock/attachment block bodies never leak in as classes or keys
    assert_eq!(
        assets.classes.len(),
        2,
        "unexpected classes: {:?}",
        assets.classes
    );
    // mesh files absent here: name registered, file not found
    assert!(assets.mesh_file("ISS").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn locator_scale_respects_floor_and_20x_cap() {
    let fov = 45f64.to_radians();
    // far away: capped at LOCATOR_SCALE_CAP * radius, for any radius
    for radius in [1.0, 12.0, 65.0, 4000.0] {
        let s = renderer::locator_scale(1e15, radius, 720, fov, 30.0);
        assert_eq!(s, renderer::LOCATOR_SCALE_CAP * radius.max(1e-3));
    }
    // monotonically capped from near to absurd distance
    let mut prev = 1.0f64;
    for dist_m in [1.0, 1e3, 1e6, 1e9, 1e12, 1e18] {
        let s = renderer::locator_scale(dist_m, 1.0, 720, fov, 30.0);
        assert!(s >= prev - f64::EPSILON);
        assert!(s <= 20.0 + f64::EPSILON);
        prev = s;
    }
    // close up: true scale, never below 1
    assert_eq!(renderer::locator_scale(10.0, 65.0, 720, fov, 30.0), 1.0);
}
