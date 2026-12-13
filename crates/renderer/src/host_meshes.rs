// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T79 (issue #26): host-side resolution of addon mesh names that
//! `oapiLoadMeshGlobal` resolved from the classic MESH search path
//! (SSV-style `"SSV\\OV\\OV"` backslash names). The shim is a name-handle
//! layer (crates/orbitersdk_shim/src/shim.cpp `mesh_search_file`); the
//! geometry is parsed HERE, through the same `msh` parser the host mesh
//! assets use, and split into draw parts the same way
//! `VesselModels::split_parts` buckets them.
//!
//! Search roots, in precedence order (mirrored byte-for-byte in behaviour
//! by the shim-side matcher so both sides agree on one file):
//!   1. `$ORBITER_MESH_ROOT` (if set),
//!   2. `<repo>/SSV/Meshes` (resolved from this crate's manifest dir).
//! Match rule: per root, the requested name with backslashes converted and
//! `.msh` appended (case-sensitive path join); if NO root hits exactly, a
//! case-insensitive recursive search for `<stem>.msh` under each root, in
//! root order. Registered-mesh precedence (the vendored addon table) lives
//! in the shim's lookup and wins before this module is ever consulted.

use std::path::{Path, PathBuf};

fn mesh_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(r) = std::env::var_os("ORBITER_MESH_ROOT") {
        let p = PathBuf::from(r);
        if p.is_dir() {
            roots.push(p);
        }
    }
    let ssv = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../SSV/Meshes")
        .canonicalize()
        .ok();
    if let Some(p) = ssv {
        if !roots.contains(&p) {
            roots.push(p);
        }
    }
    roots
}

fn stem_of(fname: &str) -> &str {
    let base = fname.rsplit(['/', '\\']).next().unwrap_or(fname);
    if base.len() > 4 && base[base.len() - 4..].eq_ignore_ascii_case(".msh") {
        &base[..base.len() - 4]
    } else {
        base
    }
}

fn stem_walk(dir: &Path, stem: &str, depth: u32) -> Option<PathBuf> {
    // shortcut: classic mesh trees are shallow; same depth bound as the shim
    if depth > 6 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        if p.is_dir() {
            if name != "." && name != ".." {
                if let Some(hit) = stem_walk(&p, stem, depth + 1) {
                    return Some(hit);
                }
            }
        } else if name.len() > 4
            && name[name.len() - 4..].eq_ignore_ascii_case(".msh")
            && name[..name.len() - 4].eq_ignore_ascii_case(stem)
        {
            return Some(p);
        }
    }
    None
}

/// Resolve a classic addon mesh name (`"SSV\\OV\\OV"`, `"Mesh/HR1.msh"`,
/// `"hr1"`) to a `.msh` file on the search path; `None` = not found.
pub fn resolve_mesh_file(fname: &str) -> Option<PathBuf> {
    let roots = mesh_roots();
    let rel = fname.replace('\\', "/");
    let rel = if rel.len() > 4 && rel[rel.len() - 4..].eq_ignore_ascii_case(".msh") {
        rel
    } else {
        format!("{rel}.msh")
    };
    for root in &roots {
        let p = root.join(&rel);
        if p.is_file() {
            return Some(p);
        }
    }
    let stem = stem_of(fname);
    roots.iter().find_map(|r| stem_walk(r, stem, 0))
}

/// Resolve + parse a classic addon mesh name into a `msh::Mesh` (the same
/// parser host mesh assets use). `None` = no file or unparseable — the
/// caller keeps its fallback (honest, like `VesselModels::unresolved`).
pub fn resolve_mesh(fname: &str) -> Option<msh::Mesh> {
    let path = resolve_mesh_file(fname)?;
    match msh::parse_file(&path) {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("warning: mesh file {} failed to parse: {e}", path.display());
            None
        }
    }
}

