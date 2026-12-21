// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T42 (issue #2): Earth-anchored KSC launch-complex scenery.
//!
//! Upstream ships the geometry (`Meshes/KSC_*.msh`, `KLC39B*.msh`, `Vab.msh`,
//! ...) but the 2024 pack's `Config/Base.cfg` is a 46-line stub with ZERO
//! `BEGIN_BASE` entries — no placement data exists upstream, so the manifest
//! below is authored from published NASA KSC coordinates:
//! - LC-39A 28.60833 N, 80.60444 W (Wikipedia "Launch Complex 39A" infobox;
//!   TheSpaceDevs pad API gives 28.60823/-80.60428 — both within ~50 m)
//! - LC-39B 28.62722 N, 80.62083 W (Wikipedia "LC-39B" infobox)
//! - VAB    28.58639 N, 80.65139 W (Wikipedia "Vehicle Assembly Building"
//!   infobox; consistent with the ~5.2 km VAB<->39A crawlerway distance)
//!
//! Anchor policy (per the repo's own ground truth): `scenarios/dg_launch.scn`
//! lands the DG at POS 28.60807/-80.60400 (51.8 m from the published 39A
//! coordinate), so the LC-39A pad is placed AT the scn anchor (the DG then
//! sits on the pad deck exactly) and every other structure carries its
//! published DELTA from the published 39A point (39B +0.01889/-0.01639 deg,
//! VAB -0.02194/-0.04695 deg).
//!
//! Shared rotation math: positions come from
//! [`physics::bridge::landed_surface_state`] (the landed-vessel path) carried
//! into the ecliptic render frame by [`vessel_ecliptic_pos`]; the local
//! east/up/north basis vectors ride the SAME `ephem::ground::ecef_to_eci` +
//! `Rx(obliquity)` chain — one place for the Earth-rotation math.
//!
//! Mesh frame convention: upstream MSH frames are left-handed (X right, Y
//! up, Z forward, e.g. every KSC bbox is tall along +y). Embedding them in
//! this right-handed world with +z -> local north therefore maps mesh +x to
//! local WEST; `heading_deg` is a compass azimuth (clockwise from north)
//! applied to the mesh forward (+z) axis about local up.
//!
//! Identity caveats: what each `KSC_*` mesh depicts is NOT documented
//! upstream. `KSC_1/2/5/7/8/9` share one authored local frame (bboxes span
//! the same 2-4.3 km zone); `KSC_9` is a 100 m x 5500 m strip matching the
//! 5222 m anchor->VAB crawlerway distance, so that frame is anchored at
//! LC-39A with its +z axis pointed at the VAB (compass 242 deg) and all six
//! share anchor+heading, preserving their relative authored layout. The
//! alternative reading (frame origin at the VAB, +z north) puts the same
//! strip on the same physical line but slides the other five 5.2 km; neither
//! reading is decidable from the meshes alone. Per-mesh notes in
//! `assets/scenery/README.md`. `Taxiway1.msh` is not vendored: upstream line
//! 2 is `GROUPS1` (no space), unparseable by the MSHX1 grammar.
//!
//! # T51 (issue #11): data-driven per-object scenery `.cfg`
//!
//! Orbiter GitHub issues 575/576 (issue refs — not tree-verifiable in the
//! 2024 open-source clone) ask for base objects declared via per-object
//! config with a VESSEL entry class, retiring the monolithic `Base.cfg`.
//! That grammar DOES NOT EXIST upstream: `Config/Base.cfg` here is a 46-line
//! stub (empty `BEGIN_MESHES`, generic texture names), so the object grammar
//! below is DESIGNED-IN by this repo, following the ini conventions T24
//! verified against real upstream vessel-class `.cfg` files. It is parsed by
//! the SAME tokenizer as vessel configs ([`crate::cfg_items`]) — one ini
//! parser, extended, never forked.
//!
//! Grammar (a scenery `.cfg` is any `*.cfg` under [`scenery_cfg_roots`]
//! containing `BEGIN_OBJECT` blocks; files without them keep their existing
//! vessel-class meaning):
//!
//! ```ini
//! ; comments: ';' or '--' lines, trailing ';' strips
//! BEGIN_OBJECT lc39b_pad      ; block name = object label (cosmetic)
//!   VESSEL = KLC39BPad        ; entry-class name (issue #11); required
//!   MESH = KLC39B             ; mesh basename; required
//!   LAT = 28.62696            ; deg, required   (absolute geodetic: the
//!   LON = -80.62039           ; deg, required    minimal form that stores
//!   ALT = 0.0                 ; m, default 0     KSC_MANIFEST exactly)
//!   HEADING = 0.0             ; deg compass, default 0
//!   SCALE = 1.0               ; default 1
//! END_OBJECT                  ; first END_* closes (non-nesting, shared
//!                             ;  grammar rule with the vessel scan)
//! END_PARSE                   ; a script section may follow, never parsed
//! ```
//!
//! Unknown keys inside a block are ignored (forward-compatible). Files that
//! declare `BEGIN_OBJECT` blocks are scenery data, not vessel classes —
//! `ClassAssets` skips them. Merge rule (documented + tested):
//! [`merge_scenery`] OVERRIDES a built-in entry whose mesh key matches
//! case-insensitively (in place, preserving order — the only field a
//! built-in entry and a cfg entry share), and APPENDS an entry with a new
//! mesh key. `KSC_MANIFEST` stays the built-in fallback: a missing,
//! unreadable or object-free config tree reproduces it unchanged, and
//! `tests/t51_scenery_cfg.rs` pins the shipped `tests/fixtures/ksc_base.cfg`
//! to it field-by-field so data-driving cannot drift verified placements.
//!
//! v0 limits: cfg meshes resolve through the embedded vendored table
//! ([`SceneryModels`]); an entry naming an unknown mesh is placed CPU-side
//! but uploads no GPU parts (warn once). Harvest-era upgrade: resolve mesh
//! basenames through the [`crate::ClassAssets`] file index too.

