// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T46 (issue #6): the renderer honours per-group visibility.
//!
//! Upstream MSHX1 has NO per-group visibility keyword (group grammar in
//! `Src/Orbiter/Mesh.cpp`; `FLAG <hex>` is the free-form UsrFlag — see the
//! msh crate's group_visibility test for the evidence). The draw gate
//! therefore keys off the runtime `MeshGroup::visible` flag, default true.
//! Gates here, on a synthetic two-group fixture built in code (no shipped
//! mesh carries a hidden state today — none can, the token does not exist):
//! (a) both groups visible -> class resolves to its own parts, one DrawItem
//!     per part;
//! (b) hide group 0 -> the part carrying it is gone from the draw list;
//! (c) restore -> part count returns (re-upload is round-trip safe).

use renderer::{DrawItem, ModelTransform, Renderer, VesselModels};
use scn::Vessel;

const MSH: &str = "\
MSHX1
GROUPS 2
MATERIAL 1
GEOM 3 1
-1 0 0 0 0 1 0 0
1 0 0 0 0 1 0 0
0 1 0 0 0 1 0 0
0 1 2
MATERIAL 2
GEOM 3 1
0 -1 0 0 0 1 0 0
0 1 0 0 0 1 0 0
1 0 0 0 0 1 0 0
0 1 2
MATERIALS 2
m0
MATERIAL m0
1 0 0 1
1 0 0 1
0 0 0 0
1 0 0 1
m1
MATERIAL m1
0 1 0 1
0 1 0 1
0 0 0 0
1 0 0 1
";

fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

fn vessel(name: &str, class: &str) -> Vessel {
    let mut v = Vessel::default();
    v.name = name.into();
    v.class_name = Some(class.into());
    v
}

#[test]
fn hidden_groups_leave_the_draw_list() {
    let r = match headless_or_skip(64, 64) {
        Some(r) => r,
        None => return,
    };
    // Isolated fixture tree (PID-suffixed: parallel legs must not collide).
    let dir = std::env::temp_dir().join(format!("t46_vis_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmpdir");
    std::fs::write(
        dir.join("T46Vis.cfg"),
        "ClassName = T46Vis\nMeshname = t46_vis\n",
    )
    .unwrap();
    std::fs::write(dir.join("t46_vis.msh"), MSH).unwrap();

    let mut models = VesselModels::new(&r, &[dir.clone()], &[vessel("ship", "T46Vis")]);
    assert!(
        models.unresolved.iter().all(|c| c != "T46Vis"),
        "fixture class must resolve, got {:?}",
        models.unresolved
    );
    let (parts, _radius) = models.model("T46Vis").expect("model present");
    assert_eq!(parts.len(), 2, "one part per material bucket");

    // Draw list mirrors parts 1:1.
    fn items_of(m: &VesselModels) -> Vec<DrawItem<'_>> {
        let (parts, _) = m.model("T46Vis").unwrap();
        parts
            .iter()
            .map(|p| DrawItem {
                mesh: &p.mesh,
                transform: ModelTransform::IDENTITY,
                albedo: p.albedo,
                textures: p.textures.as_ref(),
                light_dir: [0.0, 0.0, 1.0],
                lit: true,
                light_override: false,
                transparent: false,
                dome: false,
            })
            .collect()
    }
    assert_eq!(
        items_of(&models).len(),
        2,
        "flag absent -> both groups drawn"
    );

    // Hide the group-0 part: draw list drops exactly one item.
    assert!(
        models.set_group_visible(&r, "t46vis", 0, false),
        "case-insensitive class lookup"
    );
    let items = items_of(&models);
    assert_eq!(items.len(), 1, "hidden group must not reach the draw list");
    assert_eq!(items.iter().filter(|i| i.mesh.index_count() > 0).count(), 1);

    // Round-trip: restore -> back to two; out-of-range group is rejected.
    assert!(models.set_group_visible(&r, "T46Vis", 0, true));
    assert_eq!(items_of(&models).len(), 2);
    assert!(!models.set_group_visible(&r, "T46Vis", 99, false));
    assert!(!models.set_group_visible(&r, "NoSuchClass", 0, false));

    // The vendored shipped meshes all parse default-visible: nothing shipped
    // changes behaviour (Atlantis_tank's 18 `FLAG 1` groups are UsrFlag
    // shadow bits, still drawn).
    let tank = renderer::procedural::mesh_for_class("Atlantis_Tank").expect("tank registered");
    assert_eq!(tank.groups.iter().filter(|g| g.user_flags == 1).count(), 18);
    assert!(tank.groups.iter().all(|g| g.visible));
    std::fs::remove_dir_all(&dir).ok();
}
