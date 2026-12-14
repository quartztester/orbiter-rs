// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T25 vendored vessel meshes for classes whose geometry is *code-loaded*
//! upstream (the class `.cfg` carries no `Meshname`, so the T24 config scan
//! cannot resolve them).
//!
//! Honest geometry provenance (verified against `orbiter-ref`): upstream
//! `DeltaGlider::DeltaGlider` (Src/Vessel/DeltaGlider/DeltaGlider.cpp:1219)
//! and `ShuttleA::ShuttleA` (Src/Vessel/ShuttleA/ShuttleA.cpp:1231) build
//! their hulls with `AddMesh(oapiLoadMeshGlobal("DG\\deltaglider_ns"))` /
//! `("ShuttleA\\ShuttleA")` — there is NO `DefMesh`/`BeginMesh` vertex-array
//! code in either module; the real geometry lives in shipped ASCII MSHX1
//! files. Those files exist in the ref tree, so the faithful port is to
//! vendor them byte-identically (md5-verified copies under
//! `crates/renderer/assets/vessels/`, see the README there) and parse them
//! with the in-crate `msh` reader — no re-quantised stand-ins:
//! - `DeltaGlider` / `DeltaGliders` → `deltaglider_ns.msh`
//!   (DeltaGlider.cpp:1219, non-scramjet branch of the ternary)
//! - `DG-S` (Scramjet = TRUE) → `deltaglider.msh`
//! - `ShuttleA` → `ShuttleA.msh` (ShuttleA.cpp:1231)
//!
//! T40 extends the same mechanism to the 2024-pack code-loaded classes
//! `ShuttleA_pl` (ShuttleA_pl.cpp:221), `Atlantis_Tank` (Atlantis_Tank.cpp:48),
//! `Atlantis_SRB` (Atlantis_SRB.cpp:48) and `SolarSail` (Solarsail.cpp:66).
//! Cfg-declared classes (Mir/Wheel/Carina/HST/Leonardo_mplm/LDEF) need no
//! entry here — their vendored `.cfg` + `.msh` pairs under `tests/fixtures`
//! resolve through the generic T24 scan.
//! Texture group mapping needs no code here: the vendored meshes carry their
//! own `TEXTURES` tables (`DG\DGMK4_*.dds`, `ShuttleA\SHA1TX*.dds`, ...), and
//! [`crate::texture::texture_name_for`] + `VesselModels::split_parts` resolve
//! them through [`crate::scenario::ClassAssets`] per group whenever the
//! upstream texture files are in the scanned roots. Materials inside the
//! files (DG: 27, incl. `cockpitglass`/`visor`/`HUD_glass` tints) provide the
//! flat tints when no texture tree is present.
//!
//! The VC (virtual-cockpit) meshes and the 2D panel meshes are NOT vendored:
//! they are interior/panel geometry the exterior render path never draws;
//! add them when a VC render path exists.

use msh::Mesh;
use std::sync::OnceLock;

fn embedded(name: &str) -> Mesh {
    // Vendored upstream files; a parse failure is a corrupted checkout, not
    // a runtime condition. Parse once, clone out (callers may mutate `name`).
    static CACHE: OnceLock<Vec<Mesh>> = OnceLock::new();
    let all = CACHE.get_or_init(|| {
        [
            (DG_NS, "deltaglider_ns"),
            (DG_SCRAM, "deltaglider"),
            (SHUTTLEA, "ShuttleA"),
            (SHUTTLEA_PL, "ShuttleA_pl"),
            (ATLANTIS_TANK, "Atlantis_tank"),
            (ATLANTIS_SRB, "Atlantis_SRB"),
            (SOLARSAIL, "SolarSail"),
        ]
        .map(|(b, n)| {
            let mut m = msh::parse_bytes(b)
                .unwrap_or_else(|e| panic!("vendored mesh {n} failed to parse: {e}"));
            m.name = n.to_string();
            m
        })
        .to_vec()
    });
    all.iter()
        .find(|m| m.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("unknown procedural mesh {name:?}"))
}