use crate::bodies::RenderView;
use crate::scenario::vessel_ecliptic_pos;
use crate::{DrawItem, GpuMesh, ModelTransform, Renderer};
use obcore::{Mat3, Mjd, Vec3};
use std::sync::OnceLock;

/// One static structure: vendored mesh key + surface placement. `alt_m` is
/// the mesh-origin altitude on the reference sphere (mesh-local +y runs up
/// from there); `heading_deg` is a compass azimuth for the mesh +z axis.
#[derive(Clone)]
pub struct SceneryEntry {
    pub mesh: &'static str,
    pub lat: f64,
    pub lon: f64,
    pub alt_m: f64,
    pub heading_deg: f64,
    pub scale: f64,
    pub note: &'static str,
}

/// The dg_launch.scn spawn point (POS -80.60400 28.60807): the LC-39A pad
/// anchor. See module docs — landed vessels and the pad share this point.
pub const LC39A_ANCHOR: (f64, f64) = (28.60807, -80.60400);

/// Full KSC manifest. Entries at `LC39A_ANCHOR` are the LC-39A complex;
/// 39B/VAB carry the published deltas from the published 39A point (module
/// docs). All scales are 1.0 — the upstream meshes are metric true-size
/// (Vab.msh tops out at 171.8 m vs the real 160 m VAB) — except `Cyl`, used
/// as a scaled pad-deck filler stand-in.
///
/// T51: this stays the built-in FALLBACK; [`merge_scenery`] layers shipped
/// or harvested `BEGIN_OBJECT` configs on top (override-by-mesh /
/// append-if-new, module docs).
pub const KSC_MANIFEST: &[SceneryEntry] = &[
    SceneryEntry {
        // Pad-39B structure incl. ~122 m tower (upstream `KLC39B.msh` depicts
        // the whole pad assembly; placed at the published 39B coordinate
        // offset by the scn-anchor delta: 28.62722-28.60833, -80.62083+80.60444).
        mesh: "KLC39B",
        lat: 28.62696,
        lon: -80.62039,
        alt_m: 0.0,
        heading_deg: 0.0,
        scale: 1.0,
        note: "LC-39B pad + tower",
    },
    SceneryEntry {
        mesh: "KLC39Bground",
        lat: 28.62696,
        lon: -80.62039,
        alt_m: 0.0,
        heading_deg: 0.0,
        scale: 1.0,
        note: "LC-39B ground apron",
    },
    SceneryEntry {
        // Origin-footed 97 m service-structure tower (measured bbox: y
        // 0.7..97.1 — base sits on the surface), placed on the 39A pad
        // offset within the mesh frame (x to 121 m, z to 102 m of origin).
        // Identity medium-confidence (shape-consistent, not documented
        // upstream).
        mesh: "KSC_3",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 0.0,
        scale: 1.0,
        note: "39A service-structure tower",
    },
    SceneryEntry {
        // Pad deck: mesh top is at local y=14.8 m; lowering the origin by
        // 14.8 m puts the deck surface at alt 0, the altitude the
        // dg_launch.scn DG touches down at, so the vessel rests ON the deck
        // instead of inside the pedestal (approximate: KSC ground is ~3 m
        // MSL, the sphere model ignores that).
        mesh: "KSC_4",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: -14.8,
        heading_deg: 0.0,
        scale: 1.0,
        note: "39A pad deck (MLP pedestal), deck top at vessel touchdown alt",
    },
    SceneryEntry {
        mesh: "Tarmac2",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 0.0,
        scale: 1.0,
        note: "39A tarmac apron",
    },
    SceneryEntry {
        // 100 m x 5500 m strip = crawlerway (module docs: anchor 39A, +z
        // toward the VAB at compass 242 deg, measured 5222 m vs mesh length
        // 5500 m).
        mesh: "KSC_9",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 242.5,
        scale: 1.0,
        note: "crawlerway 39A -> VAB",
    },
    // Shared local frame as the crawlerway strip (module docs): same anchor
    // + heading, authored relative layout preserved; identities undocumented.
    SceneryEntry {
        mesh: "KSC_1",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 242.5,
        scale: 1.0,
        note: "shared-frame structures 2.2-4.3 km toward VAB (identity unknown)",
    },
    SceneryEntry {
        mesh: "KSC_2",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 242.5,
        scale: 1.0,
        note: "shared-frame flat apron ~5.5 m elev",
    },
    SceneryEntry {
        mesh: "KSC_5",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 242.5,
        scale: 1.0,
        note: "shared-frame flat apron ~5.6 m elev",
    },
    SceneryEntry {
        mesh: "KSC_7",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 242.5,
        scale: 1.0,
        note: "shared-frame 114 m tower ~2.3 km out (identity unknown)",
    },
    SceneryEntry {
        mesh: "KSC_8",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 242.5,
        scale: 1.0,
        note: "shared-frame tip marker at KSC_1 top corner",
    },
    SceneryEntry {
        // VAB silhouette at the published coordinate + anchor delta
        // (28.58639-28.60833, -80.65139+80.60444). Heading 0 = mesh +z faces
        // north; the real high-bay doors face the pads/crawlerway on the
        // north end of the building. Which way the mesh was authored is not
        // documented — cosmetic either way (171.8 m tall block).
        mesh: "Vab",
        lat: 28.58613,
        lon: -80.65095,
        alt_m: 0.0,
        heading_deg: 0.0,
        scale: 1.0,
        note: "Vehicle Assembly Building",
    },
    SceneryEntry {
        // Base boundary outline, line-only (zero triangles -> the triangle
        // draw path renders nothing; kept for provenance completeness).
        mesh: "KSC_10",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 0.0,
        scale: 1.0,
        note: "2 km base perimeter (line-only, invisible to triangle pass)",
    },
    SceneryEntry {
        // Generic upstream unit cylinder reused as a 30 m pad-deck filler
        // block under the KSC_4 deck (role is ours, mesh is upstream generic).
        mesh: "Cyl",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: -14.8,
        heading_deg: 0.0,
        scale: 15.0,
        note: "pad-deck filler stand-in (scaled generic cylinder)",
    },
    SceneryEntry {
        // Upstream docking-target ring mesh (1.8 m ring on a 10 m boom).
        // Placed as pad service-structure detail; the pad role is ours.
        mesh: "docking",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 90.0,
        scale: 1.0,
        note: "pad service detail (upstream docking mesh, role ours)",
    },
    SceneryEntry {
        // Carina example-vessel launch cradle, reused as 39A pad cradle.
        mesh: "Carina_cradle",
        lat: LC39A_ANCHOR.0,
        lon: LC39A_ANCHOR.1,
        alt_m: 0.0,
        heading_deg: 0.0,
        scale: 1.0,
        note: "39A pad cradle (upstream Carina cradle mesh)",
    },
];

