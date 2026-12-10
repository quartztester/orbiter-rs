// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Golden tests against the upstream fixtures + binary roundtrip.

use msh::{MshError, Vertex};
use obcore::Vec3;

fn fixture(name: &str) -> msh::Mesh {
    let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    msh::parse_file(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// --- (1) golden: Cyl.msh ------------------------------------------------------
// Counts read off the file: GROUPS 1; GEOM 36 34; MATERIALS 1; TEXTURES 1.

#[test]
fn golden_cyl() {
    let m = fixture("Cyl.msh");
    assert_eq!(m.name, "Cyl.msh");
    assert_eq!(m.groups.len(), 1);
    let g = &m.groups[0];
    assert_eq!(g.vertices.len(), 36);
    assert_eq!(g.indices.len(), 34);
    // "MATERIAL 0" / "TEXTURE 0" -> SPEC_INHERIT
    assert_eq!(g.material, None);
    assert_eq!(g.texture, None);
    assert_eq!(g.zbias, 0);
    assert_eq!(g.flags, 0);
    assert_eq!(g.user_flags, 0);
    // first two vertex lines: "1 1 0 1 0 0 0 0" and "1 0 0 1 0 0 0 0"
    assert_eq!(g.vertices[0].pos, Vec3::new(1.0, 1.0, 0.0));
    assert_eq!(g.vertices[0].norm, Vec3::new(1.0, 0.0, 0.0));
    assert_eq!(g.vertices[0].uv, (0.0, 0.0));
    assert_eq!(g.vertices[1].pos, Vec3::new(1.0, 0.0, 0.0));
    // line 3: "0.866025 0 -0.5 0.866025 0 -0.5 0 0"
    assert_eq!(g.vertices[2].pos.x, 0.866025f32 as f64);
    assert_eq!(g.vertices[2].pos.z, -0.5);
    // first/last index lines: "0 1 2" and "20 24 25"
    assert_eq!(g.indices[0], [0, 1, 2]);
    assert_eq!(g.indices[33], [20, 24, 25]);
    assert_eq!(m.materials.len(), 1);
    let mat = &m.materials[0];
    assert_eq!(mat.name, "DefaultMaterial");
    assert_eq!(mat.diffuse, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(mat.ambient, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(mat.specular, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(mat.emissive, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(mat.power, 0.0);
    assert!(!mat.transparent);
    // TEXTURES 1 with placeholder "0"
    assert_eq!(m.textures, vec![None]);
    assert!(m.attachments.is_empty());
}

// --- (2) golden: D3D9Sphere.msh ------------------------------------------------
// File: GROUPS 1; GEOM 642 1280; vertex lines carry 6 floats (no uv);
// MATERIALS 1 (Material.001, diffuse alpha 0.5); TEXTURES 0.

#[test]
fn golden_d3d9sphere() {
    let m = fixture("D3D9Sphere.msh");
    assert_eq!(m.groups.len(), 1);
    let g = &m.groups[0];
    assert_eq!(g.vertices.len(), 642);
    assert_eq!(g.indices.len(), 1280);
    assert_eq!(g.material, Some(0)); // "MATERIAL 1 // Material.001"
    assert_eq!(g.texture, None); // no TEXTURE line; LABEL ignored
    assert_eq!(g.vertices[0].uv, (0.0, 0.0)); // 6-float lines => uv default
    assert_eq!(m.materials.len(), 1);
    let mat = &m.materials[0];
    assert_eq!(mat.name, "Material.001");
    assert_eq!(mat.diffuse, [0.028, 0.061, 0.800, 0.500]);
    assert_eq!(mat.power, 1.0); // 5th field on the specular line
    assert!(mat.transparent);
    assert!(m.textures.is_empty());
}

// --- (3) binary roundtrip -------------------------------------------------------
// Crate-defined binary layout (see lib.rs docs): header + u32 rectype +
// u32 len + LE payload per record.

fn rec(out: &mut Vec<u8>, typ: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(typ);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
}

fn v8(out: &mut Vec<u8>, v: &Vertex) {
    for f in [
        v.pos.x as f32,
        v.pos.y as f32,
        v.pos.z as f32,
        v.norm.x as f32,
        v.norm.y as f32,
        v.norm.z as f32,
        v.uv.0,
        v.uv.1,
    ] {
        out.extend_from_slice(&f.to_le_bytes());
    }
}

fn name(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn idx(out: &mut Vec<u8>, i: Option<usize>) {
    out.extend_from_slice(&i.map_or(0, |i| i as u32 + 1).to_le_bytes());
}

/// Serialize a known mesh with the crate binary layout (test-side writer).
fn build_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MSHB");
    out.extend_from_slice(&1u32.to_le_bytes());

    let mut p = Vec::new();
    p.extend_from_slice(&2u32.to_le_bytes()); // 2 materials
    name(&mut p, "Hull");
    for _ in 0..16 {
        p.extend_from_slice(&0f32.to_le_bytes());
    } // placeholder rgba x4 sets
    p.extend_from_slice(&12.5f32.to_le_bytes()); // power
    idx(&mut p, Some(0)); // texture
    p.extend_from_slice(&0xABu32.to_le_bytes()); // flags
    name(&mut p, "Glass");
    for rgba in 0..4 {
        for c in 0..4 {
            let v: f32 = if rgba == 0 && c == 3 { 0.5 } else { 0.25 };
            p.extend_from_slice(&v.to_le_bytes());
        }
    }
    p.extend_from_slice(&0f32.to_le_bytes());
    idx(&mut p, None);
    p.extend_from_slice(&0u32.to_le_bytes());
    rec(&mut out, b"MTRL", &p);

    p.clear();
    p.extend_from_slice(&2u32.to_le_bytes());
    name(&mut p, "alpha.png");
    name(&mut p, ""); // placeholder = no texture
    rec(&mut out, b"TXRL", &p);

    p.clear();
    p.extend_from_slice(&1u32.to_le_bytes()); // 1 group
    idx(&mut p, Some(1)); // material = Glass
    idx(&mut p, Some(0)); // texture = alpha.png
    p.extend_from_slice(&7u16.to_le_bytes()); // zbias
    p.extend_from_slice(&0x04u32.to_le_bytes()); // static
    p.extend_from_slice(&0x2Au32.to_le_bytes()); // user flags
    p.extend_from_slice(&3u32.to_le_bytes()); // nvtx
    p.extend_from_slice(&2u32.to_le_bytes()); // ntri
    let verts = [
        Vertex {
            pos: Vec3::new(0.5, 1.5, -2.25),
            norm: Vec3::new(0.0, 1.0, 0.0),
            uv: (0.25, 0.75),
        },
        Vertex {
            pos: Vec3::new(-0.5, 0.0, 4.0),
            norm: Vec3::new(0.0, 0.0, 1.0),
            uv: (1.0, 0.0),
        },
        Vertex {
            pos: Vec3::new(0.0, 0.0, 0.0),
            norm: Vec3::new(-1.0, 0.0, 0.0),
            uv: (65535.0, 0.0),
        },
    ];
    for v in verts.iter() {
        v8(&mut p, v);
    }
    for tri in [[0u16, 1, 2], [2, 1, 65535]] {
        for i in tri {
            p.extend_from_slice(&i.to_le_bytes());
        }
    }
    rec(&mut out, b"GEOM", &p);

    p.clear();
    p.extend_from_slice(&1u32.to_le_bytes()); // 1 line group
    idx(&mut p, None);
    p.extend_from_slice(&2u32.to_le_bytes());
    v8(
        &mut p,
        &Vertex {
            pos: Vec3::new(1.0, 2.0, 3.0),
            norm: Vec3::ZERO,
            uv: (0.0, 0.0),
        },
    );
    v8(
        &mut p,
        &Vertex {
            pos: Vec3::new(4.0, 5.0, 6.0),
            norm: Vec3::ZERO,
            uv: (0.0, 0.0),
        },
    );
    rec(&mut out, b"LN  ", &p);

    p.clear();
    p.extend_from_slice(&1u32.to_le_bytes()); // 1 attachment
    name(&mut p, "nose");
    for c in [1.5f64, -2.25, 0.0] {
        p.extend_from_slice(&c.to_le_bytes());
    }
    p.extend_from_slice(&3u32.to_le_bytes()); // visibility group
    rec(&mut out, b"ATT ", &p);

    rec(&mut out, b"ENDE", &[]);
    out
}

#[test]
fn binary_roundtrip() {
    let m = msh::parse_bytes(&build_bytes()).expect("binary parse");
    assert_eq!(m.materials.len(), 2);
    assert_eq!(m.materials[0].name, "Hull");
    assert_eq!(m.materials[0].power, 12.5);
    assert_eq!(m.materials[0].texture_idx, Some(0));
    assert_eq!(m.materials[0].flags, 0xAB);
    assert_eq!(m.materials[1].name, "Glass");
    assert!(m.materials[1].transparent); // diffuse alpha 0.5
    assert_eq!(m.materials[1].texture_idx, None);
    assert_eq!(m.textures, vec![Some("alpha.png".into()), None]);

    assert_eq!(m.groups.len(), 1);
    let g = &m.groups[0];
    assert_eq!(g.material, Some(1));
    assert_eq!(g.texture, Some(0));
    assert_eq!(g.zbias, 7);
    assert_eq!(g.flags, 0x04);
    assert_eq!(g.user_flags, 0x2A);
    assert_eq!(
        g.vertices,
        vec![
            Vertex {
                pos: Vec3::new(0.5, 1.5, -2.25),
                norm: Vec3::new(0.0, 1.0, 0.0),
                uv: (0.25, 0.75)
            },
            Vertex {
                pos: Vec3::new(-0.5, 0.0, 4.0),
                norm: Vec3::new(0.0, 0.0, 1.0),
                uv: (1.0, 0.0)
            },
            Vertex {
                pos: Vec3::ZERO,
                norm: Vec3::new(-1.0, 0.0, 0.0),
                uv: (65535.0, 0.0)
            },
        ]
    );
    assert_eq!(g.indices, vec![[0, 1, 2], [2, 1, 65535]]);

    assert_eq!(m.line_groups.len(), 1);
    assert_eq!(m.line_groups[0].material, None);
    assert_eq!(m.line_groups[0].vertices[1].pos, Vec3::new(4.0, 5.0, 6.0));

    assert_eq!(m.attachments.len(), 1);
    assert_eq!(m.attachments[0].name, "nose");
    assert_eq!(m.attachments[0].offset, Vec3::new(1.5, -2.25, 0.0));
    assert_eq!(m.attachments[0].visibility_group, 3);
}

// --- (4) ATTACH + LINE_* parsed (ASCII) -----------------------------------------

#[test]
fn ascii_attach_and_linegeom() {
    let text = "MSHX1\nGROUPS 0\nATTACH nose 1 2 3\nATTACH tail 0 -1 0 5\nLINE_MATERIAL 1\nLINE_GEOM 2\n0 0 0 0 1 0 0 0\n1 0 0 0 1 0 0 0\n";
    let m = msh::parse_bytes(text.as_bytes()).expect("parse");
    assert_eq!(m.attachments.len(), 2);
    assert_eq!(m.attachments[0].name, "nose");
    assert_eq!(m.attachments[0].offset, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(m.attachments[0].visibility_group, 1); // default
    assert_eq!(m.attachments[1].visibility_group, 5);
    assert_eq!(m.line_groups.len(), 1);
    assert_eq!(m.line_groups[0].material, Some(0));
    assert_eq!(m.line_groups[0].vertices.len(), 2);
}

// --- (5) malformed input ----------------------------------------------------------

#[test]
fn malformed_header_errors() {
    assert_eq!(
        msh::parse_bytes(b"hello world").unwrap_err(),
        MshError::MalformedHeader("hello world".into())
    );
    assert!(matches!(
        msh::parse_bytes(b"MSHX1XYZ\n"),
        Err(MshError::MalformedHeader(_))
    ));
    assert!(matches!(
        msh::parse_bytes(b"MSHX1\n"),
        Err(MshError::UnexpectedEof { .. }) // no GROUPS line
    ));
    assert!(matches!(
        msh::parse_bytes(b"MSHX1\nGROUPS 1\nMATERIAL 1\n"),
        Err(MshError::UnexpectedEof { .. }) // group never finishes
    ));
    assert!(matches!(
        msh::parse_bytes(b"MSHB\x09\x00\x00\x00"),
        Err(MshError::MalformedHeader(_)) // bad binary version
    ));
    assert!(matches!(
        msh::parse_bytes(b"MSHB\x01\x00\x00\x00GEOM\x08\x00\x00\x00\x01\x00"),
        Err(MshError::UnexpectedEof { .. }) // truncated binary payload
    ));
}

// --- (6) empty mesh -----------------------------------------------------------------

#[test]
fn groups_zero_tolerated() {
    let m = msh::parse_bytes(b"MSHX1\nGROUPS 0\n").expect("parse");
    assert_eq!(m, msh::Mesh::default());
    let m = msh::parse_bytes(b"MSHX1\nGROUPS 0\nMATERIALS 0\nTEXTURES 0\n").expect("parse");
    assert!(m.materials.is_empty() && m.textures.is_empty() && m.groups.is_empty());
}
