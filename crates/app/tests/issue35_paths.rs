// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #35: packaged-root resolution — env vars win; otherwise roots
//! resolve relative to a base dir (the exe's directory in production).

use std::fs;
use std::path::{Path, PathBuf};

fn tmp_base(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("orbiter-paths-it-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn env_var_override_wins() {
    let base = tmp_base("override");
    fs::create_dir_all(base.join("assets")).unwrap();
    // Same env var the app reads: the packaged fallback must never beat it.
    std::env::set_var("ORBITER_ASSETS", "/env/wins");
    let got = app::paths::resolve(&base, "ORBITER_ASSETS", &["assets"]);
    std::env::remove_var("ORBITER_ASSETS");
    assert_eq!(got, Some(PathBuf::from("/env/wins")));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn full_zip_layout_resolves_from_base_dir() {
    let base = tmp_base("layout");
    for d in ["assets", "SSV/Meshes", "Addon", "Scenarios"] {
        fs::create_dir_all(base.join(d)).unwrap();
    }
    for v in ["ORBITER_ASSETS", "ORBITER_MESH_ROOT", "ORBITER_ADDON_DIR"] {
        std::env::remove_var(v);
    }
    // SSV/Meshes beats a bare Meshes/ (release-zip precedence).
    fs::create_dir_all(base.join("Meshes")).unwrap();
    let checks: [(&str, &Path, &[&str]); 4] = [
        ("ORBITER_ASSETS", &base.join("assets"), &["assets"]),
        (
            "ORBITER_MESH_ROOT",
            &base.join("SSV/Meshes"),
            &["SSV/Meshes", "Meshes"],
        ),
        ("ORBITER_ADDON_DIR", &base.join("Addon"), &["Addon"]),
        (
            "ORBITER_SCENARIO_DIR",
            &base.join("Scenarios"),
            &["Scenarios"],
        ),
    ];
    for (var, want, fallbacks) in checks {
        assert_eq!(
            app::paths::resolve(&base, var, fallbacks),
            Some(want.to_path_buf()),
            "{var}"
        );
    }
    let _ = fs::remove_dir_all(&base);
}