fn embedded(name: &str) -> &'static msh::Mesh {
    // Same pattern as `procedural::embedded`: vendored bytes, parse once,
    // a parse failure is a corrupted checkout not a runtime condition.
    static CACHE: OnceLock<Vec<msh::Mesh>> = OnceLock::new();
    let all = CACHE.get_or_init(|| {
        [
            ("KSC_1", &include_bytes!("../assets/scenery/KSC_1.msh")[..]),
            ("KSC_2", &include_bytes!("../assets/scenery/KSC_2.msh")[..]),
            ("KSC_3", &include_bytes!("../assets/scenery/KSC_3.msh")[..]),
            ("KSC_4", &include_bytes!("../assets/scenery/KSC_4.msh")[..]),
            ("KSC_5", &include_bytes!("../assets/scenery/KSC_5.msh")[..]),
            ("KSC_7", &include_bytes!("../assets/scenery/KSC_7.msh")[..]),
            ("KSC_8", &include_bytes!("../assets/scenery/KSC_8.msh")[..]),
            ("KSC_9", &include_bytes!("../assets/scenery/KSC_9.msh")[..]),
            (
                "KSC_10",
                &include_bytes!("../assets/scenery/KSC_10.msh")[..],
            ),
            (
                "KLC39B",
                &include_bytes!("../assets/scenery/KLC39B.msh")[..],
            ),
            (
                "KLC39Bground",
                &include_bytes!("../assets/scenery/KLC39Bground.msh")[..],
            ),
            ("Vab", &include_bytes!("../assets/scenery/Vab.msh")[..]),
            (
                "Tarmac2",
                &include_bytes!("../assets/scenery/Tarmac2.msh")[..],
            ),
            ("Cyl", &include_bytes!("../assets/scenery/Cyl.msh")[..]),
            (
                "docking",
                &include_bytes!("../assets/scenery/docking.msh")[..],
            ),
            (
                "Carina_cradle",
                &include_bytes!("../assets/scenery/Carina_cradle.msh")[..],
            ),
        ]
        .map(|(n, b)| {
            let mut m = msh::parse_bytes(b)
                .unwrap_or_else(|e| panic!("vendored scenery mesh {n} failed to parse: {e}"));
            m.name = n.to_string();
            m
        })
        .to_vec()
    });
    all.iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("unknown scenery mesh key {name:?}"))
}

