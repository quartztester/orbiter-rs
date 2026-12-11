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

    /// Quaternion reproducing a rotation matrix (Shepperd's trace method,
    /// all four branches). Exact inverse of [`Quat::to_mat3`].
    pub fn from_mat3(m: Mat3) -> Quat {
        let a = m.m;
        let tr = a[0][0] + a[1][1] + a[2][2];
        let (x, y, z, s) = if tr > 0.0 {
            let s = (1.0 + tr).sqrt() * 0.5;
            let q = 0.25 / s;
            (
                (a[2][1] - a[1][2]) * q,
                (a[0][2] - a[2][0]) * q,
                (a[1][0] - a[0][1]) * q,
                s,
            )
        } else if a[0][0] > a[1][1] && a[0][0] > a[2][2] {
            let x = (1.0 + a[0][0] - a[1][1] - a[2][2]).sqrt() * 0.5;
            let q = 0.25 / x;
            (
                x,
                (a[1][0] + a[0][1]) * q,
                (a[0][2] + a[2][0]) * q,
                (a[2][1] - a[1][2]) * q,
            )
        } else if a[1][1] > a[2][2] {
            let y = (1.0 + a[1][1] - a[0][0] - a[2][2]).sqrt() * 0.5;
            let q = 0.25 / y;
            (
                (a[1][0] + a[0][1]) * q,
                y,
                (a[2][1] + a[1][2]) * q,
                (a[0][2] - a[2][0]) * q,
            )
        } else {
            let z = (1.0 + a[2][2] - a[0][0] - a[1][1]).sqrt() * 0.5;
            let q = 0.25 / z;
            (
                (a[0][2] + a[2][0]) * q,
                (a[2][1] + a[1][2]) * q,
                z,
                (a[1][0] - a[0][1]) * q,
            )
        };
        Quat::new(x, y, z, s).normalized()
    }

    /// Attitude quaternion from upstream `AROT` Euler angles (radians),
    /// reproducing `Matrix::Set(const Vector &rot)`
    /// (orbiter-ref `Src/Orbiter/Vecmat.cpp:96-105`, used verbatim by
    /// `Vessel::SetGlobalOrientation`, `Vessel.cpp:909-924`):
    /// body→world matrix rows
    /// `[cy*cz, cy*sz, -sy; sx*sy*cz-cx*sz, sx*sy*sz+cx*cz, sx*cy;
    /// cx*sy*cz+sx*sz, cx*sy*sz-sx*cz, cx*cy]`.
    /// shortcut: undefined at the pitch pole |e.y| = 90° (|m13| = 1), same
    /// gimbal limit upstream's `EulerAngles` extraction has.
    pub fn from_euler_arot(e: Vec3) -> Quat {
        let (sinx, cosx) = (e.x.sin(), e.x.cos());
        let (siny, cosy) = (e.y.sin(), e.y.cos());
        let (sinz, cosz) = (e.z.sin(), e.z.cos());
        Quat::from_mat3(Mat3::new(
            [cosy * cosz, cosy * sinz, -siny],
            [
                sinx * siny * cosz - cosx * sinz,
                sinx * siny * sinz + cosx * cosz,
                sinx * cosy,
            ],
            [
                cosx * siny * cosz + sinx * sinz,
                cosx * siny * sinz - sinx * cosz,
                cosx * cosy,
            ],
        ))
    }

    /// `AROT` Euler angles (radians) of this body→world attitude: upstream
    /// `EulerAngles (const Matrix &R, Vector &e)` (orbiter-ref
    /// `Src/Orbiter/Util.h:51-56`), the exact inverse of
    /// [`Quat::from_euler_arot`] away from the pitch pole.
    pub fn to_euler_arot(self) -> Vec3 {
        let r = self.to_mat3().m;
        Vec3::new(
            r[1][2].atan2(r[2][2]),
            -r[0][2].clamp(-1.0, 1.0).asin(),
            r[0][1].atan2(r[0][0]),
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

    /// Hand-pinned AROT cases against the upstream `Matrix::Set(rot)`
    /// rows (Vecmat.cpp:103-105) — pins the handedness of both euler
    /// conversions, no identity shortcuts.
    fn upstream_matrix(e: Vec3) -> Mat3 {
        let (sinx, cosx) = (e.x.sin(), e.x.cos());
        let (siny, cosy) = (e.y.sin(), e.y.cos());
        let (sinz, cosz) = (e.z.sin(), e.z.cos());
        Mat3::new(
            [cosy * cosz, cosy * sinz, -siny],
            [
                sinx * siny * cosz - cosx * sinz,
                sinx * siny * sinz + cosx * cosz,
                sinx * cosy,
            ],
            [
                cosx * siny * cosz + sinx * sinz,
                cosx * siny * sinz - sinx * cosz,
                cosx * cosy,
            ],
        )
    }

    #[test]
    fn arot_euler_90deg_hand_pinned() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        // AROT (90, 0, 0): upstream matrix = Rx(-90) = [1,0,0; 0,0,1; 0,-1,0]
        let q = Quat::from_euler_arot(Vec3::new(std::f64::consts::FRAC_PI_2, 0.0, 0.0));
        assert!((q.v.x + h).abs() < 1e-12 && q.v.y.abs() < 1e-12 && q.v.z.abs() < 1e-12);
        assert!((q.s - h).abs() < 1e-12);
        let m = q.to_mat3().m;
        let want = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]];
        for (i, row) in m.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                assert!((v - want[i][j]).abs() < 1e-12, "m[{i}][{j}] = {v}");
            }
        }
        // AROT (0, 0, 90): matrix = Rz(-90) = [0,1,0; -1,0,0; 0,0,1]
        let q = Quat::from_euler_arot(Vec3::new(0.0, 0.0, std::f64::consts::FRAC_PI_2));
        assert!((q.v.z + h).abs() < 1e-12 && (q.s - h).abs() < 1e-12);
        // hand-multiplied Rx(-90)*Rz(-90) = [0,1,0; 0,0,1; 1,0,0]
        let q = Quat::from_euler_arot(Vec3::new(
            std::f64::consts::FRAC_PI_2,
            0.0,
            std::f64::consts::FRAC_PI_2,
        ));
        let got = q.to_mat3().m.map(|r| r.map(|v| (v * 1e12).round() / 1e12));
        assert_eq!(got, [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]);
        // extraction back from that matrix: e = (90, 0, 90) exactly
        let e = q.to_euler_arot();
        assert!((e.x - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert!(e.y.abs() < 1e-12);
        assert!((e.z - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }

    #[test]
    fn arot_euler_round_trips() {
        // incl. negative angles (fixture-style ISS attitude) and a 90° roll
        let d = std::f64::consts::PI / 180.0;
        for e in [
            Vec3::new(110.0 * d, -10.0 * d, 80.0 * d),
            Vec3::new(-110.0 * d, -15.0 * d, -84.0 * d),
            Vec3::new(90.0 * d, 0.0, 0.0),
            Vec3::new(-0.31, 0.47, -2.13),
            Vec3::new(0.05, -1.4, 3.0),
        ] {
            let back = Quat::from_euler_arot(e).to_euler_arot();
            assert!(
                (back - e).norm() < 1e-12,
                "e={e:?} back={back:?} err={:.3e}",
                (back - e).norm()
            );
            // and the quat reproduces the upstream matrix exactly
            let q = Quat::from_euler_arot(e);
            let m = q.to_mat3().m;
            let u = upstream_matrix(e).m;
            for (i, row) in m.iter().enumerate() {
                for (j, v) in row.iter().enumerate() {
                    assert!(
                        (v - u[i][j]).abs() < 1e-12,
                        "m[{i}][{j}] {v} vs {}",
                        u[i][j]
                    );
                }
            }
        }
    }

    #[test]
    fn from_mat3_inverts_to_mat3() {
        for e in [
            Vec3::new(0.3, -0.6, 1.2),
            Vec3::new(-2.0, 0.1, 0.4),
            Vec3::new(0.0, 0.0, -3.0),
        ] {
            let q = Quat::from_euler_arot(e);
            let r = Quat::from_mat3(q.to_mat3());
            assert!((r.v - q.v).norm().max((r.s - q.s).abs()) < 1e-12);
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