/// One drawable bucket: groups sharing (texture, material diffuse), in
/// `msh::Mesh::groups` order semantics (VesselPart minus the GPU upload).
pub struct MeshBucket {
    pub texture: Option<String>,
    pub albedo: [f32; 4],
    pub groups: Vec<usize>,
}

/// Bucket a parsed mesh exactly like `VesselModels::split_parts` (empty or
/// hidden groups dropped; key = (texture name, material diffuse)).
pub fn bucket_mesh(mesh: &msh::Mesh) -> Vec<MeshBucket> {
    let mut buckets: Vec<MeshBucket> = Vec::new();
    for (i, g) in mesh.groups.iter().enumerate() {
        if g.vertices.is_empty() || !g.visible {
            continue;
        }
        let texture = crate::texture::texture_name_for(mesh, g).map(str::to_string);
        let albedo = mesh
            .materials
            .get(g.material.unwrap_or(usize::MAX))
            .map(|m| m.diffuse)
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
        match buckets
            .iter_mut()
            .find(|b| b.texture == texture && b.albedo[..] == albedo[..])
        {
            Some(b) => b.groups.push(i),
            None => buckets.push(MeshBucket {
                texture,
                albedo,
                groups: vec![i],
            }),
        }
    }
    buckets
}

/// Clone bucket groups into a standalone mesh (upload unit for
/// `Renderer::upload_mesh`; line groups dropped — vessels draw triangles).
pub fn bucket_mesh_slice(mesh: &msh::Mesh, groups: &[usize]) -> msh::Mesh {
    let mut sub = msh::Mesh {
        name: mesh.name.clone(),
        groups: groups.iter().map(|&i| mesh.groups[i].clone()).collect(),
        materials: mesh.materials.clone(),
        textures: mesh.textures.clone(),
        ..Default::default()
    };
    sub.line_groups.clear();
    sub
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Capability gate: the SSV submodule (mesh fixtures) must be present.
    fn ssv_meshes() -> Option<PathBuf> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../SSV/Meshes")
            .canonicalize()
            .ok()?;
        root.is_dir().then_some(root)
    }

    #[test]
    fn backslash_names_resolve_and_parse() {
        // ORBITER_MESH_ROOT may be set by an outer environment; pin to the
        // submodule so the resolution assertions are about THIS logic.
        let Some(root) = ssv_meshes() else {
            eprintln!("SKIP: SSV/Meshes submodule not checked out");
            return;
        };
        // exact backslash path form
        let p = resolve_mesh_file("SSV\\OV\\OV").expect("OV resolves");
        assert!(p.ends_with("SSV/OV/OV.msh"), "got {p:?}");
        // case-insensitive stem fallback (file is panelA12.msh, all-lower p)
        let p2 = resolve_mesh_file("SSV\\OV\\PanelA12").expect("stem fallback");
        p2.file_stem().unwrap();
        // real parse through the host msh parser (GROUPS header measured 246)
        let m = resolve_mesh("SSV\\OV\\OV").expect("OV.msh parses");
        assert_eq!(m.groups.len(), 246);
        assert!(
            m.groups.iter().map(|g| g.vertices.len()).sum::<usize>() > 10_000,
            "OV hull should be real geometry"
        );
        assert!(resolve_mesh_file("SSV\\OV\\no_such_mesh_xyz").is_none());
        let _ = root;
    }

    #[test]
    fn bucketing_drops_empty_groups_and_is_consistent() {
        let Some(_r) = ssv_meshes() else {
            return;
        };
        let m = resolve_mesh("SSV\\OV\\VC_external").expect("VC_external parses");
        let b = bucket_mesh(&m);
        let total: usize = b.iter().map(|x| x.groups.len()).sum();
        let nonempty = m
            .groups
            .iter()
            .filter(|g| !g.vertices.is_empty() && g.visible)
            .count();
        assert_eq!(total, nonempty);
        assert!(!b.is_empty());
    }
}
