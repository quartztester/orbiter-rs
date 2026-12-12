// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T66 (issue #24 milestone 4): vendorable meshes for CLASSNAMEs provided
//! by runtime-loaded addon `.so` modules — the render half of "addon
//! vessels are visible".
//!
//! Path chosen: HOST-SIDE mesh resolution keyed by the mesh name the addon
//! asks for, normalised the same way the shim normalises it
//! ([`normalize_mesh_key`]: strip leading directories, strip `.msh`,
//! lowercase). No ABI change: the addon's `AddMesh("HR1")` runs through
//! the shim's now-real mesh-name registry (crates/orbitersdk_shim), and
//! the shim records the key per vessel; the host reads it back through the
//! OPTIONAL `orbitersdk_addon_mesh_count/_mesh_name` exports (missing
//! export = no mesh info, everything else unaffected — additive, so
//! `OSDK_SHIM_ABI_VERSION` stays 1: the version gate covers struct
//! layouts and existing entry-point signatures, and neither changed).
//! Class→mesh pairing therefore comes from the addon's own code, not a
//! guessed table; the class-name lookup in
//! [`addon_mesh_for_class`] is the same table consulted by name because
//! vendor key == class mesh name for both addons (upstream
//! HR1.cpp:283 / Luna3.cpp:93 `AddMesh("<Class>")`).
//!
//! Mesh bytes are vendored byte-identically under `assets/addons/` with
//! per-addon provenance + sha256 in `assets/addons/README.md` (T25/T40
//! rule: real addon geometry, never re-quantised stand-ins).

use msh::Mesh;
use std::sync::OnceLock;

/// Normalise an upstream mesh reference to a registry key: strip leading
/// path components (`HR1\\HR1`, `Mesh/HR1.msh`, `hr1` all key to `hr1`),
/// strip a trailing `.msh`, lowercase. Mirrors the shim-side normaliser
/// in crates/orbitersdk_shim/src/shim.cpp byte-for-byte in behaviour.
pub fn normalize_mesh_key(fname: &str) -> String {
    let base = fname.rsplit(['/', '\\']).next().unwrap_or(fname);
    let stem = if base.len() > 4 && base[base.len() - 4..].eq_ignore_ascii_case(".msh") {
        &base[..base.len() - 4]
    } else {
        base
    };
    stem.to_ascii_lowercase()
}

/// `Mesh/HR1.msh` (MIT, MatiasSaibene/HR1_orbiter_addon — provenance +
/// sha256 in `assets/addons/README.md`).
const HR1: &'static [u8] = include_bytes!("../assets/addons/HR1/HR1.msh");
/// `Luna3.msh` (MIT, MatiasSaibene/Luna3_orbiter_addon — same README).
const LUNA3: &'static [u8] = include_bytes!("../assets/addons/Luna3/Luna3.msh");

fn embedded() -> &'static Vec<(String, Mesh)> {
    static CACHE: OnceLock<Vec<(String, Mesh)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        [(HR1, "hr1"), (LUNA3, "luna3")]
            .map(|(b, k)| {
                let mut m = msh::parse_bytes(b)
                    .unwrap_or_else(|e| panic!("vendored addon mesh {k} failed to parse: {e}"));
                m.name = k.to_string();
                (k.to_string(), m)
            })
            .to_vec()
    })
}

/// Addon-mesh registry lookup by normalised mesh key
/// ([`normalize_mesh_key`]): `Some(mesh)` when vendorable bytes exist.
pub fn addon_mesh_for_key(key: &str) -> Option<Mesh> {
    embedded()
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, m)| m.clone())
}

/// Class-name lookup used by the procedural fallback chain in
/// `procedural::mesh_for_class`: addon classes name their exterior mesh
/// after the class (HR1.cpp:283, Luna3.cpp:93), so the key is just the
/// normalised class name.
pub fn addon_mesh_for_class(class: &str) -> Option<Mesh> {
    addon_mesh_for_key(&normalize_mesh_key(class))
}

/// Keys with vendored bytes (registry self-check, tests).
pub fn vendored_keys() -> Vec<&'static str> {
    embedded().iter().map(|(k, _)| &**k).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_normalisation_matches_upstream_reference_shapes() {
        assert_eq!(normalize_mesh_key("HR1\\HR1"), "hr1");
        assert_eq!(normalize_mesh_key("Mesh/HR1.msh"), "hr1");
        assert_eq!(normalize_mesh_key("hr1"), "hr1");
        assert_eq!(normalize_mesh_key("/abs/path/Luna3.MSH"), "luna3");
    }

    #[test]
    fn vendored_addon_meshes_parse_and_resolve() {
        // Group counts transcribed from the vendored files' MSHX1 headers.
        assert_eq!(addon_mesh_for_key("hr1").unwrap().groups.len(), 15);
        assert_eq!(addon_mesh_for_key("luna3").unwrap().groups.len(), 14);
        assert!(addon_mesh_for_class("HR1").is_some());
        assert!(addon_mesh_for_class("luna3").is_some());
        assert!(
            addon_mesh_for_class("DeltaGlider").is_none(),
            "built-ins stay in procedural::mesh_for_class"
        );
        assert_eq!(vendored_keys(), vec!["hr1", "luna3"]);
    }
}
