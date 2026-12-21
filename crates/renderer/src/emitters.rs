// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T48 (issue #8): light emitters v0 — scene-level beacons/floodlights and
//! per-vessel exterior lights, drawn as emissive translucent solids on the
//! EXISTING blend pipeline (T47 pinned translucency policy at `encode_items`
//! lib.rs: single blend variant, depth-test on / depth-write off,
//! back-to-front transparent block). No new pipeline.
//!
//! Upstream semantics anchor (2024 open tree — LightEmitter DOES exist):
//! - `Src/Orbiter/LightEmitter.cpp` — logical, device-independent light
//!   objects; `Activate(bool)` forwards to `Vessel::LightEmitterState`
//!   (LightEmitter.cpp:49-58).
//! - Vessel API `AddPointLight`/`AddSpotLight`/`DelLightEmitter`:
//!   `Src/Orbiter/Vessel.h:756-777`.
//! - Visibility enum `VIS_EXTERNAL=1, VIS_COCKPIT=2, VIS_ALWAYS=3`:
//!   `Orbitersdk/include/OrbiterAPI.h:735`; DG sets `VIS_COCKPIT` for
//!   cockpit light and `VIS_ALWAYS` for the beacon
//!   (`Src/Vessel/DeltaGlider/LightSubsys.cpp:242,389`).
//! - DG rear beacon is a real upstream point light:
//!   `AddPointLight(_V(0,0,-10), 200, …)` — `DeltaGlider.cpp:1173`.
//! NOT in the tree: any core keyboard light key (`Src/Orbiter/Keymap.cpp`
//! has zero light bindings; DG toggles lights from the VC panel switch,
//! LightSubsys.cpp:435), and no `.cfg` file declares LIGHT groups
//! (`Src/Vessel/ISS/Config/ISS.cfg`: zero light tokens — upstream issue #433
//! "stock ISS lacks exterior lights" is consistent). So: the L key and all
//! mount offsets below are OUR authored placements, same provenance
//! discipline as the T42 scenery manifest — except the DG rear beacon,
//! cited from DeltaGlider.cpp:1173.
//!
//! Visibility rule interpretation (issue #8 "emitters always render
//! regardless of occluder distance checks upstream got wrong"): emitters
//! are NEVER dropped by distance/size heuristics — one DrawItem per emitter,
//! every frame, no locator-floor/`min_dot` billboard culling applies. They
//! ARE depth-tested normally, so a planet in front still occludes (the rule
//! targets upstream's distance-culling bug, not drawing through planets).
//!
//! Day/night: scene emitters render only while the local sun is below the
//! horizon at the pad (see [`ksc_emitters`]); vessel lights are always on
//! (no per-vessel lighting-state model yet — documented shortcut).

use crate::bodies::RenderView;
use crate::scenario::vessel_ecliptic_pos;
use crate::{DrawItem, GpuMesh, ModelTransform};
use obcore::{Mat3, Mjd, Vec3};

/// Emitter geometry kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EmitterKind {
    /// Omnidirectional glow: unit sphere scaled to `radius`.
    Point,
    /// Directional glow: unit cone (apex at origin, base at local z=1,
    /// see `crate::dockdebug::cone_mesh`) along `dir_world`, `radius` long.
    Beam { dir_world: Vec3 },
}

/// Authored scene emitter: surface-anchored like T42 scenery.
pub struct SceneEmitter {
    pub lat: f64,
    pub lon: f64,
    /// Emitter height above the reference sphere [m].
    pub alt_m: f64,
    /// Glow radius [m] (Point) or beam length [m].
    pub radius: f64,
    /// Emissive tint, linear rgb.
    pub color: [f32; 3],
    pub kind: EmitterKind,
    pub note: &'static str,
}

/// KSC scene emitters. All placements AUTHORED by us (no upstream
/// placement data exists — Base.cfg is a 46-line stub, see scenery.rs
/// module docs). Provenance:
/// - Floodlights: two mast lights on the LC-39A pad corner, offset ~30 m
///   N/S of the pad anchor (`LC39A_ANCHOR`, scenery.rs) at 45 m mast
///   height — real 39A flood masts are ~50 m; authored positions.
/// - Clock tower beacon: the historic KSC clock tower stands near 39A;
///   position authored ~40 m NE of the anchor, 90 m tower top, red beacon
///   (aviation-obstruction style, our authored colour).
pub const KSC_EMITTERS: &[SceneEmitter] = &[
    SceneEmitter {
        lat: 28.60834,
        lon: -80.60400,
        alt_m: 45.0,
        radius: 6.0,
        color: [1.0, 0.97, 0.85],
        kind: EmitterKind::Point,
        note: "LC-39A pad floodlight mast N (authored)",
    },
    SceneEmitter {
        lat: 28.60780,
        lon: -80.60400,
        alt_m: 45.0,
        radius: 6.0,
        color: [1.0, 0.97, 0.85],
        kind: EmitterKind::Point,
        note: "LC-39A pad floodlight mast S (authored)",
    },
    SceneEmitter {
        lat: 28.60843,
        lon: -80.60353,
        alt_m: 90.0,
        radius: 3.0,
        color: [1.0, 0.12, 0.08],
        kind: EmitterKind::Point,
        note: "KSC clock tower beacon (authored)",
    },
];

