// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T44 (issue #5): docking debug draw — the diagnostic intent of upstream
//! PR 743 (collider debug visuals for the Orbiter #737 docking bug). We
//! have no colliders (capture is analytic, [`physics::dockcap`]), so the
//! equivalent diagnostic is the *decision geometry itself*: per undocked
//! hardpoint, a node marker at the port, an axis pointer along the capture
//! axis, and the translucent capture cone.
//!
//! Line-free by construction: the renderer has no line primitives, so the
//! shapes are a unit sphere ([`crate::uv_sphere`], already uploaded) and
//! procedural cones built here — the axis pointer is just a narrow cone.
//! Flat emissive tints via `DrawItem` — no shader changes.

use crate::{locator_scale, DrawItem, GpuMesh, ModelTransform, RenderView};
use obcore::{Mat3, Vec3};

/// One hardpoint evaluated into world (ephemeris) frame for drawing —
/// mirrors `physics::dockcap::WorldHardpoint` plus its gate geometry.
#[derive(Clone, Copy, Debug)]
pub struct DockPortDebug {
    /// Port origin, world [m].
    pub pos: Vec3,
    /// Body→world rotation (port axes are rotated by it).
    pub rot: Mat3,
    /// Capture axis, world (unit).
    pub dir: Vec3,
    /// Capture radius [m] (`HardpointGeom::capture_radius`).
    pub capture_radius: f64,
    /// Capture cone half-angle [rad].
    pub cone_half_angle: f64,
}

/// Which debug shape a transform belongs to (app maps to the uploaded
/// meshes / tints).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockDebugPart {
    /// Small sphere at the port origin.
    Node,
    /// Narrow cone along the capture axis (port frame Z pointer).
    Axis,
    /// Translucent capture cone (half-angle, capture_radius long).
    Cone,
}

