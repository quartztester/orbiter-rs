// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T46 (issue #6): per-group visibility semantics.
//!
//! Ground truth verified against the upstream reference tree: the MSHX1
//! group grammar in `Src/Orbiter/Mesh.cpp` (operator>>) accepts exactly
//! MATERIAL/TEXTURE/ZBIAS/TEXWRAP/NONORMAL/FLAG/FLIP/LABEL/STATIC/DYNAMIC —
//! there is NO visibility keyword. `FLAG <hex>` is the free-form user flag
//! (parsed base-16 at `Mesh.cpp:864-865`, stored to `Grp[].UsrFlag` at
//! `:937`); its only file-level consumer interprets bit0 as "no ground
//! shadow" for base objects (`Baseobj.cpp:294,326`), and vessel modules
//! rewrite it at runtime (`DeltaGlider.cpp:928-931`). Upstream visibility is
//! runtime state (`Mesh.h:230` `GrpVis`, per-mesh `vismode` `Vessel.h:1732`).
//! So: parse preserves `FLAG` verbatim, every parsed group is
//! default-visible, and toggling goes through `Mesh::set_group_visible`.

fn tri(offset: f64) -> String {
    format!(
        "GEOM 3 1\n{} 0 0 0 0 1 0 0\n{off} 1 0 0 0 1 0 0\n{off} 0 1 0 0 1 0 0\n0 1 2\n",
        offset,
        off = offset
    )
}

#[test]
fn flag_parses_verbatim_as_user_flag_and_never_touches_visibility() {
    // One group per shipped-flag shape: FLAG absent, FLAG 1 (the value ALL
    // 18 Atlantis_tank groups carry), FLAG 3 (DG cockpit panels), FLAG 7
    // (ShuttleA_vc), plus an unknown-keyword neighbour for tolerance.
    let text = format!(
        "MSHX1\nGROUPS 4\n{}\nFLAG 1\n{}\nLABEL gear\nFLAG 3\nUNKNOWNKEY 42\n{}\nFLAG 7\n{}\n",
        tri(0.0),
        tri(1.0),
        tri(2.0),
        tri(3.0)
    );
    let m = msh::parse_bytes(text.as_bytes()).expect("parse");
    assert_eq!(m.groups.len(), 4);
    assert_eq!(
        m.groups.iter().map(|g| g.user_flags).collect::<Vec<_>>(),
        vec![0, 1, 3, 7],
        "FLAG must land in user_flags verbatim (hex per upstream), never in visibility"
    );
    assert!(
        m.groups.iter().all(|g| g.visible),
        "no MSHX1 keyword may make a parsed group invisible"
    );
    // Unknown group keywords are still tolerated (pre-existing behaviour).
    assert_eq!(m.groups[2].vertices.len(), 3);
}

#[test]
fn set_group_visible_roundtrip_and_noop_bounds() {
    let text = format!("MSHX1\nGROUPS 2\n{}\n{}\n", tri(0.0), tri(1.0));
    let mut m = msh::parse_bytes(text.as_bytes()).expect("parse");
    assert!(m.groups.iter().all(|g| g.visible), "absent -> visible");
    m.set_group_visible(1, false);
    assert!(m.groups[0].visible);
    assert!(!m.groups[1].visible);
    m.set_group_visible(1, true);
    assert!(m.groups[1].visible);
    m.set_group_visible(99, false); // out of range: no-op, no panic
    assert!(m.groups.iter().all(|g| g.visible));
}

#[test]
fn binary_geom_records_are_default_visible() {
    // Smallest valid MSHB GEOM payload (crate-defined layout, parse.rs):
    // n=1, material/texture inherit, zbias 0, flags 0, user_flags 0x1,
    // 3 verts, 1 tri.
    let mut p = Vec::new();
    p.extend_from_slice(&1u32.to_le_bytes());
    p.extend_from_slice(&0u32.to_le_bytes()); // material idx (0 = inherit)
    p.extend_from_slice(&0u32.to_le_bytes()); // texture idx
    p.extend_from_slice(&0u16.to_le_bytes()); // zbias
    p.extend_from_slice(&0u32.to_le_bytes()); // flags
    p.extend_from_slice(&1u32.to_le_bytes()); // user_flags
    p.extend_from_slice(&3u32.to_le_bytes()); // nvtx
    p.extend_from_slice(&1u32.to_le_bytes()); // ntri
    for i in 0..3 {
        for v in [i as f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
            p.extend_from_slice(&v.to_le_bytes());
        }
    }
    for i in 0..3u16 {
        p.extend_from_slice(&i.to_le_bytes());
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"MSHB");
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&u32::from_le_bytes(*b"GEOM").to_le_bytes());
    out.extend_from_slice(&(p.len() as u32).to_le_bytes());
    out.extend_from_slice(&p);
    let m = msh::parse_bytes(&out).expect("binary parse");
    assert_eq!(m.groups.len(), 1);
    assert_eq!(m.groups[0].user_flags, 1);
    assert!(m.groups[0].visible, "binary groups default visible too");
}
