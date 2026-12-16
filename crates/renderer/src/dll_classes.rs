// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Curated class -> global-mesh registry for the SSV DLL-provided vessel
//! classes. Their `Config/Vessels/*.cfg` carry only `ClassName`/`Module`
//! (verified against the SSV checkout), so the generic `ClassAssets`
//! `Meshname` scan can never resolve them; the real Orbiter loads their
//! meshes inside the vessel DLL via `oapiLoadMeshGlobal` + `AddMesh`.
//! This map replays exactly what the in-repo SSV C++ loads (file:line cited
//! per entry; sources under `SSV/Orbitersdk/Space Shuttle Vessel/`).
//!
//! Each entry is a mesh name in `oapiLoadMeshGlobal` form (backslashes,
//! no extension, resolved through `ClassAssets::mesh_file`) plus the
//! `AddMesh` offset in vessel-mesh-frame metres — DLL code translates the
//! baked-position pad meshes by these, so the offsets are replayed here
//! before merging. Merging is valid because `msh` group indices are
//! per-group; see `scenario::dll_merged_mesh`.

/// One `AddMesh` call the DLL performs for a class.
pub struct DllMesh {
    /// `oapiLoadMeshGlobal` name (`"SSV\\LC39\\FSS"`).
    pub name: &'static str,
    /// `AddMesh` offset, vessel-mesh-frame metres.
    pub offset: [f64; 3],
    /// Source citation `file:line` (AddMesh site) for provenance.
    pub src: &'static str,
}