/// One scene emitter placed in the heliocentric ecliptic render frame.
#[derive(Debug, Clone)]
pub struct PlacedEmitter {
    pub pos: Vec3,
    pub radius: f64,
    pub color: [f32; 3],
    pub kind: EmitterKind,
}

/// Place the KSC emitter manifest like `crate::scenery::ksc_scenery` does
/// for meshes: `landed_surface_state` + `vessel_ecliptic_pos`, so emitters
/// ride the rotating Earth on exactly the same math as scenery/vessels.
/// Day/night gate: emitters are skipped while the local sun is above the
/// horizon at the pad (real flood masts/beacons run after dark). v0 used a
/// fixed always-on shortcut; this is the sun-position upgrade the module
/// docs called for — per-emitter local-up vs sun-bearing test, no new state.
pub fn ksc_emitters(eph: &ephem::Ephemeris, mjd: &Mjd) -> Vec<PlacedEmitter> {
    let earth = eph.heliocentric("Earth", mjd);
    KSC_EMITTERS
        .iter()
        .filter_map(|e| {
            let st =
                physics::bridge::landed_surface_state(eph, "Earth", e.lat, e.lon, e.alt_m, mjd)?;
            let pos = vessel_ecliptic_pos(eph, mjd, "Earth", &st.pos)?;
            if let Some(ep) = earth {
                let up = (pos - ep).normalized();
                if up.dot((Vec3::ZERO - pos).normalized()) > 0.0 {
                    return None; // local daytime at the pad: lights off
                }
            }
            Some(PlacedEmitter {
                pos,
                radius: e.radius,
                color: e.color,
                kind: e.kind,
            })
        })
        .collect()
}

/// Meshes the emitter pass needs (uploaded once by the app, same
/// unit meshes as the rest of the renderer: uv_sphere + debug cone).
pub struct EmitterMeshes<'a> {
    pub sphere: &'a GpuMesh,
    pub cone: &'a GpuMesh,
}

/// Emissive tint for an emitter: flat colour, `lit=false`, and
/// `transparent=true` so the item rides the pinned blend pipeline
/// (depth-tested, depth-write off, auto back-to-front sorted).
fn glow_item<'a>(
    mesh: &'a GpuMesh,
    rot: Mat3,
    pos_world: Vec3,
    scale: f64,
    color: [f32; 3],
    alpha: f32,
    view: &RenderView,
) -> DrawItem<'a> {
    DrawItem {
        mesh,
        transform: ModelTransform::scaled(rot, pos_world * view.scale, scale * view.scale),
        albedo: [color[0], color[1], color[2], alpha],
        textures: None,
        light_dir: [0.0; 3],
        lit: false,
        light_override: false,
        transparent: true,
        dome: false,
    }
}

/// Draw items for placed scene emitters: one item per emitter, ALWAYS —
/// no distance/size culling (module docs). Beam direction for v0 scene
/// emitters is straight down at the pad (dir_world supplied by caller in
/// `EmitterKind::Beam`; Points need no orientation).
pub fn emitter_items<'a>(
    meshes: &EmitterMeshes<'a>,
    placed: &[PlacedEmitter],
    view: &RenderView,
) -> Vec<DrawItem<'a>> {
    let mut items = Vec::with_capacity(placed.len());
    for p in placed {
        match p.kind {
            EmitterKind::Point => items.push(glow_item(
                meshes.sphere,
                Mat3::IDENTITY,
                p.pos,
                p.radius,
                p.color,
                0.85,
                view,
            )),
            EmitterKind::Beam { dir_world } => {
                // Cone apex at the emitter, base along dir_world, length
                // = radius (unit-cone contract from dockdebug::cone_mesh:
                // apex at origin, base disc at local z = 1).
                let f = dir_world.normalized();
                let seed = if f.dot(Vec3::Z).abs() < 0.9 {
                    Vec3::Z
                } else {
                    Vec3::X
                };
                let x = seed.cross(f).normalized();
                let y = f.cross(x);
                let rot = Mat3::new([x.x, y.x, f.x], [x.y, y.y, f.y], [x.z, y.z, f.z]);
                items.push(glow_item(
                    meshes.cone,
                    rot,
                    p.pos,
                    p.radius,
                    p.color,
                    0.35,
                    view,
                ));
            }
        }
    }
    items
}