/// `Src/Vessel/DeltaGlider/Meshes/deltaglider_ns.msh` (MSHX1, 122 groups).
const DG_NS: &'static [u8] = include_bytes!("../assets/vessels/deltaglider_ns.msh");
/// `Src/Vessel/DeltaGlider/Meshes/deltaglider.msh` (scramjet skin variant).
const DG_SCRAM: &'static [u8] = include_bytes!("../assets/vessels/deltaglider.msh");
/// `Src/Vessel/ShuttleA/Meshes/ShuttleA.msh` (MSHX1, 67 groups).
const SHUTTLEA: &'static [u8] = include_bytes!("../assets/vessels/ShuttleA.msh");
/// `Src/Vessel/ShuttleA/ShuttleA_PL/Meshes/ShuttleA_pl.msh` (payload bay).
const SHUTTLEA_PL: &'static [u8] = include_bytes!("../assets/vessels/ShuttleA_pl.msh");
/// `Src/Vessel/Atlantis/Atlantis_Tank/Meshes/Atlantis_tank.msh` (external tank).
const ATLANTIS_TANK: &'static [u8] = include_bytes!("../assets/vessels/Atlantis_tank.msh");
/// `Src/Vessel/Atlantis/Atlantis_SRB/Meshes/Atlantis_SRB.msh` (solid booster).
const ATLANTIS_SRB: &'static [u8] = include_bytes!("../assets/vessels/Atlantis_SRB.msh");
/// `Src/Vessel/Solarsail/Meshes/SolarSail.msh` (solar demonstrator).
const SOLARSAIL: &'static [u8] = include_bytes!("../assets/vessels/SolarSail.msh");

/// The DeltaGlider Mk.IV exterior mesh (non-scramjet variant, the one the
/// `DeltaGlider`/`DeltaGliders` classes load at DeltaGlider.cpp:1219).
pub fn delta_glider_mesh() -> Mesh {
    embedded("deltaglider_ns")
}

/// The Scramjet DeltaGlider (the `DG-S` class: `Scramjet = TRUE` selects
/// `deltaglider.msh` at DeltaGlider.cpp:1219).
pub fn delta_glider_scramjet_mesh() -> Mesh {
    embedded("deltaglider")
}

/// The ShuttleA orbiter exterior mesh (ShuttleA.cpp:1231).
pub fn shuttle_a_mesh() -> Mesh {
    embedded("ShuttleA")
}

