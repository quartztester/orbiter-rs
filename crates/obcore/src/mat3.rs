// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! f64 3x3 matrix, row-major, mirroring Orbiter's `Matrix` (Src/Orbiter/Vecmat.cpp).

use crate::vec3::Vec3;
use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3 {
    /// Row-major: m[row][col]
    pub m: [[f64; 3]; 3],
}

impl Mat3 {
    pub const IDENTITY: Mat3 = Mat3 {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    pub const fn new(r0: [f64; 3], r1: [f64; 3], r2: [f64; 3]) -> Self {
        Mat3 { m: [r0, r1, r2] }
    }

    pub const fn identity() -> Mat3 {
        Self::IDENTITY
    }

    pub fn transpose(self) -> Mat3 {
        let m = self.m;
        Mat3::new(
            [m[0][0], m[1][0], m[2][0]],
            [m[0][1], m[1][1], m[2][1]],
            [m[0][2], m[1][2], m[2][2]],
        )
    }

    /// Matrix product A * B (Orbiter `Matrix::operator*`).
    pub fn mat_mul(self, b: Mat3) -> Mat3 {
        let mut out = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                out[i][j] =
                    self.m[i][0] * b.m[0][j] + self.m[i][1] * b.m[1][j] + self.m[i][2] * b.m[2][j];
            }
        }
        Mat3 { m: out }
    }

    /// Returns a transpose * v (Orbiter `tmul`).
    pub fn tmul(self, v: Vec3) -> Vec3 {
        Vec3::new(
            self.m[0][0] * v.x + self.m[1][0] * v.y + self.m[2][0] * v.z,
            self.m[0][1] * v.x + self.m[1][1] * v.y + self.m[2][1] * v.z,
            self.m[0][2] * v.x + self.m[1][2] * v.y + self.m[2][2] * v.z,
        )
    }

    /// Determinant.
    pub fn det(self) -> f64 {
        let m = self.m;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    /// Rotation matrix for `angle` radians about a unit axis (right-hand rule):
    /// Rodrigues' formula, R = I + sin(a) K + (1-cos a) K^2, K = axis hat-matrix.
    pub fn rotation_about_axis(axis: Vec3, angle: f64) -> Mat3 {
        let a = axis.normalized();
        let (s, c) = (angle.sin(), angle.cos());
        let t = 1.0 - c;
        let (x, y, z) = (a.x, a.y, a.z);
        Mat3::new(
            [
                c + x * x * t,
                x * y * t - z * s,
                x * z * t + y * s,
            ],
            [
                y * x * t + z * s,
                c + y * y * t,
                y * z * t - x * s,
            ],
            [
                z * x * t - y * s,
                z * y * t + x * s,
                c + z * z * t,
            ],
        )
    }

    /// Convenience: rotations about the principal axes (right-hand rule).
    pub fn rotation_x(angle: f64) -> Mat3 {
        Self::rotation_about_axis(Vec3::X, angle)
    }
    pub fn rotation_y(angle: f64) -> Mat3 {
        Self::rotation_about_axis(Vec3::Y, angle)
    }
    pub fn rotation_z(angle: f64) -> Mat3 {
        Self::rotation_about_axis(Vec3::Z, angle)
    }
}

impl Mul<Vec3> for Mat3 {
    type Output = Vec3;
    /// A * b (Orbiter `mul(A, b)`).
    fn mul(self, v: Vec3) -> Vec3 {
        Vec3::new(
            self.m[0][0] * v.x + self.m[0][1] * v.y + self.m[0][2] * v.z,
            self.m[1][0] * v.x + self.m[1][1] * v.y + self.m[1][2] * v.z,
            self.m[2][0] * v.x + self.m[2][1] * v.y + self.m[2][2] * v.z,
        )
    }
}

impl Mul<Mat3> for Mat3 {
    type Output = Mat3;
    fn mul(self, b: Mat3) -> Mat3 {
        self.mat_mul(b)
    }
}

impl Mul<f64> for Mat3 {
    type Output = Mat3;
    fn mul(self, s: f64) -> Mat3 {
        Mat3 {
            m: self.m.map(|r| r.map(|v| v * s)),
        }
    }
}

impl Add for Mat3 {
    type Output = Mat3;
    fn add(self, b: Mat3) -> Mat3 {
        Mat3 {
            m: std::array::from_fn(|i| std::array::from_fn(|j| self.m[i][j] + b.m[i][j])),
        }
    }
}