/// Authored exterior-light mount on a vessel, body frame.
pub struct VesselLightMount {
    /// Vessel class (case-insensitive, matches renderer class lookup).
    pub class: &'static str,
    /// Body-frame position [m] (mesh frame: +x right, +y up, +z forward —
    /// same convention the vendored MSHs use).
    pub offset: Vec3,
    /// Glow radius [m].
    pub radius: f64,
    pub color: [f32; 3],
    /// Provenance: `upstream` = cited from ref tree, `authored` = ours.
    pub provenance: &'static str,
}

/// v0 exterior-light registry. Upstream has NO per-vessel light-group cfg
/// syntax (ISS.cfg: zero light tokens — issue #433), so every mount here
/// is authored BY US except the DG rear beacon (DeltaGlider.cpp:1173
/// `AddPointLight(_V(0,0,-10), 200, …)`: tail cone, 10 m aft of origin).
/// Vessels with no entry simply have no lights (honest v0).
pub const VESSEL_LIGHT_MOUNTS: &[VesselLightMount] = &[
    // --- DeltaGlider (class `DG-S`) ---
    VesselLightMount {
        class: "DG-S",
        offset: Vec3::new(0.0, 0.0, -10.0),
        radius: 1.2,
        color: [1.0, 0.1, 0.08],
        provenance: "upstream: DeltaGlider.cpp:1173 rear beacon (0,0,-10)",
    },
    VesselLightMount {
        class: "DG-S",
        offset: Vec3::new(0.0, 1.2, 7.0),
        radius: 1.0,
        color: [1.0, 1.0, 0.95],
        provenance: "authored: nose formation light (no upstream token)",
    },
    // --- ShuttleA (Atlantis stand-in mesh) ---
    VesselLightMount {
        class: "ShuttleA",
        offset: Vec3::new(0.0, 2.4, 15.0),
        radius: 1.2,
        color: [1.0, 1.0, 0.95],
        provenance: "authored: nose formation lights (no upstream token)",
    },
    VesselLightMount {
        class: "ShuttleA",
        offset: Vec3::new(0.0, 1.0, -18.0),
        radius: 1.0,
        color: [1.0, 0.1, 0.08],
        provenance: "authored: tail beacon (no upstream token)",
    },
    // --- ISS (issue #433: stock ISS has NO lights upstream — all authored) ---
    VesselLightMount {
        class: "ISS",
        offset: Vec3::new(0.0, 6.0, 0.0),
        radius: 1.5,
        color: [1.0, 1.0, 0.95],
        provenance: "authored: mast formation light (upstream lacks ISS lights, #433)",
    },
    VesselLightMount {
        class: "ISS",
        offset: Vec3::new(-30.0, -4.0, 0.0),
        radius: 1.2,
        color: [1.0, 0.1, 0.08],
        provenance: "authored: port tip nav light (upstream lacks ISS lights, #433)",
    },
    VesselLightMount {
        class: "ISS",
        offset: Vec3::new(30.0, -4.0, 0.0),
        radius: 1.2,
        color: [0.08, 1.0, 0.2],
        provenance: "authored: starboard tip nav light (upstream lacks ISS lights, #433)",
    },
];

/// Mounts for a vessel class (empty = vessel has no lights v0).
pub fn mounts_for_class(class: &str) -> Vec<&'static VesselLightMount> {
    VESSEL_LIGHT_MOUNTS
        .iter()
        .filter(|m| m.class.eq_ignore_ascii_case(class))
        .collect()
}

/// Draw items for one vessel's exterior lights, parented to its pose:
/// world = vessel_pos + body_rot·offset, scaled into the render frame like
/// every other draw item. `lights_on` false = empty (the toggle seam).
pub fn vessel_light_items<'a>(
    sphere: &'a GpuMesh,
    class: &str,
    body_rot: Mat3,
    vessel_pos: Vec3,
    lights_on: bool,
    view: &RenderView,
) -> Vec<DrawItem<'a>> {
    if !lights_on {
        return Vec::new();
    }
    mounts_for_class(class)
        .into_iter()
        .map(|m| {
            let pos = vessel_pos + body_rot * m.offset;
            glow_item(sphere, Mat3::IDENTITY, pos, m.radius, m.color, 0.85, view)
        })
        .collect()
}
