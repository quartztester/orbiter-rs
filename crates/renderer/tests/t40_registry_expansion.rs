// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T40 registry-expansion gate: every class that used to draw a fallback
//! sphere in the vendored 2024 scenario pack must now resolve — with NO
//! ORBITER_REF (the CI condition). Two mechanisms, both pinned:
//! (a) cfg-scan classes resolve from the vendored tests/fixtures tree
//!     (Mir/Wheel/Carina/HST/Leonardo_mplm/LDEF: upstream .cfg Meshname ->
//!     vendored byte-identical .msh, group counts from the files themselves);
//! (b) code-loaded classes resolve through the procedural registry
//!     (ShuttleA_pl/Atlantis_Tank/Atlantis_SRB/SolarSail: upstream
//!     oapiLoadMeshGlobal cites in procedural.rs).
//! Pure CPU: ClassAssets::scan + msh::parse — no wgpu device (T24 rule: one
//! test, one live device; this test needs none).

fn fixtures_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .canonicalize()
        .expect("vendored fixtures present")
}

/// class -> Meshname -> on-disk .msh parses, with expected group count
/// (transcribed from the vendored upstream files' GROUPS headers).
#[test]
fn t40_cfg_classes_resolve_from_vendored_fixtures() {
    let assets = renderer::ClassAssets::scan(&[fixtures_dir()]);
    for (class, meshname, groups) in [
        ("Mir", "Mir", 11),          // Config/Vessels/Mir.cfg:3
        ("Wheel", "Wheel", 12),      // Config/Vessels/Wheel.cfg:3
        ("Carina", "carina", 15),    // Src/Vessel/Carina/Config/Carina.cfg:2-3
        ("HST", "HST_STS-109", 104), // Src/Vessel/HST/Config/HST.cfg:2,4
        (
            "Leonardo_mplm",
            "ISS\\Leonardo_mplm",
            9, // Src/Vessel/Leonardo/Config/Leonardo_mplm.cfg:3
        ),
        ("LDEF", "LDEF", 2), // Src/Vessel/LDEF/Config/LDEF.cfg:2-3
    ] {
        let mn = assets
            .class_mesh_name(class)
            .unwrap_or_else(|| panic!("{class}: class cfg or Meshname missing"));
        assert_eq!(
            mn.to_lowercase(),
            meshname.to_lowercase(),
            "{class} Meshname"
        );
        let path = assets
            .mesh_file(mn)
            .unwrap_or_else(|| panic!("{class}: Meshname {meshname} not found under fixtures"));
        let mesh = msh::parse_file(path)
            .unwrap_or_else(|e| panic!("{class}: {} failed to parse: {e}", path.display()));
        assert_eq!(mesh.groups.len(), groups, "{class} group count");
    }
}

/// Code-loaded classes: procedural registry answers even with zero asset
/// roots (embedded include_bytes! meshes).
#[test]
fn t40_procedural_classes_resolve_without_asset_roots() {
    for (class, groups) in [
        ("ShuttleA_pl", 2),    // ShuttleA_pl.cpp:221
        ("Atlantis_Tank", 20), // Atlantis_Tank.cpp:48 (STATICMESH groups)
        ("Atlantis_SRB", 8),   // Atlantis_SRB.cpp:48
        ("SolarSail", 21),     // Solarsail.cpp:66
    ] {
        let mesh = renderer::procedural::mesh_for_class(class)
            .unwrap_or_else(|| panic!("{class} missing from procedural registry"));
        assert_eq!(mesh.groups.len(), groups, "{class} group count");
    }
    // Case variants as they appear in scenario files.
    assert!(renderer::procedural::mesh_for_class("ShuttleA_PL").is_some());
    assert!(renderer::procedural::mesh_for_class("Deltaglider").is_some());
}