impl Sub for Mat3 {
    type Output = Mat3;
    fn sub(self, b: Mat3) -> Mat3 {
        Mat3 {
            m: std::array::from_fn(|i| std::array::from_fn(|j| self.m[i][j] - b.m[i][j])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn max_abs_diff(a: Mat3, b: Mat3) -> f64 {
    (0..3)
        .flat_map(|i| (0..3).map(move |j| (a.m[i][j] - b.m[i][j]).abs()))
        .fold(0.0, f64::max)
}

    fn assert_m(a: Mat3, b: Mat3, eps: f64) {
        assert!(max_abs_diff(a, b) <= eps, "{a:?} vs {b:?}");
    }

    #[test]
    fn identity_mul() {
        let a = Mat3::new([2.0, -1.0, 0.5], [0.0, 3.0, 1.0], [-2.0, 0.25, 4.0]);
        assert_m(a * Mat3::identity(), a, 1e-15);
        assert_m(Mat3::identity() * a, a, 1e-15);
        assert_v(a * Vec3::X, Vec3::new(2.0, 0.0, -2.0), 1e-15); // column 0
    }

    fn assert_v(a: Vec3, b: Vec3, eps: f64) {
        assert!((a - b).norm() < eps, "{a:?} vs {b:?}");
    }

    #[test]
    fn transpose_flips() {
        let a = Mat3::new([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0]);
        assert_m(
            a.transpose(),
            Mat3::new([1.0, 4.0, 7.0], [2.0, 5.0, 8.0], [3.0, 6.0, 10.0]),
            0.0,
        );
        assert_m(a.transpose().transpose(), a, 0.0);
        // (A*B)^T = B^T * A^T
        let b = Mat3::new([0.5, 1.5, -1.0], [2.0, 0.0, 3.0], [1.0, -2.0, 0.25]);
        assert_m((a * b).transpose(), b.transpose() * a.transpose(), 1e-12);
    }

    #[test]
    fn matmul_associative_and_det() {
        let a = Mat3::new([1.0, 2.0, 3.0], [0.0, 1.0, 4.0], [5.0, 6.0, 0.0]);
        let b = Mat3::new([2.0, 0.0, 1.0], [1.0, 3.0, 0.0], [0.0, 1.0, 4.0]);
        let c = Mat3::new([1.0, 1.0, 1.0], [2.0, 0.0, 3.0], [0.0, 5.0, 2.0]);
        assert_m((a * b) * c, a * (b * c), 1e-10);
        // det by expansion along row 0: 1*(0-24) -2*(0-20) +3*(0-5) = -24+40-15 = 1
        assert!((a.det() - 1.0).abs() < 1e-12);
        assert!((a.det() * b.det() - (a * b).det()).abs() < 1e-9);
    }

    #[test]
    fn rotate_known_vectors() {
        let frac_pi_2 = std::f64::consts::FRAC_PI_2;
        // +90 deg about Z takes X to Y (right-hand rule)
        let rz = Mat3::rotation_z(frac_pi_2);
        assert_v(rz * Vec3::X, Vec3::Y, 1e-12);
        assert_v(rz * Vec3::Y, -Vec3::X, 1e-12);
        assert_v(rz * Vec3::Z, Vec3::Z, 1e-15);
        // +90 deg about X takes Y to Z
        let rx = Mat3::rotation_x(frac_pi_2);
        assert_v(rx * Vec3::Y, Vec3::Z, 1e-12);
        // +90 deg about Y takes Z to X
        let ry = Mat3::rotation_y(frac_pi_2);
        assert_v(ry * Vec3::Z, Vec3::X, 1e-12);
        // full turn = identity
        assert_m(
            Mat3::rotation_about_axis(Vec3::new(1.0, 2.0, -1.0).normalized(), std::f64::consts::TAU),
            Mat3::identity(),
            1e-12,
        );
    }

    #[test]
    fn rotation_is_orthonormal() {
        let r = Mat3::rotation_about_axis(Vec3::new(0.3, -0.8, 0.5).normalized(), 1.234);
        assert_m(r * r.transpose(), Mat3::identity(), 1e-12);
        assert!((r.det() - 1.0).abs() < 1e-12);
        // lengths preserved
        let v = Vec3::new(1.0, -5.0, 2.5);
        assert!((r * v).norm() - v.norm() < 1e-12);
    }

    #[test]
    fn tmul_matches_transpose_mul() {
        let a = Mat3::new([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 10.0]);
        let v = Vec3::new(1.0, -1.0, 2.0);
        assert_v(a.tmul(v), a.transpose() * v, 1e-15);
    }
}
