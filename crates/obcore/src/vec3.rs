// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! f64 3-vector, mirroring Orbiter's `Vector` class (Src/Orbiter/Vecmat.h).

use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    pub const X: Vec3 = Vec3 {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    pub const Y: Vec3 = Vec3 {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    pub const Z: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Vec3 { x, y, z }
    }

    pub fn dot(self, b: Vec3) -> f64 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }

    pub fn cross(self, b: Vec3) -> Vec3 {
        Vec3::new(
            self.y * b.z - self.z * b.y,
            self.z * b.x - self.x * b.z,
            self.x * b.y - self.y * b.x,
        )
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// Alias for [`Vec3::length`] — Orbiter calls this `norm`.
    pub fn norm(self) -> f64 {
        self.length()
    }

    pub fn length_sqr(self) -> f64 {
        self.dot(self)
    }

    /// Unit vector in this direction. Zero vector maps to NaN (no silent fallback).
    pub fn normalized(self) -> Vec3 {
        let n = self.length();
        self * (1.0 / n)
    }

    /// In-place normalize; returns the old length.
    pub fn normalize(&mut self) -> f64 {
        let n = self.length();
        *self = *self * (1.0 / n);
        n
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, b: Vec3) -> Vec3 {
        Vec3::new(self.x + b.x, self.y + b.y, self.z + b.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, b: Vec3) -> Vec3 {
        Vec3::new(self.x - b.x, self.y - b.y, self.z - b.z)
    }
}

impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }
}

impl Mul<f64> for Vec3 {
    type Output = Vec3;
    fn mul(self, f: f64) -> Vec3 {
        Vec3::new(self.x * f, self.y * f, self.z * f)
    }
}

impl Mul<Vec3> for Vec3 {
    type Output = Vec3;
    /// Component-wise product (Orbiter's `Vector operator*(Vector)`).
    fn mul(self, b: Vec3) -> Vec3 {
        Vec3::new(self.x * b.x, self.y * b.y, self.z * b.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_v(a: Vec3, b: Vec3, eps: f64) {
        assert!((a - b).norm() < eps, "{a:?} vs {b:?}");
    }

    #[test]
    fn add_sub_scale() {
        let a = Vec3::new(1.0, 2.0, 3.0);
        let b = Vec3::new(-0.5, 4.0, 1.5);
        assert_v(a + b, Vec3::new(0.5, 6.0, 4.5), 1e-15);
        assert_v(a - b, Vec3::new(1.5, -2.0, 1.5), 1e-15);
        assert_v(a * 2.5, Vec3::new(2.5, 5.0, 7.5), 1e-15);
        assert_v(-a, Vec3::new(-1.0, -2.0, -3.0), 1e-15);
    }

    #[test]
    fn dot_symmetric() {
        let a = Vec3::new(1.0, -2.0, 3.0);
        let b = Vec3::new(0.5, 4.0, -1.0);
        assert_eq!(a.dot(b), b.dot(a));
        assert!((a.dot(b) - (0.5 - 8.0 - 3.0)).abs() < 1e-15);
    }

    #[test]
    fn cross_anticommutative_and_orthogonal() {
        let a = Vec3::new(1.0, 2.0, -1.0);
        let b = Vec3::new(3.0, -1.0, 0.5);
        let c = a.cross(b);
        assert_v(c, -b.cross(a), 1e-12); // a×b = -(b×a)
        assert!(c.dot(a).abs() < 1e-12); // ⊥ a
        assert!(c.dot(b).abs() < 1e-12); // ⊥ b
    }

    #[test]
    fn cross_basis() {
        assert_v(Vec3::X.cross(Vec3::Y), Vec3::Z, 1e-15);
        assert_v(Vec3::Y.cross(Vec3::Z), Vec3::X, 1e-15);
        assert_v(Vec3::Z.cross(Vec3::X), Vec3::Y, 1e-15);
    }

    #[test]
    fn lagrange_identity() {
        // |a×b|² + (a·b)² = |a|²|b|²
        let a = Vec3::new(1.5, -2.5, 0.25);
        let b = Vec3::new(-0.75, 3.5, 2.0);
        let lhs = a.cross(b).length_sqr() + a.dot(b) * a.dot(b);
        let rhs = a.length_sqr() * b.length_sqr();
        assert!((lhs - rhs).abs() < 1e-10 * rhs);
    }

    #[test]
    fn normalize() {
        let a = Vec3::new(3.0, 0.0, -4.0);
        assert!((a.norm() - 5.0).abs() < 1e-15);
        let u = a.normalized();
        assert!((u.norm() - 1.0).abs() < 1e-15);
        assert_v(u, Vec3::new(0.6, 0.0, -0.8), 1e-15);
        let mut m = a;
        let n = m.normalize();
        assert!((n - 5.0).abs() < 1e-15);
        assert_v(m, u, 1e-15);
    }
}