// ---------------------------------------------------------------------------
// T51 (issue #11): per-object scenery .cfg loading
// ---------------------------------------------------------------------------

/// Names of the embedded (vendored) scenery meshes. `SceneryModels` uploads
/// parts for these only; a cfg entry naming anything else is placed CPU-side
/// but stays invisible to the triangle pass until its bytes are vendored
/// (shortcut: known limit, upgrade = resolve via the ClassAssets mesh index).
const EMBEDDED_MESHES: &[&str] = &[
    "KSC_1",
    "KSC_2",
    "KSC_3",
    "KSC_4",
    "KSC_5",
    "KSC_7",
    "KSC_8",
    "KSC_9",
    "KSC_10",
    "KLC39B",
    "KLC39Bground",
    "Vab",
    "Tarmac2",
    "Cyl",
    "docking",
    "Carina_cradle",
];

fn embedded_mesh_key(name: &str) -> Option<&'static str> {
    EMBEDDED_MESHES
        .iter()
        .find(|k| **k == name)
        .copied()
        .or(EMBEDDED_MESHES
            .iter()
            .find(|k| k.eq_ignore_ascii_case(name))
            .copied())
}

/// Roots scanned for scenery `*.cfg` files: `ORBITER_REF` wins when set
/// (harvest case — mods' object configs are found anywhere beneath it),
/// else the vendored fixture dir — the same discovery convention as
/// `app::meshes_dir` / the T24 vessel-class scan.
pub fn scenery_cfg_roots() -> Vec<std::path::PathBuf> {
    if let Some(r) = std::env::var("ORBITER_REF").ok() {
        return vec![std::path::PathBuf::from(r)];
    }
    vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")]
}

