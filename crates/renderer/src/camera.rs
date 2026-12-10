// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Camera math for the renderer: [`Mat4`], `look_at` view basis, and a
//! right-handed perspective projection with wgpu's `[0, 1]` depth range.
//!
//! `obcore` stays a pure f64 math crate (Mat3/Vec3 only); the f32, GPU-facing
//! 4x4 matrix lives here.

use obcore::{Mat3, Vec3};

/// Row-major f32 4x4 matrix (column vectors: `M * v`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    pub r: [[f32; 4]; 4],
}

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4 {
        r: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    /// 4x4 homogeneous matrix from a rotation and a translation: `p -> R*p + t`.
    pub fn from_rot_trans(rot: Mat3, t: Vec3) -> Mat4 {
        let m = rot.m;
        Mat4 {
            r: [
                [m[0][0] as f32, m[0][1] as f32, m[0][2] as f32, t.x as f32],
                [m[1][0] as f32, m[1][1] as f32, m[1][2] as f32, t.y as f32],
                [m[2][0] as f32, m[2][1] as f32, m[2][2] as f32, t.z as f32],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    /// Matrix product `self * b` (row-major).
    pub fn mul(&self, b: &Mat4) -> Mat4 {
        let mut r = [[0.0f32; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                r[i][j] = (0..4).map(|k| self.r[i][k] * b.r[k][j]).sum();
            }
        }
        Mat4 { r }
    }

    /// Append matrix entries in column-major order (WGSL `mat4x4` uniform layout).
    pub fn write_cols(&self, out: &mut Vec<f32>) {
        for c in 0..4 {
            for r in 0..4 {
                out.push(self.r[r][c]);
            }
        }
    }
}

/// Right-handed `look_at`: returns the world-to-view rotation (rows = view
/// basis `s`, `u`, `-f`) and translation, so the camera looks along its -Z.
/// `view * p == rot * p + t`.
pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> (Mat3, Vec3) {
    let f = (target - eye).normalized();
    let s = f.cross(up).normalized();
    let u = s.cross(f);
    let rot = Mat3::new([s.x, s.y, s.z], [u.x, u.y, u.z], [-f.x, -f.y, -f.z]);
    let t = -(rot * eye);
    (rot, t)
}

/// Full view matrix for [`look_at`].
pub fn view_matrix(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    let (rot, t) = look_at(eye, target, up);
    Mat4::from_rot_trans(rot, t)
}

/// Perspective projection, vertical FOV in radians, wgpu depth `[0, 1]`.
/// Maps view-space `-near` -> 0 and `-far` -> 1 (verified in tests).
pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let y = 1.0 / (fov_y * 0.5).tan();
    let x = y / aspect;
    let z0 = far / (near - far);
    let z1 = near * far / (near - far);
    Mat4 {
        r: [
            [x, 0.0, 0.0, 0.0],
            [0.0, y, 0.0, 0.0],
            [0.0, 0.0, z0, z1],
            [0.0, 0.0, -1.0, 0.0],
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_at_from_plus_z_is_view_translation() {
        let eye = Vec3::new(0.0, 0.0, 3.0);
        let (rot, t) = look_at(eye, Vec3::ZERO, Vec3::Y);
        // Looking down -Z with default basis: rotation is identity...
        assert_eq!(rot, Mat3::identity());
        // ...and the origin lands at view-space z = -3.
        let v = rot * Vec3::ZERO + t;
        assert!((v - Vec3::new(0.0, 0.0, -3.0)).norm() < 1e-12);
    }

    #[test]
    fn perspective_maps_near_far_to_depth_range() {
        let (near, far) = (0.1f32, 100.0f32);
        let p = perspective(std::f32::consts::FRAC_PI_3, 1.0, near, far);
        for (zd, want) in [(-near, 0.0f32), (-far, 1.0)] {
            // clip = p * (0,0,zd,1); ndc_z = clip.z / clip.w, clip.w = -zd
            let cz = p.r[2][2] * zd + p.r[2][3];
            let cw = p.r[3][2] * zd;
            assert!((cz / cw - want).abs() < 1e-5, "z={zd}");
        }
    }
}