/// Procedural registry lookup used by `VesselModels`: `Some(mesh)` when the
/// class's geometry is code-loaded upstream and vendored here.
pub fn mesh_for_class(class: &str) -> Option<Mesh> {
    if class.eq_ignore_ascii_case("DeltaGlider") || class.eq_ignore_ascii_case("DeltaGliders") {
        Some(delta_glider_mesh())
    } else if class.eq_ignore_ascii_case("DG-S") {
        Some(delta_glider_scramjet_mesh())
    } else if class.eq_ignore_ascii_case("ShuttleA")
        // Atlantis is a ShuttleA-hull orbiter (the STS airframe); its own
        // implementation ships only with NASSP, which is not in the ref
        // tree — the geometry fact needs no code cite.
        || class.eq_ignore_ascii_case("Atlantis")
    {
        Some(shuttle_a_mesh())
    } else if class.eq_ignore_ascii_case("ShuttleA_pl") {
        // ShuttleA payload-bay door assembly: ShuttleA_pl.cpp:221
        // `oapiLoadMeshGlobal("ShuttleA\\ShuttleA_pl")`. The drogue/main
        // parachute meshes (_chpr/_chmain, :222-223) are deploy-state only.
        Some(embedded("ShuttleA_pl"))
    } else if class.eq_ignore_ascii_case("Atlantis_Tank") {
        // Atlantis_Tank.cpp:48 `oapiLoadMeshGlobal("Atlantis\\Atlantis_tank")`.
        Some(embedded("Atlantis_tank"))
    } else if class.eq_ignore_ascii_case("Atlantis_SRB") {
        // Atlantis_SRB.cpp:48 `oapiLoadMeshGlobal("Atlantis\\Atlantis_srb")`.
        Some(embedded("Atlantis_SRB"))
    } else if class.eq_ignore_ascii_case("SolarSail") {
        // Solarsail.cpp:66 `oapiLoadMeshGlobal("SolarSail")`; the class cfg
        // (Src/Vessel/Solarsail/Config/SolarSail.cfg) carries no Meshname.
        Some(embedded("SolarSail"))
    } else if let Some(m) = crate::addon_meshes::addon_mesh_for_class(class) {
        // T66: runtime addon classes (HR1/Luna3): code-loaded via
        // AddMesh("<Class>") in the addon .so; vendored bytes + the
        // class->key rationale live in crate::addon_meshes.
        Some(m)
    } else if let Some(rest) = ssv_host_mesh_name(class) {
        // SSV classes load their hull at runtime through
        // AddMesh("SSV\\<Class>")-style keys; the same names resolve through
        // the classic host search path ($ORBITER_MESH_ROOT, else
        // <repo>/SSV/Meshes) — strip the "SSV_" class prefix to get the
        // mesh name (SSV_OV -> OV, SSV_CentaurGPrime -> CentaurGPrime).
        // Without the SSV submodule this returns None (fallback sphere),
        // so non-SSV checkouts stay byte-identical.
        crate::host_meshes::resolve_mesh(rest)
    } else {
        None
    }
}

/// `SSV_OV` -> `Some("OV")` (classic SSV class-name -> mesh-name rule);
/// anything else None.
fn ssv_host_mesh_name(class: &str) -> Option<&str> {
    if class.len() > 4 {
        let (pre, rest) = class.split_at(4);
        if pre.eq_ignore_ascii_case("SSV_") {
            return Some(rest);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendored_dg_mesh_is_the_upstream_file() {
        let m = delta_glider_mesh();
        // Counts transcribed from the vendored file headers (GROUPS 122,
        // MATERIALS 27, TEXTURES 10 in both DG variants).
        assert_eq!(m.groups.len(), 122);
        assert_eq!(m.materials.len(), 27);
        assert_eq!(m.textures.len(), 10);
        assert!(m
            .textures
            .iter()
            .flatten()
            .any(|t| t.to_ascii_lowercase().contains("dgmk4_1.dds")));
        // Fuselage spans ~±8.5 m laterally, ~17 m nose-to-tail.
        let r = crate::scenario::mesh_radius(&m);
        assert!((r - 9.0).abs() < 3.0, "DG radius {r} implausible");
    }

    #[test]
    fn registry_maps_classes() {
        assert_eq!(
            delta_glider_scramjet_mesh().groups.len(),
            122,
            "DG-S shares the 122-group DG geometry"
        );
        let sa = shuttle_a_mesh();
        assert_eq!(sa.groups.len(), 67);
        assert_eq!(sa.materials.len(), 11);
        assert!(mesh_for_class("DeltaGliders").is_some());
        assert!(mesh_for_class("DG-S").is_some());
        assert!(mesh_for_class("shuttlea").is_some());
        assert!(mesh_for_class("ISS").is_none(), "ISS resolves via .cfg");
        // T29: Atlantis is a ShuttleA-hull orbiter (NASSP ships no geometry
        // here), so it aliases the vendored ShuttleA mesh.
        let atlantis = mesh_for_class("Atlantis").expect("Atlantis aliases ShuttleA hull");
        assert_eq!(atlantis.groups.len(), 67);
        assert!(mesh_for_class("atlantis").is_some());
    }
}
