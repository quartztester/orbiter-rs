// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Issue #35: self-contained root resolution for packaged (zip) launches.
//!
//! The release layout puts `assets/`, `SSV/Meshes` (or `Meshes`) and `Addon`
//! next to the exe. When the classic env vars are unset we resolve them
//! relative to the executable's directory and re-export them via `set_var`,
//! so every downstream consumer — the renderer mesh search, the shim
//! registry, and shim.cpp's `getenv` — sees one consistent set of roots.
//! Env vars always win; dev runs from a checkout are untouched (the
//! fallback dirs do not exist next to `target/debug`).

use std::path::{Path, PathBuf};

/// `env_var` wins verbatim; else the first entry of `fallbacks` that exists
/// as a directory under `base` (None when none is present).
pub fn resolve(base: &Path, env_var: &str, fallbacks: &[&str]) -> Option<PathBuf> {
    if let Some(v) = std::env::var_os(env_var) {
        return Some(PathBuf::from(v));
    }
    fallbacks.iter().map(|f| base.join(f)).find(|p| p.is_dir())
}

/// Directory containing the running executable (None if unavailable).
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

/// Set `ORBITER_ASSETS` / `ORBITER_MESH_ROOT` / `ORBITER_ADDON_DIR` from the
/// layout next to the exe, only when unset AND the fallback dir exists.
/// Called once at the top of `main`, before any window/loader code.
pub fn apply_defaults() {
    let Some(base) = exe_dir() else { return };
    for (var, fallbacks) in [
        ("ORBITER_ASSETS", &["assets"][..]),
        ("ORBITER_MESH_ROOT", &["SSV/Meshes", "Meshes"][..]),
        ("ORBITER_CONFIG_ROOT", &["Config"][..]),
        ("ORBITER_ADDON_DIR", &["Addon"][..]),
    ] {
        if let Some(p) = resolve(&base, var, fallbacks) {
            std::env::set_var(var, p);
        }
    }
}

/// Fixtures root pick (release build): an exe-sibling `fixtures/`
/// dir (staged by assemble_dist_win.sh) wins; the compile-time dev checkout
/// path is the fallback. Pure over `exe_dir` so it is unit-testable.
pub fn pick_fixtures_root(exe_dir: Option<&Path>, dev_fallback: &Path) -> PathBuf {
    exe_dir
        .map(|d| d.join("fixtures"))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| dev_fallback.to_path_buf())
}

/// Zip-layout default scenario (relative to the dist root next to the exe),
/// the same file run-orbiter.bat passes. Double-clicking orbiter-app.exe
/// with no args boots straight into it.
pub const PACKAGED_DEFAULT_SCENARIO: &str =
    "Scenarios/Space Shuttle Vessel/Theoretical missions/STS-61G/Atlantis in orbit.scn";

/// `base/PACKAGED_DEFAULT_SCENARIO` when that file exists (None otherwise,
/// e.g. dev checkout or bare `target/debug` — behavior unchanged there).
pub fn packaged_default_scenario(base: &Path) -> Option<PathBuf> {
    let p = base.join(PACKAGED_DEFAULT_SCENARIO);
    p.is_file().then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp_base(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "orbiter-paths-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn env_var_wins_over_fallback() {
        let base = tmp_base("env");
        fs::create_dir_all(base.join("assets")).unwrap();
        std::env::set_var("ORBITER_PATHS_TEST_ASSETS", "/somewhere/else");
        let got = resolve(&base, "ORBITER_PATHS_TEST_ASSETS", &["assets"]);
        std::env::remove_var("ORBITER_PATHS_TEST_ASSETS");
        assert_eq!(got, Some(PathBuf::from("/somewhere/else")));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn fallback_relative_to_base_in_order() {
        let base = tmp_base("order");
        // only Meshes present -> it wins
        fs::create_dir_all(base.join("Meshes")).unwrap();
        assert_eq!(
            resolve(&base, "ORBITER_PATHS_TEST_MESH", &["SSV/Meshes", "Meshes"]),
            Some(base.join("Meshes"))
        );
        // SSV/Meshes appears -> precedence flips (zip layout order)
        fs::create_dir_all(base.join("SSV").join("Meshes")).unwrap();
        assert_eq!(
            resolve(&base, "ORBITER_PATHS_TEST_MESH", &["SSV/Meshes", "Meshes"]),
            Some(base.join("SSV").join("Meshes"))
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn no_env_and_no_dir_is_none() {
        let base = tmp_base("none");
        assert_eq!(
            resolve(&base, "ORBITER_PATHS_TEST_MISSING", &["assets"]),
            None
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn default_scenario_needs_full_classic_path() {
        let base = tmp_base("scn");
        assert_eq!(packaged_default_scenario(&base), None);
        let scn = base
            .join("Scenarios")
            .join("Space Shuttle Vessel")
            .join("Theoretical missions")
            .join("STS-61G");
        fs::create_dir_all(&scn).unwrap();
        let file = scn.join("Atlantis in orbit.scn");
        fs::write(&file, "BEGIN_SCENE\nEND_SCENE\n").unwrap();
        assert_eq!(packaged_default_scenario(&base), Some(file));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn fixtures_root_prefers_exe_sibling_dir() {
        let base = tmp_base("fixt");
        let dev = base.join("dev").join("tests").join("fixtures");
        // no exe sibling yet -> dev fallback
        assert_eq!(
            pick_fixtures_root(Some(&base), &dev),
            dev,
            "missing exe-sibling fixtures must fall back to dev path"
        );
        // staged fixtures/ next to the exe -> it wins
        let staged = base.join("fixtures");
        fs::create_dir_all(&staged).unwrap();
        assert_eq!(pick_fixtures_root(Some(&base), &dev), staged);
        // no exe_dir at all -> dev fallback
        assert_eq!(pick_fixtures_root(None, &dev), dev);
        let _ = fs::remove_dir_all(&base);
    }
}