/// Parse one scenery `.cfg` text: every `BEGIN_OBJECT` block becomes a
/// `SceneryEntry` (mesh basename, LAT/LON degrees, ALT/HEADING/SCALE
/// optional; VESSEL entry-class name required — issue #11). Bad or
/// incomplete blocks warn to stderr and are skipped, mirroring the T24
/// unresolved-class policy. Keys/`BEGIN_OBJECT` token are case-insensitive.
pub fn parse_scenery_cfg(text: &str) -> Vec<SceneryEntry> {
    use crate::scenario::{cfg_items, CfgItem};
    // Scenery entries live for the process lifetime (merged once at boot,
    // module docs), so the &'static mesh/note strings are interned by
    // leaking their owned buffers: loaded_once * sizeof(names) bytes.
    let intern = |s: String| -> &'static str {
        let b: Box<str> = s.into();
        Box::leak(b)
    };
    let mut out = Vec::new();
    for item in cfg_items(text) {
        let CfgItem::BlockBegin { token, rest, items } = item else {
            continue; // top-level keys belong to the vessel-class grammar
        };
        if !token.eq_ignore_ascii_case("BEGIN_OBJECT") {
            continue; // BEGIN_MESHES etc.: not our object grammar
        }
        let get = |k: &str| items.iter().find(|(ik, _)| ik == k).map(|(_, iv)| *iv);
        let label = if rest.is_empty() { token } else { rest };
        let warn = |why: &str| {
            eprintln!("scenery cfg: object {label}: {why} — entry skipped");
        };
        let (Some(vessel), Some(mesh), Some(lat), Some(lon)) =
            (get("vessel"), get("mesh"), get("lat"), get("lon"))
        else {
            warn("missing required VESSEL/MESH/LAT/LON key");
            continue;
        };
        let num = |k: &str, d: f64, bad: &mut bool| match get(k) {
            Some(v) => match v.parse::<f64>() {
                Ok(x) if x.is_finite() => x,
                _ => {
                    *bad = true;
                    warn(&format!("invalid {k} = {v}"));
                    d
                }
            },
            None => d,
        };
        let mut bad = false;
        let (alt_m, heading_deg, scale) = (
            num("alt", 0.0, &mut bad),
            num("heading", 0.0, &mut bad),
            num("scale", 1.0, &mut bad),
        );
        let (Ok(lat), Ok(lon)) = (lat.parse::<f64>(), lon.parse::<f64>()) else {
            warn("LAT/LON not numeric");
            continue;
        };
        if bad {
            continue; // alt/heading/scale already reported
        }
        if scale <= 0.0 {
            warn("scale must be > 0");
            continue;
        }
        if embedded_mesh_key(mesh).is_none() {
            // Keep the declared basename verbatim: placement is mesh-agnostic
            // and SceneryModels warns once instead of uploading.
            eprintln!(
                "scenery cfg: object {label}: mesh {mesh} not in the embedded scenery table — placed CPU-side, not drawn"
            );
        }
        out.push(SceneryEntry {
            mesh: intern(mesh.to_string()),
            lat,
            lon,
            alt_m,
            heading_deg,
            scale,
            note: intern(format!("cfg object {label} (VESSEL {vessel})")),
        });
    }
    out
}

/// Scan [`scenery_cfg_roots`]-style roots for scenery `*.cfg` files (any
/// `.cfg` under them is parsed; files without `BEGIN_OBJECT` blocks yield
/// nothing here — the vessel scan owns those).
pub fn load_scenery_cfg(roots: &[std::path::PathBuf]) -> Vec<SceneryEntry> {
    let mut files = Vec::new();
    for r in roots {
        crate::scenario::walk_files(r, &mut files);
    }
    files.sort(); // deterministic across filesystems
    let mut out = Vec::new();
    for f in files {
        if f.extension().is_none_or(|e| !e.eq_ignore_ascii_case("cfg")) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue; // unreadable: fallback manifest already covers it
        };
        if !text
            .lines()
            .any(|l| l.trim().to_ascii_uppercase().starts_with("BEGIN_OBJECT"))
        {
            continue;
        }
        out.extend(parse_scenery_cfg(&text));
    }
    out
}

/// Merge scanned cfg entries over the built-in fallback. Rule (module docs,
/// tested both arms): a cfg entry whose mesh key matches an existing entry
/// case-insensitively OVERRIDES it in place (mesh key is the only field a
/// built-in and a cfg entry share); a new mesh key APPENDS. Within the cfg
/// list, the last entry for a mesh key wins.
pub fn merge_scenery(base: &[SceneryEntry], cfg: &[SceneryEntry]) -> Vec<SceneryEntry> {
    let mut out: Vec<SceneryEntry> = base.to_vec();
    for e in cfg {
        match out.iter_mut().find(|b| b.mesh.eq_ignore_ascii_case(e.mesh)) {
            Some(slot) => *slot = e.clone(),
            None => out.push(e.clone()),
        }
    }
    out
}

/// Built-in manifest + the shipped/scanned object configs, merged once per
/// process ([`merge_scenery`] semantics). This is what the render paths use.
pub fn merged_scenery() -> &'static [SceneryEntry] {
    static MERGED: OnceLock<Vec<SceneryEntry>> = OnceLock::new();
    MERGED.get_or_init(|| merge_scenery(KSC_MANIFEST, &load_scenery_cfg(&scenery_cfg_roots())))
}

