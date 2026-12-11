// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T24 Saturn rings: flat annulus mesh + procedurally generated radial ring
//! texture. NO asset files: the texture is synthesised here at scene-build
//! time (upstream ships no ring texture; D3D9Client's `RingMgr.cpp` renders
//! viewer rings from code, procedural textures are its norm — checked
//! `RingMgr.h`: it defines only `RingManager(planet, inner_rad, outer_rad)`,
//! no radius constants and no alpha-profile comments, so the radii below are
//! cited from the standard Voyager-era figures instead).
//!
//! Geometry: one flat quad strip in the model XY plane (z = 0), vertices on
//! the inner/outer circles, normal +Z. The scene pipeline draws with
//! `cull_mode: None` (msh winding is not guaranteed), so ONE winding order
//! already renders both faces — no duplicated strip. Ring lighting uses the
//! unlit item path: with a single flat plane normal the Lambert path would
//! put the whole ring at ambient-only whenever the planet's north pole
//! leans away from the sun (e.g. the top-down overview), so the radial
//! luminance profile is baked into the texture instead ("unlit-ish"), and
//! the visible banding comes entirely from texture rgb x alpha.
//!
//! Radial profile (r in Saturn equatorial radii, Voyager standard boundaries;
//! artistic approximation — optical depth simplified to one alpha per band):
//!
//! ```text
//!   C ring   1.240 .. 1.525   faint    alpha 0.05..0.25, lum 110..150
//!   B ring   1.525 .. 1.950   brightest inner band, alpha 0.85, lum 215
//!   Cassini  1.950 .. 2.030   division gap, alpha 0.03 (< 0.05 gate)
//!   A ring   2.030 .. 2.270   bright outer band, alpha 0.75, lum 190
//!   Encke    2.214 .. 2.222   thin gap inside A, alpha 0.10
//! ```
//!
//! Inner/outer span 1.24/2.27 Saturn radii = C-ring inner edge / A-ring
//! outer edge (matches the task-brief defaults; the brief's Cassini-gap
//! sketch at 0.42 of span is NOT real-proportioned — the real division sits
//! at (1.95-1.24)/(2.27-1.24) = 0.69 of the span, and since RingMgr.cpp
//! carries no numbers to cite, the real proportions win per the brief's own
//! "per real Saturn proportions" clause).
//!
//! Texture encoding: 1D radial profile stored as an `RING_TEX_WIDTH` x 1
//! RGBA image; the mesh carries u = normalised radial position
//! ((r - inner)/(outer - inner), v = 0.5), so bilinear sampling reproduces
//! the band edges (alpha jumps get ~1 px of AA at the mesh's own resolution).

use crate::RgbaImage;
use image::Rgba;
use obcore::Vec3;

/// Saturn ring span in Saturn equatorial radii (C-ring inner edge).
pub const SATURN_RING_MIN_R: f64 = 1.24;
/// Saturn ring span in Saturn equatorial radii (A-ring outer edge).
pub const SATURN_RING_MAX_R: f64 = 2.27;

/// Width of the generated 1D ring profile texture (height is always 1).
pub const RING_TEX_WIDTH: u32 = 512;

