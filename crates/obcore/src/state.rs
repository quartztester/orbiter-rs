// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Body state vectors and attitude quaternion (Orbiter `Quaternion` convention:
//! vector part (x,y,z) + scalar part `s`).

use crate::mat3::Mat3;
use crate::vec3::Vec3;

/// Quaternion (x, y, z, s) — vector part first, scalar last, as in Orbiter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub v: Vec3,
    pub s: f64,
}

impl Quat {
    /// Identity (no rotation).
    pub const IDENTITY: Quat = Quat {
        v: Vec3::ZERO,
        s: 1.0,
    };

    pub const fn new(x: f64, y: f64, z: f64, s: f64) -> Self {
        Quat {
            v: Vec3::new(x, y, z),
            s,
        }
    }

    pub fn norm(self) -> f64 {
        (self.v.length_sqr() + self.s * self.s).sqrt()
    }

    pub fn normalized(self) -> Quat {
        let n = self.norm();
        Quat {
            v: self.v * (1.0 / n),
            s: self.s / n,
        }
    }

    /// Rotation by `angle` radians about `axis` (right-hand rule).
    pub fn from_axis_angle(axis: Vec3, angle: f64) -> Quat {
        let a = axis.normalized();
        let (sin_h, cos_h) = ((angle * 0.5).sin(), (angle * 0.5).cos());
        Quat {
            v: a * sin_h,
            s: cos_h,
        }
    }

    /// Rotation matrix equivalent (Orbiter `Matrix::Set(Quaternion)`).
    pub fn to_mat3(self) -> Mat3 {
        let q = self.normalized();
        let (x, y, z, s) = (q.v.x, q.v.y, q.v.z, q.s);
        Mat3::new(
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - z * s),
                2.0 * (x * z + y * s),
            ],
            [
                2.0 * (x * y + z * s),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - x * s),
            ],
            [
                2.0 * (x * z - y * s),
                2.0 * (y * z + x * s),
                1.0 - 2.0 * (x * x + y * y),
            ],
        )
    }
}

impl Default for Quat {
    fn default() -> Self {
        Quat::IDENTITY
    }
}

/// Translational (and optionally rotational) state of a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyState {
    pub pos: Vec3,
    pub vel: Vec3,
    /// Attitude; `None` for point-mass bodies.
    pub quat: Option<Quat>,
}

impl BodyState {
    pub const fn new(pos: Vec3, vel: Vec3) -> Self {
        BodyState {
            pos,
            vel,
            quat: None,
        }
    }

    pub const fn with_attitude(pos: Vec3, vel: Vec3, quat: Quat) -> Self {
        BodyState {
            pos,
            vel,
            quat: Some(quat),
        }
    }

    pub fn speed(self) -> f64 {
        self.vel.norm()
    }

    pub fn distance(self) -> f64 {
        self.pos.norm()
    }

    /// Specific orbital energy for gravitational parameter mu.
    pub fn specific_energy(self, mu: f64) -> f64 {
        0.5 * self.vel.length_sqr() - mu / self.pos.norm()
    }

    /// Specific angular momentum vector.
    pub fn ang_momentum(self) -> Vec3 {
        self.pos.cross(self.vel)
    }
}

impl Default for BodyState {
    fn default() -> Self {
        BodyState {
            pos: Vec3::ZERO,
            vel: Vec3::ZERO,
            quat: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quat_identity_rotates_nothing() {
        let v = Vec3::new(1.0, 2.0, 3.0);
        let m = Quat::IDENTITY.to_mat3();
        assert!(((m * v) - v).norm() < 1e-15);
    }

    #[test]
    fn quat_matches_matrix_rotation() {
        let axis = Vec3::new(0.3, -0.7, 0.62).normalized();
        let ang = 0.9;
        let qm = Quat::from_axis_angle(axis, ang).to_mat3();
        let rm = Mat3::rotation_about_axis(axis, ang);
        for v in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::new(1.0, 2.0, -3.0)] {
            assert!(((qm * v) - (rm * v)).norm() < 1e-12, "{v:?}");
        }
    }

    #[test]
    fn state_basics() {
        let s = BodyState::new(Vec3::new(3.0, 4.0, 0.0), Vec3::new(0.0, 0.0, 5.0));
        assert!((s.distance() - 5.0).abs() < 1e-15);
        assert!((s.speed() - 5.0).abs() < 1e-15);
        assert_eq!(s.quat, None);
        let h = s.ang_momentum();
        assert!(((h - Vec3::new(20.0, -15.0, 0.0)).norm()) < 1e-12);
        let e = s.specific_energy(40.0); // 0.5*25 - 40/5 = 4.5
        assert!((e - 4.5).abs() < 1e-12);
        let s2 = BodyState::with_attitude(s.pos, s.vel, Quat::IDENTITY);
        assert_eq!(s2.quat, Some(Quat::IDENTITY));
    }
}
