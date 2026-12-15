// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Release-build scan roots: the class-cfg scan must start at the fixtures
//! root (exe-sibling `fixtures/` in the zip layout — pick unit-tested in
//! paths.rs — dev checkout path otherwise) and must honour
//! `ORBITER_CONFIG_ROOT` (set exe-relative by paths::apply_defaults), else
//! vessel classes like SSV_CentaurGPrime never see their Config/Vessels cfg.

#[test]
fn scan_roots_lead_with_fixtures_and_honour_config_root() {
    let roots = app::app::meshes_dir();
    assert_eq!(
        roots.first(),
        Some(&app::app::fixtures_root()),
        "fixtures root must be the first cfg-scan root"
    );
    let dir = std::env::temp_dir().join(format!("orbiter-config-root-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("ORBITER_CONFIG_ROOT", &dir);
    let roots = app::app::meshes_dir();
    std::env::remove_var("ORBITER_CONFIG_ROOT");
    assert!(
        roots.contains(&dir),
        "ORBITER_CONFIG_ROOT dir missing from {roots:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