/// Procedural cone: apex at the origin, base disc at local `z = 1`, base
/// radius `tan(half_angle)` — so a uniform scale of `capture_radius`
/// reproduces the real gate cone exactly. Unit length keeps `DrawItem`'s
/// uniform-scale contract. Normals point outward along the side; the
/// debug pass draws emissive anyway.
pub fn cone_mesh(half_angle: f64, segments: usize) -> msh::Mesh {
    let segments = segments.max(3);
    let r = half_angle.max(1e-3).tan();
    let mut vertices = Vec::with_capacity(segments + 1);
    let apex_norm = Vec3::new(0.0, 0.0, -1.0);
    vertices.push(msh::Vertex {
        pos: Vec3::ZERO,
        norm: apex_norm,
        uv: (0.5, 0.0),
    });
    for j in 0..=segments {
        let th = std::f64::consts::TAU * j as f64 / segments as f64;
        let (st, ct) = th.sin_cos();
        let p = Vec3::new(r * ct, r * st, 1.0);
        // outward side normal (ignores the slant's z-component sign flip:
        // emissive debug shapes, a plausible shading is enough)
        let n = Vec3::new(ct, st, -r).normalized();
        vertices.push(msh::Vertex {
            pos: p,
            norm: n,
            uv: (j as f32 / segments as f32, 1.0),
        });
    }
    let mut indices = Vec::with_capacity(segments);
    for j in 0..segments as u16 {
        indices.push([0, 1 + j, 2 + j]);
    }
    msh::Mesh {
        groups: vec![msh::MeshGroup {
            vertices,
            indices,
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// Rotation taking local +Z onto `dir` (roll arbitrary — the debug shapes
/// are roll-symmetric except the port node).
fn align_z(dir: Vec3) -> Mat3 {
    let z = dir.normalized();
    let hint = Vec3::X;
    let mut x = hint - z * hint.dot(z);
    if x.length_sqr() < 1e-9 {
        x = Vec3::Y - z * z.y;
    }
    let x = x.normalized();
    let y = z.cross(x);
    // Mat3::new takes ROWS; columns are x, y, z (body/port -> world)
    Mat3::new([x.x, y.x, z.x], [x.y, y.y, z.y], [x.z, y.z, z.z])
}

/// Flat per-part tints (emissive, alpha = blend weight for the cone).
pub fn dock_debug_tint(part: DockDebugPart) -> [f32; 4] {
    match part {
        DockDebugPart::Node => [1.0, 0.25, 0.25, 1.0],
        DockDebugPart::Axis => [0.3, 1.0, 0.4, 1.0],
        DockDebugPart::Cone => [0.35, 0.6, 1.0, 0.25],
    }
}

/// Pure geometry builder: per port, one (part, transform, tint) triple for
/// Node + Axis + Cone, in scaled render space (positions `* view.scale`,
/// sizes floored to a few pixels via [`locator_scale`] so the metre-sized
/// gates stay visible from orbit — same trick as the vessel locators).
pub fn dock_debug_transforms(
    ports: &[DockPortDebug],
    view: &RenderView,
    height_px: u32,
) -> Vec<(DockDebugPart, ModelTransform, [f32; 4])> {
    let mut out = Vec::with_capacity(ports.len() * 3);
    for p in ports {
        // pixel floor: draw the capture-radius-sized gate >= 8 px, never
        // below true scale (locator_scale only raises, capped separately)
        let dist = (p.pos - view.eye).norm();
        let gate_m = locator_scale(
            dist,
            p.capture_radius.max(0.05),
            height_px.max(1),
            f64::from(view.fov_y),
            8.0,
        );
        let s = gate_m * view.scale;
        let at = p.pos * view.scale;
        let rot = align_z(p.dir);
        out.push((
            DockDebugPart::Node,
            ModelTransform::scaled(Mat3::IDENTITY, at, s * 0.15),
            dock_debug_tint(DockDebugPart::Node),
        ));
        out.push((
            DockDebugPart::Axis,
            ModelTransform::scaled(rot, at, s * 0.6),
            dock_debug_tint(DockDebugPart::Axis),
        ));
        out.push((
            DockDebugPart::Cone,
            ModelTransform::scaled(rot, at, s),
            dock_debug_tint(DockDebugPart::Cone),
        ));
    }
    out
}

/// DrawItems for one debug frame: `node` = unit sphere mesh
/// ([`crate::uv_sphere`], the scene's already-uploaded fallback works),
/// `axis`/`cone` = [`cone_mesh`] uploads (narrow / gate half-angle).
pub fn dock_debug_items<'a>(
    node: &'a GpuMesh,
    axis: &'a GpuMesh,
    cone: &'a GpuMesh,
    ports: &[DockPortDebug],
    view: &RenderView,
    height_px: u32,
) -> Vec<DrawItem<'a>> {
    dock_debug_transforms(ports, view, height_px)
        .into_iter()
        .map(|(part, transform, albedo)| DrawItem {
            mesh: match part {
                DockDebugPart::Node => node,
                DockDebugPart::Axis => axis,
                DockDebugPart::Cone => cone,
            },
            transform,
            albedo,
            textures: None,
            light_dir: [1.0, 0.0, 0.0],
            lit: false,
            light_override: true,
            transparent: part == DockDebugPart::Cone,
            dome: false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cone_mesh_is_finite_and_well_formed() {
        let m = cone_mesh(10f64.to_radians(), 16);
        assert_eq!(m.groups.len(), 1);
        let g = &m.groups[0];
        assert_eq!(g.vertices.len(), 18, "apex + seam-duplicated ring");
        assert_eq!(g.indices.len(), 16, "one side triangle per segment");
        for v in &g.vertices {
            assert!(v.pos.x.is_finite() && v.pos.y.is_finite() && v.pos.z.is_finite());
        }
        // base ring sits at z = 1 with radius tan(half)
        let r = (10f64.to_radians()).tan();
        let v = &g.vertices[2];
        assert!((v.pos.z - 1.0).abs() < 1e-12);
        assert!((v.pos.length_sqr() - (1.0 + r * r)).abs() < 1e-9);
    }

    #[test]
    fn transforms_finite_for_port_pair() {
        let view = RenderView {
            eye: Vec3::new(1.0e6, 0.0, 0.0),
            target: Vec3::ZERO,
            up: Vec3::Z,
            scale: 1.0e-6,
            near: 1e-4,
            far: 10.0,
            fov_y: std::f64::consts::FRAC_PI_3 as f32,
            sky: false,
            min_dot_px: None,
        };
        let ports = [
            DockPortDebug {
                pos: Vec3::ZERO,
                rot: Mat3::IDENTITY,
                dir: Vec3::Z,
                capture_radius: 0.5,
                cone_half_angle: 10f64.to_radians(),
            },
            DockPortDebug {
                pos: Vec3::Z * 0.3,
                rot: Mat3::IDENTITY,
                dir: -Vec3::Z,
                capture_radius: 0.5,
                cone_half_angle: 10f64.to_radians(),
            },
        ];
        let t = dock_debug_transforms(&ports, &view, 800);
        assert_eq!(t.len(), 6, "node + axis + cone per port");
        for (part, tr, tint) in &t {
            let v = tr.translation;
            assert!(
                v.x.is_finite() && v.y.is_finite() && v.z.is_finite(),
                "{part:?}"
            );
            assert!(tr.scale.is_finite() && tr.scale > 0.0, "{part:?}");
            assert!(tint.iter().all(|t| t.is_finite()));
        }
        // debug gates are floored ABOVE true scale from orbit distances
        let cone = t.iter().find(|(p, ..)| *p == DockDebugPart::Cone).unwrap();
        assert!(
            cone.1.scale > 0.5 * view.scale,
            "pixel floor raises gate-sized debug"
        );
    }
}