/// Flat annulus in the model XY plane: `segments` quads between the circles
/// of radius `inner_r` and `outer_r`. Vertex UVs: u = 0 on the inner circle,
/// u = 1 on the outer (radial texture coordinate), v = 0.5. Normals +Z.
/// Single winding — the renderer draws without back-face culling.
pub fn ring_mesh(inner_r: f64, outer_r: f64, segments: usize) -> msh::Mesh {
    assert!(
        outer_r > inner_r && inner_r > 0.0,
        "ring: need 0 < inner < outer"
    );
    let seg = segments.max(3);
    let mut vertices = Vec::with_capacity(2 * (seg + 1));
    for j in 0..=seg {
        let th = 2.0 * std::f64::consts::PI * j as f64 / seg as f64;
        let (st, ct) = (th.sin(), th.cos());
        for (r, u) in [(inner_r, 0.0f32), (outer_r, 1.0)] {
            vertices.push(msh::Vertex {
                pos: Vec3::new(r * ct, r * st, 0.0),
                norm: Vec3::Z,
                uv: (u, 0.5),
            });
        }
    }
    let mut indices = Vec::with_capacity(2 * seg);
    for j in 0..seg {
        let a = (2 * j) as u16; // inner[j]
        indices.extend_from_slice(&[[a, a + 1, a + 2], [a + 1, a + 3, a + 2]]);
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

/// Band edge at a radius in Saturn radii, normalised to the texture axis.
fn band(r_sat: f64) -> f64 {
    (r_sat - SATURN_RING_MIN_R) / (SATURN_RING_MAX_R - SATURN_RING_MIN_R)
}

/// Procedural Saturn ring texture (`RING_TEX_WIDTH` x 1 RGBA8): radial
/// luminance + alpha profile per module docs. Sampled by the ring mesh's u.
pub fn ring_texture() -> RgbaImage {
    // (u_start, alpha 0..255, luminance 0..255) band table over the span:
    // the value of the LAST edge with u_start <= u is active at u.
    let bands: [(f64, u8, u8); 6] = [
        (band(1.240), 20, 110),  // C ring (faint; alpha ramps in below)
        (band(1.525), 217, 215), // B ring: brightest inner band (alpha 0.85)
        (band(1.950), 8, 80),    // Cassini division (alpha 0.03 < 0.05)
        (band(2.030), 191, 190), // A ring (alpha 0.75)
        (band(2.214), 26, 80),   // Encke gap
        (band(2.222), 191, 190), // A ring outer of Encke
    ];
    let mut img = RgbaImage::from_pixel(RING_TEX_WIDTH, 1, Rgba([80, 70, 60, 255]));
    for x in 0..RING_TEX_WIDTH {
        let u = x as f64 / (RING_TEX_WIDTH - 1) as f64;
        let (mut a, mut l) = (bands[0].1, bands[0].2);
        for &(e, ba, bl) in bands.iter() {
            if u >= e {
                a = ba;
                l = bl;
            }
        }
        // C ring fades 20 -> 64 alpha across its span (table start only).
        if u < bands[1].0 {
            let t = u / bands[1].0;
            a = (20.0 + t * 44.0) as u8;
            l = (110.0 + t * 40.0) as u8;
        }
        // Ring material is a pale tan: scale the profile luminance warm.
        img.put_pixel(
            x,
            0,
            Rgba([l, (l as f32 * 0.93) as u8, (l as f32 * 0.80) as u8, a]),
        );
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_mesh_bounds_and_uv() {
        let m = ring_mesh(1.24, 2.27, 64);
        let g = &m.groups[0];
        let rmin = g
            .vertices
            .iter()
            .map(|v| v.pos.norm())
            .fold(f64::INFINITY, f64::min);
        let rmax = g
            .vertices
            .iter()
            .map(|v| v.pos.norm())
            .fold(0.0f64, f64::max);
        assert!((rmin - 1.24).abs() < 1e-9 && (rmax - 2.27).abs() < 1e-9);
        assert!(g.vertices.iter().all(|v| v.uv.0 == 0.0 || v.uv.0 == 1.0));
        assert_eq!(g.indices.len(), 2 * 64);
    }

    #[test]
    fn ring_profile_bands() {
        let t = ring_texture();
        let at = |r_sat: f64| -> (u8, u8) {
            let u = band(r_sat);
            let x = (u * (RING_TEX_WIDTH - 1) as f64).round() as u32;
            let p = t.get_pixel(x.min(RING_TEX_WIDTH - 1), 0);
            (p[0], p[3])
        };
        assert!(
            at(1.99).1 < 13,
            "Cassini alpha {} must be < 0.05*255",
            at(1.99).1
        );
        assert!(at(1.70).1 > 200, "B ring alpha must be ~0.85*255");
        assert!(
            at(2.12).1 > 160 && at(2.12).1 < 210,
            "A ring alpha ~0.75*255"
        );
        assert!(at(1.70).0 > at(2.12).0, "B brighter than A");
    }
}