/// One manifest entry placed in the heliocentric ecliptic render frame.
#[derive(Debug, Clone)]
pub struct PlacedScenery {
    pub key: &'static str,
    pub scale: f64,
    /// Structure position, metres, heliocentric ecliptic J2000 (render frame).
    pub pos: Vec3,
    /// Columns = mesh-axis images (mesh +z -> local north rotated by the
    /// entry heading, mesh +y -> local up).
    pub rot: Mat3,
}

/// Right-handed `Mat3` whose columns are `c1, c2, c3` (`Mat3::new` is rows).
fn from_cols(c1: Vec3, c2: Vec3, c3: Vec3) -> Mat3 {
    Mat3::new([c1.x, c2.x, c3.x], [c1.y, c2.y, c3.y], [c1.z, c2.z, c3.z])
}

/// Place the whole KSC manifest on the rotating Earth at `mjd`. Empty when
/// Earth has no ephemeris (never, with Sol). The position goes through
/// [`physics::bridge::landed_surface_state`] + [`vessel_ecliptic_pos`] and
/// the local basis through the same `ecef_to_eci` + `Rx(obliquity)` chain,
/// so scenery and landed vessels share one rotation implementation.
pub fn ksc_scenery(eph: &ephem::Ephemeris, mjd: &Mjd) -> Vec<PlacedScenery> {
    let Some(body) = eph.body("Earth") else {
        return Vec::new();
    };
    let rot_angle = eph.rotation_angle("Earth", mjd).unwrap_or(0.0);
    let tilt = Mat3::rotation_x(body.obliquity);
    // ecef local frame -> ecliptic render frame (same composition as
    // vessel_ecliptic_pos / heliocentric_surface_state).
    let to_world = |v: Vec3| tilt * ephem::ground::ecef_to_eci(v, rot_angle);
    let manifest = merged_scenery();
    let mut out = Vec::with_capacity(manifest.len());
    for e in manifest {
        let Some(st) =
            physics::bridge::landed_surface_state(eph, "Earth", e.lat, e.lon, e.alt_m, mjd)
        else {
            continue;
        };
        let Some(pos) = vessel_ecliptic_pos(eph, mjd, "Earth", &st.pos) else {
            continue;
        };
        // Unit local basis in ECEF (sphere model: geodetic == geocentric).
        let (lat, lon) = (e.lat.to_radians(), e.lon.to_radians());
        let up = ephem::ground::geodetic_to_ecef(lat, lon, 0.0, 1.0);
        let east = Vec3::Z.cross(up).normalized();
        let north = up.cross(east);
        let h = e.heading_deg.to_radians();
        // Mesh +z (forward) points at compass azimuth h from north toward
        // east; (u x f, u, f) is right-handed and at h=0 maps mesh +x->west,
        // +y->up, +z->north — the left-handed MSH frame embedded without
        // mirroring (module docs).
        let f = to_world(north) * h.cos() + to_world(east) * h.sin();
        let u = to_world(up);
        out.push(PlacedScenery {
            key: e.mesh,
            scale: e.scale,
            pos,
            rot: from_cols(u.cross(f), u, f),
        });
    }
    out
}

/// One GPU part of a scenery mesh (flat material tint, no textures —
/// the accepted precedent for vendored meshes without a texture tree).
pub struct SceneryPart {
    pub mesh: GpuMesh,
    pub albedo: [f32; 4],
}

/// The manifest's meshes, uploaded once per scenario boot. Like
/// [`crate::VesselModels`] but from embedded bytes, not an asset scan.
pub struct SceneryModels {
    models: Vec<(&'static str, Vec<SceneryPart>)>,
}

impl SceneryModels {
    pub fn new(renderer: &Renderer) -> Self {
        let mut models = Vec::new();
        for e in merged_scenery() {
            if models.iter().any(|(k, _)| *k == e.mesh) {
                continue;
            }
            // T51: cfg entries may name a mesh the embedded table lacks —
            // placed CPU-side by ksc_scenery, drawn nothing (warn once).
            let Some(key) = embedded_mesh_key(e.mesh) else {
                eprintln!(
                    "scenery: mesh {:?} has no embedded bytes — not drawn",
                    e.mesh
                );
                continue;
            };
            let mesh = embedded(key);
            // One part per distinct material diffuse (same bucketing idea as
            // VesselModels::split_parts, minus texture resolution).
            let mut buckets: Vec<([f32; 4], Vec<usize>)> = Vec::new();
            for (i, g) in mesh.groups.iter().enumerate() {
                // T46 draw gate: invisible groups never enter a part
                // (same rule as VesselModels::split_parts).
                if g.vertices.is_empty() || !g.visible {
                    continue;
                }
                let albedo = mesh
                    .materials
                    .get(g.material.unwrap_or(usize::MAX))
                    .map(|m| m.diffuse)
                    .unwrap_or([0.75, 0.75, 0.77, 1.0]);
                match buckets.iter_mut().find(|(a, _)| *a == albedo) {
                    Some(b) => b.1.push(i),
                    None => buckets.push((albedo, vec![i])),
                }
            }
            let parts = buckets
                .into_iter()
                .map(|(albedo, idx)| {
                    let mut sub = msh::Mesh {
                        name: mesh.name.clone(),
                        groups: idx.iter().map(|&i| mesh.groups[i].clone()).collect(),
                        materials: mesh.materials.clone(),
                        textures: mesh.textures.clone(),
                        ..Default::default()
                    };
                    sub.line_groups.clear();
                    SceneryPart {
                        mesh: renderer.upload_mesh(&sub),
                        albedo,
                    }
                })
                .collect();
            models.push((e.mesh, parts));
        }
        SceneryModels { models }
    }