/// Meshes the SSV DLL loads for `class`, in DLL load order. `None` = not a
/// curated DLL class (caller continues with its other fallbacks). An empty
/// slice is only ever returned via `is_meshless_dll_class` below.
pub fn dll_meshes_for_class(class: &str) -> Option<&'static [DllMesh]> {
    // LC39 pad: four baked-position meshes, all AddMesh'd offset-free
    // (LC39.cpp:1238-1241); names at LC39.cpp:58-61.
    const LC39: &[DllMesh] = &[
        DllMesh {
            name: "SSV\\LC39\\FSS",
            offset: [0.0; 3],
            src: "LC39/LC39.cpp:1238",
        },
        DllMesh {
            name: "SSV\\LC39\\RSS",
            offset: [0.0; 3],
            src: "LC39/LC39.cpp:1239",
        },
        DllMesh {
            name: "SSV\\LC39\\LC39A_hardstand",
            offset: [0.0; 3],
            src: "LC39/LC39.cpp:1240",
        },
        DllMesh {
            name: "SSV\\LC39\\WaterTower",
            offset: [0.0; 3],
            src: "LC39/LC39.cpp:1241",
        },
    ];
    // Crawler Transporter 2004 hull (Crawler.cpp:173, AddMesh :372 offset 0
    // per CRAWLER_MESH_OFFSET, Crawler.cpp:171) + four crawler trucks
    // (drivetrucks(_reversed), Crawler.cpp:377-393, offsets from
    // Crawler_defs.h:50-52) + two crawler-verticals (panels(_reversed),
    // Crawler.cpp:397-402, offsets from Crawler_vc_defs.h:42-43).
    const CT: &[DllMesh] = &[
        DllMesh {
            name: "SSV\\CT\\mainbody_2004",
            offset: [0.0; 3],
            src: "CT/Crawler.cpp:372",
        },
        DllMesh {
            name: "SSV\\CT\\drivetrucks_reversed",
            offset: [12.30, 3.3524, 13.58725],
            src: "CT/Crawler.cpp:381 (offsets Crawler_defs.h:50-52)",
        },
        DllMesh {
            name: "SSV\\CT\\drivetrucks",
            offset: [-12.30, 3.3524, 13.58725],
            src: "CT/Crawler.cpp:385",
        },
        DllMesh {
            name: "SSV\\CT\\drivetrucks_reversed",
            offset: [12.30, 3.3524, -13.58725],
            src: "CT/Crawler.cpp:389",
        },
        DllMesh {
            name: "SSV\\CT\\drivetrucks",
            offset: [-12.30, 3.3524, -13.58725],
            src: "CT/Crawler.cpp:393",
        },
        DllMesh {
            name: "SSV\\CT\\panels_reversed",
            offset: [15.242, 4.544, 18.35],
            src: "CT/Crawler.cpp:398 (offset Crawler_vc_defs.h:43)",
        },
        DllMesh {
            name: "SSV\\CT\\panels",
            offset: [-15.242, 4.544, -18.35],
            src: "CT/Crawler.cpp:402 (offset Crawler_vc_defs.h:42)",
        },
    ];
    const CT_1980: &[DllMesh] = &[DllMesh {
        name: "SSV\\CT\\mainbody_1980",
        offset: [0.0; 3],
        src: "CT/Crawler.cpp:369 (1980_Mesh=TRUE cfg -> :174)",
    }];
    // SLC-6 pad: seven baked-position meshes, all offsets 0.0
    // (VERT_MESH_OFFSET = 0.0, SLC6.cpp:64; AddMesh SLC6.cpp:226-232;
    // names SLC6.cpp:56-62).
    const SLC6: &[DllMesh] = &[
        DllMesh {
            name: "SSV\\SLC6\\terrain",
            offset: [0.0; 3],
            src: "SLC6/SLC6.cpp:226",
        },
        DllMesh {
            name: "SSV\\SLC6\\LaunchMount",
            offset: [0.0; 3],
            src: "SLC6/SLC6.cpp:227",
        },
        DllMesh {
            name: "SSV\\SLC6\\AT",
            offset: [0.0; 3],
            src: "SLC6/SLC6.cpp:228",
        },
        DllMesh {
            name: "SSV\\SLC6\\PCR",
            offset: [0.0; 3],
            src: "SLC6/SLC6.cpp:229",
        },
        DllMesh {
            name: "SSV\\SLC6\\SAB",
            offset: [0.0; 3],
            src: "SLC6/SLC6.cpp:230",
        },
        DllMesh {
            name: "SSV\\SLC6\\MST",
            offset: [0.0; 3],
            src: "SLC6/SLC6.cpp:231",
        },
        DllMesh {
            name: "SSV\\SLC6\\PPR",
            offset: [0.0; 3],
            src: "SLC6/SLC6.cpp:232",
        },
    ];
    // ET: one tank mesh, offset-free (ET.cpp:836); default type = SLWT
    // (ET.cpp:833 "default to SLWT tank"). SWT/LWT variants (ET.cpp:55-56)
    // need the mission JSON tank type — deferred; every shipped scenario
    // flies SLWT-class tanks.
    const ET: &[DllMesh] = &[DllMesh {
        name: "SSV\\ET\\SLWT",
        offset: [0.0; 3],
        src: "ET/ET.cpp:833,836",
    }];
    // SRB stack (default RSRM propellant, SRB.cpp:620 else-branch): four
    // segment meshes + forward skirt, stacked along +Y at
    // SRB_SECTION_YPOS[i] + CG_OFFSET (SRB.cpp:106-114,117; AddMesh loop
    // SRB.cpp:731-737). SPM/HPM/FWC segment variants (SRB.cpp:52-93) are
    // cfg-driven and rare — deferred. Y values: SRB_SECTION_YPOS[0] =
    // 24.81167 - 40.06799, +6.2484, +8.128, +8.128, +7.378192; CG_OFFSET
    // = 7.319328.
    const SRB_LH: &[DllMesh] = &[
        DllMesh {
            name: "SSV\\SRB\\LH_aft_segment_RSRM",
            offset: [0.0, -7.936992, 0.0],
            src: "SRB/SRB.cpp:622 (622-625 loop :731-737)",
        },
        DllMesh {
            name: "SSV\\SRB\\LH_aft_center_segment_RSRM",
            offset: [0.0, -1.688592, 0.0],
            src: "SRB/SRB.cpp:623",
        },
        DllMesh {
            name: "SSV\\SRB\\LH_fwd_center_segment_RSRM",
            offset: [0.0, 6.439408, 0.0],
            src: "SRB/SRB.cpp:624",
        },
        DllMesh {
            name: "SSV\\SRB\\LH_fwd_segment_RSRM",
            offset: [0.0, 14.567408, 0.0],
            src: "SRB/SRB.cpp:625",
        },
        DllMesh {
            name: "SSV\\SRB\\LH_fwd_assembly",
            offset: [0.0, 21.9456, 0.0],
            src: "SRB/SRB.cpp:596 (mesh index [4], loop :731-737)",
        },
    ];
    const SRB_RH: &[DllMesh] = &[
        DllMesh {
            name: "SSV\\SRB\\RH_aft_segment_RSRM",
            offset: [0.0, -7.936992, 0.0],
            src: "SRB/SRB.cpp:622",
        },
        DllMesh {
            name: "SSV\\SRB\\RH_aft_center_segment_RSRM",
            offset: [0.0, -1.688592, 0.0],
            src: "SRB/SRB.cpp:623",
        },
        DllMesh {
            name: "SSV\\SRB\\RH_fwd_center_segment_RSRM",
            offset: [0.0, 6.439408, 0.0],
            src: "SRB/SRB.cpp:624",
        },
        DllMesh {
            name: "SSV\\SRB\\RH_fwd_segment_RSRM",
            offset: [0.0, 14.567408, 0.0],
            src: "SRB/SRB.cpp:625",
        },
        DllMesh {
            name: "SSV\\SRB\\RH_fwd_assembly",
            offset: [0.0, 21.9456, 0.0],
            src: "SRB/SRB.cpp:596",
        },
    ];
    const XENON: &[DllMesh] = &[DllMesh {
        name: "SSV\\XenonLights\\KSC_xenon_lights_trailer",
        offset: [0.0; 3],
        src: "Xenon_Lights/XenonLights.cpp:82",
    }];
    const IUS_SRM1: &[DllMesh] = &[DllMesh {
        name: "SSV\\IUS\\IUS_SRM1",
        offset: [0.0; 3],
        src: "IUS_SRM1/IUS_SRM1.cpp:108",
    }];
    // stage 2 hull only; the payload adapter mesh is added dynamically at
    // the mated payload (IUS_SRM2.cpp:990-996) — deferred.
    const IUS_SRM2: &[DllMesh] = &[DllMesh {
        name: "SSV\\IUS\\IUS_SRM2",
        offset: [0.0; 3],
        src: "IUS_SRM2/IUS_SRM2.cpp:209",
    }];

    if class.eq_ignore_ascii_case("SSV_LC39") {
        Some(LC39)
    } else if class.eq_ignore_ascii_case("SSV_CT") {
        Some(CT)
    } else if class.eq_ignore_ascii_case("SSV_CT_1980") {
        Some(CT_1980)
    } else if class.eq_ignore_ascii_case("SSV_SLC6") {
        Some(SLC6)
    } else if class.eq_ignore_ascii_case("SSV_ET") {
        Some(ET)
    } else if class.eq_ignore_ascii_case("SSV_SRB_LH") {
        Some(SRB_LH)
    } else if class.eq_ignore_ascii_case("SSV_SRB_RH") {
        Some(SRB_RH)
    } else if class.eq_ignore_ascii_case("SSV_XenonLights") {
        Some(XENON)
    } else if class.eq_ignore_ascii_case("SSV_IUS_2Stage_SRM1") {
        Some(IUS_SRM1)
    } else if class.eq_ignore_ascii_case("SSV_IUS_2Stage_SRM2") {
        Some(IUS_SRM2)
    } else {
        None
    }
}

/// Curated DLL classes that load NO mesh at all: `SSV_LCC` is the launch
/// countdown controller — the SSV LCC sources contain zero AddMesh /
/// oapiLoadMeshGlobal calls (LCC/LCC.cpp, 725 lines, verified), and no
/// `SSV/Meshes/SSV/LCC` tree exists, so real Orbiter draws nothing for it.
/// Resolving it to an empty model silences the fallback sphere + warning.
pub fn is_meshless_dll_class(class: &str) -> bool {
    class.eq_ignore_ascii_case("SSV_LCC")
}
