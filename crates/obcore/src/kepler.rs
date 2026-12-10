// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Keplerian orbital elements.

use crate::vec3::Vec3;

/// Classical Keplerian elements. Angles in radians, `a` in metres (or any
/// length unit consistent with `mu`), `M` is mean anomaly at epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeplerElements {
    /// Semi-major axis
    pub a: f64,
    /// Eccentricity
    pub e: f64,
    /// Inclination (i)
    pub i: f64,
    /// Longitude of ascending node (Omega)
    pub omega_asc: f64,
    /// Argument of periapsis (omega)
    pub arg_peri: f64,
    /// Mean anomaly at epoch (M)
    pub mean_anom: f64,
}

impl KeplerElements {
    pub const fn new(
        a: f64,
        e: f64,
        i: f64,
        omega_asc: f64,
        arg_peri: f64,
        mean_anom: f64,
    ) -> Self {
        KeplerElements {
            a,
            e,
            i,
            omega_asc,
            arg_peri,
            mean_anom,
        }
    }

    /// Mean motion n = sqrt(mu / a^3) [rad per time-unit of mu].
    pub fn mean_motion(&self, mu: f64) -> f64 {
        (mu / (self.a * self.a * self.a)).sqrt()
    }

    /// Orbital period T = 2*pi/n.
    pub fn period(&self, mu: f64) -> f64 {
        std::f64::consts::TAU / self.mean_motion(mu)
    }

    /// Mean anomaly after `dt` time units: M(t) = M0 + n*dt, wrapped to [0, 2pi).
    pub fn mean_anomaly_at(&self, mu: f64, dt: f64) -> f64 {
        let m = self.mean_anom + self.mean_motion(mu) * dt;
        m.rem_euclid(std::f64::consts::TAU)
    }

    /// Solve Kepler's equation M = E - e sin E for eccentric anomaly E
    /// (Newton iteration, converges for e < 1).
    pub fn eccentric_anomaly(&self, mean_anom: f64) -> f64 {
        let two_pi = std::f64::consts::TAU;
        let mut e_anom = mean_anom.rem_euclid(two_pi);
        for _ in 0..50 {
            let f = e_anom - self.e * e_anom.sin() - mean_anom;
            let fp = 1.0 - self.e * e_anom.cos();
            let dx = f / fp;
            e_anom -= dx;
            if dx.abs() < 1e-14 {
                break;
            }
        }
        e_anom
    }

    /// Position in the perifocal frame at a given mean anomaly.
    pub fn perifocal_position(&self, mean_anom: f64) -> Vec3 {
        let e_anom = self.eccentric_anomaly(mean_anom);
        Vec3::new(
            self.a * (e_anom.cos() - self.e),
            self.a * (1.0 - self.e * self.e).sqrt() * e_anom.sin(),
            0.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Gaussian gravitational constant style: mu_sun such that a=1 AU gives n=2pi/yr
    const AU: f64 = 1.495978707e11;
    const YEAR_S: f64 = 3.155815e7; // sidereal year, s
    const MU_EARTH: f64 = 3.986004418e14; // m^3/s^2
    const MU_SUN: f64 = 1.32712440018e20;

    #[test]
    fn earth_mean_motion_sanity() {
        // Earth around Sun: a ~ 1 AU, mu = mu_sun -> period ~ 1 sidereal year
        let earth = KeplerElements::new(AU, 0.0167, 0.0, 0.0, 0.0, 0.0);
        let n = earth.mean_motion(MU_SUN);
        let n_year = n * YEAR_S; // rad per year
        assert!(
            (n_year - std::f64::consts::TAU).abs() / std::f64::consts::TAU < 1e-3,
            "n = {n_year} rad/yr, expected ~2pi"
        );
        let t_yr = earth.period(MU_SUN) / YEAR_S;
        assert!((t_yr - 1.0).abs() < 1e-3);
    }

    #[test]
    fn leo_mean_motion_sanity() {
        // 7000 km orbit radius -> period ~ 97.2 min (2*pi*sqrt(a^3/mu))
        let leo = KeplerElements::new(7.0e6, 0.001, 0.0, 0.0, 0.0, 0.0);
        let t_min = leo.period(MU_EARTH) / 60.0;
        assert!((t_min - 97.2).abs() < 0.5, "period {t_min} min");
        // higher orbit = slower (Kepler's third law)
        let geo = KeplerElements::new(4.2164e7, 0.0, 0.0, 0.0, 0.0, 0.0);
        assert!(geo.mean_motion(MU_EARTH) < leo.mean_motion(MU_EARTH));
        let t_hr = geo.period(MU_EARTH) / 3600.0;
        assert!((t_hr - 23.93).abs() < 0.1, "GEO period {t_hr} h");
    }

    #[test]
    fn kepler_equation_solves() {
        for e in [0.0, 0.1, 0.5, 0.9] {
            let el = KeplerElements::new(1.0, e, 0.0, 0.0, 0.0, 0.0);
            for m in [0.0, 0.7, std::f64::consts::PI, 5.5] {
                let ea = el.eccentric_anomaly(m);
                assert!((ea - e * ea.sin() - m).abs() < 1e-10, "e={e} M={m}");
            }
        }
    }

    #[test]
    fn circular_perifocal_radius_constant() {
        let el = KeplerElements::new(1.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for m in [0.0, 1.0, 3.0, 6.0] {
            let p = el.perifocal_position(m);
            assert!((p.norm() - 1.0).abs() < 1e-12);
        }
        // elliptical: periapsis and apoapsis distances
        let el = KeplerElements::new(2.0, 0.5, 0.0, 0.0, 0.0, 0.0);
        let peri = el.perifocal_position(0.0).norm();
        let apo = el.perifocal_position(std::f64::consts::PI).norm();
        assert!((peri - 1.0).abs() < 1e-10); // a(1-e)
        assert!((apo - 3.0).abs() < 1e-10); // a(1+e)
    }

    #[test]
    fn mean_anomaly_wraps() {
        let el = KeplerElements::new(1.0, 0.1, 0.0, 0.0, 0.0, 6.0);
        let m = el.mean_anomaly_at(1.0, 0.0);
        assert!((0.0..std::f64::consts::TAU).contains(&m));
    }
}