    /// GPU parts for a manifest mesh key (empty for line-only meshes).
    pub fn parts(&self, key: &str) -> &[SceneryPart] {
        self.models
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, p)| &p[..])
            .unwrap_or(&[])
    }
}

/// Draw items for placed scenery in the given view: true scale (no locator
/// floor — scenery is ground geometry), lit by the real sun (same
/// `light_dir` uniform as the planets, so scenery shading matches the
/// sun-lit ground).
pub fn scenery_items<'a>(
    models: &'a SceneryModels,
    placed: &[PlacedScenery],
    view: &RenderView,
) -> Vec<DrawItem<'a>> {
    let mut items = Vec::new();
    for p in placed {
        let ldir = (Vec3::ZERO - p.pos).normalized(); // REAL sun (render frame origin)
        let light = [ldir.x as f32, ldir.y as f32, ldir.z as f32];
        for part in models.parts(p.key) {
            items.push(DrawItem {
                mesh: &part.mesh,
                transform: ModelTransform::scaled(p.rot, p.pos * view.scale, p.scale * view.scale),
                albedo: part.albedo,
                textures: None,
                light_dir: light,
                lit: true,
                light_override: true,
                transparent: false,
                dome: false,
            });
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eph_mjd() -> (ephem::Ephemeris, Mjd) {
        // Same epoch as dg_launch.scn.
        (ephem::Ephemeris::new(), Mjd::new(60000.0))
    }

    #[test]
    fn manifest_is_sane_and_ksc_clustered() {
        // Cluster bound: 0.05 deg of the LC-39 area centre.
        for e in KSC_MANIFEST {
            assert!(e.lat.is_finite() && e.lon.is_finite() && e.alt_m.is_finite());
            assert!(
                (e.lat - 28.6066).abs() < 0.05 && (e.lon + 80.6277).abs() < 0.05,
                "{} outside the KSC cluster: {},{}",
                e.mesh,
                e.lat,
                e.lon
            );
            assert!((0.0..360.0).contains(&e.heading_deg));
            assert!(e.scale > 0.0 && e.scale <= 100.0);
        }
        assert_eq!(KSC_MANIFEST.len(), 16);
    }

    #[test]
    fn every_manifest_mesh_resolves_and_has_triangles() {
        for e in KSC_MANIFEST {
            let m = embedded(e.mesh);
            if e.mesh == "KSC_10" {
                // Line-perimeter mesh: 4 vertices but no triangle indices.
                assert_eq!(
                    m.groups.iter().map(|g| g.indices.len() / 3).sum::<usize>(),
                    0
                );
                assert!(m.groups.iter().map(|g| g.vertices.len()).sum::<usize>() > 0);
                continue;
            }
            let tris: usize = m.groups.iter().map(|g| g.indices.len() / 3).sum();
            assert!(tris > 0, "{} has no triangles", e.mesh);
        }
    }

    #[test]
    fn pad_anchor_matches_dg_launch_spawn() {
        // Anchor alignment: the scn spawn POS and the LC-39A pad entry are
        // the same authored point (module docs), so a landed DG sits on it.
        let scn_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/dg_launch.scn");
        let scn = scn::parse_file(&scn_path).expect("dg_launch.scn parses");
        let v = scn.vessels.first().expect("one vessel");
        let raw = v
            .unknown
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("pos"))
            .map(|(_, s)| s.as_str())
            .expect("POS line");
        let mut it = raw.split_whitespace();
        let lon: f64 = it.next().unwrap().parse().unwrap();
        let lat: f64 = it.next().unwrap().parse().unwrap();
        let pad = KSC_MANIFEST
            .iter()
            .find(|e| e.mesh == "KSC_4")
            .expect("39A deck entry");
        let same = (pad.lat - lat).abs() < 1e-9 && (pad.lon - lon).abs() < 1e-9;
        assert!(same, "pad entry {lat},{lon} != scn spawn");
        // Sanity: the authored anchor is < 200 m from the published 39A
        // coordinate cited in the module docs.
        let r = 6_371_010.0f64;
        let dp = (pad.lat - 28.60833).to_radians();
        let dl = (pad.lon + 80.60444).to_radians() * pad.lat.to_radians().cos();
        let dist = r * (dp * dp + dl * dl).sqrt();
        assert!(dist < 200.0, "anchor {dist:.1} m from published LC-39A");
    }

    #[test]
    fn physics_anchor_table_mirrors_scenery() {
        // T56 (issue #14): the physics bridge resolves named landing bases
        // (`BASE KSC:1` etc.) against its own LC39A_ANCHOR; it must stay
        // byte-identical to this crate's T42 pad anchor.
        assert_eq!(physics::bridge::LC39A_ANCHOR, LC39A_ANCHOR);
        assert!(physics::bridge::named_base_anchor("KSC").is_some());
        assert!(physics::bridge::named_base_anchor("lc-39 A").is_some());
        assert!(physics::bridge::named_base_anchor("Habana").is_none());
    }

    #[test]
    fn world_placement_tracks_landed_vessels_at_two_epochs() {
        let (eph, mjd) = eph_mjd();
        let late = ksc_scenery(&eph, &Mjd(mjd.0 + 0.25)); // +6 h
        for dmjd in [0.0, 0.25] {
            let t = Mjd(mjd.0 + dmjd);
            let placed = ksc_scenery(&eph, &t);
            assert_eq!(placed.len(), KSC_MANIFEST.len());
            for (e, p) in KSC_MANIFEST.iter().zip(&placed) {
                // Exactly where landed_surface_state puts a vessel at the
                // entry's own lat/lon/alt, in the render frame.
                let st =
                    physics::bridge::landed_surface_state(&eph, "Earth", e.lat, e.lon, e.alt_m, &t)
                        .unwrap();
                let want = vessel_ecliptic_pos(&eph, &t, "Earth", &st.pos).unwrap();
                assert!(
                    (want - p.pos).norm() < 1e-6,
                    "{} off the landed-vessel surface frame at +{} d",
                    e.mesh,
                    dmjd
                );
                // Orthonormal, right-handed rotation.
                let id = p.rot * p.rot.transpose();
                for i in 0..3 {
                    for j in 0..3 {
                        assert!((id.m[i][j] - if i == j { 1.0 } else { 0.0 }).abs() < 1e-9);
                    }
                }
                assert!((p.rot.det() - 1.0).abs() < 1e-9);
            }
        }
        // Earth-rotation sync: over 6 h the complex rides through the
        // render frame (rotation + orbit), not a frozen constant.
        let a = ksc_scenery(&eph, &mjd);
        assert!(
            (a[0].pos - late[0].pos).norm() > 1.0e6,
            "scenery did not move with the Earth over 6 h"
        );
    }

    #[test]
    fn local_up_and_heading_point_where_authored() {
        let (eph, mjd) = eph_mjd();
        let placed = ksc_scenery(&eph, &mjd);
        let earth = eph.heliocentric("Earth", &mjd).unwrap();
        for (e, p) in KSC_MANIFEST.iter().zip(&placed) {
            // Mesh +y (column 2) is local vertical: parallel to up.
            let up = (p.pos - earth).normalized();
            let ycol = p.rot * Vec3::Y;
            assert!(up.dot(ycol) > 0.999999, "{}: mesh up not vertical", e.mesh);
        }
        // Crawlerway strip's +z axis (column 3) aims at the VAB entry.
        let i9 = KSC_MANIFEST.iter().position(|e| e.mesh == "KSC_9").unwrap();
        let iv = KSC_MANIFEST.iter().position(|e| e.mesh == "Vab").unwrap();
        let to_vab = (placed[iv].pos - placed[i9].pos).normalized();
        let strip_z = placed[i9].rot * Vec3::Z;
        assert!(to_vab.dot(strip_z) > 0.999, "crawlerway +z not at VAB");
    }
}
